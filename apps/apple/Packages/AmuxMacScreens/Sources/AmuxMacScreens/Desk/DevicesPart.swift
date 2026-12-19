import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// Optional subview factories for `DevicesSidebarPartView` so pairing cards,
/// failed-ask lines, and the empty-state illustration can be injected from
/// sibling AppKit modules.
public struct DevicesSidebarHooks {
    public var makePairingAskCard: (@MainActor (_ ask: AskView, _ desk: DeskDoing) -> NSView)?
    public var makeAskFailedLine: (@MainActor (_ failed: AskFailed, _ desk: DeskDoing) -> NSView)?
    public var makeEmptyIllustration: (@MainActor () -> NSView)?

    public init(
        makePairingAskCard: (@MainActor (_ ask: AskView, _ desk: DeskDoing) -> NSView)? = nil,
        makeAskFailedLine: (@MainActor (_ failed: AskFailed, _ desk: DeskDoing) -> NSView)? = nil,
        makeEmptyIllustration: (@MainActor () -> NSView)? = nil
    ) {
        self.makePairingAskCard = makePairingAskCard
        self.makeAskFailedLine = makeAskFailedLine
        self.makeEmptyIllustration = makeEmptyIllustration
    }
}

/// The devices beside the middle, while Devices is in front: devices asking
/// to pair, then the profile's devices as the core places them, this Mac,
/// the ones it is paired with, the ones ready to pair, and at the foot one
/// row for the ones put out of sight.
public final class DevicesSidebarPartView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing
    private let hooks: DevicesSidebarHooks

    private let rootStack = MacVStackView(spacing: 0, alignment: .leading)
    private let topBar: MacWindowBar
    private let addButton: MacBarButton

    private let listArea = NSView()
    private let scrollView = NSScrollView()
    private let documentView = MacView()
    private let listStack = MacVStackView(spacing: 2, alignment: .leading)
    private let loadingSpinner = NSProgressIndicator()

    // Ignored footer
    private let ignoredSection = MacVStackView(spacing: 2, alignment: .leading)
    private let ignoredToggleButton: MacButton
    private let ignoredCountLabel = MacLabel("0", size: .meta, digits: true, color: Palette.nsTextSecondary, lines: 1)
    private let ignoredRowsStack = MacVStackView(spacing: 2, alignment: .leading)

    private var showsIgnored = false
    private var currentAddOffer: Offer = .hidden
    private var rowCache: [String: HostRowView] = [:]
    private var emptyIllustrationView: NSView?
    private var clockTimer: Timer?

    public init(
        mirror: DeskMirror,
        desk: DeskDoing,
        hooks: DevicesSidebarHooks = DevicesSidebarHooks()
    ) {
        self.mirror = mirror
        self.desk = desk
        self.hooks = hooks

        let titleLabel = MacLabel("Devices", size: .row, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
        let barSpacer = NSView()
        barSpacer.translatesAutoresizingMaskIntoConstraints = false
        barSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        self.addButton = MacBarButton(symbol: .plus, help: "Add a device")
        self.topBar = MacWindowBar(leading: 14, rule: false, arrangedSubviews: [titleLabel, barSpacer, addButton])

        let banIcon = MacIconView(.ban, size: 14, tint: Palette.nsTextSecondary)
        let ignoredTitle = MacLabel("Ignored", size: .meta, color: Palette.nsTextSecondary, lines: 1)
        let ignoredSpacer = NSView()
        ignoredSpacer.translatesAutoresizingMaskIntoConstraints = false
        ignoredSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let ignoredHeader = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10),
            arrangedSubviews: [banIcon, ignoredTitle, ignoredSpacer, ignoredCountLabel]
        )
        self.ignoredToggleButton = MacButton(label: "Ignored", cornerRadius: Radius.row, content: ignoredHeader)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
    }

    isolated deinit {
        clockTimer?.invalidate()
        clockTimer = nil
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            clockTimer?.invalidate()
            clockTimer = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.setNeedsUpdateProperties() }
            }
        } else {
            clockTimer?.invalidate()
            clockTimer = nil
        }
    }

    private func setupViews() {
        addButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.currentAddOffer)
        }

        // Scrollable device list
        listArea.translatesAutoresizingMaskIntoConstraints = false
        listArea.setContentHuggingPriority(.defaultLow, for: .vertical)
        listArea.setContentCompressionResistancePriority(.defaultLow, for: .vertical)

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay

        documentView.translatesAutoresizingMaskIntoConstraints = false
        listStack.edgeInsets = NSEdgeInsets(top: 0, left: 8, bottom: 8, right: 8)
        documentView.addPinnedSubview(listStack)
        scrollView.documentView = documentView
        listArea.addPinnedSubview(scrollView)

        let clip = scrollView.contentView
        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: clip.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: clip.leadingAnchor),
            documentView.trailingAnchor.constraint(equalTo: clip.trailingAnchor),
            documentView.widthAnchor.constraint(equalTo: clip.widthAnchor),
        ])

        loadingSpinner.translatesAutoresizingMaskIntoConstraints = false
        loadingSpinner.style = .spinning
        loadingSpinner.controlSize = .small
        loadingSpinner.isDisplayedWhenStopped = false
        listArea.addSubview(loadingSpinner)
        loadingSpinner.center(in: listArea)

        // Ignored section
        let hairline = MacHairlineView(axis: .horizontal)
        ignoredToggleButton.constrainSize(height: 30)
        ignoredToggleButton.onClick(owner: self) { view in
            view.showsIgnored.toggle()
            view.setNeedsUpdateProperties()
        }
        let toggleWrap = NSView()
        toggleWrap.translatesAutoresizingMaskIntoConstraints = false
        toggleWrap.addPinnedSubview(ignoredToggleButton, insets: NSEdgeInsets(top: 4, left: 8, bottom: 4, right: 8))

        ignoredRowsStack.edgeInsets = NSEdgeInsets(top: 0, left: 8, bottom: 8, right: 8)

        ignoredSection.addArrangedSubview(hairline)
        ignoredSection.addArrangedSubview(toggleWrap)
        ignoredSection.addArrangedSubview(ignoredRowsStack)
        hairline.widthAnchor.constraint(equalTo: ignoredSection.widthAnchor).isActive = true
        toggleWrap.widthAnchor.constraint(equalTo: ignoredSection.widthAnchor).isActive = true
        ignoredRowsStack.widthAnchor.constraint(equalTo: ignoredSection.widthAnchor).isActive = true

        rootStack.addArrangedSubview(topBar)
        rootStack.addArrangedSubview(listArea)
        rootStack.addArrangedSubview(ignoredSection)
        topBar.widthAnchor.constraint(equalTo: rootStack.widthAnchor).isActive = true
        listArea.widthAnchor.constraint(equalTo: rootStack.widthAnchor).isActive = true
        ignoredSection.widthAnchor.constraint(equalTo: rootStack.widthAnchor).isActive = true
        addPinnedSubview(rootStack)
    }

    public override func updateProperties() {
        let pages = mirror.shared.pages
        guard let devices = pages.devices else {
            addButton.isHidden = true
            listArea.isHidden = true
            ignoredSection.isHidden = true
            return
        }
        listArea.isHidden = false

        currentAddOffer = devices.addDevice
        addButton.isHidden = !devices.addDevice.shown
        addButton.isEnabled = devices.addDevice.ready != nil
        addButton.helpText = devices.addDevice.why.map(ChatWords.why) ?? "Add a device"

        let now = Date()
        let around = pages.devicesAround
        let rows = devices.rows
        let here = rows.filter { $0.place == .thisDevice }
        let paired = rows.filter { $0.place == .paired }
        let ready = rows.filter { $0.place == .ready }
        let ignored = rows.filter { $0.place == .ignored }

        if devices.loading && rows.isEmpty {
            loadingSpinner.startAnimation(nil)
        } else {
            loadingSpinner.stopAnimation(nil)
        }

        // Rebuild list items, reusing HostRowViews by "\(row.place) \(row.host)"
        var nextKeys = Set<String>()
        var views: [NSView] = []

        for ask in around.asks {
            let card = hooks.makePairingAskCard?(ask, desk) ?? makeFallbackAskCard(ask)
            let wrap = NSView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(card, insets: NSEdgeInsets(top: 6, left: 0, bottom: 0, right: 0))
            views.append(wrap)
        }
        for failed in around.failed {
            let line = hooks.makeAskFailedLine?(failed, desk) ?? makeFallbackFailedLine(failed)
            views.append(line)
        }

        for row in here {
            let item = hostRowView(for: row, open: devices.open, now: now, trailing: nil, keys: &nextKeys)
            let wrap = NSView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(item, insets: NSEdgeInsets(top: 6, left: 0, bottom: 0, right: 0))
            views.append(wrap)
        }

        if !paired.isEmpty {
            views.append(MacSectionTitle("Paired", first: here.isEmpty))
            for row in paired {
                views.append(hostRowView(for: row, open: devices.open, now: now, trailing: nil, keys: &nextKeys))
            }
        }

        if !ready.isEmpty {
            views.append(MacSectionTitle("Ready to pair", first: here.isEmpty && paired.isEmpty))
            for row in ready {
                let pairBtn = MacPillButton("Pair", style: .quiet, small: true)
                pairBtn.apply(row.pair, desk: desk)
                views.append(
                    hostRowView(
                        for: row, open: devices.open, now: now,
                        trailing: row.pair.shown ? pairBtn : nil,
                        keys: &nextKeys
                    ))
            }
        }

        if !devices.loading, !here.isEmpty, paired.isEmpty, ready.isEmpty {
            views.append(makeEmptyPairedState())
        }

        for sub in listStack.arrangedSubviews {
            listStack.removeArrangedSubview(sub)
            sub.removeFromSuperview()
        }
        for v in views {
            listStack.addArrangedSubview(v)
            v.widthAnchor.constraint(equalTo: listStack.widthAnchor, constant: -16).isActive = true
        }

        // Ignored section at foot
        if ignored.isEmpty {
            ignoredSection.isHidden = true
            for sub in ignoredRowsStack.arrangedSubviews {
                ignoredRowsStack.removeArrangedSubview(sub)
                sub.removeFromSuperview()
            }
        } else {
            ignoredSection.isHidden = false
            ignoredCountLabel.stringValue = "\(ignored.count)"
            ignoredToggleButton.setAccessibilityLabel("Ignored, \(ignored.count)")
            ignoredToggleButton.setAccessibilityValue(showsIgnored ? "Shown" : "Hidden")
            ignoredRowsStack.isHidden = !showsIgnored
            for sub in ignoredRowsStack.arrangedSubviews {
                ignoredRowsStack.removeArrangedSubview(sub)
                sub.removeFromSuperview()
            }
            if showsIgnored {
                for row in ignored {
                    let restoreBtn = MacPillButton("Restore", style: .quiet, small: true)
                    restoreBtn.apply(row.restore, desk: desk)
                    let item = hostRowView(
                        for: row, open: devices.open, now: now,
                        trailing: row.restore.shown ? restoreBtn : nil,
                        keys: &nextKeys
                    )
                    ignoredRowsStack.addArrangedSubview(item)
                    item.widthAnchor.constraint(equalTo: ignoredRowsStack.widthAnchor, constant: -16).isActive = true
                }
            }
        }

        for key in Array(rowCache.keys) where !nextKeys.contains(key) {
            rowCache.removeValue(forKey: key)
        }
    }

    private func hostRowView(
        for row: DeviceRow,
        open: ByteKey?,
        now: Date,
        trailing: NSView?,
        keys: inout Set<String>
    ) -> HostRowView {
        let key = "\(row.place) \(row.host)"
        keys.insert(key)
        let selected = open == row.host
        let view: HostRowView
        if let cached = rowCache[key] {
            cached.update(row: row, now: now, selected: selected)
            cached.setTrailing(trailing)
            view = cached
        } else {
            let created = HostRowView(row: row, now: now, selected: selected, trailing: trailing)
            rowCache[key] = created
            view = created
        }
        view.onSelect = { [desk] in desk.press(row.open) }
        view.buildContextMenu = { [desk] in
            let menu = NSMenu()
            for (title, offer) in [
                ("Pair", row.pair),
                ("Restore", row.restore),
                ("Ignore", row.ignore),
                ("Unpair…", row.unpair),
                ("Remove", row.remove),
            ] {
                if let item = desk.menuItem(title, offer: offer) {
                    menu.addItem(item)
                }
            }
            return menu.items.isEmpty ? nil : menu
        }
        return view
    }

    private func makeEmptyPairedState() -> NSView {
        let stack = MacVStackView(
            spacing: 10,
            alignment: .centerX,
            insets: NSEdgeInsets(top: 22, left: 9, bottom: 0, right: 9)
        )
        if let illustration = emptyIllustrationView ?? hooks.makeEmptyIllustration?() {
            emptyIllustrationView = illustration
            illustration.removeFromSuperview()
            stack.addArrangedSubview(illustration)
            illustration.widthAnchor.constraint(lessThanOrEqualToConstant: 220).isActive = true
        }
        let caption = MacLabel(
            "Devices you pair show up here.",
            size: .meta,
            color: Palette.nsTextTertiary,
            lines: 0,
            alignment: .center
        )
        stack.addArrangedSubview(caption)
        return stack
    }

    private func makeFallbackAskCard(_ ask: AskView) -> NSView {
        let name = PlaceNames.host(ask.name)
        let card = MacSurfaceView(
            fill: Palette.nsRaised,
            border: Palette.nsEdge,
            borderWidth: 1,
            cornerRadius: Radius.card
        )
        let title = MacLabel("\(name) wants to pair", size: .row, weight: .semibold, color: Palette.nsText, lines: 2)
        let number = MacLabel(ask.number, size: .heading, weight: .semibold, mono: true, color: Palette.nsText, lines: 1, selectable: true)
        let yesBtn = MacPillButton("They Match", style: .prominent, small: true)
        yesBtn.apply(ask.yes, desk: desk)
        let noBtn = MacPillButton("Not Now", style: .quiet, small: true)
        noBtn.apply(ask.no, desk: desk)
        let buttons = MacHStackView(spacing: 6, alignment: .centerY, arrangedSubviews: [yesBtn, noBtn])
        let stack = MacVStackView(
            spacing: 10,
            alignment: .leading,
            insets: NSEdgeInsets(top: 12, left: 12, bottom: 12, right: 12),
            arrangedSubviews: [title, number, buttons]
        )
        card.addPinnedSubview(stack)
        return card
    }

    private func makeFallbackFailedLine(_ failed: AskFailed) -> NSView {
        let icon = MacIconView(.triangleAlert, size: 12, tint: Palette.nsFailure)
        let text = MacLabel(
            PairingWords.ended(failed.why, with: PlaceNames.host(failed.name)),
            size: .meta, color: Palette.nsTextSecondary, lines: 0, selectable: true
        )
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        var views: [NSView] = [icon, text, spacer]
        if failed.putAway.shown {
            let dismiss = MacBarButton(symbol: .x, help: failed.putAway.why.map(ChatWords.why) ?? "Dismiss", size: 12, disabled: failed.putAway.ready == nil) { [desk] in
                desk.press(failed.putAway)
            }
            views.append(dismiss)
        }
        return MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 6, left: 10, bottom: 6, right: 10),
            arrangedSubviews: views
        )
    }
}

