import AmuxAppCore
import AmuxDesign
import AmuxPreview
import AmuxValues
import Foundation
import Network
import Observation
import UIKit
import WebKit

/// The web views of every chat's open pages, kept while the core lists them
/// so a page covered by another keeps its state, scripts and sign-ins.
@MainActor
public final class PhonePageWebs {
    public static let shared = PhonePageWebs()

    private struct Key: Hashable {
        let chat: ChatId
        let page: UInt64
    }

    private var webs: [Key: PhonePageWeb] = [:]
    private var reads: [UInt64: (web: PhonePageWeb, task: any WKURLSchemeTask)] = [:]
    private var numbered: UInt64 = 0

    public func web(_ chat: ChatId, _ page: UInt64) -> PhonePageWeb {
        let key = Key(chat: chat, page: page)
        if let web = webs[key] { return web }
        let made = PhonePageWeb(chat: chat, page: page)
        webs[key] = made
        return made
    }

    /// Lets go of the web views of pages no longer listed by any chat.
    public func keep(_ listed: Set<PageId>) {
        let keys = Set(listed.map { Key(chat: $0.chat, page: $0.page) })
        for (key, web) in webs where !keys.contains(key) {
            web.close()
            webs[key] = nil
        }
    }

    public struct PageId: Hashable {
        public let chat: ChatId
        public let page: UInt64
        public init(chat: ChatId, page: UInt64) {
            self.chat = chat
            self.page = page
        }
    }

    fileprivate func read(_ task: any WKURLSchemeTask, for web: PhonePageWeb) -> UInt64 {
        numbered += 1
        reads[numbered] = (web, task)
        return numbered
    }

    fileprivate func stop(_ task: any WKURLSchemeTask) {
        reads = reads.filter { $0.value.task !== task }
    }

    /// The core's answer to a page's request for a file of the agent's device.
    public func answer(_ request: UInt64, _ file: AmuxAppCore.PageFile) {
        guard let (web, task) = reads.removeValue(forKey: request) else { return }
        web.answer(task, file)
    }

    /// Removes the web data of workspaces no longer kept for `profile`.
    public func keepData(_ profile: Data, _ workspaces: [String]) {
        Task { await PreviewStores.prune(keeping: workspaces, account: Self.account(profile)) }
    }

    static func account(_ profile: some Sequence<UInt8>) -> String {
        profile.map { String(format: "%02x", $0) }.joined()
    }
}

/// One page's web view on iOS, made when the core gives it somewhere to go,
/// reporting navigations, loads, failures and loopback calls back to the core.
@MainActor
@Observable
public final class PhonePageWeb {
    let chat: ChatId
    let page: UInt64
    public private(set) var webView: WKWebView?
    public private(set) var title = ""
    public private(set) var progress = 1.0
    public private(set) var loading = false
    public private(set) var canGoBack = false
    public private(set) var canGoForward = false

    @ObservationIgnored public var act: @MainActor (PreviewsAct) -> Void = { _ in }
    @ObservationIgnored private var delegate: Delegate?
    @ObservationIgnored private var watching: [NSKeyValueObservation] = []
    @ObservationIgnored private var done: UInt64?
    @ObservationIgnored private var store: WKWebsiteDataStore?
    @ObservationIgnored private var proxied: (port: UInt16, names: [String])?

    init(chat: ChatId, page: UInt64) {
        self.chat = chat
        self.page = page
    }

    public func follow(_ view: PageView) {
        if case .preview(_, _, _, let port?, let names) = view.kind {
            proxy(port: port, names: names)
        }
        guard let go = view.go, go.number != done else { return }
        if case .preview(_, _, _, nil, _) = view.kind { return }
        if webView == nil { make(view) }
        guard let webView else { return }
        done = go.number
        switch go.to {
        case .address(let url):
            if let url = URL(string: url) { webView.load(URLRequest(url: url)) }
        case .file(let path):
            if let url = URL(string: pageUrl(base: PhonePageFiles.base, path: path)) {
                webView.load(URLRequest(url: url))
            }
        case .again:
            webView.reload()
        }
    }

    public func goBack() { webView?.goBack() }
    public func goForward() { webView?.goForward() }

    func close() {
        watching = []
        webView?.stopLoading()
    }

    private func proxy(port: UInt16, names: [String]) {
        guard let store, proxied.map({ $0.port != port || $0.names != names }) ?? true,
              let endpoint = NWEndpoint.Port(rawValue: port)
        else { return }
        proxied = (port, names)
        var configuration = ProxyConfiguration(socksv5Proxy: .hostPort(host: "127.0.0.1", port: endpoint))
        configuration.allowFailover = false
        configuration.matchDomains = ["localhost"] + names.sorted()
        store.proxyConfigurations = [configuration]
    }

