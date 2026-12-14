import AmuxValues
import Foundation
import Observation
import WebKit

/// One browser tab: a web view showing pages of an agent's workspace,
/// where `localhost` means the workspace's device, or an `.html` file from
/// the chat. It holds what its pane draws (the address, the title, how far
/// a load has got, why a page did not load, and a notice when the page
/// reaches for this device's own `localhost`) and what its buttons do.
@MainActor @Observable public final class PreviewPage {
    public enum Source {
        /// Pages of the workspace, through its proxy.
        case workspace(PreviewWorkspace)
        /// An `.html` file on the agent's device and the files beside it,
        /// read through `read`.
        case file(path: String, read: @Sendable (String) async -> Result<PageFile, PreviewFailure>)
    }

    /// Where a page's request for a literal loopback address ends up.
    public enum Loopback: Sendable {
        /// At the agent's device, as the page means: this is that device.
        case agentsDevice
        /// At this device.
        case thisDevice
        /// Nowhere: a Mac showing another device's pages blocks them, as
        /// the developer's own copy of the server may be listening here.
        case blocked
    }

    /// The address as the address field shows it.
    public private(set) var address = ""
    public private(set) var title = ""
    /// How far the current load has got, 0 to 1; 1 once it has finished.
    public private(set) var progress = 1.0
    public private(set) var loading = false
    public private(set) var canGoBack = false
    public private(set) var canGoForward = false
    /// Why no page shows, instead of WebKit's own error page.
    public private(set) var failure: PreviewFailure? {
        didSet { if failure?.kind == .unreachable { retryWhenBack() } }
    }
    /// The first literal loopback address the page has called since it
    /// loaded, which did not reach the workspace's device.
    public private(set) var notice: String?
    /// Said once the page was loaded again because the app was away long
    /// enough for its connections to close.
    public private(set) var reloaded: String?
    /// The web view, once the page has somewhere to load from.
    public private(set) var webView: WKWebView?

    /// The device the workspace lives on, as the person knows it.
    public let device: String
    /// The workspace as an address field labels it: its folder; for a
    /// file, the file's name.
    public let label: String
    public let loopback: Loopback
    /// Opens an address that is not the workspace's in the system's
    /// browser.
    public var openElsewhere: @MainActor (URL) -> Void = { _ in }

    private let source: Source
    private let rules: PreviewRules
    private var delegate: Delegate?
    private var watching: [NSKeyValueObservation] = []
    private var closed = false
    /// The last address asked for, or that failed, to try again.
    private var requested: String?
    /// When the page's process last went away under it.
    private var stoppedAt: ContinuousClock.Instant?
    /// The next quiet try of a page the device could not be reached for.
    private var retry: Task<Void, Never>?
    /// How long the next try waits: it doubles while the device stays out
    /// of reach, since a link can read as up a moment before it is.
    private var retryPause = PreviewPage.firstRetry
    /// A try is under way, and the failure stays on screen until it loads.
    private var retrying = false
    private static let firstRetry = Duration.milliseconds(500)
    private static let longestRetry = Duration.seconds(8)
    private static let stopsAgain = Duration.seconds(10)

    public init(source: Source, rules: PreviewRules, device: String, label: String, loopback: Loopback) {
        self.source = source
        self.rules = rules
        self.device = device
        self.label = label
        self.loopback = loopback
        if case .workspace(let workspace) = source { workspace.opened() }
    }

    /// Nothing has been opened here yet.
    public var blank: Bool { requested == nil }

    /// The real address, for the menu: under `.localhost`, which also
    /// works in the developer's own browser on the workspace's device.
    public var realAddress: String? { webView?.url?.absoluteString }

    /// The workspace's name under `.localhost`; none for a file.
    private var name: String? {
        if case .workspace(let workspace) = source { workspace.target.name } else { nil }
    }

    /// Loads `url`: an address the preview opens as it is, already
    /// re-pointed for a workspace (`PreviewRules.link`); for a file, its
    /// page address is made here.
    public func open(_ url: String) {
        stopRetrying()
        // Asked for from now, not once its web view is ready: the tab is
        // blank until then.
        requested = url
        Task { await start(url) }
    }

    /// Opens the file the page was made for.
    public func openFile() {
        guard case .file(let path, _) = source else { return }
        open(rules.pageURL(PageFiles.base, path))
    }

    /// Opens an address the person typed: the workspace's own in the
    /// preview, anything else in the system's browser.
    public func submit(_ typed: String) {
        guard let name else { return }
        switch rules.typed(typed, name) {
        case .preview(let url): open(url)
        case .elsewhere(let url): if let url = URL(string: url) { openElsewhere(url) }
        case nil: break
        }
    }

    /// Opens a link that is not the workspace's own as written, sending
    /// its host through the proxy: for developers with names of their own
    /// that mean their machine (`myapp.test`).
    public func openAsWritten(_ url: URL) {
        if case .workspace(let workspace) = source, let host = url.host() { workspace.allow(host) }
        open(url.absoluteString)
    }

