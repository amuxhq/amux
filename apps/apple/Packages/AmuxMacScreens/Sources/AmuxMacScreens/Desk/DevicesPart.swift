import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// The devices beside the middle, while Devices is in front: devices asking
/// to pair, then the profile's devices as the core places them, this Mac,
/// the ones it is paired with, the ones ready to pair, and at the foot one
/// row for the ones put out of sight.
public final class DevicesSidebarPartView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing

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
    private var askCards: [(wrap: NSView, card: PairingAskCardView)] = []
    private var failedLines: [AskFailedLineView] = []
    private var trailingButtons: [String: MacPillButton] = [:]
    private var rowCache: [String: HostRowView] = [:]
    private var hereWrappers: [String: NSView] = [:]
    private let pairedSectionTitle = MacSectionTitle("Paired")
    private let readySectionTitle = MacSectionTitle("Ready to pair")
    private var emptyIllustrationView: NSView?
    private var emptyPairedStateView: NSView?
    private var lastDevicesSnapshot: DevicesView?
    private var lastAroundSnapshot: DevicesAround?
    private var lastShowsIgnored: Bool?
    private var lastRenderedMinute: Int = -1
    private var clockTimer: Timer?

    public init(
        mirror: DeskMirror,
        desk: DeskDoing,
    ) {
        self.mirror = mirror
        self.desk = desk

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
        syncTimer()
    }

    public override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        syncTimer()
    }

    private func syncTimer() {
        if window != nil && isSurfaceActive {
            guard clockTimer == nil else { return }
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

        let now = Date()
        let minute = Int(now.timeIntervalSince1970 / 60)
        let around = pages.devicesAround
        if lastDevicesSnapshot == devices,
           lastAroundSnapshot == around,
           lastShowsIgnored == showsIgnored,
           lastRenderedMinute == minute
        {
            return
        }
        lastDevicesSnapshot = devices
        lastAroundSnapshot = around
        lastShowsIgnored = showsIgnored
        lastRenderedMinute = minute

        currentAddOffer = devices.addDevice
        addButton.isHidden = !devices.addDevice.shown
        addButton.isEnabled = devices.addDevice.ready != nil
        addButton.helpText = devices.addDevice.why.map(ChatWords.why) ?? "Add a device"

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

        askCards.removeLast(max(0, askCards.count - around.asks.count))
        for (at, ask) in around.asks.enumerated() {
            if at < askCards.count {
                askCards[at].card.update(ask: ask)
            } else {
                let card = PairingAskCardView(ask: ask, desk: desk)
                let wrap = NSView()
                wrap.translatesAutoresizingMaskIntoConstraints = false
                wrap.addPinnedSubview(card, insets: NSEdgeInsets(top: 6, left: 0, bottom: 0, right: 0))
                askCards.append((wrap, card))
            }
            views.append(askCards[at].wrap)
        }
        failedLines.removeLast(max(0, failedLines.count - around.failed.count))
        for (at, failed) in around.failed.enumerated() {
            if at < failedLines.count {
                failedLines[at].update(failed: failed)
            } else {
                failedLines.append(AskFailedLineView(failed: failed, desk: desk))
            }
            views.append(failedLines[at])
        }

        for row in here {
            let item = hostRowView(for: row, open: devices.open, now: now, trailing: nil, keys: &nextKeys)
            let key = "\(row.place) \(row.host)"
            let wrap: NSView
            if let existing = hereWrappers[key] {
                wrap = existing
            } else {
                let made = NSView()
                made.translatesAutoresizingMaskIntoConstraints = false
                made.addPinnedSubview(item, insets: NSEdgeInsets(top: 6, left: 0, bottom: 0, right: 0))
                hereWrappers[key] = made
                wrap = made
            }
            views.append(wrap)
        }

        if !paired.isEmpty {
            views.append(pairedSectionTitle)
            for row in paired {
                views.append(hostRowView(for: row, open: devices.open, now: now, trailing: nil, keys: &nextKeys))
            }
        }

        if !ready.isEmpty {
            views.append(readySectionTitle)
            for row in ready {
                let pairBtn = trailingButton("Pair", for: row)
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

        if listStack.arrangedSubviews != views {
            for sub in listStack.arrangedSubviews {
                listStack.removeArrangedSubview(sub)
                sub.removeFromSuperview()
            }
            for v in views {
                listStack.addArrangedSubview(v)
                v.widthAnchor.constraint(equalTo: listStack.widthAnchor, constant: -16).isActive = true
            }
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
            var shown: [NSView] = []
            if showsIgnored {
                for row in ignored {
                    let restoreBtn = trailingButton("Restore", for: row)
                    restoreBtn.apply(row.restore, desk: desk)
                    let item = hostRowView(
                        for: row, open: devices.open, now: now,
                        trailing: row.restore.shown ? restoreBtn : nil,
                        keys: &nextKeys
                    )
                    shown.append(item)
                }
            }
            if ignoredRowsStack.arrangedSubviews != shown {
                for sub in ignoredRowsStack.arrangedSubviews {
                    ignoredRowsStack.removeArrangedSubview(sub)
                    sub.removeFromSuperview()
                }
                for item in shown {
                    ignoredRowsStack.addArrangedSubview(item)
                    item.widthAnchor.constraint(equalTo: ignoredRowsStack.widthAnchor, constant: -16).isActive = true
                }
            }
        }

        for key in Array(rowCache.keys) where !nextKeys.contains(key) {
            rowCache.removeValue(forKey: key)
            trailingButtons.removeValue(forKey: key)
            hereWrappers.removeValue(forKey: key)
        }
    }

    private func trailingButton(_ title: String, for row: DeviceRow) -> MacPillButton {
        let key = "\(row.place) \(row.host)"
        if let kept = trailingButtons[key] { return kept }
        let made = MacPillButton(title, style: .quiet, small: true)
        trailingButtons[key] = made
        return made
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
        if let existing = emptyPairedStateView {
            return existing
        }
        let stack = MacVStackView(
            spacing: 10,
            alignment: .centerX,
            insets: NSEdgeInsets(top: 22, left: 9, bottom: 0, right: 9)
        )
        do {
            let illustration: NSView
            if let kept = emptyIllustrationView {
                illustration = kept
                illustration.removeFromSuperview()
            } else {
                illustration = SetupDrawingView(scene: .welcome, at: SetupDrawingView.held)
                emptyIllustrationView = illustration
                // As wide as it may be, up to 220 pt, and as tall as the
                // drawing's 2:1 box. These stay with the drawing as it moves
                // between rebuilds, so they are made with it.
                let wide = illustration.widthAnchor.constraint(equalToConstant: 220)
                wide.priority = .defaultHigh
                NSLayoutConstraint.activate([
                    illustration.widthAnchor.constraint(lessThanOrEqualToConstant: 220), wide,
                    illustration.heightAnchor.constraint(equalTo: illustration.widthAnchor, multiplier: 0.5),
                ])
            }
            stack.addArrangedSubview(illustration)
        }
        let caption = MacLabel(
            "Devices you pair show up here.",
            size: .meta,
            color: Palette.nsTextTertiary,
            lines: 0,
            alignment: .center
        )
        stack.addArrangedSubview(caption)
        emptyPairedStateView = stack
        return stack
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

    private let mirror: DeskMirror
    private let desk: DeskDoing

    private let rootStack = MacVStackView(spacing: 0, alignment: .leading)
    private let problemLine: ProblemLineView
    private let contentHost = NSView()

    private var currentKind: MiddleKind = .none
    private var currentContentView: NSView?
    private var cachedHostPage: HostPageView?
    private var cachedAddDevicePage: AddDevicePageView?
    private let sheets = SheetSlot()
    private var clockTimer: Timer?

    public init(
        mirror: DeskMirror,
        desk: DeskDoing
    ) {
        self.mirror = mirror
        self.desk = desk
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
        syncActiveState()
    }

    public override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        syncActiveState()
    }

    private func syncActiveState() {
        if window != nil && isSurfaceActive {
            if clockTimer == nil {
                clockTimer = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
                    MainActor.assumeIsolated { self?.setNeedsUpdateProperties() }
                }
            }
        } else {
            clockTimer?.invalidate()
            clockTimer = nil
            dismissSheet()
        }
    }

    public override func updateProperties() {
        if let device = mirror.frame.device {
            contentHost.isHidden = false
            problemLine.isHidden = true
            dismissSheet()
            let kind = MiddleKind.deviceFiles(device.of)
            if currentKind == kind, let files = currentContentView as? DeviceFilesPartView {
                files.update(device: device, mirror: mirror)
            } else {
                mountContent(DeviceFilesPartView(device: device, mirror: mirror, desk: desk), kind: kind)
            }
            return
        }

        guard let devices = mirror.shared.pages.devices else {
            problemLine.isHidden = true
            contentHost.isHidden = true
            dismissSheet()
            return
        }
        contentHost.isHidden = false

        if let problem = devices.problem {
            problemLine.isHidden = false
            problemLine.update(problem: problem)
        } else {
            problemLine.isHidden = true
        }

        let now = Date()
        if let pairing = devices.pairing {
            if currentKind == .pairing, let existing = currentContentView as? PairingStagePageView {
                existing.update(pairing: pairing)
            } else {
                mountContent(PairingStagePageView(pairing: pairing, desk: desk), kind: .pairing)
            }
        } else if let adding = devices.adding {
            let kind = MiddleKind.adding(devices.profile)
            if currentKind == kind, let existing = currentContentView as? AddingPageView {
                existing.update(adding: adding, profile: devices.profile)
            } else {
                mountContent(AddingPageView(adding: adding, profile: devices.profile, desk: desk), kind: kind)
            }
        } else if let open = devices.open, let row = devices.rows.first(where: { $0.host == open }) {
            let kind = MiddleKind.host(row.host)
            if currentKind == kind, let hostPage = currentContentView as? HostPageView {
                hostPage.update(row: row, now: now)
            } else if let cached = cachedHostPage {
                cached.update(row: row, now: now)
                mountContent(cached, kind: kind)
            } else {
                let hostPage = HostPageView(row: row, now: now, desk: desk)
                cachedHostPage = hostPage
                mountContent(hostPage, kind: kind)
            }
        } else if devices.loading && devices.rows.isEmpty {
            contentHost.isHidden = true
        } else {
            if currentKind == .addDevice, let existing = currentContentView as? AddDevicePageView {
                existing.update(devices: devices)
            } else if let cached = cachedAddDevicePage {
                cached.update(devices: devices)
                mountContent(cached, kind: .addDevice)
            } else {
                let addPage = AddDevicePageView(devices: devices, desk: desk)
                cachedAddDevicePage = addPage
                mountContent(addPage, kind: .addDevice)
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
        let desk = desk
        if let question = devices.unpair {
            sheets.show(
                "unpair", on: window,
                make: { UnpairSheetView(question: question, desk: desk) },
                update: { $0.update(question: question) })
        } else if let choices = devices.choosing {
            let profile = devices.profile
            sheets.show(
                "choosing", on: window,
                make: { AddMachineSheetView(choices: choices, profile: profile, desk: desk) },
                update: { $0.update(choices: choices, profile: profile) })
        } else {
            sheets.dismiss()
        }
    }

    private func dismissSheet() {
        sheets.dismiss()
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