/// Optional subview and modal sheet factories for `DevicesPartView`, allowing
/// sibling AppKit views (`DeviceFilesPartView`, `PairingStagePageView`,
/// `AddingPageView`, `AddDevicePageView`, `UnpairSheetView`,
/// `AddMachineSheetView`) to be wired cleanly without SwiftUI dependencies.
public struct DevicesPartHooks {
    public var makeDeviceFiles: (@MainActor (_ device: DeviceFilesView, _ mirror: DeskMirror, _ desk: DeskDoing) -> NSView)?
    public var makePairingStage: (@MainActor (_ pairing: PairingView, _ desk: DeskDoing) -> NSView)?
    public var updatePairingStage: (@MainActor (_ view: NSView, _ pairing: PairingView) -> Void)?
    public var makeAddingPage: (@MainActor (_ adding: AddingView, _ profile: ByteKey, _ desk: DeskDoing) -> NSView)?
    public var updateAddingPage: (@MainActor (_ view: NSView, _ adding: AddingView, _ profile: ByteKey) -> Void)?
    public var makeAddDevicePage: (@MainActor (_ devices: DevicesView, _ desk: DeskDoing) -> NSView)?
    public var updateAddDevicePage: (@MainActor (_ view: NSView, _ devices: DevicesView) -> Void)?
    public var makeUnpairSheet: (@MainActor (_ question: UnpairQuestion, _ desk: DeskDoing) -> NSView)?
    public var updateUnpairSheet: (@MainActor (_ view: NSView, _ question: UnpairQuestion) -> Void)?
    public var makeAddMachineSheet: (@MainActor (_ choices: AddChoices, _ profile: ByteKey, _ desk: DeskDoing) -> NSView)?
    public var updateAddMachineSheet: (@MainActor (_ view: NSView, _ choices: AddChoices, _ profile: ByteKey) -> Void)?
    public var openURL: @MainActor (URL) -> Void