    /// Loads the page again, or tries again the address that did not load:
    /// the web view still holds the page before it.
    public func reload() {
        if failure == nil, let webView, webView.url != nil {
            webView.reload()
        } else if let requested {
            open(requested)
        }
    }

    /// Shows the page larger or smaller, its words and pictures alike, or
    /// with neither at its own size.
    public func zoom(larger: Bool?) {
        guard let webView else { return }
        webView.pageZoom = larger.map { min(3, max(0.5, webView.pageZoom * ($0 ? 1.1 : 1 / 1.1))) } ?? 1
    }

    public func goBack() { webView?.goBack() }
    public func goForward() { webView?.goForward() }

    public func dismissNotice() { notice = nil }

    public func dismissReloaded() { reloaded = nil }

    /// The app runs again: a page whose connections the suspension cut
    /// loads again, saying why, rather than sitting half-loaded.
    public func resumed() {
        guard case .workspace(let workspace) = source, workspace.wasCut(), failure == nil, webView?.url != nil
        else { return }
        reloaded = previewReloaded(device: device)
        webView?.reload()
    }

    /// Ends the tab: its connections close with the workspace's last tab.
    public func close() {
        guard !closed else { return }
        closed = true
        stopRetrying()
        watching = []
        webView?.stopLoading()
        if case .workspace(let workspace) = source { workspace.closed() }
    }

    // MARK: - Loading

    private func start(_ raw: String) async {
        guard let url = URL(string: raw) else { return }
        requested = raw
        if !retrying { failure = nil }
        reloaded = nil
        if webView == nil {
            guard let made = await makeWebView(), !closed else { return }
            webView = made
        }
        webView?.load(URLRequest(url: url))
    }

    private func makeWebView() async -> WKWebView? {
        let configuration = WKWebViewConfiguration()
        let content = configuration.userContentController
        content.addUserScript(PreviewScripts.observer)
        let delegate = Delegate(page: self)
        self.delegate = delegate
        content.add(delegate, name: PreviewScripts.handler)
        switch source {
        case .workspace(let workspace):
            switch await workspace.ready() {
            case .success: break
            case .failure(let failure):
                self.failure = failure
                return nil
            }
            configuration.websiteDataStore = workspace.store
        case .file(_, let read):
            configuration.websiteDataStore = .nonPersistent()
            configuration.setURLSchemeHandler(
                PageFiles(read: read, pagePath: rules.pagePath), forURLScheme: PageFiles.scheme)
        }
        if loopback == .blocked, let rules = await PreviewScripts.blockingRules() {
            content.add(rules)
        }
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.navigationDelegate = delegate
        view.uiDelegate = delegate
        #if os(iOS)
            view.allowsBackForwardNavigationGestures = true
        #endif
        view.isInspectable = true
        watching = [
            view.observe(\.title) { [weak self] view, _ in
                MainActor.assumeIsolated { self?.title = view.title ?? "" }
            },
            view.observe(\.url) { [weak self] view, _ in
                MainActor.assumeIsolated { self?.moved(to: view.url) }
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
        return view
    }

    private func moved(to url: URL?) {
        guard let url else { return }
        address = shown(url)
    }

    private func shown(_ url: URL) -> String {
        if let name { return rules.shown(url.absoluteString, name) }
        return label
    }

    // MARK: - What the web view reports

    /// A top-level navigation to a literal loopback address goes to the
    /// workspace's name instead, or from a file, which has no workspace, out
    /// to whoever opens the chat's links. Mail links leave the app too; a
    /// page gets no say in opening any other app.
    fileprivate func decide(_ action: WKNavigationAction) -> WKNavigationActionPolicy {
        guard let url = action.request.url, action.targetFrame?.isMainFrame ?? true else { return .allow }
        switch url.scheme?.lowercased() {
        case PageFiles.scheme, "about", "blob", "data": return .allow
        case "http", "https": break
        case "mailto":
            openElsewhere(url)
            return .cancel
        default: return .cancel
        }
        guard let repointed = rules.link(url.absoluteString, name ?? "page.localhost") else { return .allow }
        if name == nil {
            openElsewhere(url)
        } else if repointed != url.absoluteString {
            open(repointed)
        } else {
            return .allow
        }
        return .cancel
    }

    fileprivate func started() {
        if !retrying { failure = nil }
        notice = nil
        moved(to: webView?.url)
    }

    fileprivate func finished() {
        retrying = false
        retryPause = Self.firstRetry
        failure = nil
    }

    /// The device could not be reached, and the failure says the page loads
    /// again once it is back: it is tried again quietly, the failure staying
    /// on screen until a try loads. Coming back from the background is the
    /// usual case, when the page reloads before the link has returned.
    private func retryWhenBack() {
        guard !closed, retry == nil else { return }
        let pause = retryPause
        retryPause = min(retryPause * 2, Self.longestRetry)
        retry = Task { [weak self] in
            try? await Task.sleep(for: pause)
            guard let self, !Task.isCancelled else { return }
            retry = nil
            guard !closed, failure?.kind == .unreachable else { return }
            retrying = true
            if let requested { await start(requested) }
        }
    }

    private func stopRetrying() {
        retry?.cancel()
        retry = nil
        retrying = false
        retryPause = Self.firstRetry
    }

    fileprivate func failed(_ error: any Error) {
        let error = error as NSError
        // A load another replaced, or the person stopped, is no failure.
        if error.domain == NSURLErrorDomain, error.code == NSURLErrorCancelled { return }
        if error.domain == "WebKitErrorDomain", error.code == 102 { return }
        retrying = false
        let failing = error.userInfo[NSURLErrorFailingURLErrorKey] as? URL
        if let failing { requested = failing.absoluteString }
        if case .workspace(let workspace) = source, let problem = workspace.problem(),
            failing.map({ problem.about($0) }) ?? true
        {
            failure = PreviewFailure(problem)
        } else {
            failure = PreviewFailure(
                kind: .failed, title: "This page didn’t load", detail: error.localizedDescription)
        }
        // The web view goes back to the address before; the field says
        // what did not load.
        if let failing { address = shown(failing) }
    }

    fileprivate func called(_ address: String) {
        if notice == nil, loopback != .agentsDevice { notice = address }
    }

    /// The page's process went away, as the system does to free memory, and
    /// left the view blank: the page loads again, unless that has just
    /// happened.
    fileprivate func stopped() {
        guard !closed else { return }
        let now = ContinuousClock.now
        let again = stoppedAt.map { now - $0 < Self.stopsAgain } ?? false
        stoppedAt = now
        if again {
            requested = webView?.url?.absoluteString ?? requested
            failure = PreviewFailure(
                kind: .failed, title: "This page stopped",
                detail: "It crashed or ran out of memory twice in a row. Reload to try it again.")
        } else {
            webView?.reload()
        }
    }

    /// The web view's delegates, apart from the page so the page need not
    /// be an Objective-C object.
    private final class Delegate: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
        weak var page: PreviewPage?

        init(page: PreviewPage) { self.page = page }

        func webView(
            _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
            decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void
        ) {
            decisionHandler(page?.decide(action) ?? .allow)
        }

        func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
            page?.started()
        }

        func webView(
            _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error
        ) {
            page?.failed(error)
        }

        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: any Error) {
            page?.failed(error)
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            page?.finished()
        }

