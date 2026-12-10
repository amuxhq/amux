import AmuxPreview
import AmuxValues
import AppKit
import Foundation
import WebKit

/// Opens one dev server's page in WebKit through the apps' own preview
/// component, as the Mac app does, and prints what happened as one JSON
/// line: the WebKit half of scripts/preview-matrix.py, beside
/// js/preview-matrix/check.mjs, whose arguments and verdict it shares.
///
///     PreviewMatrix '<json>'
///
/// The JSON names `proxy` (the port of the `amux forward --socks` proxy),
/// `url` (under `.localhost`), and optionally `edit` ({file, from, to,
/// expect}) and `fetch` ({path}).
///
/// The page is a real `PreviewPage` over a `PreviewWorkspace`, so names
/// under `.localhost` go through SOCKS exactly as in the apps and literal
/// loopback requests are blocked and reported through the page's notice.
@main
enum PreviewMatrix {
    @MainActor static func main() {
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        let arguments = CommandLine.arguments
        guard arguments.count > 1, let job = try? JSONDecoder().decode(Job.self, from: Data(arguments[1].utf8))
        else {
            FileHandle.standardError.write(Data("usage: PreviewMatrix '<json>'\n".utf8))
            exit(2)
        }
        let run = Run(job: job)
        // A hang detector, not an expectation: a whole check takes seconds.
        DispatchQueue.main.asyncAfter(deadline: .now() + 240) {
            run.report.error = "the check took longer than four minutes"
            run.finish()
        }
        Task { @MainActor in
            await run.check()
            run.finish()
        }
        app.run()
    }
}

struct Job: Decodable {
    struct Edit: Decodable {
        var file: String
        var from: String
        var to: String
        var expect: String
    }

    struct Fetch: Decodable {
        var path: String
    }

    var proxy: UInt16
    var url: String
    var edit: Edit?
    var fetch: Fetch?
}

/// The verdict, in check.mjs's shape.
struct Report: Encodable {
    var url: String
    var loaded = false
    var status: Int?
    var text = ""
    var consoleErrors: [String] = []
    var literal: [String] = []
    var proxied: [String] = []
    var direct: [String] = []
    var hmr: String?
    var fetched: Fetched?
    var cookies: [String] = []
    var error: String?
    var textAfterEdit: String?

    struct Fetched: Encodable {
        var status: Int?
        var body: String
    }

    // Absent values are written as null, as check.mjs writes them.
    func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(url, forKey: .url)
        try c.encode(loaded, forKey: .loaded)
        try c.encode(status, forKey: .status)
        try c.encode(text, forKey: .text)
        try c.encode(consoleErrors, forKey: .consoleErrors)
        try c.encode(literal, forKey: .literal)
        try c.encode(proxied, forKey: .proxied)
        try c.encode(direct, forKey: .direct)
        try c.encode(hmr, forKey: .hmr)
        try c.encode(fetched, forKey: .fetched)
        try c.encode(cookies, forKey: .cookies)
        try c.encode(error, forKey: .error)
        try c.encodeIfPresent(textAfterEdit, forKey: .textAfterEdit)
    }

    enum CodingKeys: String, CodingKey {
        case url, loaded, status, text, consoleErrors, literal, proxied, direct, hmr, fetched, cookies, error
        case textAfterEdit
    }
}

@MainActor final class Run {
    let job: Job
    var report: Report
    private var page: PreviewPage?
    private var console: Console?
    private var finished = false
    /// Puts the edited file back, while an edit is out.
    private var restore: (() -> Void)?
    private let started = ContinuousClock.now

    init(job: Job) {
        self.job = job
        report = Report(url: job.url)
    }

    /// Whose previews the matrix's are, apart from any account's.
    static let account = "preview-matrix"

