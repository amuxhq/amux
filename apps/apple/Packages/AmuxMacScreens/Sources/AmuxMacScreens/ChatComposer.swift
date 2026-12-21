import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// Where the person writes to a chat's agent, as the app's core has it: the
/// messages waiting for the agent's turn to end, what the core has to say,
/// the commands a "/" matches, and the field with its one button.
@MainActor
public final class ChatComposerView: MacView {
    private var chat: ChatMirror
    private let files: PickedFiles
    private let bytes: @MainActor (BlobRef) -> Data?
    private let act: @MainActor (Act) -> Void
    private let desk: DeskDoing

    private let fieldHandle = DraftFieldHandle()
    private let rootStack = MacVStackView(spacing: 8, alignment: .width)

    private let noticeRow = NSView()
    private var withDismiss: [NSLayoutConstraint] = []
    private let noticeLabel = MacLabel("", size: .meta, color: Palette.nsFailure, lines: 0, lineBreakMode: .byWordWrapping)
    private let noticeDismiss: MacButton

    private let signInNotice = ComposerSignInNoticeView()
    private let lostList: LostListView
    private let queueList = QueueListView()

    private let commandList = CommandListView()
    private let reviewChipWrapper = NSView()
    private let reviewChip = ChipLabelView(icon: .icon(.messageSquareText), text: nil, menu: false)
    private let discardReview: MacButton
    private let fieldView: MessageFieldView
    private let fieldScroll: MessageScrollView<MessageFieldView>
    private let attachButton: AttachButtonView
    private let runsOnHost: ComposerRunsOnHostView
    private let roundButton = RoundButtonView()
    private let composerFrame: ComposerFrameView

