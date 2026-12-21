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

/// One of a chat's pages (a live preview or an `.html` file), drawn natively
/// in UIKit with direct `WKWebView` embedding.
@MainActor
final class CorePageController: AmuxViewController, UITextFieldDelegate {
    private let chat: ChatMirror
    private let chatId: ChatId
    private let pageId: UInt64
    private let phone: PhoneDoing

    private let ground = GroundView()
    private let mainStack = VStackView(spacing: 0, alignment: .fill)
    private let placeholderView = PagePlaceholderView(
        .waiting(String(localized: "Opening page")), identifier: "browser")

    // Address bar
    private let addressWrapper = UIView()
    private let addressPill = UIView()
    private let globeIcon = AmuxIconView(.globe, size: 15, tint: Design.app.inkFaint.uiColor)
    private let addressField = UITextField()
    private let labelBadge = AmuxLabel(role: .caption, ink: Design.app.inkFaint, lines: 1)

    // Progress bar
    private let progressContainer = UIView()
    private let progressHairline = HairlineView()
    private let progressFill = UIView()
    private var progressWidthConstraint: NSLayoutConstraint?

    // Banners
    private let reloadedBanner = UIView()
    private let reloadedLabel = AmuxLabel(role: .caption, ink: Design.app.ink, lines: 0)
    private var reloadedDismiss: AmuxAppCore.Offer = .hidden

    private let noticeBanner = UIView()
    private let noticeTextView = UITextView()
    private var noticeDismiss: AmuxAppCore.Offer = .hidden

    // Content area (WKWebView + failure overlay)
    private let contentArea = UIView()
    private let webHost = UIView()
    private let failureView = UIView()
    private let failureIcon = AmuxIconView(.triangleAlert, size: 30, tint: Design.app.inkFaint.uiColor)
    private let failureTitle = AmuxLabel(role: .sectionTitle, ink: Design.app.ink, alignment: .center)
    private let failureDetail = AmuxLabel(role: .detail, ink: Design.app.inkMuted, alignment: .center)
    private var failureRetryButton: ActionButton!

    // Nav bar buttons
    private var reloadBarItem: UIBarButtonItem!
    private var moreButton: AmuxMenuButton!

    private var currentReloadOffer: AmuxAppCore.Offer = .hidden
    private var currentAddress = ""
    private weak var mountedWebView: WKWebView?

    init(chat: ChatMirror, id: ChatId, pageId: UInt64, phone: PhoneDoing) {
        self.chat = chat
        self.chatId = id
        self.pageId = pageId
        self.phone = phone
        super.init(design: .app)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        navigationItem.largeTitleDisplayMode = .never
        setupChrome()
        setupNavButtons()
        setNeedsUpdateProperties()
    }

    private func setupNavButtons() {
        reloadBarItem = makeNavIconButton(
            icon: .refreshCw, size: 22, identifier: "browser.reload",
            label: String(localized: "Reload")
        ) { [weak self] in
            guard let self else { return }
            self.phone.press(self.currentReloadOffer)
        }
        moreButton = AmuxMenuButton(
            identifier: "browser.more",
            label: String(localized: "More")
        )
        moreButton.setImage(
            AmuxIcon.ellipsis.uiImage(size: 22).withRenderingMode(.alwaysTemplate),
            for: .normal)
        moreButton.tintColor = design.ink.uiColor
        moreButton.constrainSize(width: 44, height: 44)
        navigationItem.rightBarButtonItems = [
            UIBarButtonItem(customView: moreButton),
            reloadBarItem,
        ]
    }