    /// Writes the verdict and ends the process, once, putting back an
    /// edited file first.
    func finish() {
        guard !finished else { return }
        finished = true
        restore?()
        page?.close()
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        let line = (try? encoder.encode(report)) ?? Data("{}".utf8)
        FileHandle.standardOutput.write(line + Data("\n".utf8))
        exit(0)
    }

    /// The page's navigations and console go to stderr, which the matrix
    /// keeps in the starter's log, for working out a failure.
    func note(_ line: String) {
        let elapsed = (ContinuousClock.now - started).components
        let ms = elapsed.seconds * 1000 + elapsed.attoseconds / 1_000_000_000_000_000
        FileHandle.standardError.write(Data("webkit +\(ms)ms \(line)\n".utf8))
    }

    func check() async {
        guard let url = URL(string: job.url), let host = url.host() else {
            report.error = "not an address: \(job.url)"
            return
        }
        // A workspace of its own each time, so each check starts with no
        // cookies. The last check's web data is removed here, not as it
        // ends: WebKit cannot remove a store its view still holds.
        await PreviewStores.prune(keeping: [], account: Self.account)
        let target = PreviewTarget(
            hostId: [1], device: "desk", workspaceId: UUID().uuidString, name: host, label: host)
        let workspace = PreviewWorkspace(
            target: target, account: Self.account, device: Proxy(port: job.proxy), blocksThisDevice: true)
        let page = PreviewPage(source: .workspace(workspace), rules: Self.rules, device: "desk", label: host)
        self.page = page
        watchNotice()

        // The web view is made by the first load; the console listener
        // joins it before the page itself loads.
        page.open("about:blank")
        guard let view = await until(seconds: 30, { page.webView }) else {
            report.error = page.failure.map { "\($0.title): \($0.detail)" } ?? "the preview made no web view"
            return
        }
        // Playwright's viewport, so layout-dependent reads (innerText)
        // see what Chrome's do; the view is still in no window.
        view.frame = NSRect(x: 0, y: 0, width: 1280, height: 720)
        let console = Console(run: self)
        self.console = console
        view.configuration.userContentController.addUserScript(Console.script)
        view.configuration.userContentController.add(console, name: Console.handler)

        page.open(job.url)
        let loaded = await until(seconds: 60) { () -> Bool? in
            if page.failure != nil { return true }
            let there = view.url?.absoluteString.hasPrefix("http") ?? false
            return there && !page.loading ? true : nil
        }
        if let failure = page.failure {
            report.error = "\(failure.title): \(failure.detail)"
            return
        }
        guard loaded != nil else {
            report.error = "the page did not finish loading in 60 s"
            return
        }
        note("loaded \(view.url?.absoluteString ?? "")")
        await idle(view)
        report.loaded = true
        report.status = await evaluate(view, Self.statusScript) as? Int
        report.text = String((await evaluate(view, "return document.body ? document.body.innerText : ''") as? String ?? "").prefix(400))

        if let fetch = job.fetch {
            let answer = await evaluate(view, Self.fetchScript, ["path": fetch.path]) as? [String: Any]
            report.fetched = Report.Fetched(
                status: answer?["status"] as? Int, body: answer?["body"] as? String ?? "no answer")
        }

        if let edit = job.edit { await check(edit, in: view) }

        for raw in await evaluate(view, Self.resourcesScript) as? [String] ?? [] { record(raw) }
        record(view.url?.absoluteString ?? job.url)
        let cookies = await view.configuration.websiteDataStore.httpCookieStore.allCookies()
        report.cookies = cookies.filter { cookie in
            let domain = cookie.domain.hasPrefix(".") ? String(cookie.domain.dropFirst()) : cookie.domain
            return host == domain || host.hasSuffix("." + domain)
        }.map { "\($0.name)@\($0.domain)" }
    }

