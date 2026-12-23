import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// The ways to add a device: a code for a phone to scan, and the machines
/// SSH reaches.
final class AddDevicePageView: MacView {
    private let desk: DeskDoing
    private var devices: DevicesView
    private var lastDevices: DevicesView?

    private let scrollView = NSScrollView()
    private let documentView = MacView()
    private let phoneGroup = MacTitledView("Your phone")
    private var phoneCodeView: CodeOnShowView?
    private let phonePromptRow: NSView
    private let showCodeButton = MacPillButton("Show QR Code", style: .quiet)
    private let sshGroup: SshGroupView

    init(devices: DevicesView, desk: DeskDoing) {
        self.devices = devices
        self.desk = desk
        self.sshGroup = SshGroupView(devices: devices, desk: desk)
        self.phonePromptRow = NSView()
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        addPinnedSubview(scrollView)

        documentView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.documentView = documentView

        phonePromptRow.translatesAutoresizingMaskIntoConstraints = false
        let phoneTitle = MacLabel("iPhone or Android", size: .row, weight: .medium, color: Palette.nsText, lines: 1)
        let phoneSub = MacLabel("Gets the app, then pairs", size: .meta, color: Palette.nsTextSecondary, lines: 1)
        let phoneText = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [phoneTitle, phoneSub])
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        showCodeButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.devices.showCode)
        }
        let promptStack = MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 12, left: 14, bottom: 12, right: 14),
            arrangedSubviews: [DeviceTileView(icon: .phone), phoneText, spacer, showCodeButton]
        )
        phonePromptRow.addPinnedSubview(promptStack)

        let heading = MacLabel("Add a device", size: .heading, weight: .semibold, color: Palette.nsText, lines: 1)
        let footnote = MacLabel(
            "A device running amux on this network, or on your account, is listed under Ready to pair.",
            size: .meta,
            color: Palette.nsTextSecondary,
            lines: 0
        )
        let footnoteHolder = NSView()
        footnoteHolder.translatesAutoresizingMaskIntoConstraints = false
        footnoteHolder.addSubview(footnote)
        NSLayoutConstraint.activate([
            footnote.topAnchor.constraint(equalTo: footnoteHolder.topAnchor),
            footnote.leadingAnchor.constraint(equalTo: footnoteHolder.leadingAnchor, constant: 2),
            footnote.trailingAnchor.constraint(equalTo: footnoteHolder.trailingAnchor),
            footnote.bottomAnchor.constraint(equalTo: footnoteHolder.bottomAnchor),
        ])

        let column = MacVStackView(
            spacing: 26,
            alignment: .leading,
            insets: NSEdgeInsets(top: 24, left: Metrics.gutter, bottom: 24, right: Metrics.gutter),
            arrangedSubviews: [heading, phoneGroup, sshGroup, footnoteHolder]
        )
        documentView.addSubview(column)

        let maxWidth = column.widthAnchor.constraint(lessThanOrEqualToConstant: 620 + 2 * Metrics.gutter)
        let preferredWidth = column.widthAnchor.constraint(equalTo: documentView.widthAnchor)
        preferredWidth.priority = .defaultHigh

        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: scrollView.contentView.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: scrollView.contentView.leadingAnchor),
            documentView.widthAnchor.constraint(equalTo: scrollView.contentView.widthAnchor),
            column.topAnchor.constraint(equalTo: documentView.topAnchor),
            column.bottomAnchor.constraint(equalTo: documentView.bottomAnchor),
            column.centerXAnchor.constraint(equalTo: documentView.centerXAnchor),
            column.leadingAnchor.constraint(greaterThanOrEqualTo: documentView.leadingAnchor),
            column.trailingAnchor.constraint(lessThanOrEqualTo: documentView.trailingAnchor),
            maxWidth,
            preferredWidth,
        ])

        heading.pinHorizontal(to: column, leading: Metrics.gutter, trailing: Metrics.gutter)
        phoneGroup.pinHorizontal(to: column, leading: Metrics.gutter, trailing: Metrics.gutter)
        sshGroup.pinHorizontal(to: column, leading: Metrics.gutter, trailing: Metrics.gutter)
        footnoteHolder.pinHorizontal(to: column, leading: Metrics.gutter, trailing: Metrics.gutter)

        update(devices: devices)
    }

    func update(devices: DevicesView) {
        if lastDevices == devices { return }
        lastDevices = devices
        self.devices = devices
        if let code = devices.code {
            if let existing = phoneCodeView {
                existing.update(code: code)
            } else {
                let codeView = CodeOnShowView(code: code, size: 150, desk: desk)
                phoneCodeView = codeView
                let wrapper = NSView()
                wrapper.translatesAutoresizingMaskIntoConstraints = false
                wrapper.addPinnedSubview(codeView, inset: 16)
                phoneGroup.setRows([wrapper])
            }
        } else {
            if phoneCodeView != nil || phonePromptRow.superview == nil {
                phoneCodeView = nil
                phoneGroup.setRows([phonePromptRow])
            }
            showCodeButton.isHidden = !devices.showCode.shown
            showCodeButton.isEnabled = devices.showCode.ready != nil
            showCodeButton.toolTip = devices.showCode.why.map(ChatWords.why)
        }
        sshGroup.update(devices: devices)
        // Were its field there before the machines above it, they would push
        // it from under the pointer.
        sshGroup.isHidden = devices.sshLooking
    }
}