    private func setupChrome() {
        view.addPinnedSubview(ground)
        view.addSubview(mainStack)
        NSLayoutConstraint.activate([
            mainStack.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            mainStack.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            mainStack.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            mainStack.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])

        // Address bar
        addressWrapper.translatesAutoresizingMaskIntoConstraints = false
        addressPill.translatesAutoresizingMaskIntoConstraints = false
        addressPill.backgroundColor = design.sunken.uiColor
        addressPill.layer.cornerRadius = design.metrics.controlRadius
        addressPill.layer.cornerCurve = .continuous
        addressWrapper.addSubview(addressPill)
        addressPill.pin(
            to: addressWrapper,
            insets: UIEdgeInsets(
                top: Space.s, left: design.metrics.gutter,
                bottom: Space.s, right: design.metrics.gutter))
        addressPill.heightAnchor.constraint(greaterThanOrEqualToConstant: 40).isActive = true

        addressField.translatesAutoresizingMaskIntoConstraints = false
        addressField.placeholder = String(localized: "Port or address")
        addressField.font = design.uiFont(.body, traits: traitCollection)
        addressField.textColor = design.ink.uiColor
        addressField.keyboardType = .URL
        addressField.autocapitalizationType = .none
        addressField.autocorrectionType = .no
        addressField.returnKeyType = .go
        addressField.delegate = self
        addressField.accessibilityIdentifier = "browser.address"
        addressField.setContentHuggingPriority(.defaultLow, for: .horizontal)
        addressField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        labelBadge.setContentHuggingPriority(.required, for: .horizontal)
        labelBadge.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)

        let addressRow = HStackView(spacing: Space.s, alignment: .center)
        addressRow.addArrangedSubview(globeIcon)
        addressRow.addArrangedSubview(addressField)
        addressRow.addArrangedSubview(labelBadge)
        addressPill.addSubview(addressRow)
        addressRow.pin(
            to: addressPill,
            insets: UIEdgeInsets(top: 6, left: Space.m, bottom: 6, right: Space.m))
        mainStack.addArrangedSubview(addressWrapper)

        // Progress bar
        progressContainer.translatesAutoresizingMaskIntoConstraints = false
        progressContainer.heightAnchor.constraint(equalToConstant: 2).isActive = true
        progressContainer.addSubview(progressHairline)
        NSLayoutConstraint.activate([
            progressHairline.topAnchor.constraint(equalTo: progressContainer.topAnchor),
            progressHairline.leadingAnchor.constraint(equalTo: progressContainer.leadingAnchor),
            progressHairline.trailingAnchor.constraint(equalTo: progressContainer.trailingAnchor),
        ])
        progressFill.translatesAutoresizingMaskIntoConstraints = false
        progressFill.backgroundColor = design.accent.uiColor
        progressFill.isHidden = true
        progressContainer.addSubview(progressFill)
        let widthConstraint = progressFill.widthAnchor.constraint(equalToConstant: 0)
        progressWidthConstraint = widthConstraint
        NSLayoutConstraint.activate([
            progressFill.topAnchor.constraint(equalTo: progressContainer.topAnchor),
            progressFill.leadingAnchor.constraint(equalTo: progressContainer.leadingAnchor),
            progressFill.heightAnchor.constraint(equalToConstant: 2),
            widthConstraint,
        ])
        mainStack.addArrangedSubview(progressContainer)

        // Reloaded banner
        configureBanner(
            reloadedBanner, icon: .refreshCw, content: reloadedLabel,
            dismissId: "browser.reloaded.dismiss"
        ) { [weak self] in
            guard let self else { return }
            self.phone.press(self.reloadedDismiss)
        }
        reloadedBanner.isHidden = true
        mainStack.addArrangedSubview(reloadedBanner)

        // Notice banner
        noticeTextView.translatesAutoresizingMaskIntoConstraints = false
        noticeTextView.isEditable = false
        noticeTextView.isScrollEnabled = false
        noticeTextView.backgroundColor = .clear
        noticeTextView.textContainerInset = .zero
        noticeTextView.textContainer.lineFragmentPadding = 0
        noticeTextView.linkTextAttributes = [.foregroundColor: design.accent.uiColor]
        configureBanner(
            noticeBanner, icon: .triangleAlert, content: noticeTextView,
            dismissId: "browser.notice.dismiss"
        ) { [weak self] in
            guard let self else { return }
            self.phone.press(self.noticeDismiss)
        }
        noticeBanner.isHidden = true
        mainStack.addArrangedSubview(noticeBanner)

        // Content area
        contentArea.translatesAutoresizingMaskIntoConstraints = false
        webHost.translatesAutoresizingMaskIntoConstraints = false
        webHost.backgroundColor = .clear
        contentArea.addPinnedSubview(webHost)

