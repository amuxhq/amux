import AmuxAppCore
import AmuxPreview
import AmuxValues
import AppKit
import Foundation
import Network
import Observation
import WebKit

/// The web views of the pages open in every chat, kept while their tabs
/// are, so a page keeps its place, its scripts and its sign-ins while
/// another tab is in front.
@MainActor
final class PageWebs {
    static let shared = PageWebs()

    private struct Key: Hashable {
        let chat: ChatId
        let page: UInt64
    }

    private var webs: [Key: PageWeb] = [:]
    /// The requests of `.html` pages waiting on the core for a file, by the
    /// number they were asked with.
    private var reads: [UInt64: (web: PageWeb, task: any WKURLSchemeTask)] = [:]
    private var numbered: UInt64 = 0

    func web(_ chat: ChatId, _ page: UInt64) -> PageWeb {
        let key = Key(chat: chat, page: page)
        if let web = webs[key] { return web }
        let made = PageWeb(chat: chat, page: page)
        webs[key] = made
        return made
    }

    /// Lets go of the web views of a chat's pages that closed.
    func keep(_ chat: ChatId, pages: Set<UInt64>) {
        for (key, web) in webs where key.chat == chat && !pages.contains(key.page) {
            web.close()
            webs[key] = nil
        }
    }

    /// Numbers a page's request for a file, to be answered by that number.
    func read(_ task: any WKURLSchemeTask, for web: PageWeb) -> UInt64 {
        numbered += 1
        reads[numbered] = (web, task)
        return numbered
    }

    /// A request the web view gave up on, which must not be answered.
    func stop(_ task: any WKURLSchemeTask) {
        reads = reads.filter { $0.value.task !== task }
    }

    func answer(_ request: UInt64, _ file: AmuxAppCore.PageFile) {
        guard let (web, task) = reads.removeValue(forKey: request) else { return }
        web.answer(task, file)
    }

    /// Removes the web data of workspaces no longer kept: each profile's
    /// own, never another's.
    func keepData(_ profile: Data, _ workspaces: [String]) {
        Task { await PreviewStores.prune(keeping: workspaces, account: Self.account(profile)) }
    }

    /// Whose previews' web data it is: the profile's.
    static func account(_ profile: some Sequence<UInt8>) -> String {
        profile.map { String(format: "%02x", $0) }.joined()
    }
}

/// One page's web view, made once the page has somewhere to go, and what
/// it reports to the core.
@MainActor
@Observable
final class PageWeb {
    let chat: ChatId
    let page: UInt64
    private(set) var webView: WKWebView?
    /// How far the current load has got, 0 to 1; 1 once it has finished.
    private(set) var progress = 1.0
    private(set) var loading = false
    private(set) var canGoBack = false
    private(set) var canGoForward = false

    @ObservationIgnored var act: @MainActor (PreviewsAct) -> Void = { _ in }
    @ObservationIgnored private var delegate: Delegate?
    @ObservationIgnored private var watching: [NSKeyValueObservation] = []
    @ObservationIgnored private var done: UInt64?
    @ObservationIgnored private var store: WKWebsiteDataStore?
    @ObservationIgnored private var making = false
    /// The proxy its web data is sent through, as last set.
    @ObservationIgnored private var proxied: (port: UInt16, names: [String])?

    init(chat: ChatId, page: UInt64) {
        self.chat = chat
        self.page = page
    }

    /// Follows the page as the core has it: made when it has somewhere to
    /// go, sent through the workspace's proxy, and gone where each new
    /// number says.
    func follow(_ view: PageView) {
        if case .preview(_, _, _, let port?, let names) = view.kind { proxy(port: port, names: names) }
        guard let go = view.go, go.number != done else { return }
        guard let webView else {
            if !making { make(view) }
            return
        }
        done = go.number
        switch go.to {
        case .address(let url): if let url = URL(string: url) { webView.load(URLRequest(url: url)) }
        case .file(let path): if let url = URL(string: PageFiles.url(path)) { webView.load(URLRequest(url: url)) }
        case .again: webView.reload()
        }
    }

    func goBack() { webView?.goBack() }
    func goForward() { webView?.goForward() }

    func close() {
        watching = []
        webView?.stopLoading()
    }

    private func proxy(port: UInt16, names: [String]) {
        guard let store, proxied.map({ $0.port != port || $0.names != names }) ?? true,
              let endpoint = NWEndpoint.Port(rawValue: port)
        else { return }
        proxied = (port, names)
        // SOCKS for the names under `localhost` and the developer's own
        // names, with no failover: a page that cannot reach the device
        // fails rather than loading from somewhere else.
        var configuration = ProxyConfiguration(socksv5Proxy: .hostPort(host: "127.0.0.1", port: endpoint))
        configuration.allowFailover = false
        configuration.matchDomains = ["localhost"] + names.sorted()
        store.proxyConfigurations = [configuration]
    }

