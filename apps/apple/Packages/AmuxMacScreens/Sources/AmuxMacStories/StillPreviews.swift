import AmuxPreview
import AmuxValues
import Foundation
import Network

/// Browser tabs for the stories: real pages in a real web view,
/// reaching a stand-in for the device through the same SOCKS proxy setting
/// the app's previews use, so a story draws what a person sees.
@MainActor enum StillPreviews {
    static let device = "build-box"
    static let folder = "site"
    static let name = "site-7c2e.localhost"

    /// The shared rules as the bridge applies them, for the addresses the
    /// stories use: `localhost` and loopback mean the workspace's name.
    static let rules = PreviewRules(
        link: { url, name in
            guard var parts = URLComponents(string: url), let host = parts.host,
                ["localhost", "127.0.0.1", "[::1]"].contains(host)
            else { return nil }
            parts.host = name
            return parts.string
        },
        typed: { typed, name in
            if let port = UInt16(typed) { return .preview(url: "http://\(name):\(port)/") }
            return .elsewhere(url: typed)
        },
        shown: { url, name in url.replacingOccurrences(of: "http://\(name)", with: "localhost") },
        pageURL: { base, path in base + path },
        pagePath: { path in path })

    /// A page of the workspace on `build-box`, opened at `path`.
    static func page(_ path: String, problem: PreviewProblem? = nil) -> PreviewPage {
        let page = PreviewPage(
            source: .workspace(workspace(problem: problem)), rules: rules, device: device, label: folder,
            loopback: .blocked)
        page.open("http://\(name):5173\(path)")
        return page
    }

    private static func workspace(problem: PreviewProblem?) -> PreviewWorkspace {
        let target = PreviewTarget(
            hostId: [2], device: device, workspaceId: "6f1d2c4e-8a3b-5c7d-9e0f-1a2b3c4d5e6f", name: name,
            label: folder)
        return PreviewWorkspace(
            target: target, account: "story", device: StillDevice(problem: problem))
    }

    /// A browser tab with no address typed yet.
    static func blank() -> PreviewPage {
        PreviewPage(
            source: .workspace(workspace(problem: nil)), rules: rules, device: device, label: folder,
            loopback: .blocked)
    }

    /// The report an agent wrote, opened from its chat.
    static func file() -> PreviewPage {
        let path = "/home/ada/src/site/report.html"
        let page = PreviewPage(
            source: .file(path: path, read: { path in
                guard let (mime, body) = files[(path as NSString).lastPathComponent] else {
                    return .failure(
                        PreviewFailure(kind: .failed, title: "No such file", detail: path))
                }
                return .success(PageFile(mime: mime, bytes: Data(body.utf8)))
            }), rules: rules, device: device, label: "report.html", loopback: .blocked)
        page.openFile()
        return page
    }

    /// Each way a connection fails, as the runtime words it.
    static func problem(_ kind: PreviewProblemKind) -> PreviewProblem {
        let (title, detail): (String, String) = switch kind {
        case .nothingListening: (
                "Nothing is running on port 5173",
                "Nothing on build-box is listening on localhost:5173. Start the server there, or ask the agent to, then reload."
            )
        case .unreachable: ("build-box can't be reached", "The preview loads again once build-box is back online.")
        case .planLapsed: (
                "build-box is reachable only through the relay",
                "Previews through the relay need a subscription. On the same network as build-box, they connect directly."
            )
        case .tunnelsOff: (
                "Previews are off on build-box",
                "Switch on the Tunnels experiment in build-box's settings to preview its pages."
            )
        case .notTheDevice: (
                "\(name):5173 isn't on build-box",
                "A preview reaches only build-box's own localhost and names under .localhost."
            )
        case .failed: ("\(name):5173 didn't load", "The connection was reset by the device.")
        }
        return PreviewProblem(kind: kind, host: name, port: 5173, title: title, detail: detail)
    }

    /// What the stand-in device serves, by path.
    nonisolated fileprivate static let site: [String: (String, String)] = [
        "/": ("text/html", page(script: "")),
        "/orders": (
            "text/html",
            page(script: "fetch('http://127.0.0.1:8000/api/orders').catch(() => {});")
        ),
        "/style.css": ("text/css", style),
    ]