/// A code another device scans to pair, and what scanning it does.
final class CodeOnShowView: MacView {
    private let desk: DeskDoing
    private var code: CodeView
    private var wasAttached = false

    private let qrCode: PairingCodeView
    private let statusLabel = MacLabel("", size: .row, weight: .medium, color: Palette.nsText, lines: 0)
    private let detailLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0)
    private let waitingView = WaitingWordsView()
    private let othersTick = OthersTickView(what: .pair)
    private let closeButton = MacPillButton("Hide Code", style: .quiet, small: true)
    private let right = MacVStackView(spacing: 4, alignment: .leading)

    init(code: CodeView, size: CGFloat, desk: DeskDoing) {
        self.code = code
        self.desk = desk
        self.qrCode = PairingCodeView(link: code.link, joining: code.joining != nil, size: size)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        othersTick.onToggle = { [weak self] on in
            guard let self else { return }
            self.desk.press(on ? self.code.others.turnOn : self.code.others.turnOff)
        }

        closeButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.code.close)
        }

        for view in [statusLabel, detailLabel, waitingView, othersTick, closeButton] { right.addArrangedSubview(view) }
        right.setCustomSpacing(14, after: detailLabel)
        right.setCustomSpacing(14, after: othersTick)
        right.setCustomSpacing(14, after: waitingView)
        right.widthAnchor.constraint(lessThanOrEqualToConstant: 260).isActive = true

        let row = MacHStackView(spacing: 24, alignment: .centerY, arrangedSubviews: [qrCode, right])
        addPinnedSubview(row)

        update(code: code)
    }

    func update(code: CodeView) {
        self.code = code
        qrCode.update(link: code.link, joining: code.joining != nil)

        if let paired = code.paired {
            statusLabel.stringValue = PairingWords.paired(PlaceNames.host(paired), will: [])
            statusLabel.isHidden = false
            detailLabel.stringValue = PairingWords.nameTaken(PlaceNames.host(paired))
            detailLabel.isHidden = !code.nameTaken
            waitingView.isHidden = true
            othersTick.isHidden = true
        } else if let joining = code.joining {
            statusLabel.isHidden = true
            detailLabel.isHidden = true
            waitingView.update("\(PlaceNames.host(joining)) is pairing")
            waitingView.isHidden = false
            othersTick.isHidden = true
        } else {
            statusLabel.stringValue = "Scan with the phone’s camera"
            statusLabel.isHidden = false
            detailLabel.stringValue = "It gets amux if the phone doesn’t have it. If it does, they pair."
            detailLabel.isHidden = false
            waitingView.isHidden = true
            let offer = code.others.on ? code.others.turnOff : code.others.turnOn
            othersTick.update(
                what: .pair,
                names: code.others.names,
                on: code.others.on,
                enabled: offer.ready != nil,
                help: offer.why.map(ChatWords.why)
            )
        }

        right.setCustomSpacing(detailLabel.isHidden ? 14 : 4, after: statusLabel)
        closeButton.title = code.paired == nil ? "Hide Code" : "Done"
        closeButton.isHidden = !code.close.shown
        closeButton.isEnabled = code.close.ready != nil
        closeButton.toolTip = code.close.why.map(ChatWords.why)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            wasAttached = true
        } else if wasAttached {
            wasAttached = false
            // The code works only while it can be seen.
            desk.press(code.close)
        }
    }
}