    private func check(_ edit: Job.Edit, in view: WKWebView) async {
        guard let before = try? String(contentsOfFile: edit.file, encoding: .utf8) else {
            report.error = "cannot read \(edit.file)"
            return
        }
        guard let range = before.range(of: edit.from) else {
            report.error = "\(edit.file) lacks \(edit.from)"
            return
        }
        _ = await evaluate(view, Self.markScript)
        try? before.replacingCharacters(in: range, with: edit.to).write(toFile: edit.file, atomically: false, encoding: .utf8)
        note("edited \(edit.file)")
        restore = { try? before.write(toFile: edit.file, atomically: false, encoding: .utf8) }
        defer {
            restore?()
            restore = nil
        }
        let shown = await until(seconds: 30) { [self] () async -> String? in
            let found = await evaluate(view, Self.findScript, ["text": edit.expect]) as? String
            return found == "none" ? nil : found
        }
        report.hmr = shown ?? "none"
        if shown == nil {
            report.textAfterEdit = String((await evaluate(view, "return document.body ? document.body.innerText : ''") as? String ?? "").prefix(400))
        }
    }

    /// Records a request's host and port, as check.mjs does: `.localhost`
    /// names went through the proxy, others direct. Literal loopback ones
    /// come from the page's notice instead.
    private func record(_ raw: String) {
        guard let url = URL(string: raw), let scheme = url.scheme, scheme.hasPrefix("http") || scheme.hasPrefix("ws"),
            let host = url.host()
        else { return }
        if ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host) { return }
        let port = url.port.map(String.init) ?? (scheme == "https" || scheme == "wss" ? "443" : "80")
        let shown = "\(host):\(port)"
        if host.hasSuffix(".localhost") {
            if !report.proxied.contains(shown) { report.proxied.append(shown) }
        } else if !report.direct.contains(shown) {
            report.direct.append(shown)
        }
    }

    /// Every literal loopback call the page makes, through the notice the
    /// app shows for it: each is taken and dismissed so the next shows.
    private func watchNotice() {
        guard let page else { return }
        withObservationTracking {
            _ = page.notice
        } onChange: {
            Task { @MainActor [weak self] in self?.noticed() }
        }
    }

    private func noticed() {
        if let page, let notice = page.notice {
            note("notice \(notice)")
            report.literal.append(notice)
            page.dismissNotice()
        }
        watchNotice()
    }

    func consoleError(_ text: String) {
        note("console error \(text)")
        report.consoleErrors.append(text)
    }

    /// Waits for the network to be quiet, as Playwright's networkidle
    /// does: no new resource and no frame loading anew for half a second,
    /// for at most 15. Frames count: Storybook's story frame loads twice
    /// as it starts, and an edit made between the two looks like a reload.
    private func idle(_ view: WKWebView) async {
        var last = ""
        var quiet = 0
        let deadline = ContinuousClock.now + .seconds(15)
        while quiet < 5, ContinuousClock.now < deadline {
            try? await Task.sleep(for: .milliseconds(100))
            let now = await evaluate(view, Self.activityScript) as? String ?? last
            quiet = now == last ? quiet + 1 : 0
            last = now
        }
    }

    private func evaluate(_ view: WKWebView, _ body: String, _ arguments: [String: Any] = [:]) async -> Any? {
        do {
            return try await view.callAsyncJavaScript(body, arguments: arguments, contentWorld: .page)
        } catch {
            return nil
        }
    }

    private func until<T>(seconds: Int, _ probe: () async -> T?) async -> T? {
        let deadline = ContinuousClock.now + .seconds(seconds)
        while ContinuousClock.now < deadline {
            if let value = await probe() { return value }
            try? await Task.sleep(for: .milliseconds(250))
        }
        return nil
    }

    // MARK: - Scripts

    /// The shared rules as the bridge applies them, for the addresses the
    /// matrix uses: `localhost` and loopback mean the workspace's name.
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

    /// The page's HTTP status: WebKit gives it to the navigation delegate,
    /// which is the page's own, so it is read from the page's timing or
    /// asked again.
    static let statusScript = """
        const entry = performance.getEntriesByType('navigation')[0];
        if (entry && entry.responseStatus) return entry.responseStatus;
        try { return (await fetch(location.href, { cache: 'no-store' })).status; } catch { return null; }
        """

    static let fetchScript = """
        try {
          const answer = await fetch(path);
          return { status: answer.status, body: (await answer.text()).slice(0, 200) };
        } catch (error) {
          return { status: null, body: String(error) };
        }
        """

    /// The documents an edit may show in: the page and its same-origin
    /// frames (Storybook draws stories in one).
    static let documents = """
        const documents = (win) => {
          const found = [win];
          for (const frame of win.document.querySelectorAll('iframe')) {
            try { if (frame.contentWindow && frame.contentWindow.document) found.push(...documents(frame.contentWindow)); } catch {}
          }
          return found;
        };
        """

    static let markScript = documents + """
        for (const win of documents(window)) win.__sameDocument = true;
        return true;
        """

    /// "hot" when the edit shows in a document that was there before it,
    /// "reloaded" when in a new one, "none" when nowhere yet.
    static let findScript = documents + """
        for (const win of documents(window)) {
          const body = win.document.body;
          if (body && body.innerText.includes(text)) return win.__sameDocument === true ? 'hot' : 'reloaded';
        }
        return 'none';
        """

    static let activityScript = documents + """
        return documents(window)
          .map((win) => `${win.performance.timeOrigin}:${win.performance.getEntriesByType('resource').length}`)
          .join(' ');
        """

    static let resourcesScript = documents + """
        const names = [];
        for (const win of documents(window)) {
          for (const entry of win.performance.getEntriesByType('resource')) names.push(entry.name);
        }
        return names;
        """
}

