import AmuxAppCore
import AmuxCore
import Darwin
import Foundation

/// What the scripted account service will answer for sign-in in a driven
/// journey (`door.cloud`). Every field defaults so a driver states only what
/// it is changing.
public struct CloudScript: Codable, Sendable, Equatable {
    /// `succeeds`, `cancelled`, `refused` or `offline`.
    public var signIn = "succeeds"
    public var account = "ada"
    public var email = "ada@example.com"
    public var displayName: String?
    public var reason = "amux.sh could not sign this account in"
    public var entitlement = "active"
    public var source = "web"
    public var token: String? = "scripted-connect-token"
    public var relayHost = "relay.example"
    public var relayPort = 443
    public var deletion = "deleted"
    public var recordPurchase = "accepted"
    public var purchaseReason = "amux.sh could not accept that purchase"
    public var manageURL = "https://apps.apple.com/account/subscriptions"
    public var latencyMillis = 0

    public init() {}

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        func said(_ key: CodingKeys, _ fallback: String) throws -> String {
            try fields.decodeIfPresent(String.self, forKey: key) ?? fallback
        }
        signIn = try said(.signIn, signIn)
        account = try said(.account, account)
        email = try said(.email, email)
        displayName = try fields.decodeIfPresent(String.self, forKey: .displayName)
        reason = try said(.reason, reason)
        entitlement = try said(.entitlement, entitlement)
        source = try said(.source, source)
        token = fields.contains(.token)
            ? try fields.decodeIfPresent(String.self, forKey: .token) : token
        relayHost = try said(.relayHost, relayHost)
        relayPort = try fields.decodeIfPresent(Int.self, forKey: .relayPort) ?? relayPort
        deletion = try said(.deletion, deletion)
        recordPurchase = try said(.recordPurchase, recordPurchase)
        purchaseReason = try said(.purchaseReason, purchaseReason)
        manageURL = try said(.manageURL, manageURL)
        latencyMillis = try fields.decodeIfPresent(Int.self, forKey: .latencyMillis)
            ?? latencyMillis
    }
}

/// In-process scripted sign-in responder for journeys driving `PhoneHost`:
/// answers `SignInWent` without opening a browser and records the exact calls
/// made (`signIn select`, `signIn hint <email>`, `handOver <account>`,
/// `forgetSession <account>`, `recordPurchase <account>`).
public final class ScriptedSignIn: @unchecked Sendable {
    private let lock = NSLock()
    private var current: CloudScript
    private var recorded: [String] = []
    private var waiters: [CheckedContinuation<Void, Never>] = []
    private var tokenAccounts: [String: String] = [:]
    private var proxy: ScriptedCloudProxy?
    private var fallbackRelay: (host: String, port: Int)?
    private var purchaseAcceptedFlag = false

    public init(script: CloudScript = CloudScript()) {
        self.current = script
    }

    public func startProxy(portFile: URL?, fallbackRelayURL: String? = nil) {
        lock.withLock {
            if let fallbackRelayURL, let url = URL(string: fallbackRelayURL),
               let host = url.host, let port = url.port {
                fallbackRelay = (host, port)
            }
            if proxy == nil {
                proxy = ScriptedCloudProxy(owner: self, portFile: portFile)
            }
        }
    }

    public var proxyURL: String? {
        lock.withLock { proxy?.baseURL }
    }

    public var script: CloudScript {
        get { lock.withLock { current } }
        set {
            let wake = lock.withLock { () -> [CheckedContinuation<Void, Never>] in
                current = newValue
                let pending = waiters
                waiters = []
                return pending
            }
            for continuation in wake { continuation.resume() }
        }
    }

    public var calls: [String] { lock.withLock { recorded } }

    public func reset() {
        lock.withLock {
            recorded = []
            purchaseAcceptedFlag = false
        }
    }

    fileprivate var purchaseAccepted: Bool {
        get { lock.withLock { purchaseAcceptedFlag } }
        set { lock.withLock { purchaseAcceptedFlag = newValue } }
    }

    public func record(_ call: String) {
        lock.withLock { recorded.append(call) }
    }

    public func forgetSession(_ account: String) {
        record("forgetSession \(account)")
    }

    fileprivate func account(forToken token: String?) -> String {
        lock.withLock {
            if let token, let name = tokenAccounts[token] { return name }
            return current.account
        }
    }

    fileprivate func upstreamTarget() -> (host: String, port: Int) {
        lock.withLock {
            if current.relayHost != "relay.example" {
                return (current.relayHost, current.relayPort)
            }
            if let fallbackRelay { return fallbackRelay }
            return (current.relayHost, current.relayPort)
        }
    }

