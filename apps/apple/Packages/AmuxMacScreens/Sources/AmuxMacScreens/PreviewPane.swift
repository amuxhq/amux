import AmuxAppCore
import AmuxMirror
import AmuxPreview
import AmuxValues
import AmuxWords
import AppKit
import WebKit

/// A page in the tool window: pages of the agent's workspace, where
/// `localhost` means the device the workspace is on, or an `.html` file
/// from the chat. A bar with back, forward, reload, the address and a menu;
/// under it, while a load runs, a hairline of progress; then the page, or
/// in its place why it did not load.
final class PreviewPaneView: MacView, NSTextFieldDelegate {
    private var chat: ChatId
    private var page: PageView
    private var device: String?
    private var web: PageWeb
    private let desk: DeskDoing

    private var editing = false
    private weak var registeredKeys: FocusFollower<KeysTarget>?
    private var registeredAddressTarget: KeysTarget?

    private let rootStack = MacFillVStackView(spacing: 0)
    private let barView = MacView()
    private let backButton: MacBarButton
    private let forwardButton: MacBarButton
    private let reloadButton: MacBarButton
    private let addressSurface = MacSurfaceView(fill: Palette.nsHover, cornerRadius: Radius.control)
    let addressField = NSTextField()
    private let workspaceLabel = MacLabel("", size: .meta, color: Palette.nsTextTertiary, lines: 1)
    private let moreMenuButton: MacMenuButton

    private let progressTrack = MacView()
    private let progressLine = MacHairlineView(axis: .horizontal, color: Palette.nsLine, thickness: 0.5)
    private let progressFill = MacView()

    private let noticeView = PreviewNoticeView()

    private let contentContainer = MacView()
    private let webHost = MacView()
    private weak var mountedWebView: WKWebView?
    private let failureView = PreviewFailureView()
    private let blankMessageView = ToolMessageView(symbol: .globe, title: "", detail: "")

    init(chat: ChatId, page: PageView, device: String?, web: PageWeb, desk: DeskDoing) {
        self.chat = chat
        self.page = page
        self.device = device
        self.web = web
        self.desk = desk

        self.backButton = MacBarButton(symbol: .chevronLeft, help: "Back", disabled: !web.canGoBack)
        self.forwardButton = MacBarButton(symbol: .chevronRight, help: "Forward", disabled: !web.canGoForward)
        self.reloadButton = MacBarButton(symbol: .refreshCw, help: "Reload", size: 14)

        let moreIcon = MacIconView(.ellipsis, size: 16, tint: Palette.nsTextSecondary, optical: false)
        let moreHolder = NSView()
        moreHolder.translatesAutoresizingMaskIntoConstraints = false
        moreHolder.constrainSize(width: 28, height: 26)
        moreHolder.addSubview(moreIcon)
        moreIcon.center(in: moreHolder)
        self.moreMenuButton = MacMenuButton(label: "More", help: "More", cornerRadius: Radius.row, content: moreHolder)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
        addressField.stringValue = page.address
        applyAppearance()
        followPage()
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    func update(chat: ChatId, page: PageView, device: String?, web: PageWeb) {
        let oldAddress = self.page.address
        let targetChanged = self.chat != chat || self.page.id != page.id
        self.chat = chat
        self.page = page
        self.device = device
        self.web = web
        if targetChanged {
            remountKeys()
        }
        if !editing, oldAddress != page.address || addressField.stringValue.isEmpty {
            addressField.stringValue = page.address
        }
        followPage()
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    private func followPage() {
        let currentDesk = desk
        let currentChat = chat
        web.act = { currentDesk.act(.previews(currentChat, $0)) }
        web.follow(page)
    }

    private var deviceName: String {
        if case .preview(let device, _, _, _, _) = page.kind { return device }
        return device ?? String(localized: "its device")
    }

    private var label: String {
        if case .preview(_, _, let label, _, _) = page.kind { return label }
        return ""
    }

    private func setupViews() {
        // Bar
        barView.translatesAutoresizingMaskIntoConstraints = false
        barView.constrainSize(height: 38)

        backButton.onClick = { [weak self] in self?.web.goBack() }
        forwardButton.onClick = { [weak self] in self?.web.goForward() }
        reloadButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.page.reload)
        }
        moreMenuButton.buildMenu = { [weak self] in self?.buildMoreMenu() }

        addressSurface.constrainSize(height: 26)
        addressSurface.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let globeIcon = MacIconView(.globe, size: 13, tint: Palette.nsTextTertiary)

        addressField.translatesAutoresizingMaskIntoConstraints = false
        addressField.isBordered = false
        addressField.drawsBackground = false
        addressField.focusRingType = .none
        addressField.font = Faces.ui(.body)
        addressField.textColor = Palette.nsText
        addressField.placeholderString = "Port or address"
        addressField.cell?.usesSingleLineMode = true
        addressField.cell?.isScrollable = true
        addressField.delegate = self
        addressField.target = self
        addressField.action = #selector(submitAddress)
        addressField.setContentHuggingPriority(.defaultLow, for: .horizontal)
        addressField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        workspaceLabel.setContentHuggingPriority(.required, for: .horizontal)
        workspaceLabel.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)