        // Failure overlay
        failureView.translatesAutoresizingMaskIntoConstraints = false
        failureView.backgroundColor = design.ground.uiColor
        failureView.isHidden = true
        let failStack = VStackView(spacing: Space.s, alignment: .center)
        failStack.addArrangedSubview(failureIcon)
        failStack.addArrangedSubview(failureTitle)
        failStack.addArrangedSubview(failureDetail)
        failureRetryButton = ActionButton(
            String(localized: "Try Again"),
            kind: .outline,
            fill: false,
            identifier: "browser.retry",
            accessibilityLabel: String(localized: "Try Again"),
            design: design
        ) { [weak self] in
            guard let self else { return }
            self.phone.press(self.currentReloadOffer)
        }
        failStack.addArrangedSubview(failureRetryButton)
        failStack.setCustomSpacing(Space.m, after: failureDetail)
        failureView.addSubview(failStack)
        NSLayoutConstraint.activate([
            failStack.centerYAnchor.constraint(equalTo: failureView.centerYAnchor),
            failStack.leadingAnchor.constraint(equalTo: failureView.leadingAnchor, constant: design.metrics.gutter * 2),
            failStack.trailingAnchor.constraint(equalTo: failureView.trailingAnchor, constant: -design.metrics.gutter * 2),
        ])
        contentArea.addPinnedSubview(failureView)
        mainStack.addArrangedSubview(contentArea)