/// A pairing on screen, from reaching the device to how it ended.
final class PairingStagePageView: MacView {
    private let desk: DeskDoing
    private var pairing: PairingView
    private var askedView: AskedPageView?
    private var pageView: PairingPageView?

    init(pairing: PairingView, desk: DeskDoing) {
        self.pairing = pairing
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        update(pairing: pairing)
    }

    func update(pairing: PairingView) {
        if pairing == self.pairing, askedView != nil || pageView != nil { return }
        self.pairing = pairing
        let name = PlaceNames.host(pairing.name)

        switch pairing.stage {
        case .asked(let ask):
            pageView?.isHidden = true
            if let askedView {
                askedView.isHidden = false
                askedView.update(ask: ask)
            } else {
                let view = AskedPageView(ask: ask, desk: desk)
                askedView = view
                addPinnedSubview(view)
            }

        case let stage:
            askedView?.isHidden = true
            let icon = HostWords.symbol(pairing.platform)
            let page: PairingPageView
            if let existing = pageView {
                existing.isHidden = false
                existing.update(icon: icon)
                page = existing
            } else {
                let created = PairingPageView(icon: icon)
                pageView = created
                addPinnedSubview(created)
                page = created
            }

            var body: [NSView] = []
            switch stage {
            case .asking, .asked:
                body.append(Self.titleLabel("Connecting to \(name)"))
                body.append(WaitingWordsView("Getting a number to compare"))
                if let btn = makePill("Cancel", style: .quiet, offer: pairing.putAway) { body.append(btn) }

            case .compare(let number, let others, let yes, let no):
                body.append(Self.titleLabel("Pairing with \(name)"))
                if let number { body.append(PairingNumberView(digits: number)) }
                body.append(Self.questionLabel("Does \(name) show the same number?\nConfirm on both."))
                let tick = makeOthersTick(others)
                if !tick.isHidden { body.append(tick) }
                let row = MacHStackView(spacing: 8, alignment: .centerY)
                if let match = makePill("They Match", style: .prominent, offer: yes) { row.addArrangedSubview(match) }
                if let cancel = makePill("Cancel", style: .quiet, offer: no) { row.addArrangedSubview(cancel) }
                body.append(row)
                body.append(Self.nothingThereLabel(name))

            case .waiting(let number):
                body.append(Self.titleLabel("Pairing with \(name)"))
                if let number { body.append(PairingNumberView(digits: number)) }
                body.append(WaitingWordsView("Waiting for \(name)"))
                if let btn = makePill("Cancel", style: .quiet, offer: pairing.putAway) { body.append(btn) }
                body.append(Self.nothingThereLabel(name))

            case .paired:
                body.append(Self.titleLabel(PairingWords.paired(name, will: [])))
                if pairing.nameTaken {
                    let taken = MacLabel(
                        PairingWords.nameTaken(name),
                        size: .body,
                        color: Palette.nsTextSecondary,
                        lines: 0,
                        alignment: .center
                    )
                    taken.widthAnchor.constraint(lessThanOrEqualToConstant: 380).isActive = true
                    body.append(taken)
                }
                if let done = makePill("Done", style: .prominent, offer: pairing.putAway) { body.append(done) }

            case .ended(let why, let tryAgain, let getPro, let addOverSsh):
                let ended = MacLabel(
                    PairingWords.ended(why, with: name),
                    size: .title,
                    color: Palette.nsText,
                    lines: 0,
                    alignment: .center,
                    selectable: true
                )
                ended.widthAnchor.constraint(lessThanOrEqualToConstant: 380).isActive = true
                body.append(ended)

                let row = MacHStackView(spacing: 8, alignment: .centerY)
                if let pro = makePill("Get Pro", style: .prominent, offer: getPro) { row.addArrangedSubview(pro) }
                if let retry = makePill("Try Again", style: .prominent, offer: tryAgain) { row.addArrangedSubview(retry) }
                if let ssh = makePill("Add over SSH", style: .quiet, offer: addOverSsh) { row.addArrangedSubview(ssh) }
                if let back = makePill("Back", style: .quiet, offer: pairing.putAway) { row.addArrangedSubview(back) }
                body.append(row)
            }
            page.setBody(body)
        }
    }