    nonisolated private static let files: [String: (String, String)] = [
        "report.html": ("text/html", report),
        "logo.svg": ("image/svg+xml", logo),
    ]

    nonisolated private static func page(script: String) -> String {
        """
        <!doctype html>
        <html><head><meta charset="utf-8"><title>Orders · Juniper</title>
        <link rel="stylesheet" href="/style.css"></head>
        <body>
        <header><b>Juniper</b><nav><a class="on">Orders</a><a>Customers</a><a>Stock</a></nav></header>
        <main>
        <h1>Orders</h1>
        <p class="sub">This week, across every shop.</p>
        <section class="tiles">
        <div><span>Placed</span><strong>1,284</strong><em>+12%</em></div>
        <div><span>Shipped</span><strong>1,197</strong><em>+9%</em></div>
        <div><span>Returned</span><strong>23</strong><em class="down">−4%</em></div>
        </section>
        <table>
        <tr><th>Order</th><th>Customer</th><th>Total</th><th>Status</th></tr>
        <tr><td>#4821</td><td>Mira Okafor</td><td>€84.00</td><td><i class="ok">Shipped</i></td></tr>
        <tr><td>#4820</td><td>Tomás Ruiz</td><td>€19.50</td><td><i>Packing</i></td></tr>
        <tr><td>#4819</td><td>Hana Sato</td><td>€212.30</td><td><i class="ok">Shipped</i></td></tr>
        <tr><td>#4818</td><td>Lena Fischer</td><td>€45.00</td><td><i class="ok">Shipped</i></td></tr>
        </table>
        </main>
        <script>\(script)</script>
        </body></html>
        """
    }

    nonisolated private static let style = """
        :root { color-scheme: light dark; font: 14px -apple-system, system-ui, sans-serif; }
        body { margin: 0; background: Canvas; color: CanvasText; }
        header { display: flex; gap: 24px; align-items: center; padding: 14px 24px;
          border-bottom: 1px solid color-mix(in srgb, CanvasText 12%, transparent); }
        nav a { margin-right: 16px; opacity: .6; } nav a.on { opacity: 1; font-weight: 600; }
        main { padding: 24px; max-width: 720px; }
        h1 { margin: 0; font-size: 24px; } .sub { margin: 4px 0 20px; opacity: .6; }
        .tiles { display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; margin-bottom: 24px; }
        .tiles div { padding: 14px; border-radius: 10px;
          background: color-mix(in srgb, CanvasText 5%, transparent); }
        .tiles span { display: block; opacity: .6; font-size: 12px; }
        .tiles strong { font-size: 22px; margin-right: 6px; }
        em { font-style: normal; color: #2f9e5b; font-size: 12px; } em.down { color: #c2410c; }
        table { width: 100%; border-collapse: collapse; }
        th { text-align: left; font-weight: 500; opacity: .6; font-size: 12px; }
        th, td { padding: 9px 0; border-bottom: 1px solid color-mix(in srgb, CanvasText 8%, transparent); }
        i { font-style: normal; font-size: 12px; padding: 2px 8px; border-radius: 99px;
          background: color-mix(in srgb, CanvasText 8%, transparent); }
        i.ok { background: color-mix(in srgb, #2f9e5b 18%, transparent); }
        """

    nonisolated private static let report = """
        <!doctype html>
        <html><head><meta charset="utf-8"><title>Load test, 9 December</title>
        <style>
        :root { color-scheme: light dark; font: 14px -apple-system, system-ui, sans-serif; }
        body { margin: 32px; max-width: 640px; line-height: 1.5; }
        header { display: flex; gap: 12px; align-items: center; }
        h1 { font-size: 22px; margin: 0; }
        .bar { height: 10px; border-radius: 5px; background: #6d5dfc; margin: 4px 0 14px; }
        td { padding: 4px 16px 4px 0; }
        </style></head>
        <body>
        <header><img src="logo.svg" width="36" height="36"><h1>Load test, 9 December</h1></header>
        <p>Checkout held 400 requests a second for ten minutes with no errors. The slowest
        step is the stock check, which the cache added this week halves.</p>
        <table>
        <tr><td>Median</td><td>38 ms</td></tr>
        <tr><td>99th percentile</td><td>142 ms</td></tr>
        <tr><td>Errors</td><td>0 of 240,000</td></tr>
        </table>
        <p>Stock check</p><div class="bar" style="width: 62%"></div>
        <p>Payment</p><div class="bar" style="width: 31%"></div>
        <p>Receipt</p><div class="bar" style="width: 7%"></div>
        </body></html>
        """