    private let endedLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping)
    private let endedWrapper = NSView()

    private struct LayoutSignature: Equatable {
        var notice: String?
        var noticeDismiss: Bool
        var signIn: Bool
        var lostCount: Int
        var queueCount: Int
        var commandsCount: Int
        var hasComments: Bool
        var hasField: Bool
        var ended: Bool
    }
    private var lastLayoutSignature: LayoutSignature?

    public var onHeightChanged: (@MainActor () -> Void)?

    /// - Parameters:
    ///   - files: where the files picked here wait for the core to ask for
    ///     them.
    ///   - bytes: a file's bytes, once they are here.
    public init(
        _ chat: ChatMirror,
        files: PickedFiles,
        bytes: @escaping @MainActor (BlobRef) -> Data?,
        act: @escaping @MainActor (Act) -> Void,
        desk: DeskDoing? = nil
    ) {
        self.chat = chat
        self.files = files
        self.bytes = bytes
        self.act = act
        self.desk = desk ?? DeskDoing(
            send: { intent in
                if case .act(let a) = intent { act(a) }
            },
            picked: files
        )

        self.noticeDismiss = Self.crossButton("Dismiss")
        self.discardReview = Self.crossButton("Discard Drafts")
        noticeRow.translatesAutoresizingMaskIntoConstraints = false
        noticeLabel.translatesAutoresizingMaskIntoConstraints = false
        noticeDismiss.translatesAutoresizingMaskIntoConstraints = false
        noticeRow.addSubview(noticeLabel)
        noticeRow.addSubview(noticeDismiss)
        noticeLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        // Dismiss is centred on the notice's first line however many lines it
        // wraps to. What it takes presses on reaches past its glyph, over the
        // row's own edges, so the glyph ends where the composer does.
        let capHeight = noticeLabel.font?.capHeight ?? 0
        let labelTop = noticeLabel.topAnchor.constraint(equalTo: noticeRow.topAnchor)
        labelTop.priority = .defaultHigh
        let shortest = noticeRow.heightAnchor.constraint(equalToConstant: 0)
        shortest.priority = NSLayoutConstraint.Priority(1)
        // Without Dismiss the words alone set the row's height.
        withDismiss = [
            noticeLabel.trailingAnchor.constraint(lessThanOrEqualTo: noticeDismiss.leadingAnchor, constant: -8),
            noticeDismiss.centerYAnchor.constraint(
                equalTo: noticeLabel.firstBaselineAnchor, constant: -capHeight / 2),
        ]
        NSLayoutConstraint.activate(withDismiss + [
            noticeLabel.leadingAnchor.constraint(equalTo: noticeRow.leadingAnchor),
            noticeLabel.trailingAnchor.constraint(lessThanOrEqualTo: noticeRow.trailingAnchor),
            noticeLabel.topAnchor.constraint(greaterThanOrEqualTo: noticeRow.topAnchor),
            labelTop,
            noticeLabel.bottomAnchor.constraint(lessThanOrEqualTo: noticeRow.bottomAnchor),
            noticeDismiss.trailingAnchor.constraint(equalTo: noticeRow.trailingAnchor, constant: 4.5),
            shortest,
        ])

        self.lostList = LostListView(act: act)
        self.fieldView = MessageFieldView(chat, files: files, bytes: bytes, act: act)
        self.fieldScroll = MessageScrollView(fieldView, lines: 2...12)
        self.attachButton = AttachButtonView(field: fieldHandle, message: "")
        self.runsOnHost = ComposerRunsOnHostView(chat: chat, desk: self.desk)

        let controlsSpacer = NSView()
        controlsSpacer.translatesAutoresizingMaskIntoConstraints = false
        controlsSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        controlsSpacer.constrainMinSize(width: 8)

        self.composerFrame = ComposerFrameView(
            field: fieldHandle,
            wordsView: fieldScroll,
            controls: [attachButton, controlsSpacer, runsOnHost],
            actionView: roundButton
        )

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        fieldHandle.view = fieldView
        fieldView.handle = fieldHandle
        fieldView.focused = { [weak self] now in
            self?.composerFrame.isFocused = now
        }
        fieldView.dropping = { [weak self] now in
            self?.composerFrame.isDroppingIn = now
        }
        fieldScroll.onHeightChanged = { [weak self] in
            self?.onHeightChanged?()
        }

        reviewChipWrapper.translatesAutoresizingMaskIntoConstraints = false
        reviewChipWrapper.addSubview(reviewChip)
        reviewChipWrapper.addSubview(discardReview)
        NSLayoutConstraint.activate([
            reviewChip.leadingAnchor.constraint(equalTo: reviewChipWrapper.leadingAnchor, constant: 8),
            reviewChip.topAnchor.constraint(equalTo: reviewChipWrapper.topAnchor, constant: 8),
            reviewChip.bottomAnchor.constraint(equalTo: reviewChipWrapper.bottomAnchor),
            discardReview.leadingAnchor.constraint(equalTo: reviewChip.trailingAnchor, constant: -4),
            discardReview.centerYAnchor.constraint(equalTo: reviewChip.centerYAnchor),
            discardReview.trailingAnchor.constraint(lessThanOrEqualTo: reviewChipWrapper.trailingAnchor, constant: -8),
        ])

        composerFrame.aboveContainer.addArrangedSubview(commandList)
        composerFrame.aboveContainer.addArrangedSubview(reviewChipWrapper)

        endedWrapper.translatesAutoresizingMaskIntoConstraints = false
        endedWrapper.addPinnedSubview(endedLabel, insets: NSEdgeInsets(top: 8, left: 0, bottom: 8, right: 0))

        for section in [noticeRow, signInNotice, lostList, queueList, composerFrame, endedWrapper] {
            rootStack.addArrangedSubview(section)
        }
        addPinnedSubview(rootStack)
    }

    private static func crossButton(_ label: String) -> MacButton {
        let icon = MacIconView(.x, size: 11, tint: Palette.nsTextSecondary, optical: false)
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(icon)
        icon.center(in: holder)
        holder.constrainSize(width: 20, height: 20)
        return MacButton(label: label, help: label, cornerRadius: 4, content: holder)
    }

    public convenience init(_ chat: ChatMirror, desk: DeskDoing) {
        self.init(chat, files: desk.picked, bytes: { desk.blob($0.hash) }, act: desk.act, desk: desk)
    }

    /// Rebinds to `chat` in place when switching chats so the composer and its
    /// `MessageFieldView` are not torn down and recreated.
    public func update(chat next: ChatMirror) {
        guard chat !== next else { return }
        chat = next
        runsOnHost.update(chat: next)
        setNeedsUpdateProperties()
    }

    public override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard isSurfaceActive else { return false }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if flags == .command, event.charactersIgnoringModifiers == ".",
            let ready = chat.composerStatic.stop.ready
        {
            press(ready)
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    public override func updateProperties() {
        super.updateProperties()
        let composer = chat.composerStatic
        let agent = chat.parts.agent
        let host = agent.card?.host ?? ""
        let providerName = agent.card?.providerName

        // Notice banner
        if let notice = composer.notice {
            noticeLabel.stringValue = ChatWords.notice(notice, agent: providerName)
            noticeDismiss.isHidden = !composer.putAwayNotice.shown
            if composer.putAwayNotice.shown {
                NSLayoutConstraint.activate(withDismiss)
            } else {
                NSLayoutConstraint.deactivate(withDismiss)
            }
            noticeDismiss.isEnabled = composer.putAwayNotice.ready != nil
            noticeDismiss.toolTip = composer.putAwayNotice.why.map(ChatWords.why) ?? "Dismiss"
            noticeDismiss.onClick = { [weak self] in
                if let ready = composer.putAwayNotice.ready { self?.press(ready) }
            }
            noticeRow.isHidden = false
        } else {
            noticeRow.isHidden = true
        }

        // Sign-in notice
        if let signIn = composer.signIn {
            signInNotice.update(
                title: ChatWords.needsSignIn(signIn.providerName),
                detail: ChatWords.signInDetail(signIn, host: host)
            )
            signInNotice.isHidden = false
        } else {
            signInNotice.isHidden = true
        }

        // Lost / underway list
        let underway = composer.underway.filter { $0.prompt.lands == .queue || $0.discard.shown }
        if underway.isEmpty {
            lostList.isHidden = true
        } else {
            lostList.update(lost: underway, host: host)
            lostList.isHidden = false
        }

        // Queue list
        if composer.queue.isEmpty {
            queueList.isHidden = true
        } else {
            queueList.update(
                queue: composer.queue.map {
                    QueueListView.Item(row: $0.row, sendNow: press($0.sendNow), takeBack: press($0.withdraw))
                })
            queueList.isHidden = false
        }

        // Writing area vs ended notice
        if composer.field != nil {
            composerFrame.isHidden = false
            endedWrapper.isHidden = true

            commandList.update(
                commands: composer.commands.map { one in
                    CommandListView.Item(command: one.command, lit: one.lit, pick: press(one.pick) ?? {})
                })

            if let comments = composer.comments {
                reviewChip.update(
                    icon: .icon(.messageSquareText),
                    text: ChatWords.reviewChip(comments),
                    detail: nil,
                    tint: Palette.nsTextSecondary,
                    menu: false
                )
                discardReview.apply(chat.parts.review?.discard ?? .hidden, desk: desk, defaultHelp: "Discard Drafts…")
                reviewChipWrapper.isHidden = false
            } else {
                reviewChipWrapper.isHidden = true
            }

            let working = if case .send = composer.button { false } else { true }
            fieldView.placeholder = ChatWords.placeholder(
                composer.mode, wait: composer.wait, host: host, working: working, device: .mac)
            fieldView.bind(chat)
            fieldHandle.take()
            attachButton.message = "Attach files for \(agent.name)"

            switch composer.button {
            case .send(let offer):
                roundButton.update(face: .send, enabled: offer.ready != nil, help: "Send (↩)") { [weak self] in
                    self?.press(offer)?()
                }
            case .queue(let offer):
                roundButton.update(face: .send, enabled: offer.ready != nil, help: "Queue (↩)") { [weak self] in
                    self?.press(offer)?()
                }
            case .stop(let offer):
                roundButton.update(face: .stop, enabled: offer.ready != nil, help: "Stop (⌘.)") { [weak self] in
                    self?.press(offer)?()
                }
            }
        } else if composer.mode == .ended {
            composerFrame.isHidden = true
            endedLabel.stringValue = ChatWords.endedForGood(provider: providerName ?? "")
            endedWrapper.isHidden = false
        } else {
            composerFrame.isHidden = true
            endedWrapper.isHidden = true
        }

        let sig = LayoutSignature(
            notice: composer.notice.map { ChatWords.notice($0, agent: providerName) },
            noticeDismiss: composer.putAwayNotice.shown,
            signIn: composer.signIn != nil,
            lostCount: underway.count,
            queueCount: composer.queue.count,
            commandsCount: composer.commands.count,
            hasComments: composer.comments != nil,
            hasField: composer.field != nil,
            ended: composer.mode == .ended
        )
        if sig != lastLayoutSignature {
            lastLayoutSignature = sig
            onHeightChanged?()
        }
    }

    private func press(_ ready: Act) {
        fieldHandle.finish()
        act(ready)
    }

    private func press(_ offer: Offer) -> (@MainActor () -> Void)? {
        guard let ready = offer.ready else { return nil }
        return { [weak self] in self?.press(ready) }
    }
}