    public init(
        makeDeviceFiles: (@MainActor (_ device: DeviceFilesView, _ mirror: DeskMirror, _ desk: DeskDoing) -> NSView)? = nil,
        makePairingStage: (@MainActor (_ pairing: PairingView, _ desk: DeskDoing) -> NSView)? = nil,
        updatePairingStage: (@MainActor (_ view: NSView, _ pairing: PairingView) -> Void)? = nil,
        makeAddingPage: (@MainActor (_ adding: AddingView, _ profile: ByteKey, _ desk: DeskDoing) -> NSView)? = nil,
        updateAddingPage: (@MainActor (_ view: NSView, _ adding: AddingView, _ profile: ByteKey) -> Void)? = nil,
        makeAddDevicePage: (@MainActor (_ devices: DevicesView, _ desk: DeskDoing) -> NSView)? = nil,
        updateAddDevicePage: (@MainActor (_ view: NSView, _ devices: DevicesView) -> Void)? = nil,
        makeUnpairSheet: (@MainActor (_ question: UnpairQuestion, _ desk: DeskDoing) -> NSView)? = nil,
        updateUnpairSheet: (@MainActor (_ view: NSView, _ question: UnpairQuestion) -> Void)? = nil,
        makeAddMachineSheet: (@MainActor (_ choices: AddChoices, _ profile: ByteKey, _ desk: DeskDoing) -> NSView)? = nil,
        updateAddMachineSheet: (@MainActor (_ view: NSView, _ choices: AddChoices, _ profile: ByteKey) -> Void)? = nil,
        openURL: @escaping @MainActor (URL) -> Void = { NSWorkspace.shared.open($0) }
    ) {
        self.makeDeviceFiles = makeDeviceFiles
        self.makePairingStage = makePairingStage
        self.updatePairingStage = updatePairingStage
        self.makeAddingPage = makeAddingPage
        self.updateAddingPage = updateAddingPage
        self.makeAddDevicePage = makeAddDevicePage
        self.updateAddDevicePage = updateAddDevicePage
        self.makeUnpairSheet = makeUnpairSheet
        self.updateUnpairSheet = updateUnpairSheet
        self.makeAddMachineSheet = makeAddMachineSheet
        self.updateAddMachineSheet = updateAddMachineSheet
        self.openURL = openURL
    }
}