        let addressRow = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [globeIcon, addressField, workspaceLabel]
        )
        addressSurface.addPinnedSubview(addressRow)

        let addressHolder = NSView()
        addressHolder.translatesAutoresizingMaskIntoConstraints = false
        addressHolder.setContentHuggingPriority(.defaultLow, for: .horizontal)
        addressHolder.addSubview(addressSurface)
        NSLayoutConstraint.activate([
            addressSurface.leadingAnchor.constraint(equalTo: addressHolder.leadingAnchor, constant: 6),
            addressSurface.trailingAnchor.constraint(equalTo: addressHolder.trailingAnchor, constant: -6),
            addressSurface.centerYAnchor.constraint(equalTo: addressHolder.centerYAnchor),
            addressHolder.heightAnchor.constraint(equalToConstant: 26),
        ])

        let barRow = MacHStackView(
            spacing: 2,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 6),
            arrangedSubviews: [backButton, forwardButton, reloadButton, addressHolder, moreMenuButton]
        )
        barView.addPinnedSubview(barRow)

        // Progress track
        progressTrack.translatesAutoresizingMaskIntoConstraints = false
        progressTrack.constrainSize(height: 2)
        progressTrack.addSubview(progressLine)
        NSLayoutConstraint.activate([
            progressLine.topAnchor.constraint(equalTo: progressTrack.topAnchor),
            progressLine.leadingAnchor.constraint(equalTo: progressTrack.leadingAnchor),
            progressLine.trailingAnchor.constraint(equalTo: progressTrack.trailingAnchor),
        ])
        progressFill.translatesAutoresizingMaskIntoConstraints = true
        progressTrack.addSubview(progressFill)

        // Content container
        contentContainer.translatesAutoresizingMaskIntoConstraints = false
        contentContainer.setContentHuggingPriority(.defaultLow, for: .vertical)
        webHost.translatesAutoresizingMaskIntoConstraints = false
        contentContainer.addPinnedSubview(webHost)
        contentContainer.addPinnedSubview(failureView)
        contentContainer.addPinnedSubview(blankMessageView)

        rootStack.addArrangedSubview(barView)
        rootStack.addArrangedSubview(progressTrack)
        rootStack.addArrangedSubview(noticeView)
        rootStack.addArrangedSubview(contentContainer)
        addPinnedSubview(rootStack)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            remountKeys()
        } else {
            unmountKeys()
        }
    }

    private func remountKeys() {
        unmountKeys()
        guard window != nil else { return }
        let target = KeysTarget.address(chat, page.id)
        let keys = MacEnvironment.current.keys
        registeredKeys = keys
        registeredAddressTarget = target
        keys?.mount(target) { [weak self] in
            guard let self, let window = self.window else { return false }
            return window.makeFirstResponder(self.addressField)
        }
    }

    private func unmountKeys() {
        if let target = registeredAddressTarget {
            registeredKeys?.unmount(target)
        }
        registeredKeys = nil
        registeredAddressTarget = nil
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
        progressFill.layer?.backgroundColor = resolvedCGColor(Palette.nsAccent)
    }

    override func layout() {
        super.layout()
        updateProgressBarFrame()
    }

    private func updateProgressBarFrame() {
        let show = web.loading && web.progress < 1
        progressFill.isHidden = !show
        if show {
            let width = progressTrack.bounds.width * max(0.08, web.progress)
            progressFill.frame = CGRect(x: 0, y: 0, width: width, height: 2)
        }
    }

    override func updateProperties() {
        super.updateProperties()
        // Track MacEnvironment.current.keys changes
        let currentKeys = MacEnvironment.current.keys
        if window != nil, registeredKeys !== currentKeys {
            remountKeys()
        }

        // Track web properties
        backButton.isEnabled = web.canGoBack
        forwardButton.isEnabled = web.canGoForward
        reloadButton.isEnabled = page.reload.ready != nil
        reloadButton.helpText = page.reload.why.map(ChatWords.why) ?? "Reload"

        let lbl = label
        if !lbl.isEmpty && lbl != page.address {
            workspaceLabel.stringValue = lbl
            workspaceLabel.toolTip = "Pages of \(lbl) on \(deviceName)"
            workspaceLabel.isHidden = false
        } else {
            workspaceLabel.isHidden = true
        }

        updateProgressBarFrame()

        // Notice banner
        if let address = page.notice {
            noticeView.configure(
                words: previewNotice(
                    address: address, device: deviceName, thisDevice: "Mac",
                    loopback: page.here ? .thisDevice : .blocked),
                learnMore: true,
                dismiss: page.dismiss,
                desk: desk
            )
            noticeView.isHidden = false
        } else if page.reloaded {
            noticeView.configure(
                words: previewReloaded(device: deviceName),
                learnMore: false,
                dismiss: page.dismiss,
                desk: desk
            )
            noticeView.isHidden = false
        } else {
            noticeView.isHidden = true
        }

        // Direct WKWebView embedding (zero NSViewRepresentable)
        if let wk = web.webView {
            if mountedWebView !== wk {
                mountedWebView?.removeFromSuperview()
                if wk.superview !== webHost {
                    wk.removeFromSuperview()
                    webHost.addPinnedSubview(wk)
                }
                mountedWebView = wk
            }
        } else if let mountedWebView {
            mountedWebView.removeFromSuperview()
            self.mountedWebView = nil
        }

        webHost.isHidden = page.failure != nil
        if let failure = page.failure {
            failureView.configure(failure: failure, device: deviceName, retry: page.reload, desk: desk)
            failureView.isHidden = false
            blankMessageView.isHidden = true
        } else if page.go == nil, case .preview = page.kind {
            failureView.isHidden = true
            blankMessageView.configure(
                symbol: .globe,
                title: "Open a page on \(deviceName)",
                detail: "Type a port like 5173, or an address.\nHere, localhost means \(deviceName)."
            )
            blankMessageView.isHidden = false
        } else {
            failureView.isHidden = true
            blankMessageView.isHidden = true
        }
    }

    private func buildMoreMenu() -> NSMenu {
        let menu = NSMenu()
        if let item = desk.menuItem("Copy Address", offer: page.copyAddress) {
            menu.addItem(item)
        }
        if let item = desk.menuItem("Reload", offer: page.reload) {
            menu.addItem(item)
        }
        return menu
    }

    @objc private func submitAddress() {
        let typed = addressField.stringValue
        desk.act(.previews(chat, .go(page: page.id, typed: typed)))
        editing = false
        if window?.firstResponder === addressField.currentEditor() {
            window?.makeFirstResponder(nil)
        }
    }

    // MARK: - NSTextFieldDelegate

    func controlTextDidBeginEditing(_ obj: Notification) {
        editing = true
        (registeredKeys ?? MacEnvironment.current.keys)?.took(.address(chat, page.id))
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        editing = false
        (registeredKeys ?? MacEnvironment.current.keys)?.lost(.address(chat, page.id))
        addressField.stringValue = page.address
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            submitAddress()
            return true
        }
        return false
    }
}