/// Keeps `chat.parts.card` observation off `ChatComposerView` so streaming
/// card updates don't re-evaluate the whole composer or `MessageFieldView`.
@MainActor
private final class ComposerRunsOnHostView: MacView {
    private var chat: ChatMirror
    private let desk: DeskDoing
    private var chip: RunsOnChipView?

    init(chat: ChatMirror, desk: DeskDoing) {
        self.chat = chat
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
    }

    func update(chat next: ChatMirror) {
        guard chat !== next else { return }
        chat = next
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()
        if let card = chat.parts.card {
            let provider = chat.parts.agent.card?.provider ?? ""
            if let chip {
                chip.isHidden = false
                chip.update(chatId: chat.id, card: card, provider: provider)
            } else {
                let chip = RunsOnChipView(chatId: chat.id, card: card, provider: provider, desk: desk)
                addPinnedSubview(chip)
                self.chip = chip
            }
            isHidden = false
        } else {
            chip?.isHidden = true
            isHidden = true
        }
    }
}

/// Pure-AppKit sign-in notice card above the composer (`SignInNotice` /
/// `ComposerNotice` equivalent).
@MainActor
private final class ComposerSignInNoticeView: MacView {
    private let titleLabel = MacLabel("", size: .body, weight: .medium, color: Palette.nsText, lines: 0, lineBreakMode: .byWordWrapping)
    private let detailLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping, selectable: true)
    private var lastTitle = ""
    private var lastDetail = ""

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.composer
        layer?.cornerCurve = .continuous
        layer?.borderWidth = 1

        let icon = MacIconView(.circleAlert, size: 15, tint: Palette.nsCaution)
        let iconHolder = NSView()
        iconHolder.translatesAutoresizingMaskIntoConstraints = false
        iconHolder.addSubview(icon)
        NSLayoutConstraint.activate([
            icon.topAnchor.constraint(equalTo: iconHolder.topAnchor, constant: 1),
            icon.leadingAnchor.constraint(equalTo: iconHolder.leadingAnchor),
            icon.trailingAnchor.constraint(equalTo: iconHolder.trailingAnchor),
            icon.bottomAnchor.constraint(lessThanOrEqualTo: iconHolder.bottomAnchor),
        ])

        let textStack = MacVStackView(spacing: 3, alignment: .width, arrangedSubviews: [titleLabel, detailLabel])
        let row = MacHStackView(
            spacing: 10,
            alignment: .top,
            insets: NSEdgeInsets(top: 11, left: 14, bottom: 11, right: 14),
            arrangedSubviews: [iconHolder, textStack]
        )
        addPinnedSubview(row)
        applyAppearance()
    }

    func update(title: String, detail: String) {
        guard title != lastTitle || detail != lastDetail else { return }
        lastTitle = title
        lastDetail = detail
        titleLabel.stringValue = title
        detailLabel.attributedStringValue = Self.attributedWithCode(detail)
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsRaised)
        layer?.borderColor = resolvedCGColor(Palette.nsLine)
        if !lastDetail.isEmpty {
            detailLabel.attributedStringValue = Self.attributedWithCode(lastDetail)
        }
    }

    private static func attributedWithCode(_ text: String) -> NSAttributedString {
        let parsed = ChatWords.withCode(text)
        let out = NSMutableAttributedString()
        for run in parsed.runs {
            let chunk = String(parsed[run.range].characters)
            let isCode = run.inlinePresentationIntent?.contains(.code) == true
            let attrs: [NSAttributedString.Key: Any] = [
                .font: isCode ? Faces.mono(.small) : Faces.ui(.meta),
                .foregroundColor: Palette.nsTextSecondary,
            ]
            out.append(NSAttributedString(string: chunk, attributes: attrs))
        }
        return out
    }
}