    nonisolated private static let logo = """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 36">
        <rect width="36" height="36" rx="9" fill="#6d5dfc"/>
        <path d="M10 24 L16 14 L21 20 L26 12" stroke="white" stroke-width="3" fill="none" stroke-linecap="round"/>
        </svg>
        """
}

/// The device a story's preview reaches: a SOCKS proxy on this Mac that
/// answers every connection itself, with the site's pages, or refuses it
/// with `problem` as the runtime would say it.
@MainActor private final class StillDevice: PreviewDevice {
    private let problem: PreviewProblem?
    private var proxy: StillProxy?

    init(problem: PreviewProblem?) { self.problem = problem }

    func openProxy(hostId: [UInt8]) async -> Result<PreviewProxy, PreviewFailure> {
        guard let proxy = try? StillProxy(refusing: problem != nil), let port = await proxy.ready() else {
            return .failure(PreviewFailure(kind: .failed, title: "The story's proxy didn't start", detail: ""))
        }
        self.proxy = proxy
        return .success(PreviewProxy(preview: 1, port: port))
    }

    func closeProxy(_ preview: UInt64) {
        proxy?.stop()
        proxy = nil
    }

    func problem(_ preview: UInt64) -> PreviewProblem? { problem }

    func cut(_ preview: UInt64) -> Bool { false }
}

/// A SOCKS5 listener on `127.0.0.1` that serves `StillPreviews.site` over
/// each connection it accepts, or refuses every connection.
private final class StillProxy: Sendable {
    private let listener: NWListener
    private let refusing: Bool
    private let queue = DispatchQueue(label: "story-proxy")

    init(refusing: Bool) throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: parameters)
        self.refusing = refusing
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
        // The greeting: any methods; answer "no authentication".
        connection.receive(minimumIncompleteLength: 2, maximumLength: 257) { [self] _, _, _, error in
            guard error == nil else { return connection.cancel() }
            connection.send(content: Data([5, 0]), completion: .contentProcessed { _ in })
            connection.receive(minimumIncompleteLength: 5, maximumLength: 300) { [self] _, _, _, error in
                guard error == nil else { return connection.cancel() }
                // 5 is "connection refused": what a device with nothing
                // on the port answers.
                let reply: UInt8 = refusing ? 5 : 0
                connection.send(
                    content: Data([5, reply, 0, 1, 0, 0, 0, 0, 0, 0]),
                    completion: .contentProcessed { _ in if self.refusing { connection.cancel() } })
                if !refusing { request(connection, Data()) }
            }
        }
    }

    private func request(_ connection: NWConnection, _ so: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [self] data, _, done, error in
            var read = so
            if let data { read.append(data) }
            guard let head = String(data: read, encoding: .utf8), head.contains("\r\n\r\n") else {
                if done || error != nil { connection.cancel() } else { request(connection, read) }
                return
            }
            let path = head.split(separator: " ").dropFirst().first.map(String.init) ?? "/"
            let (status, mime, body) = StillPreviews.site[path].map { ("200 OK", $0.0, $0.1) }
                ?? ("404 Not Found", "text/plain", "Not found")
            let bytes = Data(body.utf8)
            var response = Data(
                "HTTP/1.1 \(status)\r\nContent-Type: \(mime); charset=utf-8\r\nContent-Length: \(bytes.count)\r\nConnection: close\r\n\r\n"
                    .utf8)
            response.append(bytes)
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
        lock.lock()
        let done = self.done
        self.done = nil
        lock.unlock()
        done?.resume(returning: port)
    }
}