    public func signIn(
        hint: String?, onMismatch: @MainActor (String?) -> Void
    ) async -> SignInWent {
        record(hint.map { "signIn hint \($0)" } ?? "signIn select")
        let started = ContinuousClock.now
        while true {
            let snap = script
            guard snap.latencyMillis > 0 else { break }
            let elapsed = ContinuousClock.now - started
            let target = Duration.milliseconds(snap.latencyMillis)
            guard elapsed < target else { break }
            let remaining = target - elapsed
            await sleepOrScriptChange(min(remaining, .milliseconds(200)))
        }
        let snap = script
        switch snap.signIn.lowercased() {
        case "cancelled":
            return .cancelled
        case "refused":
            return .failed(snap.reason)
        case "offline":
            return .failed("No network connection")
        default:
            let service = proxyURL ?? "http://\(snap.relayHost):\(snap.relayPort)"
            let token = snap.token ?? "amux_session-\(snap.account)"
            lock.withLock { tokenAccounts[token] = snap.account }
            if let hint, hint.caseInsensitiveCompare(snap.email) != .orderedSame {
                await onMismatch(snap.account)
            } else {
                await onMismatch(nil)
                record("handOver \(snap.account)")
            }
            return .signedIn(SignedIn(
                service: service,
                subject: snap.account,
                email: snap.email,
                sessionToken: token
            ))
        }
    }

    private func sleepOrScriptChange(_ duration: Duration) async {
        await withTaskGroup(of: Void.self) { group in
            group.addTask { try? await Task.sleep(for: duration) }
            group.addTask { [weak self] in
                await withCheckedContinuation { continuation in
                    guard let self else {
                        continuation.resume()
                        return
                    }
                    self.lock.withLock { self.waiters.append(continuation) }
                }
            }
            await group.next()
            group.cancelAll()
        }
    }
}

/// Loopback HTTP proxy for scripted journeys: intercepts `POST /api/purchases`
/// and `POST /api/auth/logout` so Rust's `app-driver` HTTP calls honour
/// `CloudScript` and record into `ScriptedSignIn.calls`, forwarding every
/// other endpoint straight to the served test relay.
private final class ScriptedCloudProxy: @unchecked Sendable {
    private let fd: Int32
    let port: UInt16
    private weak var owner: ScriptedSignIn?

    var baseURL: String { "http://127.0.0.1:\(port)" }