        // Placeholder
        placeholderView.isHidden = true
        view.addPinnedSubview(placeholderView)
    }

    private func configureBanner(
        _ banner: UIView, icon: AmuxIcon, content: UIView,
        dismissId: String, onDismiss: @escaping @MainActor () -> Void
    ) {
        banner.translatesAutoresizingMaskIntoConstraints = false
        banner.backgroundColor = design.raised.uiColor
        let row = HStackView(spacing: Space.s, alignment: .center)
        let iconView = AmuxIconView(icon, size: 15, tint: design.inkMuted.uiColor)
        let dismissIcon = AmuxIconView(.x, size: 15, tint: design.inkMuted.uiColor)
        let dismiss = AmuxButton(
            identifier: dismissId, label: String(localized: "Dismiss"), design: design, content: dismissIcon)
        dismiss.onTap = onDismiss
        dismiss.constrainSize(width: 32, height: 32)
        row.addArrangedSubview(iconView)
        row.addArrangedSubview(content)
        row.addArrangedSubview(dismiss)
        banner.addSubview(row)
        row.pin(
            to: banner,
            insets: UIEdgeInsets(
                top: Space.xs, left: design.metrics.gutter,
                bottom: Space.xs, right: Space.s))
        let hairline = HairlineView()
        banner.addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: banner.leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: banner.trailingAnchor),
            hairline.bottomAnchor.constraint(equalTo: banner.bottomAnchor),
        ])
    }

    override func applyAppearance() {
        super.applyAppearance()
        addressField.font = design.uiFont(.body, traits: traitCollection)
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let web = PhonePageWebs.shared.web(chatId, pageId)
        if web.loading, web.progress < 1 {
            progressWidthConstraint?.constant = progressContainer.bounds.width * max(0.08, web.progress)
        }
    }

    override func updateProperties() {
        super.updateProperties()

        guard let shown = chat.parts.previews?.pages.first(where: { $0.id == pageId }) else {
            mainStack.isHidden = true
            placeholderView.isHidden = false
            return
        }

        mainStack.isHidden = false
        placeholderView.isHidden = true

        let web = PhonePageWebs.shared.web(chatId, pageId)
        web.act = { [weak self] act in
            guard let self else { return }
            self.phone.act(.previews(self.chatId, act))
        }
        web.follow(shown)

        if web.webView !== mountedWebView {
            mountedWebView?.removeFromSuperview()
            mountedWebView = web.webView
            if let webView = web.webView {
                webView.translatesAutoresizingMaskIntoConstraints = false
                webHost.addPinnedSubview(webView)
            }
        }

        let device: String = switch shown.kind {
        case .preview(let device, _, _, _, _): device
        case .file: chat.parts.agent.card?.host ?? ""
        }
        let label: String = switch shown.kind {
        case .preview(_, _, let label, _, _): label
        case .file(let name): name
        }

        // The page's own title arrives once it has loaded.
        let title = web.title.isEmpty ? label : web.title
        if navigationItem.title != title {
            navigationItem.title = title
            barChanged()
        }
        currentReloadOffer = shown.reload
        currentAddress = shown.address
        if !addressField.isFirstResponder {
            addressField.text = shown.address
        }
        addressField.accessibilityValue = shown.address

        let showBadge = !label.isEmpty && label != shown.address && !addressField.isFirstResponder
        labelBadge.isHidden = !showBadge
        labelBadge.text = label
        labelBadge.accessibilityLabel = String(localized: "Pages of \(label) on \(device)")

        // Progress bar
        let showProgress = web.loading && web.progress < 1
        progressFill.isHidden = !showProgress
        if showProgress {
            progressWidthConstraint?.constant = progressContainer.bounds.width * max(0.08, web.progress)
        }

        // Reloaded banner
        reloadedDismiss = shown.dismiss
        if shown.reloaded {
            let said = String(localized: "The connection to \(device) closed while amux was in the background, so the page loaded again.")
            reloadedLabel.text = said
            reloadedBanner.isHidden = false
            reloadedBanner.setAmuxReport("browser.reloaded", value: said)
        } else {
            reloadedBanner.isHidden = true
            reloadedBanner.amuxReport = nil
        }

        // Notice banner
        noticeDismiss = shown.dismiss
        if let called = shown.notice {
            let prefix = previewNotice(
                address: called, device: device, thisDevice: "iPhone", loopback: .thisDevice)
            let learnMore = String(localized: "Learn more")
            let full = NSMutableAttributedString(
                string: "\(prefix) ",
                attributes: [
                    .font: design.uiFont(.caption, traits: traitCollection),
                    .foregroundColor: design.ink.uiColor,
                ])
            full.append(NSAttributedString(
                string: learnMore,
                attributes: [
                    .font: design.uiFont(.caption, traits: traitCollection),
                    .foregroundColor: design.accent.uiColor,
                    .link: previewGuide,
                ]))
            noticeTextView.attributedText = full
            noticeBanner.isHidden = false
            noticeBanner.setAmuxReport("browser.notice", value: called)
        } else {
            noticeBanner.isHidden = true
            noticeBanner.amuxReport = nil
        }

        // Failure overlay
        let failure = shown.failure.map { problem($0, device: device) }
        if let failure {
            webHost.alpha = 0
            failureView.isHidden = false
            failureIcon.icon = symbol(failure.kind)
            failureTitle.text = failure.title
            failureDetail.text = failure.detail
            failureView.setAmuxReport("browser.failure", value: failure.title)
        } else {
            webHost.alpha = 1
            failureView.isHidden = true
            failureView.amuxReport = nil
        }

        // More menu
        moreButton.setItems([
            AmuxMenuItem(
                title: String(localized: "Back"),
                image: AmuxIcon.arrowLeft.uiImage(size: 16),
                disabled: !web.canGoBack
            ) { [weak web] in web?.goBack() },
            AmuxMenuItem(
                title: String(localized: "Forward"),
                image: AmuxIcon.arrowRight.uiImage(size: 16),
                disabled: !web.canGoForward
            ) { [weak web] in web?.goForward() },
            AmuxMenuItem(
                title: String(localized: "Copy Address"),
                image: AmuxIcon.copy.uiImage(size: 16),
                disabled: shown.copyAddress.ready == nil
            ) { [weak self] in
                guard let self else { return }
                self.phone.press(shown.copyAddress)
            },
        ])

        let reported = failure.map { "failed: \($0.title)" } ?? web.title
        view.setAmuxReport("browser", value: reported)
    }

    // MARK: - UITextFieldDelegate

    func textFieldDidBeginEditing(_ textField: UITextField) {
        labelBadge.isHidden = true
    }

    func textFieldDidEndEditing(_ textField: UITextField) {
        textField.text = currentAddress
        setNeedsUpdateProperties()
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        let typed = textField.text ?? ""
        phone.act(.previews(chatId, .go(page: pageId, typed: typed)))
        textField.resignFirstResponder()
        return true
    }

    private func problem(_ why: PageProblem, device: String) -> PreviewFailure {
        switch why {
        case .nothingListening(let port):
            PreviewFailure(
                kind: .nothingListening,
                title: String(localized: "Nothing is listening on port \(String(port))"),
                detail: String(localized: "Start a server on port \(String(port)) on \(device) and try again."))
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
        case .notTheDevice: .shieldAlert
        case .failed: .triangleAlert
        }
    }
}