    private func make(_ view: PageView) {
        making = true
        let configuration = WKWebViewConfiguration()
        let content = configuration.userContentController
        content.addUserScript(PageScripts.observer)
        let delegate = Delegate(web: self)
        self.delegate = delegate
        content.add(delegate, name: PageScripts.handler)
        switch view.kind {
        case .preview(_, let workspace, _, _, _):
            let store = WKWebsiteDataStore(
                forIdentifier: PreviewStores.made(account: PageWebs.account(chat.profile), workspace: workspace))
            self.store = store
            configuration.websiteDataStore = store
            if case .preview(_, _, _, let port?, let names) = view.kind { proxy(port: port, names: names) }
        case .file:
            configuration.websiteDataStore = .nonPersistent()
            configuration.setURLSchemeHandler(PageFiles(web: self), forURLScheme: PageFiles.scheme)
        }
        Task {
            // A page of another device's workspace calling this Mac's own
            // loopback would reach a server here: those calls are blocked.
            if !view.here, let rules = await PageScripts.blockingRules() { content.add(rules) }
            let made = WKWebView(frame: .zero, configuration: configuration)
            made.navigationDelegate = delegate
            made.uiDelegate = delegate
            made.isInspectable = true
            watch(made)
            webView = made
            follow(view)
        }
    }

    private func watch(_ view: WKWebView) {
        watching = [
            view.observe(\.url) { [weak self] view, _ in
                MainActor.assumeIsolated {
                    guard let self, let url = view.url else { return }
                    self.act(.at(page: self.page, url: url.absoluteString))
                }
            },
            view.observe(\.estimatedProgress) { [weak self] view, _ in
                MainActor.assumeIsolated { self?.progress = view.estimatedProgress }
            },
            view.observe(\.isLoading) { [weak self] view, _ in
                MainActor.assumeIsolated { self?.loading = view.isLoading }
            },
            view.observe(\.canGoBack) { [weak self] view, _ in
                MainActor.assumeIsolated { self?.canGoBack = view.canGoBack }
            },
            view.observe(\.canGoForward) { [weak self] view, _ in
                MainActor.assumeIsolated { self?.canGoForward = view.canGoForward }
            },
        ]
    }