    private func makePill(_ title: String, style: MacPillButton.Style, offer: Offer) -> MacPillButton? {
        guard offer.shown else { return nil }
        let button = MacPillButton(title, style: style) { [weak self] in
            self?.desk.press(offer)
        }
        button.isEnabled = offer.ready != nil
        button.toolTip = offer.why.map(ChatWords.why)
        return button
    }

    private func makeOthersTick(_ others: Others) -> OthersTickView {
        let offer = others.on ? others.turnOff : others.turnOn
        let tick = OthersTickView(
            what: .pair,
            names: others.names,
            on: others.on,
            enabled: offer.ready != nil
        ) { [weak self] on in
            self?.desk.press(on ? others.turnOn : others.turnOff)
        }
        tick.toolTip = offer.why.map(ChatWords.why)
        return tick
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let isEscape = (event.keyCode == 53 && mods.isEmpty)
            || (mods == .command && event.charactersIgnoringModifiers == ".")
        let isReturn = (event.keyCode == 36 || event.keyCode == 76) && mods.isEmpty

        switch pairing.stage {
        case .asking, .waiting, .ended:
            if isEscape, pairing.putAway.ready != nil {
                desk.press(pairing.putAway)
                return true
            }
        case .compare(_, _, _, let no):
            if isEscape, no.ready != nil {
                desk.press(no)
                return true
            }
        case .paired:
            if isReturn, pairing.putAway.ready != nil {
                desk.press(pairing.putAway)
                return true
            }
        case .asked:
            break
        }
        return super.performKeyEquivalent(with: event)
    }

    private static func titleLabel(_ text: String) -> MacLabel {
        MacLabel(text, size: .heading, weight: .semibold, color: Palette.nsText, lines: 0, alignment: .center)
    }

    private static func questionLabel(_ text: String) -> MacLabel {
        MacLabel(text, size: .title, color: Palette.nsText, lines: 0, alignment: .center)
    }

    private static func nothingThereLabel(_ name: String) -> MacLabel {
        MacLabel("Nothing on \(name)? Open amux there.", size: .meta, color: Palette.nsTextTertiary, lines: 0, alignment: .center)
    }
}

/// A device asking this profile, opened from the list: the same question as
/// the card there, asked as a pairing started here asks it.
final class AskedPageView: MacView {
    private let desk: DeskDoing
    private var ask: AskView
    private var shown = false
    private let pageView: PairingPageView

    init(ask: AskView, desk: DeskDoing) {
        self.ask = ask
        self.desk = desk
        self.pageView = PairingPageView(icon: HostWords.symbol(ask.platform))
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(pageView)
        update(ask: ask)
    }