/// Said over a page: that it called a literal loopback address, which
/// means this Mac rather than the workspace's device, or that it loaded
/// again after the app was away.
final class PreviewNoticeView: MacView {
    private let iconView = MacIconView(.triangleAlert, size: 13, tint: Palette.nsCaution)
    private let textLabel = MacLabel("", size: .meta, color: Palette.nsText, lines: 0, lineBreakMode: .byWordWrapping)
    private let learnMoreButton: MacButton
    private let learnMoreLabel = MacLabel("Learn more", size: .meta, color: Palette.nsAccent, lines: 1)
    private let dismissButton: MacButton
    private let hairline = MacHairlineView(axis: .horizontal, color: Palette.nsLine, thickness: 0.5)

    init() {
        self.learnMoreButton = MacButton(label: "Learn more", cornerRadius: Radius.tag, content: learnMoreLabel)
        learnMoreButton.hoverFill = nil
        learnMoreButton.pressedFill = nil
        learnMoreButton.onClick = { NSWorkspace.shared.open(previewGuide) }

        let closeIcon = MacIconView(.x, size: 12, tint: Palette.nsTextSecondary, optical: false)
        let closeHolder = NSView()
        closeHolder.translatesAutoresizingMaskIntoConstraints = false
        closeHolder.constrainSize(width: 18, height: 18)
        closeHolder.addSubview(closeIcon)
        closeIcon.center(in: closeHolder)
        self.dismissButton = MacButton(label: "Dismiss", help: "Dismiss", cornerRadius: Radius.row, content: closeHolder)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let wordsStack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [textLabel, learnMoreButton])
        wordsStack.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 8,
            alignment: .top,
            insets: NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12),
            arrangedSubviews: [iconView, wordsStack, dismissButton]
        )
        addPinnedSubview(row)
        addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: trailingAnchor),
            hairline.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        applyAppearance()
    }

    func configure(words: String, learnMore: Bool, dismiss: Offer, desk: DeskDoing) {
        textLabel.stringValue = words
        learnMoreButton.isHidden = !learnMore
        dismissButton.apply(dismiss, desk: desk, defaultHelp: "Dismiss")
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsCaution.withAlphaComponent(0.10))
    }
}