    /// A file the page asked for, as the core read it from the agent's
    /// device.
    fileprivate func answer(_ task: any WKURLSchemeTask, _ file: AmuxAppCore.PageFile) {
        guard let url = task.request.url else { return }
        switch file {
        case .read(let mime, let bytes):
            let response = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: "HTTP/1.1",
                headerFields: ["Content-Type": mime, "Content-Length": String(bytes.count)])
            task.didReceive(response!)
            task.didReceive(bytes)
        case .not where task.request.mainDocumentURL == url:
            // The page itself: the core says why in place of it.
            task.didFailWithError(
                NSError(
                    domain: NSURLErrorDomain, code: NSURLErrorResourceUnavailable,
                    userInfo: [NSURLErrorFailingURLErrorKey: url]))
            return
        case .not:
            let response = HTTPURLResponse(
                url: url, statusCode: 404, httpVersion: "HTTP/1.1",
                headerFields: ["Content-Type": "text/plain; charset=utf-8"])
            task.didReceive(response!)
            task.didReceive(Data("Not found".utf8))
        }
        task.didFinish()
    }

    // MARK: - What the web view reports

    fileprivate func decide(_ action: WKNavigationAction) -> WKNavigationActionPolicy {
        guard let url = action.request.url, action.targetFrame?.isMainFrame ?? true,
              url.scheme?.lowercased() != PageFiles.scheme
        else { return .allow }
        if Self.mayGo(url) { return .allow }
        act(.went(page: page, url: url.absoluteString, post: action.navigationType == .formSubmitted))
        return .cancel
    }

    /// Whether a page may go to `url` by itself: a link followed, a
    /// redirect, a form sent. This is the core's `page_may_go`, which the
    /// web view must answer at once and the bridge does not export: a
    /// literal loopback address would mean this Mac, and only web
    /// addresses stay in the page.
    private static func mayGo(_ url: URL) -> Bool {
        switch url.scheme?.lowercased() {
        case "about", "blob", "data": return true
        case "http", "https":
            let host = (url.host() ?? "").lowercased().trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
            let loopback = host == "localhost" || host == "::1" || host == "0.0.0.0"
                || (host.hasPrefix("127.") && host.split(separator: ".").count == 4
                    && host.split(separator: ".").allSatisfy { UInt8($0) != nil })
            return !loopback
        default: return false
        }
    }

    fileprivate func failed(_ error: any Error) {
        let error = error as NSError
        let failing = (error.userInfo[NSURLErrorFailingURLErrorKey] as? URL)?.absoluteString
        // A load another replaced, or the person stopped, is no failure.
        let givenUp = (error.domain == NSURLErrorDomain && error.code == NSURLErrorCancelled)
            || (error.domain == "WebKitErrorDomain" && error.code == 102)
        act(.notLoaded(page: page, url: failing, why: givenUp ? .givenUp : .failed(error.localizedDescription)))
    }

    /// The web view's delegates, apart from the page so the page need not
    /// be an Objective-C object.
    private final class Delegate: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
        weak var web: PageWeb?

        init(web: PageWeb) { self.web = web }

        func webView(
            _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
            decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void
        ) {
            decisionHandler(web?.decide(action) ?? .allow)
        }

        func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
            guard let web else { return }
            web.act(.started(page: web.page))
        }

        func webView(
            _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error
        ) {
            web?.failed(error)
        }

        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: any Error) {
            web?.failed(error)
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            guard let web else { return }
            web.act(.loaded(page: web.page))
        }

        func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
            guard let web else { return }
            web.act(.stopped(page: web.page))
        }

        /// A link that opens a new window opens in this tab.
        func webView(
            _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
            for action: WKNavigationAction, windowFeatures: WKWindowFeatures
        ) -> WKWebView? {
            if action.targetFrame == nil { webView.load(action.request) }
            return nil
        }

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            guard let web, let address = message.body as? String else { return }
            web.act(.called(page: web.page, address: address))
        }

        // A page's own dialogs, which a web view draws nothing for itself.

        func webView(
            _ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor () -> Void
        ) {
            PageAlert.show(message, cancels: false, over: webView) { _ in completionHandler() }
        }

        func webView(
            _ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor (Bool) -> Void
        ) {
            PageAlert.show(message, cancels: true, over: webView) { completionHandler($0 != nil) }
        }

        func webView(
            _ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor (String?) -> Void
        ) {
            PageAlert.show(prompt, cancels: true, text: defaultText ?? "", over: webView, done: completionHandler)
        }

        func webView(
            _ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor ([URL]?) -> Void
        ) {
            guard let window = webView.window else { return completionHandler(nil) }
            let panel = NSOpenPanel()
            panel.allowsMultipleSelection = parameters.allowsMultipleSelection
            panel.canChooseDirectories = parameters.allowsDirectories
            panel.beginSheetModal(for: window) { answer in completionHandler(answer == .OK ? panel.urls : nil) }
        }
    }
}

/// Serves an `.html` file from the chat and everything it asks for, each
/// read by the core from the agent's device: the page's address carries
/// the file's absolute path, so a relative URL resolves beside it.
@MainActor
private final class PageFiles: NSObject, WKURLSchemeHandler {
    static let scheme = "amux-page"
    static let base = "amux-page://file"

    private weak var web: PageWeb?

    init(web: PageWeb) { self.web = web }

    /// The address `path`, an absolute path on the agent's device, opens
    /// at. Windows paths become `/C:/Users/...`.
    static func url(_ path: String) -> String {
        let forward = path.replacingOccurrences(of: "\\", with: "/")
        let rooted = forward.hasPrefix("/") ? forward : "/" + forward
        let kept = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789/-._~:@!$&'()*+,;=")
        return base + (rooted.addingPercentEncoding(withAllowedCharacters: kept) ?? rooted)
    }

    /// The absolute path on the agent's device a request's URL path names.
    static func path(_ urlPath: String) -> String? {
        guard let path = urlPath.removingPercentEncoding else { return nil }
        let bytes = Array(path.utf8)
        let windows = bytes.count >= 3 && bytes[0] == UInt8(ascii: "/")
            && (bytes[1] | 0x20) >= UInt8(ascii: "a") && (bytes[1] | 0x20) <= UInt8(ascii: "z")
            && bytes[2] == UInt8(ascii: ":")
        return windows ? String(path.dropFirst()).replacingOccurrences(of: "/", with: "\\") : path
    }

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let web, let url = task.request.url,
              let encoded = URLComponents(url: url, resolvingAgainstBaseURL: false)?.percentEncodedPath,
              let path = Self.path(encoded)
        else {
            task.didFailWithError(NSError(domain: NSURLErrorDomain, code: NSURLErrorBadURL))
            return
        }
        let request = PageWebs.shared.read(task, for: web)
        web.act(.read(page: web.page, request: request, path: path))
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {
        PageWebs.shared.stop(task)
    }
}