    func update(ask: AskView) {
        if shown, ask == self.ask { return }
        shown = true
        self.ask = ask
        let name = PlaceNames.host(ask.name)
        pageView.update(icon: HostWords.symbol(ask.platform))

        var body: [NSView] = [
            MacLabel(AskWords.wants(name), size: .heading, weight: .semibold, color: Palette.nsText, lines: 0, alignment: .center),
            PairingNumberView(digits: ask.number),
            MacLabel("Does \(name) show the same number?\nConfirm on both.", size: .title, color: Palette.nsText, lines: 0, alignment: .center),
        ]

        if ask.waiting {
            body.append(WaitingWordsView("Waiting for \(name)"))
        } else {
            let offer = ask.others.on ? ask.others.turnOff : ask.others.turnOn
            let tick = OthersTickView(
                what: .pair,
                names: ask.others.names,
                on: ask.others.on,
                enabled: offer.ready != nil
            ) { [weak self] on in
                self?.desk.press(on ? ask.others.turnOn : ask.others.turnOff)
            }
            if !tick.isHidden { body.append(tick) }

            let buttons = MacHStackView(spacing: 8, alignment: .centerY)
            if ask.yes.shown {
                let yes = MacPillButton("They Match", style: .prominent) { [weak self] in
                    self?.desk.press(ask.yes)
                }
                yes.isEnabled = ask.yes.ready != nil
                yes.toolTip = ask.yes.why.map(ChatWords.why)
                buttons.addArrangedSubview(yes)
            }
            if ask.no.shown {
                let no = MacPillButton("Not Now", style: .quiet) { [weak self] in
                    self?.desk.press(ask.no)
                }
                no.isEnabled = ask.no.ready != nil
                no.toolTip = ask.no.why.map(ChatWords.why)
                buttons.addArrangedSubview(no)
            }
            body.append(buttons)
        }
        pageView.setBody(body)
    }
}

/// A device asking to pair, at the top of the device list whatever is open
/// beside it.
final class PairingAskCardView: MacView {
    private let desk: DeskDoing
    private var ask: AskView