/// Why a page did not load, in place of WebKit's error page.
final class PreviewFailureView: MacView {
    private let retryButton = MacPillButton("Try Again", style: .quiet)
    private let messageView: ToolMessageView

    init() {
        self.messageView = ToolMessageView(symbol: .triangleAlert, title: "", detail: "", actionView: retryButton)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(messageView)
    }

    func configure(failure: PageProblem, device: String, retry: Offer, desk: DeskDoing) {
        let (title, detail) = Self.words(failure, device: device)
        messageView.configure(symbol: Self.symbol(failure), title: title, detail: detail)
        retryButton.isHidden = !retry.shown
        retryButton.isEnabled = retry.ready != nil
        retryButton.toolTip = retry.why.map(ChatWords.why)
        retryButton.onClick = { desk.press(retry) }
    }

    private static func symbol(_ failure: PageProblem) -> AmuxIcon {
        switch failure {
        case .nothingListening: .server
        case .unreachable: .offline
        case .planLapsed: .cloud
        case .notTheDevice: .shieldAlert
        case .refused, .notLoaded, .stopped, .noProxy: .triangleAlert
        }
    }

    static func words(_ failure: PageProblem, device: String) -> (String, String) {
        switch failure {
        case .nothingListening(let port):
            (
                String(localized: "Nothing is running on port \(port)"),
                String(
                    localized:
                        "Nothing on \(device) is listening on localhost:\(port). Start the server there, or ask the agent to, then reload."
                )
            )
        case .planLapsed:
            (
                String(localized: "\(device) is reachable only through the relay"),
                String(
                    localized:
                        "Previews through the relay need a subscription. On the same network as \(device), they connect directly."
                )
            )
        case .notTheDevice(let address):
            (
                String(localized: "\(address) isn’t on \(device)"),
                String(localized: "A preview reaches only \(device)’s own localhost and names under .localhost.")
            )
        case .unreachable:
            (
                String(localized: "\(device) can’t be reached"),
                String(localized: "The preview loads again once \(device) is back online.")
            )
        case .refused(let address, let said):
            (String(localized: "\(address) didn’t load"), said)
        case .notLoaded(let said):
            (String(localized: "This page didn’t load"), said)
        case .stopped:
            (
                String(localized: "This page stopped"),
                String(localized: "It crashed or ran out of memory twice in a row. Reload to try it again.")
            )
        case .noProxy(let said):
            (String(localized: "Pages can’t open on this Mac"), said)
        }
    }
}

/// Words in the middle of a tool that has nothing else to show, with what
/// can be done about it under them.
final class ToolMessageView: MacView {
    private let iconView: MacIconView
    private let titleLabel = MacLabel("", size: .title, weight: .semibold, color: Palette.nsText, lines: 0, lineBreakMode: .byWordWrapping, alignment: .center)
    private let detailLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping, alignment: .center)

    init(symbol: AmuxIcon, title: String, detail: String, actionView: NSView? = nil) {
        self.iconView = MacIconView(symbol, size: 28, tint: Palette.nsTextTertiary)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        var arranged: [NSView] = [iconView, titleLabel, detailLabel]
        if let actionView {
            let actionHolder = NSView()
            actionHolder.translatesAutoresizingMaskIntoConstraints = false
            actionHolder.addSubview(actionView)
            NSLayoutConstraint.activate([
                actionView.topAnchor.constraint(equalTo: actionHolder.topAnchor, constant: 6),
                actionView.bottomAnchor.constraint(equalTo: actionHolder.bottomAnchor),
                actionView.centerXAnchor.constraint(equalTo: actionHolder.centerXAnchor),
                actionView.leadingAnchor.constraint(greaterThanOrEqualTo: actionHolder.leadingAnchor),
                actionView.trailingAnchor.constraint(lessThanOrEqualTo: actionHolder.trailingAnchor),
            ])
            arranged.append(actionHolder)
        }
        let stack = MacVStackView(spacing: 10, alignment: .centerX, arrangedSubviews: arranged)
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
            stack.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 32),
            stack.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -32),
            detailLabel.widthAnchor.constraint(lessThanOrEqualToConstant: 360),
        ])
        configure(symbol: symbol, title: title, detail: detail)
        applyAppearance()
    }

    func configure(symbol: AmuxIcon, title: String, detail: String) {
        iconView.glyph = .icon(symbol)
        titleLabel.stringValue = title
        detailLabel.stringValue = detail
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }
}