/// The middle of Devices: a pairing while one is on screen, a machine being
/// added over SSH, the device picked in the list, or how to add one; a
/// device's files over all of it while they are looked through.
public final class DevicesPartView: MacView {
    private enum MiddleKind: Equatable {
        case none
        case deviceFiles(FilesOf)
        case pairing
        case adding(ByteKey)
        case host(ByteKey)
        case addDevice
    }

    private enum ActiveSheet {
        case unpair(window: NSWindow, content: NSView)
        case choosing(window: NSWindow, content: NSView)
    }

    private let mirror: DeskMirror
    private let desk: DeskDoing
    private let hooks: DevicesPartHooks

    private let rootStack = MacVStackView(spacing: 0, alignment: .leading)
    private let problemLine: ProblemLineView
    private let contentHost = NSView()

    private var currentKind: MiddleKind = .none
    private var currentContentView: NSView?
    private var activeSheet: ActiveSheet?
    private var clockTimer: Timer?

    public init(
        mirror: DeskMirror,
        desk: DeskDoing,
        hooks: DevicesPartHooks = DevicesPartHooks()
    ) {
        self.mirror = mirror
        self.desk = desk
        self.hooks = hooks
        self.problemLine = ProblemLineView(desk: desk)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        contentHost.translatesAutoresizingMaskIntoConstraints = false
        contentHost.setContentHuggingPriority(.defaultLow, for: .vertical)
        contentHost.setContentCompressionResistancePriority(.defaultLow, for: .vertical)

        problemLine.isHidden = true
        rootStack.addArrangedSubview(problemLine)
        rootStack.addArrangedSubview(contentHost)
        problemLine.widthAnchor.constraint(equalTo: rootStack.widthAnchor).isActive = true
        contentHost.widthAnchor.constraint(equalTo: rootStack.widthAnchor).isActive = true
        addPinnedSubview(rootStack)
    }

