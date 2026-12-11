import AmuxPreview
import AmuxValues
import Foundation
import Network
import XCTest

/// A page that does not load says why, and loads once it can: the address
/// that failed, not the one the web view still holds.
@MainActor
final class PreviewRetryTests: XCTestCase {
    /// Coming back from the background, a page can reload a moment before
    /// the link to its device has returned.
    func testAPageTheDeviceCouldNotBeReachedForLoadsOnceItIsBack() async throws {
        let device = FlakyDevice()
        let page = page(on: device)
        defer { page.close() }
        page.open("http://site-0b6e.localhost:5173/")

        try await until("the page fails as unreachable") { page.failure?.kind == .unreachable }
        device.proxy?.reachable = true
        try await until("the page loads once the device is back") {
            page.failure == nil && page.title == "Back on the desk"
        }
    }

    func testALinkThatFailsIsTriedAgainRatherThanThePageItWasOn() async throws {
        let device = FlakyDevice()
        device.port = 5174
        let page = page(on: device)
        defer { page.close() }
        page.open("http://site-0b6e.localhost:5173/")
        try await until("the proxy opens") { device.proxy != nil }
        // Nothing the proxy says is about this page: it asked for 5173.
        try await until("the page fails") { page.failure != nil }
        XCTAssertEqual(page.failure?.kind, .failed)
        device.proxy?.reachable = true
        page.reload()
        try await until("the page loads") { page.failure == nil && page.title == "Back on the desk" }

        device.proxy?.reachable = false
        _ = try? await page.webView?.evaluateJavaScript("location.href = 'http://site-0b6e.localhost:5174/next'; 0")
        try await until("the link fails") { page.failure?.kind == .unreachable }
        XCTAssertEqual(page.address, "http://site-0b6e.localhost:5174/next")
        device.proxy?.reachable = true
        try await until("the link loads") {
            page.failure == nil && page.webView?.url?.absoluteString == "http://site-0b6e.localhost:5174/next"
        }
    }

    func testAPageWhoseProcessStopsLoadsAgainOnce() async throws {
        let device = FlakyDevice()
        device.reachable = true
        let page = page(on: device)
        defer { page.close() }
        page.open("http://site-0b6e.localhost:5173/")
        try await until("the page loads") { page.title == "Back on the desk" && !page.loading }
        // A dialog with no window to draw over answers as cancelled.
        let confirmed = try await page.webView?.evaluateJavaScript("confirm('Delete it?')") as? Bool
        XCTAssertEqual(confirmed, false)

        let first = try stop(page)
        try await until("the page loads again") { process(page) != first && process(page) > 0 && !page.loading }
        let words = try await page.webView?.evaluateJavaScript("document.body.innerText") as? String
        XCTAssertEqual(words, "Back")
        XCTAssertNil(page.failure)
        _ = try stop(page)
        try await until("a page that keeps stopping says so") { page.failure?.title == "This page stopped" }
        page.reload()
        try await until("Reload loads it") { page.failure == nil && page.title == "Back on the desk" }
    }

    /// Ends the page's process, as the system does to free memory, and
    /// answers which it was.
    private func stop(_ page: PreviewPage) throws -> Int32 {
        let running = process(page)
        guard running > 0 else { throw PreviewFailure(kind: .failed, title: "", detail: "the page has no process") }
        XCTAssertEqual(kill(running, SIGKILL), 0)
        return running
    }

    private func process(_ page: PreviewPage) -> Int32 {
        page.webView?.value(forKey: "_webProcessIdentifier") as? Int32 ?? 0
    }

    func testAFileThatCannotBeReadSaysWhyInPlaceOfThePage() async throws {
        let page = PreviewPage(
            source: .file(
                path: "/site/report.html",
                read: { _ in .failure(PreviewFailure(kind: .failed, title: "", detail: "desk has no such file")) }),
            rules: rules, device: "desk", label: "report.html", loopback: .thisDevice)
        defer { page.close() }
        page.openFile()
        try await until("the page fails") { page.failure != nil }
        XCTAssertEqual(page.failure?.detail, "desk has no such file")
    }

    private func page(on device: FlakyDevice) -> PreviewPage {
        let target = PreviewTarget(
            hostId: [2], device: "desk", workspaceId: "0b6e1f4c-2d3a-5e7f-8a9b-0c1d2e3f4a5b",
            name: "site-0b6e.localhost", label: "site")
        let workspace = PreviewWorkspace(
            target: target, account: "retry-test", device: device)
        return PreviewPage(
            source: .workspace(workspace), rules: rules, device: "desk", label: "site", loopback: .thisDevice)
    }