    private func make(_ view: PageView) {
        let configuration = WKWebViewConfiguration()
        let content = configuration.userContentController
        content.addUserScript(PhonePageScripts.observer)
        let delegate = Delegate(web: self)
        self.delegate = delegate
        content.add(delegate, name: PhonePageScripts.handler)
        switch view.kind {
        case .preview(_, let workspace, _, _, _):
            let store = WKWebsiteDataStore(
                forIdentifier: PreviewStores.made(account: PhonePageWebs.account(chat.profile), workspace: workspace))
            self.store = store
            configuration.websiteDataStore = store
            if case .preview(_, _, _, let port?, let names) = view.kind { proxy(port: port, names: names) }
        case .file:
            configuration.websiteDataStore = .nonPersistent()
            configuration.setURLSchemeHandler(PhonePageFiles(web: self), forURLScheme: PhonePageFiles.scheme)
        }
        let made = WKWebView(frame: .zero, configuration: configuration)
        made.allowsBackForwardNavigationGestures = true
        made.navigationDelegate = delegate
        made.uiDelegate = delegate
        made.isInspectable = true
        watch(made)
        webView = made
    }

    private func watch(_ view: WKWebView) {
        watching = [
            view.observe(\.url) { [weak self] view, _ in
                MainActor.assumeIsolated {
                    guard let self, let url = view.url else { return }
                    self.act(.at(page: self.page, url: url.absoluteString))
                }
            },
            view.observe(\.title) { [weak self] view, _ in
                MainActor.assumeIsolated { self?.title = view.title ?? "" }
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

    fileprivate func decide(_ action: WKNavigationAction) -> WKNavigationActionPolicy {
        guard let url = action.request.url, action.targetFrame?.isMainFrame ?? true,
              url.scheme?.lowercased() != PhonePageFiles.scheme
        else { return .allow }
        if pageMayGo(url: url.absoluteString) { return .allow }
        act(.went(page: page, url: url.absoluteString, post: action.navigationType == .formSubmitted))
        return .cancel
    }

    fileprivate func failed(_ error: any Error) {
        let error = error as NSError
        let failing = (error.userInfo[NSURLErrorFailingURLErrorKey] as? URL)?.absoluteString
        let givenUp = (error.domain == NSURLErrorDomain && error.code == NSURLErrorCancelled)
            || (error.domain == "WebKitErrorDomain" && error.code == 102)
        act(.notLoaded(page: page, url: failing, why: givenUp ? .givenUp : .failed(error.localizedDescription)))
    }

    private final class Delegate: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
        weak var web: PhonePageWeb?

        init(web: PhonePageWeb) { self.web = web }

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

        func webView(
            _ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor () -> Void
        ) {
            PhonePageDialog.show(message, cancels: false, over: webView) { _ in completionHandler() }
        }

        func webView(
            _ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor (Bool) -> Void
        ) {
            PhonePageDialog.show(message, cancels: true, over: webView) { completionHandler($0 != nil) }
        }

        func webView(
            _ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor (String?) -> Void
        ) {
            PhonePageDialog.show(prompt, cancels: true, text: defaultText ?? "", over: webView, done: completionHandler)
        }
    }
}

@MainActor
private enum PhonePageDialog {
    static func show(
        _ message: String, cancels: Bool, text: String? = nil, over view: WKWebView,
        done: @escaping @MainActor (String?) -> Void
    ) {
        var top = view.window?.rootViewController
        while let over = top?.presentedViewController { top = over }
        guard let top, !top.isBeingDismissed else { return done(nil) }
        let alert = UIAlertController(title: nil, message: message, preferredStyle: .alert)
        if let text { alert.addTextField { $0.text = text } }
        if cancels { alert.addAction(UIAlertAction(title: "Cancel", style: .cancel) { _ in done(nil) }) }
        alert.addAction(UIAlertAction(title: "OK", style: .default) { [weak alert] _ in
            done(alert?.textFields?.first?.text ?? "")
        })
        top.present(alert, animated: true)
    }
}

@MainActor
private final class PhonePageFiles: NSObject, WKURLSchemeHandler {
    static let scheme = "amux-page"
    static let base = "amux-page://file"

    private weak var web: PhonePageWeb?

    init(web: PhonePageWeb) { self.web = web }

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let web, let url = task.request.url,
              let encoded = URLComponents(url: url, resolvingAgainstBaseURL: false)?.percentEncodedPath,
              let path = pagePath(urlPath: encoded)
        else {
            task.didFailWithError(NSError(domain: NSURLErrorDomain, code: NSURLErrorBadURL))
            return
        }
        let request = PhonePageWebs.shared.read(task, for: web)
        web.act(.read(page: web.page, request: request, path: path))
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {
        PhonePageWebs.shared.stop(task)
    }
}

@MainActor
private enum PhonePageScripts {
    static let handler = "amuxLoopback"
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
}