/// Hears the page's console and failed loads, which WebKit offers no app a
/// way to read: errors count against the page, the rest go to the log.
@MainActor final class Console: NSObject, WKScriptMessageHandler {
    static let handler = "matrixConsole"
    static let script = WKUserScript(
        source: """
            (() => {
              const post = (kind, text) => {
                try { window.webkit.messageHandlers.\(handler).postMessage({ kind, text: String(text).slice(0, 500) }); } catch {}
              };
              const send = (text) => post('error', text);
              for (const kind of ['log', 'info', 'warn', 'debug']) {
                const original = console[kind];
                console[kind] = function (...args) {
                  post(kind, args.map(String).join(' '));
                  return original.apply(this, args);
                };
              }
              const error = console.error;
              console.error = function (...args) {
                send(args.map((arg) => (arg instanceof Error ? arg.stack || String(arg) : String(arg))).join(' '));
                return error.apply(this, args);
              };
              window.addEventListener('error', (event) => {
                const target = event.target;
                if (target && target !== window) send('Failed to load resource: ' + (target.src || target.href || ''));
                else send(event.message || String(event.error));
              }, true);
              window.addEventListener('unhandledrejection', (event) => send('Unhandled rejection: ' + String(event.reason)));
            })();
            """,
        injectionTime: .atDocumentStart, forMainFrameOnly: false)

    private weak var run: Run?

    init(run: Run) { self.run = run }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? [String: Any], let text = body["text"] as? String else { return }
        let kind = body["kind"] as? String ?? "log"
        if kind == "error" { run?.consoleError(text) } else { run?.note("console \(kind) \(text)") }
    }
}

/// The workspace's device: its proxy is the `amux forward --socks` the
/// matrix runs, which tunnels each connection to the desk's loopback.
@MainActor final class Proxy: PreviewDevice {
    let port: UInt16

    init(port: UInt16) { self.port = port }

    func openProxy(hostId: [UInt8]) async -> Result<PreviewProxy, PreviewFailure> {
        .success(PreviewProxy(preview: 1, port: port))
    }

    func closeProxy(_ preview: UInt64) {}

    func problem(_ preview: UInt64) -> PreviewProblem? { nil }

    func cut(_ preview: UInt64) -> Bool { false }
}