    init?(owner: ScriptedSignIn, portFile: URL?) {
        self.owner = owner
        let preferred = portFile
            .flatMap { try? String(contentsOf: $0, encoding: .utf8) }
            .flatMap { UInt16($0.trimmingCharacters(in: .whitespacesAndNewlines)) }
        guard let bound = Self.bindSocket(preferred: preferred) ?? Self.bindSocket(preferred: 0) else {
            return nil
        }
        self.fd = bound.fd
        self.port = bound.port
        if let portFile {
            try? FileManager.default.createDirectory(
                at: portFile.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? "\(bound.port)\n".write(to: portFile, atomically: true, encoding: .utf8)
        }
        Thread.detachNewThread { [weak self] in
            self?.acceptLoop()
        }
    }

    private static func bindSocket(preferred: UInt16?) -> (fd: Int32, port: UInt16)? {
        guard let preferred else { return nil }
        let sock = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard sock >= 0 else { return nil }
        var one: Int32 = 1
        setsockopt(sock, SOL_SOCKET, SO_REUSEADDR, &one, socklen_t(MemoryLayout<Int32>.size))
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = preferred.bigEndian
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))
        let bindRes = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.bind(sock, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bindRes == 0, Darwin.listen(sock, 32) == 0 else {
            Darwin.close(sock)
            return nil
        }
        var actual = sockaddr_in()
        var len = socklen_t(MemoryLayout<sockaddr_in>.size)
        let nameRes = withUnsafeMutablePointer(to: &actual) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.getsockname(sock, $0, &len)
            }
        }
        guard nameRes == 0 else {
            Darwin.close(sock)
            return nil
        }
        return (sock, UInt16(bigEndian: actual.sin_port))
    }

    private func acceptLoop() {
        while true {
            let client = Darwin.accept(fd, nil, nil)
            if client < 0 {
                if errno == EINTR { continue }
                return
            }
            var nosig: Int32 = 1
            setsockopt(client, SOL_SOCKET, SO_NOSIGPIPE, &nosig, socklen_t(MemoryLayout<Int32>.size))
            Thread.detachNewThread { [weak self] in
                self?.handle(client)
            }
        }
    }

    private func handle(_ client: Int32) {
        defer { Darwin.close(client) }
        guard let req = readRequest(client), let owner else { return }
        let bearer = req.headers["authorization"].flatMap { value -> String? in
            let trimmed = value.trimmingCharacters(in: .whitespaces)
            guard trimmed.lowercased().hasPrefix("bearer ") else { return nil }
            return String(trimmed.dropFirst(7)).trimmingCharacters(in: .whitespaces)
        }
        let account = owner.account(forToken: bearer)
        let pathOnly = req.path.split(separator: "?", maxSplits: 1).first.map(String.init) ?? req.path

        if req.method == "POST", pathOnly == "/api/purchases" {
            owner.record("recordPurchase \(account)")
            let snap = owner.script
            switch snap.recordPurchase.lowercased() {
            case "network":
                // Close without writing any HTTP response so reqwest sees a network error.
                return
            case "accepted":
                owner.purchaseAccepted = true
                writeResponse(client, status: 202, reason: "Accepted", body: Data("{}".utf8))
                return
            case "unauthenticated":
                writeResponse(client, status: 401, reason: "Unauthorized", body: Data("{}".utf8))
                return
            default:
                let msg = snap.purchaseReason.replacingOccurrences(of: "\"", with: "\\\"")
                writeResponse(
                    client, status: 400, reason: "Bad Request",
                    body: Data("{\"error\":\"\(msg)\"}".utf8))
                return
            }
        }

        if req.method == "POST", pathOnly == "/api/auth/logout" {
            owner.record("forgetSession \(account)")
        }

        // Forward to the real net-harness relay.
        let upstream = owner.upstreamTarget()
        guard let url = URL(string: "http://\(upstream.host):\(upstream.port)\(req.path)") else {
            writeResponse(client, status: 502, reason: "Bad Gateway", body: Data())
            return
        }
        var urlRequest = URLRequest(url: url)
        urlRequest.httpMethod = req.method
        if let auth = req.headers["authorization"] {
            urlRequest.setValue(auth, forHTTPHeaderField: "Authorization")
        }
        if let ct = req.headers["content-type"] {
            urlRequest.setValue(ct, forHTTPHeaderField: "Content-Type")
        }
        if !req.body.isEmpty {
            urlRequest.httpBody = req.body
        }
        final class ReplyBox: @unchecked Sendable {
            var status = 502
            var contentType = "application/json"
            var body = Data()
        }
        let reply = ReplyBox()
        let done = DispatchSemaphore(value: 0)
        let task = URLSession.shared.dataTask(with: urlRequest) { data, response, _ in
            if let http = response as? HTTPURLResponse {
                reply.status = http.statusCode
                if let ct = http.value(forHTTPHeaderField: "Content-Type") {
                    reply.contentType = ct
                }
            }
            if let data { reply.body = data }
            done.signal()
        }
        task.resume()
        _ = done.wait(timeout: .now() + 15)
        var responseBody = reply.body
        if pathOnly == "/api/connect",
           owner.script.entitlement.lowercased() == "none",
           !owner.purchaseAccepted,
           let text = String(data: responseBody, encoding: .utf8),
           text.contains("\"tier\":\"pro\"") {
            responseBody = Data(text.replacingOccurrences(of: "\"tier\":\"pro\"", with: "\"tier\":\"free\"").utf8)
        }
        writeResponse(
            client, status: reply.status, reason: "OK",
            contentType: reply.contentType, body: responseBody)
    }

    private struct HTTPReq {
        let method: String
        let path: String
        let headers: [String: String]
        let body: Data
    }

    private func readRequest(_ client: Int32) -> HTTPReq? {
        var buffer = Data()
        var chunk = [UInt8](repeating: 0, count: 4096)
        let separator = Data([13, 10, 13, 10])
        var headerEnd: Data.Index?
        while headerEnd == nil {
            let n = Darwin.recv(client, &chunk, chunk.count, 0)
            if n <= 0 { return nil }
            buffer.append(contentsOf: chunk[0..<n])
            if let range = buffer.range(of: separator) {
                headerEnd = range.upperBound
            }
            if buffer.count > 65536 { return nil }
        }
        guard let end = headerEnd,
              let head = String(data: buffer[..<end], encoding: .utf8)
        else { return nil }
        let lines = head.components(separatedBy: "\r\n")
        guard let first = lines.first else { return nil }
        let parts = first.split(separator: " ")
        guard parts.count >= 2 else { return nil }
        let method = String(parts[0])
        let path = String(parts[1])
        var headers: [String: String] = [:]
        for line in lines.dropFirst() where !line.isEmpty {
            if let colon = line.firstIndex(of: ":") {
                let k = line[..<colon].trimmingCharacters(in: .whitespaces).lowercased()
                let v = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
                headers[k] = v
            }
        }
        let expected = headers["content-length"].flatMap { Int($0) } ?? 0
        var body = Data(buffer[end...])
        while body.count < expected {
            let n = Darwin.recv(client, &chunk, chunk.count, 0)
            if n <= 0 { break }
            body.append(contentsOf: chunk[0..<n])
        }
        if body.count > expected { body = Data(body.prefix(expected)) }
        return HTTPReq(method: method, path: path, headers: headers, body: body)
    }

    private func writeResponse(
        _ client: Int32, status: Int, reason: String,
        contentType: String = "application/json", body: Data
    ) {
        let header = "HTTP/1.1 \(status) \(reason)\r\nContent-Type: \(contentType)\r\nContent-Length: \(body.count)\r\nConnection: close\r\n\r\n"
        var payload = Data(header.utf8)
        payload.append(body)
        payload.withUnsafeBytes { ptr in
            guard let base = ptr.baseAddress else { return }
            var sent = 0
            while sent < payload.count {
                let n = Darwin.send(client, base.advanced(by: sent), payload.count - sent, 0)
                if n <= 0 { break }
                sent += n
            }
        }
    }
}