    private let rules = PreviewRules(
        link: { _, _ in nil },
        typed: { typed, _ in .elsewhere(url: typed) },
        shown: { url, _ in url },
        pageURL: { base, path in base + path },
        pagePath: { path in path })

    private func until(_ what: String, within seconds: Double = 20, _ holds: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while !holds() {
            if Date() > deadline { return XCTFail("timed out waiting until \(what)") }
            try await Task.sleep(for: .milliseconds(50))
        }
    }
}

/// The device as the runtime presents it: unreachable while its proxy
/// refuses, as a link that has not come back reads.
@MainActor private final class FlakyDevice: PreviewDevice {
    var proxy: FlakyProxy?
    /// Whether its proxy answers from the start.
    var reachable = false
    /// The port its last failed connection asked for.
    var port: UInt16 = 5173

    func openProxy(hostId: [UInt8]) async -> Result<PreviewProxy, PreviewFailure> {
        guard let proxy = try? FlakyProxy(), let port = await proxy.ready() else {
            return .failure(PreviewFailure(kind: .failed, title: "The test's proxy didn't start", detail: ""))
        }
        proxy.reachable = reachable
        self.proxy = proxy
        return .success(PreviewProxy(preview: 1, port: port))
    }

    func closeProxy(_ preview: UInt64) {
        proxy?.stop()
        proxy = nil
    }

    func problem(_ preview: UInt64) -> PreviewProblem? {
        proxy?.reachable == true
            ? nil
            : PreviewProblem(
                kind: .unreachable, host: "site-0b6e.localhost", port: port, title: "desk can't be reached",
                detail: "The preview loads again once desk is back online.")
    }

    func cut(_ preview: UInt64) -> Bool { false }
}

/// A SOCKS5 listener on `127.0.0.1` that answers "host unreachable" until
/// it is told the device is back, then serves one small page.
private final class FlakyProxy: @unchecked Sendable {
    private let listener: NWListener
    private let queue = DispatchQueue(label: "retry-test-proxy")
    private let lock = NSLock()
    private var isReachable = false

    var reachable: Bool {
        get { lock.withLock { isReachable } }
        set { lock.withLock { isReachable = newValue } }
    }

    init() throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: parameters)
    }

    func ready() async -> UInt16? {
        await withCheckedContinuation { (done: CheckedContinuation<UInt16?, Never>) in
            let once = Once(done)
            listener.stateUpdateHandler = { [listener] state in
                switch state {
                case .ready: once.resume(listener.port?.rawValue)
                case .failed, .cancelled: once.resume(nil)
                default: break
                }
            }
            listener.newConnectionHandler = { [self] connection in serve(connection) }
            listener.start(queue: queue)
        }
    }

    func stop() { listener.cancel() }

    private func serve(_ connection: NWConnection) {
        connection.start(queue: queue)
        connection.receive(minimumIncompleteLength: 2, maximumLength: 257) { [self] _, _, _, error in
            guard error == nil else { return connection.cancel() }
            connection.send(content: Data([5, 0]), completion: .contentProcessed { _ in })
            connection.receive(minimumIncompleteLength: 5, maximumLength: 300) { [self] _, _, _, error in
                guard error == nil else { return connection.cancel() }
                let up = reachable
                // 4 is "host unreachable".
                connection.send(
                    content: Data([5, up ? 0 : 4, 0, 1, 0, 0, 0, 0, 0, 0]),
                    completion: .contentProcessed { _ in if !up { connection.cancel() } })
                if up { answer(connection, Data()) }
            }
        }
    }

    private func answer(_ connection: NWConnection, _ so: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [self] data, _, done, error in
            var read = so
            if let data { read.append(data) }
            guard let head = String(data: read, encoding: .utf8), head.contains("\r\n\r\n") else {
                if done || error != nil { connection.cancel() } else { answer(connection, read) }
                return
            }
            let body = Data("<!doctype html><title>Back on the desk</title><p>Back</p>".utf8)
            var response = Data(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: \(body.count)\r\nConnection: close\r\n\r\n"
                    .utf8)
            response.append(body)
            connection.send(content: response, completion: .contentProcessed { _ in connection.cancel() })
        }
    }
}

/// Resumes a continuation once, from whichever state comes first.
private final class Once: @unchecked Sendable {
    private var done: CheckedContinuation<UInt16?, Never>?
    private let lock = NSLock()

    init(_ done: CheckedContinuation<UInt16?, Never>) { self.done = done }

    func resume(_ port: UInt16?) {
        let done = lock.withLock {
            let done = self.done
            self.done = nil
            return done
        }
        done?.resume(returning: port)
    }
}