    isolated deinit {
        clockTimer?.invalidate()
        clockTimer = nil
        dismissSheet()
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            clockTimer?.invalidate()
            clockTimer = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.setNeedsUpdateProperties() }
            }
            setNeedsUpdateProperties()
        } else {
            clockTimer?.invalidate()
            clockTimer = nil
            dismissSheet()
        }
    }

    public override func updateProperties() {
        if let device = mirror.frame.device {
            problemLine.isHidden = true
            dismissSheet()
            let kind = MiddleKind.deviceFiles(device.of)
            if currentKind != kind {
                let view = hooks.makeDeviceFiles?(device, mirror, desk)
                mountContent(view, kind: kind)
            }
            return
        }

        guard let devices = mirror.shared.pages.devices else {
            problemLine.isHidden = true
            dismissSheet()
            mountContent(nil, kind: .none)
            return
        }

        if let problem = devices.problem {
            problemLine.isHidden = false
            problemLine.update(problem: problem)
        } else {
            problemLine.isHidden = true
        }

        let now = Date()
        if let pairing = devices.pairing {
            if currentKind == .pairing, let existing = currentContentView, let update = hooks.updatePairingStage {
                update(existing, pairing)
            } else {
                mountContent(hooks.makePairingStage?(pairing, desk), kind: .pairing)
            }
        } else if let adding = devices.adding {
            let kind = MiddleKind.adding(devices.profile)
            if currentKind == kind, let existing = currentContentView, let update = hooks.updateAddingPage {
                update(existing, adding, devices.profile)
            } else {
                mountContent(hooks.makeAddingPage?(adding, devices.profile, desk), kind: kind)
            }
        } else if let open = devices.open, let row = devices.rows.first(where: { $0.host == open }) {
            let kind = MiddleKind.host(row.host)
            if currentKind == kind, let hostPage = currentContentView as? HostPageView {
                hostPage.update(row: row, now: now)
            } else {
                let hostPage = HostPageView(row: row, now: now, desk: desk, openURL: hooks.openURL)
                mountContent(hostPage, kind: kind)
            }
        } else {
            if currentKind == .addDevice, let existing = currentContentView, let update = hooks.updateAddDevicePage {
                update(existing, devices)
            } else {
                mountContent(hooks.makeAddDevicePage?(devices, desk), kind: .addDevice)
            }
        }

        reconcileSheets(devices: devices)
    }

    private func mountContent(_ view: NSView?, kind: MiddleKind) {
        currentContentView?.removeFromSuperview()
        currentContentView = view
        currentKind = kind
        if let view {
            contentHost.addPinnedSubview(view)
        }
    }

    private func reconcileSheets(devices: DevicesView) {
        guard let hostWindow = window else { return }

        if let question = devices.unpair {
            if case .unpair(_, let content) = activeSheet {
                if let update = hooks.updateUnpairSheet {
                    update(content, question)
                } else if let fresh = hooks.makeUnpairSheet?(question, desk) {
                    replaceSheetContent(fresh, isUnpair: true)
                }
            } else {
                dismissSheet()
                if let content = hooks.makeUnpairSheet?(question, desk) {
                    presentSheet(content, on: hostWindow, isUnpair: true)
                }
            }
        } else if let choices = devices.choosing {
            if case .choosing(_, let content) = activeSheet {
                if let update = hooks.updateAddMachineSheet {
                    update(content, choices, devices.profile)
                } else if let fresh = hooks.makeAddMachineSheet?(choices, devices.profile, desk) {
                    replaceSheetContent(fresh, isUnpair: false)
                }
            } else {
                dismissSheet()
                if let content = hooks.makeAddMachineSheet?(choices, devices.profile, desk) {
                    presentSheet(content, on: hostWindow, isUnpair: false)
                }
            }
        } else {
            dismissSheet()
        }
    }

    private func presentSheet(_ content: NSView, on hostWindow: NSWindow, isUnpair: Bool) {
        let root = NSView()
        root.addPinnedSubview(content)
        root.layoutSubtreeIfNeeded()
        let controller = NSViewController()
        controller.view = root
        let sheetWindow = NSWindow(contentViewController: controller)
        sheetWindow.styleMask = [.titled]
        sheetWindow.titleVisibility = .hidden
        sheetWindow.titlebarAppearsTransparent = true
        sheetWindow.isReleasedWhenClosed = false
        sheetWindow.setContentSize(root.fittingSize)
        activeSheet = isUnpair
            ? .unpair(window: sheetWindow, content: content)
            : .choosing(window: sheetWindow, content: content)
        hostWindow.beginSheet(sheetWindow) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                switch self.activeSheet {
                case .unpair(let w, _) where w === sheetWindow:
                    self.activeSheet = nil
                case .choosing(let w, _) where w === sheetWindow:
                    self.activeSheet = nil
                default:
                    break
                }
            }
        }
    }

    private func replaceSheetContent(_ content: NSView, isUnpair: Bool) {
        guard let sheet = activeSheet else { return }
        let root = NSView()
        root.addPinnedSubview(content)
        root.layoutSubtreeIfNeeded()
        switch sheet {
        case .unpair(let window, _):
            window.contentView = root
            window.setContentSize(root.fittingSize)
            activeSheet = .unpair(window: window, content: content)
        case .choosing(let window, _):
            window.contentView = root
            window.setContentSize(root.fittingSize)
            activeSheet = .choosing(window: window, content: content)
        }
    }

    private func dismissSheet() {
        guard let sheet = activeSheet else { return }
        activeSheet = nil
        let sheetWindow: NSWindow =
            switch sheet {
            case .unpair(let w, _), .choosing(let w, _): w
            }
        if let parent = sheetWindow.sheetParent {
            parent.endSheet(sheetWindow)
        } else {
            sheetWindow.close()
        }
    }
}

