import AmuxAppCore
import AmuxDesign
import AmuxFeatures
import AmuxMirror
import AmuxPreview
import AmuxValues
import AmuxWords
import Foundation
import Network
import Observation
import SwiftUI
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

    func web(_ chat: ChatId, _ page: UInt64) -> PhonePageWeb {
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
final class PhonePageWeb {
    let chat: ChatId
    let page: UInt64
    private(set) var webView: WKWebView?
    private(set) var title = ""
    private(set) var progress = 1.0
    private(set) var loading = false
    private(set) var canGoBack = false
    private(set) var canGoForward = false

    @ObservationIgnored var act: @MainActor (PreviewsAct) -> Void = { _ in }
    @ObservationIgnored private var delegate: Delegate?
    @ObservationIgnored private var watching: [NSKeyValueObservation] = []
    @ObservationIgnored private var done: UInt64?
    @ObservationIgnored private var store: WKWebsiteDataStore?
    @ObservationIgnored private var proxied: (port: UInt16, names: [String])?

    init(chat: ChatId, page: UInt64) {
        self.chat = chat
        self.page = page
    }

    func follow(_ view: PageView) {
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

private struct HostedWebView: UIViewRepresentable {
    let webView: WKWebView?

    func makeUIView(context: Context) -> UIView {
        let host = UIView()
        host.backgroundColor = .clear
        attach(webView, to: host)
        return host
    }

    func updateUIView(_ host: UIView, context: Context) {
        attach(webView, to: host)
    }

    private func attach(_ webView: WKWebView?, to host: UIView) {
        if let webView, webView.superview === host { return }
        host.subviews.forEach { $0.removeFromSuperview() }
        guard let webView else { return }
        webView.translatesAutoresizingMaskIntoConstraints = false
        host.addSubview(webView)
        NSLayoutConstraint.activate([
            webView.leadingAnchor.constraint(equalTo: host.leadingAnchor),
            webView.trailingAnchor.constraint(equalTo: host.trailingAnchor),
            webView.topAnchor.constraint(equalTo: host.topAnchor),
            webView.bottomAnchor.constraint(equalTo: host.bottomAnchor),
        ])
    }
}

/// One of a chat's pages (a live preview or an `.html` file), drawn as the
/// core says and reporting every gesture back to it.
struct CorePageView: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let chat: ChatMirror
    let id: ChatId
    let pageId: UInt64

    @State private var typing = ""
    @FocusState private var editing: Bool

    private var shown: PageView? {
        chat.parts.previews?.pages.first { $0.id == pageId }
    }

    var body: some View {
        if let shown {
            let web = PhonePageWebs.shared.web(id, pageId)
            content(shown: shown, web: web)
                .onAppear {
                    web.act = { phone.act(.previews(id, $0)) }
                    web.follow(shown)
                    typing = shown.address
                }
                .onChange(of: shown.go) { _, _ in
                    web.act = { phone.act(.previews(id, $0)) }
                    web.follow(shown)
                }
                .onChange(of: shown.kind) { _, _ in
                    web.act = { phone.act(.previews(id, $0)) }
                    web.follow(shown)
                }
        } else {
            PagePlaceholder(.waiting(String(localized: "Opening page")), identifier: "browser")
        }
    }

    @ViewBuilder
    private func content(shown: PageView, web: PhonePageWeb) -> some View {
        let device: String = switch shown.kind {
        case .preview(let device, _, _, _, _): device
        case .file: chat.parts.agent.card?.host ?? ""
        }
        let label: String = switch shown.kind {
        case .preview(_, _, let label, _, _): label
        case .file(let name): name
        }
        let failure = shown.failure.map { problem($0, device: device) }
        let reloadedText = shown.reloaded
            ? String(localized: "The connection to \(device) closed while amux was in the background, so the page loaded again.")
            : nil
        let reported = failure.map { "failed: \($0.title)" } ?? web.title

        ZStack(alignment: .top) {
            Ground()
            VStack(spacing: 0) {
                addressBar(shown: shown, label: label, device: device)
                progressBar(web: web)
                if let said = reloadedText {
                    reloadedBanner(said, dismiss: shown.dismiss)
                }
                if let called = shown.notice {
                    noticeBanner(called, device: device, dismiss: shown.dismiss)
                }
                ZStack {
                    HostedWebView(webView: web.webView)
                        .opacity(failure == nil ? 1 : 0)
                        .ignoresSafeArea(edges: .bottom)
                    if let failure {
                        failedView(failure, reload: shown.reload)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .navigationTitle(web.title.isEmpty ? label : web.title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbarRole(.editor)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button { phone.press(shown.reload) } label: {
                    AmuxIcon.refreshCw.image(size: 22).foregroundStyle(design.ink.color)
                }
                .accessibilityLabel("Reload")
                .identified("browser.reload", label: String(localized: "Reload"))
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button { web.goBack() } label: {
                        Label { Text("Back") } icon: { AmuxIcon.arrowLeft.image(size: 16) }
                    }
                    .disabled(!web.canGoBack)
                    Button { web.goForward() } label: {
                        Label { Text("Forward") } icon: { AmuxIcon.arrowRight.image(size: 16) }
                    }
                    .disabled(!web.canGoForward)
                    Button { phone.press(shown.copyAddress) } label: {
                        Label { Text("Copy Address") } icon: { AmuxIcon.copy.image(size: 16) }
                    }
                    .disabled(shown.copyAddress.ready == nil)
                } label: {
                    AmuxIcon.ellipsis.image(size: 22).foregroundStyle(design.ink.color)
                }
                .accessibilityLabel("More")
                .identified("browser.more", label: String(localized: "More"))
            }
        }
        .accessibilityElement(children: .contain)
        .reported("browser", value: reported)
    }

    private func addressBar(shown: PageView, label: String, device: String) -> some View {
        HStack(spacing: Space.s) {
            AmuxIcon.globe.image(size: 15).foregroundStyle(design.inkFaint.color)
            TextField(String(localized: "Port or address"), text: $typing)
                .designFont(.body, design)
                .foregroundStyle(design.ink.color)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.go)
                .focused($editing)
                .onSubmit {
                    phone.act(.previews(id, .go(page: pageId, typed: typing)))
                    editing = false
                }
                .identified("browser.address", value: shown.address)
            if !label.isEmpty, label != shown.address, !editing {
                Text(verbatim: label)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkFaint.color)
                    .lineLimit(1)
                    .accessibilityLabel(String(localized: "Pages of \(label) on \(device)"))
            }
        }
        .padding(.horizontal, Space.m)
        .frame(minHeight: 40)
        .background(
            RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                .fill(design.sunken.color))
        .padding(.horizontal, design.metrics.gutter)
        .padding(.vertical, Space.s)
        .onChange(of: shown.address) { _, address in if !editing { typing = address } }
        .onChange(of: editing) { _, now in if !now { typing = shown.address } }
    }

    private func progressBar(web: PhonePageWeb) -> some View {
        ZStack(alignment: .leading) {
            Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
            if web.loading, web.progress < 1 {
                GeometryReader { proxy in
                    Rectangle().fill(design.accent.color)
                        .frame(width: proxy.size.width * max(0.08, web.progress), height: 2)
                }
            }
        }
        .frame(height: 2, alignment: .top)
    }

    private func reloadedBanner(_ said: String, dismiss: AmuxAppCore.Offer) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.s) {
            AmuxIcon.refreshCw.image(size: 15).foregroundStyle(design.inkMuted.color)
            Text(verbatim: said)
                .designFont(.caption, design)
                .foregroundStyle(design.ink.color)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button { phone.press(dismiss) } label: {
                AmuxIcon.x.image(size: 15)
                    .foregroundStyle(design.inkMuted.color)
                    .frame(width: 32, height: 32)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Dismiss")
            .identified("browser.reloaded.dismiss", label: String(localized: "Dismiss"))
        }
        .padding(.leading, design.metrics.gutter)
        .padding(.trailing, Space.s)
        .padding(.vertical, Space.xs)
        .background(design.raised.color)
        .overlay(alignment: .bottom) {
            Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
        }
        .identified("browser.reloaded", value: said)
    }

    private func noticeBanner(_ called: String, device: String, dismiss: AmuxAppCore.Offer) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.s) {
            AmuxIcon.triangleAlert.image(size: 15).foregroundStyle(design.inkMuted.color)
            Text("\(previewNotice(address: called, device: device, thisDevice: "iPhone", loopback: .thisDevice)) [Learn more](\(previewGuide.absoluteString))")
                .designFont(.caption, design)
                .foregroundStyle(design.ink.color)
                .tint(design.accent.color)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button { phone.press(dismiss) } label: {
                AmuxIcon.x.image(size: 15)
                    .foregroundStyle(design.inkMuted.color)
                    .frame(width: 32, height: 32)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Dismiss")
            .identified("browser.notice.dismiss", label: String(localized: "Dismiss"))
        }
        .padding(.leading, design.metrics.gutter)
        .padding(.trailing, Space.s)
        .padding(.vertical, Space.xs)
        .background(design.raised.color)
        .overlay(alignment: .bottom) {
            Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
        }
        .identified("browser.notice", value: called)
    }

    private func failedView(_ failure: PreviewFailure, reload: AmuxAppCore.Offer) -> some View {
        VStack(spacing: Space.s) {
            symbol(failure.kind).image(size: 30).foregroundStyle(design.inkFaint.color)
            Text(verbatim: failure.title)
                .designFont(.sectionTitle, design)
                .foregroundStyle(design.ink.color)
                .multilineTextAlignment(.center)
            Text(verbatim: failure.detail)
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .multilineTextAlignment(.center)
            Button(String(localized: "Try Again")) { phone.press(reload) }
                .buttonStyle(.bordered)
                .tint(design.ink.color)
                .padding(.top, Space.s)
                .identified("browser.retry", label: String(localized: "Try Again"))
        }
        .padding(.horizontal, design.metrics.gutter * 2)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(design.ground.color)
        .identified("browser.failure", value: failure.title)
    }

    private func problem(_ why: PageProblem, device: String) -> PreviewFailure {
        switch why {
        case .nothingListening(let port):
            PreviewFailure(
                kind: .nothingListening,
                title: String(localized: "Nothing is listening on port \(port)"),
                detail: String(localized: "Start a server on port \(port) on \(device) and try again."))
        case .planLapsed:
            PreviewFailure(
                kind: .planLapsed,
                title: String(localized: "\(device) needs Pro"),
                detail: String(localized: "Relayed connections to \(device) require Pro."))
        case .notTheDevice(let address):
            PreviewFailure(
                kind: .notTheDevice,
                title: String(localized: "\(address) isn’t on \(device)"),
                detail: String(localized: "Previews only reach addresses on \(device)."))
        case .tunnelsOff:
            PreviewFailure(
                kind: .tunnelsOff,
                title: String(localized: "Previews are turned off on \(device)"),
                detail: String(localized: "Enable tunnels in amux on \(device) to open previews."))
        case .unreachable:
            PreviewFailure(
                kind: .unreachable,
                title: String(localized: "Can’t reach \(device)"),
                detail: String(localized: "The page will try again once \(device) is back."))
        case .refused(let address, let said):
            PreviewFailure(kind: .failed, title: String(localized: "Couldn’t reach \(address)"), detail: said)
        case .notLoaded(let said):
            PreviewFailure(kind: .failed, title: String(localized: "Couldn’t load page"), detail: said)
        case .stopped:
            PreviewFailure(
                kind: .failed,
                title: String(localized: "The page stopped"),
                detail: String(localized: "Reload to open it again."))
        case .noProxy(let said):
            PreviewFailure(kind: .failed, title: String(localized: "Couldn’t load page"), detail: said)
        }
    }

    private func symbol(_ kind: PreviewProblemKind) -> AmuxIcon {
        switch kind {
        case .nothingListening: .server
        case .unreachable: .offline
        case .planLapsed: .cloud
        case .tunnelsOff: .settings
        case .notTheDevice: .shieldAlert
        case .failed: .triangleAlert
        }
    }
}