/// What a page is given besides its own scripts.
@MainActor
private enum PageScripts {
    /// The message handler the observer reports to.
    static let handler = "amuxLoopback"

    /// Runs in every frame before the page's own scripts, and reports each
    /// request the page makes to a literal loopback address: those reach
    /// this device, not the workspace's, so the page says so. It only
    /// watches; what the page asks for still goes where it was going.
    static let observer = WKUserScript(
        source: """
            (() => {
              const literal = (raw) => {
                try {
                  const host = new URL(raw, location.href).hostname;
                  return host === 'localhost' || host === '[::1]' || host === '::1'
                    || host === '0.0.0.0' || /^127\\.\\d+\\.\\d+\\.\\d+$/.test(host);
                } catch { return false; }
              };
              const tell = (raw) => {
                if (!raw || !literal(raw)) return;
                try { window.webkit.messageHandlers.\(handler).postMessage(new URL(raw, location.href).host); } catch {}
              };
              const fetched = window.fetch;
              if (fetched) {
                window.fetch = function (input, init) {
                  tell(typeof input === 'string' ? input : (input && input.url) || String(input));
                  return fetched.apply(this, arguments);
                };
              }
              const open = XMLHttpRequest.prototype.open;
              XMLHttpRequest.prototype.open = function (method, url) {
                tell(String(url));
                return open.apply(this, arguments);
              };
              const wrap = (name) => {
                if (!window[name]) return;
                window[name] = new Proxy(window[name], {
                  construct(target, args, made) {
                    tell(String(args[0]));
                    return Reflect.construct(target, args, made);
                  },
                });
              };
              wrap('WebSocket');
              wrap('EventSource');
              window.addEventListener('error', (event) => {
                const target = event.target;
                if (target && target !== window) tell(target.src || target.href || '');
              }, true);
            })();
            """,
        injectionTime: .atDocumentStart,
        forMainFrameOnly: false)

    /// Blocks requests to literal loopback addresses, so a hard-coded
    /// `localhost:3000` fails cleanly instead of reaching a server on this
    /// Mac. Content rules match without alternation, so each name is its
    /// own rule.
    private static let blockThisDevice = """
        [
          {"trigger": {"url-filter": "^[a-z]+://localhost[:/]"}, "action": {"type": "block"}},
          {"trigger": {"url-filter": "^[a-z]+://127\\\\.[0-9]+\\\\.[0-9]+\\\\.[0-9]+[:/]"}, "action": {"type": "block"}},
          {"trigger": {"url-filter": "^[a-z]+://\\\\[::1\\\\][:/]"}, "action": {"type": "block"}},
          {"trigger": {"url-filter": "^[a-z]+://0\\\\.0\\\\.0\\\\.0[:/]"}, "action": {"type": "block"}}
        ]
        """

    private static var compiled: WKContentRuleList?

    static func blockingRules() async -> WKContentRuleList? {
        if let compiled { return compiled }
        let rules = try? await WKContentRuleListStore.default().compileContentRuleList(
            forIdentifier: "amux-preview-this-device", encodedContentRuleList: blockThisDevice)
        compiled = rules
        return rules
    }
}

/// The dialogs a page asks for with `alert`, `confirm` and `prompt`, as a
/// sheet over its window.
@MainActor
private enum PageAlert {
    /// Shows `message` with OK, a Cancel beside it when it `cancels`, and a
    /// field holding `text` when there is one. Answers with the field's
    /// words, empty without one, or nil for Cancel. A page waits on it, and
    /// WebKit ends the app when a dialog goes unanswered, so one with no
    /// window to show on is answered as cancelled.
    static func show(
        _ message: String, cancels: Bool, text: String? = nil, over view: WKWebView,
        done: @escaping @MainActor (String?) -> Void
    ) {
        guard let window = view.window else { return done(nil) }
        let alert = NSAlert()
        alert.messageText = message
        alert.addButton(withTitle: "OK")
        if cancels { alert.addButton(withTitle: "Cancel") }
        let field = text.map { NSTextField(string: $0) }
        if let field {
            field.frame = NSRect(x: 0, y: 0, width: 260, height: 24)
            alert.accessoryView = field
            alert.window.initialFirstResponder = field
        }
        alert.beginSheetModal(for: window) { pressed in
            done(pressed == .alertFirstButtonReturn ? field?.stringValue ?? "" : nil)
        }
    }
}