        func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
            page?.stopped()
        }

        /// A link that opens a new window opens in this tab.
        func webView(
            _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
            for action: WKNavigationAction, windowFeatures: WKWindowFeatures
        ) -> WKWebView? {
            if action.targetFrame == nil { webView.load(action.request) }
            return nil
        }

        func userContentController(
            _ controller: WKUserContentController, didReceive message: WKScriptMessage
        ) {
            if let address = message.body as? String { page?.called(address) }
        }

        // A page's own dialogs, which a web view draws nothing for itself.

        func webView(
            _ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor () -> Void
        ) {
            PageDialog.show(message, cancels: false, over: webView) { _ in completionHandler() }
        }

        func webView(
            _ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor (Bool) -> Void
        ) {
            PageDialog.show(message, cancels: true, over: webView) { completionHandler($0 != nil) }
        }

        func webView(
            _ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?,
            initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor (String?) -> Void
        ) {
            PageDialog.show(prompt, cancels: true, text: defaultText ?? "", over: webView, done: completionHandler)
        }

        #if os(macOS)
            func webView(
                _ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
                initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping @MainActor ([URL]?) -> Void
            ) {
                PageDialog.chooseFiles(parameters, over: webView, done: completionHandler)
            }
        #endif
    }
}

extension PreviewProblem {
    /// Whether the failed connection was one for `url`, not for something
    /// else a page asked for.
    fileprivate func about(_ url: URL) -> Bool {
        let secure = url.scheme?.lowercased() == "https"
        return url.host()?.lowercased() == host.lowercased() && url.port ?? (secure ? 443 : 80) == Int(port)
    }
}

/// The notice's words, the same on the Mac and the phone.
public func previewNotice(
    address: String, device: String, thisDevice: String, loopback: PreviewPage.Loopback
) -> String {
    loopback == .blocked
        ? "This page is calling \(address) directly, which means this \(thisDevice), not \(device), so amux blocked it."
        : "This page is calling \(address) directly, which reaches this \(thisDevice), not \(device)."
}

/// Said when a page was loaded again after the app was away, the same on
/// the Mac and the phone.
public func previewReloaded(device: String) -> String {
    "The connection to \(device) closed while amux was in the background, so the page loaded again."
}

/// Where the notice's "Learn more" goes.
public let previewGuide = URL(string: "https://amux.sh/docs/use/previews")!