/// One line across the top of the middle: a change to the list that was not
/// made, until it is put away.
private final class ProblemLineView: MacView {
    private let desk: DeskDoing
    private let iconView = MacIconView(.triangleAlert, size: 14, tint: Palette.nsFailure)
    private let messageLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0, selectable: true)
    private let dismissButton: MacBarButton
    private var currentPutAway: Offer = .hidden

    init(desk: DeskDoing) {
        self.desk = desk
        self.dismissButton = MacBarButton(symbol: .x, help: "Dismiss", size: 12)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        dismissButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.currentPutAway)
        }

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 8, left: 16, bottom: 8, right: 16),
            arrangedSubviews: [iconView, messageLabel, spacer, dismissButton]
        )
        addPinnedSubview(row)
        applyAppearance()
    }

    func update(problem: DevicesProblem) {
        let name = PlaceNames.host(problem.name)
        let what =
            switch problem.change {
            case .ignore: "\(name) wasn’t ignored"
            case .restore: "\(name) wasn’t restored"
            case .remove: "\(name) wasn’t removed"
            }
        messageLabel.stringValue = "\(what): \(NotTakenWords.why(problem.why))"
        currentPutAway = problem.putAway
        dismissButton.isHidden = !problem.putAway.shown
        dismissButton.isEnabled = problem.putAway.ready != nil
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsHover)
    }
}