    private let surface = MacSurfaceView(
        fill: Palette.nsRaised,
        border: Palette.nsEdge,
        borderWidth: 1,
        cornerRadius: Radius.card
    )
    private let iconView: MacIconView
    private let titleLabel = MacLabel("", size: .row, weight: .semibold, color: Palette.nsText, lines: 2)
    private let numberView = PairingNumberView(size: .heading)
    private let otherProfileLabel = MacLabel("", size: .meta, weight: .medium, color: Palette.nsText, lines: 0)
    private let warningLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0)
    private let waitingView = WaitingWordsView()
    private let othersTick = OthersTickView(what: .pair)
    private let actionRow = MacHStackView(spacing: 6, alignment: .centerY)
    private let matchButton = MacPillButton("They Match", style: .prominent, small: true)
    private let notNowButton = MacPillButton("Not Now", style: .quiet, small: true)
    private let ignoreButton = MacInlineLink("Ignore", size: .meta)

    init(ask: AskView, desk: DeskDoing) {
        self.ask = ask
        self.desk = desk
        self.iconView = MacIconView(HostWords.symbol(ask.platform), size: 16, tint: Palette.nsText)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        addPinnedSubview(surface)

        let head = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [iconView, titleLabel])
        let detailStack = MacVStackView(spacing: 4, alignment: .leading, arrangedSubviews: [otherProfileLabel, warningLabel])
        otherProfileLabel.pinHorizontal(to: detailStack)
        warningLabel.pinHorizontal(to: detailStack)

        othersTick.onToggle = { [weak self] on in
            guard let self else { return }
            self.desk.press(on ? self.ask.others.turnOn : self.ask.others.turnOff)
        }

        matchButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.ask.yes)
        }
        notNowButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.ask.no)
        }
        ignoreButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.ask.ignore)
        }

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        actionRow.addArrangedSubview(matchButton)
        actionRow.addArrangedSubview(notNowButton)
        actionRow.addArrangedSubview(spacer)
        actionRow.addArrangedSubview(ignoreButton)

        let stack = MacVStackView(
            spacing: 10,
            alignment: .leading,
            insets: NSEdgeInsets(top: 12, left: 12, bottom: 12, right: 12),
            arrangedSubviews: [head, numberView, detailStack, waitingView, othersTick, actionRow]
        )
        surface.addPinnedSubview(stack)
        head.pinHorizontal(to: stack, leading: 12, trailing: 12)
        detailStack.pinHorizontal(to: stack, leading: 12, trailing: 12)
        othersTick.pinHorizontal(to: stack, leading: 12, trailing: 12)
        actionRow.pinHorizontal(to: stack, leading: 12, trailing: 12)

        update(ask: ask)
    }

    func update(ask: AskView) {
        self.ask = ask
        let name = PlaceNames.host(ask.name)
        iconView.glyph = .icon(HostWords.symbol(ask.platform))
        titleLabel.stringValue = AskWords.wants(name)
        numberView.update(digits: ask.number)

        if let profile = ask.otherProfile {
            otherProfileLabel.stringValue = AskWords.asks(profile)
            otherProfileLabel.isHidden = false
        } else {
            otherProfileLabel.isHidden = true
        }
        warningLabel.stringValue =
            "Pair only if you just started this on \(name) and it shows this number. It can then run agents here as you."

        if ask.waiting {
            waitingView.update("Waiting for \(name)")
            waitingView.isHidden = false
            othersTick.isHidden = true
            actionRow.isHidden = true
        } else {
            waitingView.isHidden = true
            actionRow.isHidden = false
            let offer = ask.others.on ? ask.others.turnOff : ask.others.turnOn
            othersTick.update(
                what: .pair,
                names: ask.others.names,
                on: ask.others.on,
                enabled: offer.ready != nil,
                help: offer.why.map(ChatWords.why)
            )
            matchButton.isHidden = !ask.yes.shown
            matchButton.isEnabled = ask.yes.ready != nil
            matchButton.toolTip = ask.yes.why.map(ChatWords.why)

            notNowButton.isHidden = !ask.no.shown
            notNowButton.isEnabled = ask.no.ready != nil
            notNowButton.toolTip = ask.no.why.map(ChatWords.why)

            ignoreButton.isHidden = !ask.ignore.shown
            ignoreButton.isEnabled = ask.ignore.ready != nil
            ignoreButton.toolTip = ask.ignore.why.map(ChatWords.why)
        }
    }
}

/// A yes to a device's ask that did not pair, said where the ask was until
/// it is put away.
final class AskFailedLineView: MacView {
    private let desk: DeskDoing
    private var failed: AskFailed

    private let icon = MacIconView(.triangleAlert, size: 12, tint: Palette.nsFailure)
    private let label = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0, selectable: true)
    private let dismissButton = MacBarButton(symbol: .x, help: "Dismiss", size: 12)

    init(failed: AskFailed, desk: DeskDoing) {
        self.failed = failed
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        dismissButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.failed.putAway)
        }

        let row = MacHStackView(
            spacing: 8,
            alignment: .top,
            insets: NSEdgeInsets(top: 6, left: 10, bottom: 6, right: 10),
            arrangedSubviews: [icon, label, spacer, dismissButton]
        )
        addPinnedSubview(row)
        update(failed: failed)
    }

    func update(failed: AskFailed) {
        self.failed = failed
        label.stringValue = PairingWords.ended(failed.why, with: PlaceNames.host(failed.name))
        dismissButton.isHidden = !failed.putAway.shown
        dismissButton.isEnabled = failed.putAway.ready != nil
        dismissButton.helpText = failed.putAway.why.map(ChatWords.why) ?? "Dismiss"
    }
}
