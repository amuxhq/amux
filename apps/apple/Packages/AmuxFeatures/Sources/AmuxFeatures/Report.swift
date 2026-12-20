import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// The report overlay over any active stack or sheet: either the floating
/// screenshot prompt (`report.prompt`) or the full-screen frozen-frame
/// annotation and note form (`report.screen`).
public final class ReportOverlayView: AmuxView {
    private let phone: PhoneDoing
    private var currentReport: ReportView?

    private let offeredContainer = UIView()
    private let dismissCatcher = UIControl()
    private let promptButton: AmuxButton
    private let reportScreen: ReportScreen

    private var offeredTake: AmuxAppCore.Offer = .hidden
    private var offeredDismiss: AmuxAppCore.Offer = .hidden

    public init(phone: PhoneDoing, design: Design = .app) {
        self.phone = phone

        let promptFrost = FrostedView(finish: .glass, wash: 0.88, capsule: true, design: design)
        let bugIcon = AmuxIconView(.bug, size: 18, tint: design.inkMuted.uiColor)
        let promptLabel = AmuxLabel(String(localized: "Report"), role: .detail, ink: design.ink, design: design)
        let promptContent = HStackView(
            spacing: 9,
            alignment: .center,
            insets: UIEdgeInsets(top: 11, left: 14, bottom: 11, right: 14),
            arrangedSubviews: [bugIcon, promptLabel]
        )
        promptFrost.contentView.addPinnedSubview(promptContent)
        self.promptButton = AmuxButton(
            identifier: "report.prompt",
            label: String(localized: "Report"),
            style: .control,
            design: design,
            content: promptFrost
        )
        self.reportScreen = ReportScreen(phone: phone, design: design)

        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear
        isHidden = true
        isAccessibilityElement = false

        offeredContainer.translatesAutoresizingMaskIntoConstraints = false
        offeredContainer.isHidden = true
        offeredContainer.isAccessibilityElement = false
        addPinnedSubview(offeredContainer)

        dismissCatcher.translatesAutoresizingMaskIntoConstraints = false
        dismissCatcher.backgroundColor = .clear
        dismissCatcher.isAccessibilityElement = false
        dismissCatcher.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            self.phone.press(self.offeredDismiss)
        }, for: .touchUpInside)
        offeredContainer.addPinnedSubview(dismissCatcher)

        promptButton.onTap(owner: self) { overlay in
            overlay.phone.press(overlay.offeredTake)
        }
        offeredContainer.addSubview(promptButton)
        NSLayoutConstraint.activate([
            // Leave room near the corner for a system screenshot thumbnail,
            // and sit above the composer and the tab bar.
            promptButton.leadingAnchor.constraint(equalTo: offeredContainer.leadingAnchor, constant: 101),
            promptButton.bottomAnchor.constraint(
                equalTo: offeredContainer.safeAreaLayoutGuide.bottomAnchor, constant: -108),
        ])

        reportScreen.isHidden = true
        addPinnedSubview(reportScreen)
    }

    public func update(report: ReportView?) {
        let wasVisible = currentReport != nil
        let previous = currentReport
        currentReport = report

        guard let report else {
            offeredTake = .hidden
            offeredDismiss = .hidden
            offeredContainer.isHidden = true
            reportScreen.update(open: nil)
            reportScreen.isHidden = true
            isHidden = true
            return
        }

        isHidden = false
        switch report {
        case .offered(let take, let no):
            offeredTake = take
            offeredDismiss = no
            reportScreen.update(open: nil)
            reportScreen.isHidden = true
            let entering = offeredContainer.isHidden
            offeredContainer.isHidden = false
            if entering || !wasVisible {
                offeredContainer.alpha = 0
                Motion.animateStandard { self.offeredContainer.alpha = 1 }
            }
        case .open(let open):
            offeredTake = .hidden
            offeredDismiss = .hidden
            offeredContainer.isHidden = true
            let entering = reportScreen.isHidden
            reportScreen.isHidden = false
            reportScreen.update(open: open)
            if entering, previous == nil {
                reportScreen.alpha = 0
                Motion.animateStandard { self.reportScreen.alpha = 1 }
            }
        }
    }

    public override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        guard !isHidden, currentReport != nil else { return nil }
        return super.hitTest(point, with: event)
    }
}

// MARK: - Open report screen

/// The open report form: the frozen frame, marks, whole-report note, and Send.
///
/// The frame is a photograph and not a live screen. Nothing on it can be
/// pressed, scrolled or opened, because none of it is there any more — what is
/// drawn is the moment somebody complained about, and a rectangle put on it
/// means the same place to whoever reads the bundle on a Mac.
final class ReportScreen: AmuxView {
    private let phone: PhoneDoing

    private let ground: GroundView
    private let navBackdrop = UIView()
    private let navBar = UINavigationBar()
    private let navItem = UINavigationItem(title: String(localized: "Report a Problem"))

    private let scrollView = UIScrollView()
    private let formStack = VStackView(spacing: 14)
    private let frameContainer = UIView()
    private let frameView: FrozenFrameUIView
    private let dragGuidanceLabel: AmuxLabel
    private let marksSurface: SurfaceView
    private let marksStack = VStackView(spacing: 0)
    private let refusalLabel: AmuxLabel
    private let noteSurface: SurfaceView
    private let noteTextView: ReportNoteTextView
    private let recordsGuidanceLabel: AmuxLabel

    private let sentContainer = VStackView(spacing: 12, alignment: .leading)
    private let sentTitleLabel: AmuxLabel
    private let sentExplainLabel: ExplainLabel
    private let copyReferenceButton: ActionButton

    private var currentOpen: OpenReport?
    private var loadedPictureSource: UInt64?
    private var noteRev: UInt64?
    private var copiedReference = false
    private var markRowOrder: [UInt32] = []
    private var markRowViews: [UInt32: ReportMarkNoteRowView] = [:]
    private var markRuleViews: [UInt32: UIView] = [:]
    private var frameAspectConstraint: NSLayoutConstraint?

    private struct NavBarKey: Equatable {
        let isSent: Bool
        let sending: Bool
        let isNotSent: Bool
        let close: AmuxAppCore.Offer
        let send: AmuxAppCore.Offer
    }
    private var lastNavBarKey: NavBarKey?

    private weak var presentedQuestionAlert: UIAlertController?
    private var presentedQuestion: ThrowAwayQuestion?

    init(phone: PhoneDoing, design: Design = .app) {
        self.phone = phone
        self.ground = GroundView(design: design)
        self.frameView = FrozenFrameUIView(design: design)
        self.dragGuidanceLabel = AmuxLabel(
            String(localized: "Drag a box around anything wrong. Each box takes a note."),
            role: .caption,
            ink: design.inkFaint,
            design: design
        )
        self.marksSurface = SurfaceView(always: true, design: design)
        self.refusalLabel = AmuxLabel("", role: .detail, ink: design.removed, design: design)
        self.noteSurface = SurfaceView(always: true, design: design)
        self.noteTextView = ReportNoteTextView(
            placeholder: String(localized: "What went wrong?"),
            minLines: 3,
            design: design
        )
        self.recordsGuidanceLabel = AmuxLabel("", role: .caption, ink: design.inkFaint, design: design)
        self.sentTitleLabel = AmuxLabel(
            String(localized: "Report sent"),
            role: .screenTitle,
            ink: design.ink,
            design: design
        )
        self.sentExplainLabel = ExplainLabel("", design: design)
        self.copyReferenceButton = ActionButton(
            String(localized: "Copy Reference"),
            kind: .outline,
            fill: false,
            identifier: "report.copy",
            accessibilityLabel: String(localized: "Copy Reference"),
            design: design
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        tintColor = design.accent.uiColor
        isAccessibilityElement = false

        addPinnedSubview(ground)

        navBackdrop.translatesAutoresizingMaskIntoConstraints = false
        navBackdrop.backgroundColor = design.ground.uiColor
        addSubview(navBackdrop)

        navBar.translatesAutoresizingMaskIntoConstraints = false
        let barAppearance = UINavigationBarAppearance()
        barAppearance.configureWithOpaqueBackground()
        barAppearance.backgroundColor = design.ground.uiColor
        barAppearance.shadowColor = .clear
        navBar.standardAppearance = barAppearance
        navBar.scrollEdgeAppearance = barAppearance
        navBar.setItems([navItem], animated: false)
        addSubview(navBar)

        NSLayoutConstraint.activate([
            navBackdrop.topAnchor.constraint(equalTo: topAnchor),
            navBackdrop.leadingAnchor.constraint(equalTo: leadingAnchor),
            navBackdrop.trailingAnchor.constraint(equalTo: trailingAnchor),
            navBackdrop.bottomAnchor.constraint(equalTo: navBar.bottomAnchor),

            navBar.topAnchor.constraint(equalTo: safeAreaLayoutGuide.topAnchor),
            navBar.leadingAnchor.constraint(equalTo: leadingAnchor),
            navBar.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])

        setupForm()
        setupSentView()
    }

    private func setupForm() {
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.keyboardDismissMode = .interactive
        scrollView.alwaysBounceVertical = true
        addSubview(scrollView)
        NSLayoutConstraint.activate([
            scrollView.topAnchor.constraint(equalTo: navBar.bottomAnchor),
            scrollView.leadingAnchor.constraint(equalTo: leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: trailingAnchor),
            scrollView.bottomAnchor.constraint(equalTo: keyboardLayoutGuide.topAnchor),
        ])

        frameContainer.translatesAutoresizingMaskIntoConstraints = false
        frameContainer.addSubview(frameView)
        NSLayoutConstraint.activate([
            frameView.topAnchor.constraint(equalTo: frameContainer.topAnchor),
            frameView.bottomAnchor.constraint(equalTo: frameContainer.bottomAnchor),
            frameView.leadingAnchor.constraint(equalTo: frameContainer.leadingAnchor, constant: 64),
            frameView.trailingAnchor.constraint(equalTo: frameContainer.trailingAnchor, constant: -64),
        ])
        frameView.onDrawArea = { [weak self] area in
            self?.phone.act(.reports(.mark(area)))
        }

        marksSurface.contentView.addPinnedSubview(marksStack)
        marksSurface.isHidden = true

        refusalLabel.isHidden = true
        refusalLabel.isAccessibilityElement = true
        refusalLabel.accessibilityIdentifier = "report.refusal"
        refusalLabel.accessibilityLabel = String(localized: "Not sent")

        noteTextView.accessibilityIdentifier = "report.note"
        noteTextView.accessibilityLabel = String(localized: "What went wrong?")
        noteTextView.onTextChanged = { [weak self] text in
            self?.handleNoteChanged(text)
        }
        noteSurface.contentView.addPinnedSubview(noteTextView, inset: 13)

        formStack.addArrangedSubview(frameContainer)
        formStack.addArrangedSubview(dragGuidanceLabel)
        formStack.addArrangedSubview(marksSurface)
        formStack.addArrangedSubview(refusalLabel)
        formStack.addArrangedSubview(noteSurface)
        formStack.addArrangedSubview(recordsGuidanceLabel)

        scrollView.addSubview(formStack)
        NSLayoutConstraint.activate([
            formStack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor, constant: 8),
            formStack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor, constant: -16),
            formStack.leadingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.leadingAnchor, constant: design.metrics.gutter),
            formStack.trailingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.trailingAnchor, constant: -design.metrics.gutter),
            formStack.widthAnchor.constraint(
                equalTo: scrollView.frameLayoutGuide.widthAnchor, constant: -(design.metrics.gutter * 2)),
        ])
    }

    private func setupSentView() {
        let headerStack = VStackView(spacing: 8, arrangedSubviews: [sentTitleLabel, sentExplainLabel])
        sentContainer.addArrangedSubview(headerStack)
        sentContainer.addArrangedSubview(copyReferenceButton)
        sentContainer.isHidden = true
        sentContainer.isAccessibilityElement = false

        addSubview(sentContainer)
        NSLayoutConstraint.activate([
            sentContainer.topAnchor.constraint(equalTo: navBar.bottomAnchor, constant: Space.l),
            sentContainer.leadingAnchor.constraint(equalTo: leadingAnchor, constant: design.metrics.gutter),
            sentContainer.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -design.metrics.gutter),
        ])
    }

    func update(open: OpenReport?) {
        let previous = currentOpen
        currentOpen = open

        guard let open else {
            reconcileQuestionAlert(nil)
            loadedPictureSource = nil
            noteRev = nil
            copiedReference = false
            lastNavBarKey = nil
            markRowOrder.removeAll()
            for subview in marksStack.arrangedSubviews {
                marksStack.removeArrangedSubview(subview)
                subview.removeFromSuperview()
            }
            markRowViews.removeAll()
            markRuleViews.removeAll()
            endEditing(true)
            return
        }

        reconcileQuestionAlert(open.question)

        let state = Self.state(of: open.standing)
        accessibilityIdentifier = "report.screen"
        accessibilityValue = state
        setAmuxReport("report.screen", value: state)

        updateNavBar(open)

        if case .sent(let reference) = open.standing {
            if case .sent(let prevRef)? = previous?.standing, prevRef != reference {
                copiedReference = false
            }
            scrollView.isHidden = true
            sentContainer.isHidden = false
            sentExplainLabel.text = String(localized: "Quote \(reference) if you write to us about it.")
            copyReferenceButton.setTitle(
                copiedReference ? String(localized: "Copied") : String(localized: "Copy Reference"),
                accessibilityLabel: String(localized: "Copy Reference")
            )
            copyReferenceButton.button.accessibilityValue = reference
            copyReferenceButton.button.onTap(owner: self) { screen in
                screen.phone.copy(reference)
                screen.copiedReference = true
                screen.copyReferenceButton.setTitle(
                    String(localized: "Copied"),
                    accessibilityLabel: String(localized: "Copy Reference")
                )
            }
            sentContainer.accessibilityIdentifier = "report.sent"
            sentContainer.accessibilityLabel = String(localized: "Report sent")
            sentContainer.accessibilityValue = reference
            sentContainer.setAmuxReport("report.sent", label: String(localized: "Report sent"), value: reference)
            return
        }

        scrollView.isHidden = false
        sentContainer.isHidden = true

        let locked: Bool = switch open.standing {
        case .writing, .notSent: false
        case .sending, .sent: true
        }

        // Load frozen picture when source changes or bytes become available
        let source = open.pictures.first?.source
        if source != loadedPictureSource {
            let image: CGImage? = source.flatMap { phone.picture($0) }.flatMap { UIImage(data: $0)?.cgImage }
            loadedPictureSource = image != nil ? source : nil
            frameView.setImage(image)
        }

        let extent = Self.extent(of: open.size)
        let scale = Self.scale(of: open.size)
        updateFrameAspect(extent.width / max(1, extent.height))
        frameView.update(extent: extent, scale: scale, marks: open.marks)
        frameView.isUserInteractionEnabled = !locked

        updateMarks(open.marks, locked: locked)

        if case .notSent(let why) = open.standing {
            let reason = PhoneNoticeWords.notTaken(why)
            refusalLabel.isHidden = false
            refusalLabel.text = String(localized: "Not sent: \(reason)")
            refusalLabel.accessibilityValue = reason
        } else {
            refusalLabel.isHidden = true
        }

        // Sync whole-report note
        if open.note.rev != noteRev {
            noteRev = open.note.rev
            noteTextView.setText(open.note.words.text)
        }
        noteTextView.isEditable = !locked
        noteTextView.accessibilityValue = noteTextView.text ?? ""

        recordsGuidanceLabel.text = Self.recordsGuidance(open.records)
    }

    private func updateNavBar(_ open: OpenReport) {
        let isSent: Bool = if case .sent = open.standing { true } else { false }
        let sending = open.standing == .sending
        let isNotSent: Bool = if case .notSent = open.standing { true } else { false }
        let key = NavBarKey(
            isSent: isSent, sending: sending, isNotSent: isNotSent,
            close: open.close, send: open.send
        )
        guard key != lastNavBarKey else { return }
        lastNavBarKey = key

        let closeTitle = isSent ? String(localized: "Close") : String(localized: "Cancel")
        navItem.leftBarButtonItem = makeNavIconButton(
            icon: .x,
            identifier: "report.cancel",
            label: closeTitle,
            design: design
        ) { [weak self] in
            self?.phone.press(open.close)
        }

        if sending {
            let wrap = UIView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.constrainSize(width: 36, height: 36)
            let mark = StateMarkView(state: .working, design: design)
            wrap.addSubview(mark)
            mark.center(in: wrap)
            wrap.isAccessibilityElement = true
            wrap.accessibilityIdentifier = "report.sending"
            wrap.accessibilityLabel = String(localized: "Sending")
            navItem.rightBarButtonItem = UIBarButtonItem(customView: wrap)
        } else if open.send.shown {
            let sendTitle = isNotSent ? String(localized: "Retry") : String(localized: "Send")
            let sendSymbol: AmuxIcon = isNotSent ? .refreshCw : .arrowUp
            let circle = UIView()
            circle.translatesAutoresizingMaskIntoConstraints = false
            circle.backgroundColor = design.accent.uiColor
            circle.layer.cornerRadius = 18
            circle.constrainSize(width: 36, height: 36)
            let icon = AmuxIconView(sendSymbol, size: 18, fixed: true, tint: design.onAccent.uiColor)
            circle.addSubview(icon)
            icon.center(in: circle)

            let sendButton = AmuxButton(
                identifier: "report.send",
                label: sendTitle,
                style: .control,
                design: design,
                content: circle
            )
            sendButton.constrainSize(width: 36, height: 36)
            sendButton.isEnabled = open.send.ready != nil
            sendButton.onTap(owner: self) { screen in
                screen.endEditing(true)
                screen.phone.press(open.send)
            }
            navItem.rightBarButtonItem = UIBarButtonItem(customView: sendButton)
        } else {
            navItem.rightBarButtonItem = nil
        }
    }

    private func updateMarks(_ marks: [MarkLine], locked: Bool) {
        marksSurface.isHidden = marks.isEmpty
        marksSurface.isUserInteractionEnabled = !locked

        let nextIds = marks.map(\.id)
        if nextIds != markRowOrder {
            let liveIds = Set(nextIds)
            for id in Array(markRowViews.keys) where !liveIds.contains(id) {
                if let row = markRowViews.removeValue(forKey: id) {
                    marksStack.removeArrangedSubview(row)
                    row.removeFromSuperview()
                }
                if let rule = markRuleViews.removeValue(forKey: id) {
                    marksStack.removeArrangedSubview(rule)
                    rule.removeFromSuperview()
                }
            }
            var targetIndex = 0
            for (index, mark) in marks.enumerated() {
                if index > 0 {
                    let rule = markRuleViews[mark.id] ?? {
                        let ruleWrap = UIView()
                        ruleWrap.translatesAutoresizingMaskIntoConstraints = false
                        let hairline = HairlineView(axis: .horizontal, design: design)
                        ruleWrap.addSubview(hairline)
                        NSLayoutConstraint.activate([
                            hairline.leadingAnchor.constraint(equalTo: ruleWrap.leadingAnchor, constant: 45),
                            hairline.trailingAnchor.constraint(equalTo: ruleWrap.trailingAnchor),
                            hairline.topAnchor.constraint(equalTo: ruleWrap.topAnchor),
                            hairline.bottomAnchor.constraint(equalTo: ruleWrap.bottomAnchor),
                        ])
                        markRuleViews[mark.id] = ruleWrap
                        return ruleWrap
                    }()
                    if marksStack.arrangedSubviews.count <= targetIndex || marksStack.arrangedSubviews[targetIndex] !== rule {
                        marksStack.insertArrangedSubview(rule, at: targetIndex)
                    }
                    targetIndex += 1
                } else if let staleRule = markRuleViews.removeValue(forKey: mark.id) {
                    marksStack.removeArrangedSubview(staleRule)
                    staleRule.removeFromSuperview()
                }
                let rowView = markRowViews[mark.id] ?? {
                    let created = ReportMarkNoteRowView(phone: phone, design: design)
                    markRowViews[mark.id] = created
                    return created
                }()
                if marksStack.arrangedSubviews.count <= targetIndex || marksStack.arrangedSubviews[targetIndex] !== rowView {
                    marksStack.insertArrangedSubview(rowView, at: targetIndex)
                }
                targetIndex += 1
            }
            markRowOrder = nextIds
        }

        for (index, mark) in marks.enumerated() {
            markRowViews[mark.id]?.update(at: index, mark: mark, locked: locked)
        }
    }

    private func updateFrameAspect(_ ratio: CGFloat) {
        let clamped = max(0.2, min(5.0, ratio))
        if let existing = frameAspectConstraint, abs(existing.multiplier - clamped) < 0.001 {
            return
        }
        frameAspectConstraint?.isActive = false
        let constraint = frameView.widthAnchor.constraint(equalTo: frameView.heightAnchor, multiplier: clamped)
        constraint.priority = .defaultHigh
        constraint.isActive = true
        frameAspectConstraint = constraint
    }

    private func handleNoteChanged(_ text: String) {
        guard let open = currentOpen, let rev = noteRev else { return }
        noteTextView.accessibilityValue = text
        guard text != open.note.words.text else { return }
        phone.act(fieldTyped(
            field: .reportNote,
            words: AmuxAppCore.Words(text: text, files: []),
            rev: rev
        ))
    }

    private func reconcileQuestionAlert(_ question: ThrowAwayQuestion?) {
        if question == presentedQuestion {
            if question != nil && presentedQuestionAlert?.presentingViewController == nil {
                presentedQuestionAlert = nil
                presentedQuestion = nil
            } else {
                return
            }
        }
        if let existing = presentedQuestionAlert {
            existing.dismiss(animated: false)
            presentedQuestionAlert = nil
            presentedQuestion = nil
        }
        guard let question, let presenter = topViewController() else { return }
        let alert = UIAlertController(
            title: String(localized: "Throw away this report?"),
            message: String(localized: "What you wrote isn’t sent."),
            preferredStyle: .alert
        )
        alert.addAction(UIAlertAction(title: String(localized: "Keep Writing"), style: .cancel) { [weak self] _ in
            self?.phone.press(question.no)
        })
        alert.addAction(UIAlertAction(title: String(localized: "Throw Away"), style: .destructive) { [weak self] _ in
            self?.phone.press(question.yes)
        })
        presentedQuestionAlert = alert
        presentedQuestion = question
        presenter.present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }

    private func topViewController() -> UIViewController? {
        guard var top = window?.rootViewController else { return nil }
        while let next = top.presentedViewController, !next.isBeingDismissed {
            top = next
        }
        return top
    }

    private static func extent(of size: FrameSize) -> CGSize {
        switch size {
        case .points(let width, let height, _): CGSize(width: max(1, width), height: max(1, height))
        case .cells(let width, let height): CGSize(width: max(1, Double(width)), height: max(1, Double(height)))
        }
    }

    private static func scale(of size: FrameSize) -> CGFloat {
        switch size {
        case .points(_, _, let scale): CGFloat(max(1, scale))
        case .cells: 1
        }
    }

    private static func state(of standing: ReportStanding) -> String {
        switch standing {
        case .writing: "ready"
        case .sending: "sending"
        case .notSent: "failed"
        case .sent: "sent"
        }
    }

    private static func recordsGuidance(_ records: Records) -> String {
        switch records {
        case .onTheirWay:
            String(localized: "Includes this screen and amux’s own logs (gathering…), never your conversations.")
        case .here:
            String(localized: "Includes this screen and amux’s own logs, never your conversations.")
        case .missing:
            String(localized: "Includes this screen only: amux’s logs couldn’t be gathered.")
        }
    }
}

// MARK: - Mark note row

/// One rectangle's own note, synced with the core's `MarkLine.note`.
private final class ReportMarkNoteRowView: AmuxView {
    private let phone: PhoneDoing
    private let numberBadge = UIView()
    private let numberLabel: AmuxLabel
    private let noteView: ReportNoteTextView
    private let hideLabel: AmuxLabel
    private let hideButton: AmuxButton
    private let removeButton: AmuxButton

    private var mark: MarkLine?
    private var rev: UInt64?

    init(phone: PhoneDoing, design: Design = .app) {
        self.phone = phone
        self.numberLabel = AmuxLabel("1", role: .monoSmall, ink: design.onAccent, alignment: .center, design: design)
        self.noteView = ReportNoteTextView(
            placeholder: String(localized: "What is wrong here?"),
            minLines: 1,
            design: design
        )
        self.hideLabel = AmuxLabel(String(localized: "Hide"), role: .caption, ink: design.inkMuted, design: design)
        self.hideButton = AmuxButton(
            identifier: "report.mark.0.hide",
            label: String(localized: "Black out Box \(1)"),
            style: .control,
            design: design,
            content: hideLabel
        )
        let xIcon = AmuxIconView(.x, size: 17, tint: design.inkFaint.uiColor)
        self.removeButton = AmuxButton(
            identifier: "report.mark.0.remove",
            label: String(localized: "Remove Box \(1)"),
            style: .control,
            design: design,
            content: xIcon
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false

        numberBadge.translatesAutoresizingMaskIntoConstraints = false
        numberBadge.backgroundColor = design.accent.uiColor
        numberBadge.layer.cornerRadius = 11
        numberBadge.constrainSize(width: 22, height: 22)
        numberBadge.addPinnedSubview(numberLabel)

        hideLabel.constrainMinSize(height: 22)
        hideButton.setContentHuggingPriority(.required, for: .horizontal)
        hideButton.setContentCompressionResistancePriority(.required, for: .horizontal)
        hideButton.onTap(owner: self) { row in
            if let mark = row.mark { row.phone.press(mark.hide) }
        }

        removeButton.constrainSize(width: 22, height: 22)
        removeButton.setContentHuggingPriority(.required, for: .horizontal)
        removeButton.onTap(owner: self) { row in
            if let mark = row.mark { row.phone.press(mark.remove) }
        }

        noteView.onTextChanged = { [weak self] text in
            self?.handleTextChanged(text)
        }

        let row = HStackView(
            spacing: 10,
            alignment: .top,
            insets: UIEdgeInsets(top: 12, left: 13, bottom: 12, right: 13),
            arrangedSubviews: [numberBadge, noteView, hideButton, removeButton]
        )
        addPinnedSubview(row)
    }

    func update(at index: Int, mark: MarkLine, locked: Bool) {
        self.mark = mark
        numberLabel.text = "\(index + 1)"

        if mark.note.rev != rev {
            rev = mark.note.rev
            noteView.setText(mark.note.words.text)
        }
        noteView.isEditable = !locked
        noteView.accessibilityIdentifier = "report.mark.\(index).note"
        noteView.accessibilityLabel = String(localized: "What is wrong here?")
        noteView.accessibilityValue = noteView.text ?? ""

        hideButton.isHidden = !mark.hide.shown
        hideLabel.text = mark.hidden ? String(localized: "Hidden") : String(localized: "Hide")
        hideLabel.ink = mark.hidden ? design.ink : design.inkMuted
        hideButton.accessibilityIdentifier = "report.mark.\(index).hide"
        hideButton.accessibilityLabel = mark.hidden
            ? String(localized: "Show Box \(index + 1)")
            : String(localized: "Black out Box \(index + 1)")
        hideButton.accessibilityValue = mark.hidden ? "hidden" : "shown"

        removeButton.isHidden = !mark.remove.shown
        removeButton.accessibilityIdentifier = "report.mark.\(index).remove"
        removeButton.accessibilityLabel = String(localized: "Remove Box \(index + 1)")

        let currentText = noteView.text ?? ""
        accessibilityIdentifier = "report.mark.\(index)"
        accessibilityLabel = "Box \(index + 1)"
        accessibilityValue = currentText
        setAmuxReport("report.mark.\(index)", label: "Box \(index + 1)", value: currentText)
    }

    private func handleTextChanged(_ text: String) {
        guard let mark, let rev else { return }
        noteView.accessibilityValue = text
        accessibilityValue = text
        guard text != mark.note.words.text else { return }
        phone.act(fieldTyped(
            field: .reportMark(mark.id),
            words: AmuxAppCore.Words(text: text, files: []),
            rev: rev
        ))
    }
}

// MARK: - Auto-growing multi-line note text view

private final class ReportNoteTextView: UITextView, UITextViewDelegate {
    var onTextChanged: ((String) -> Void)?

    private let design: Design
    private let minLines: Int
    private let placeholderLabel = UILabel()
    private var heightConstraint: NSLayoutConstraint?

    init(placeholder: String, minLines: Int, design: Design = .app) {
        self.design = design
        self.minLines = minLines
        super.init(frame: .zero, textContainer: nil)
        translatesAutoresizingMaskIntoConstraints = false
        delegate = self
        backgroundColor = .clear
        isScrollEnabled = false
        autocapitalizationType = .sentences
        textContainerInset = .zero
        textContainer.lineFragmentPadding = 0

        placeholderLabel.text = placeholder
        placeholderLabel.numberOfLines = 0
        placeholderLabel.isUserInteractionEnabled = false
        addSubview(placeholderLabel)

        let height = heightAnchor.constraint(greaterThanOrEqualToConstant: 24)
        height.isActive = true
        heightConstraint = height

        registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (self: Self, _) in
            self.applyStyle()
        }
        applyStyle()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func setText(_ newText: String) {
        guard text != newText else { return }
        text = newText
        placeholderLabel.isHidden = !newText.isEmpty
        invalidateIntrinsicContentSize()
    }

    private func applyStyle() {
        let resolvedFont = design.uiFont(.body, traits: traitCollection)
        font = resolvedFont
        textColor = design.ink.uiColor
        tintColor = design.accent.uiColor
        placeholderLabel.font = resolvedFont
        placeholderLabel.textColor = design.inkFaint.uiColor
        heightConstraint?.constant = ceil(resolvedFont.lineHeight) * CGFloat(minLines)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let width = max(0, bounds.width)
        let size = placeholderLabel.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude))
        placeholderLabel.frame = CGRect(x: 0, y: 0, width: width, height: ceil(size.height))
    }

    func textViewDidChange(_ textView: UITextView) {
        placeholderLabel.isHidden = !(text ?? "").isEmpty
        invalidateIntrinsicContentSize()
        onTextChanged?(text ?? "")
    }
}

// MARK: - Frozen frame annotation canvas

/// The frozen picture with its rectangles on it, and a drag that draws another.
///
/// The rectangles are held in the frame's own points, not in the points this
/// view happens to be laid out at, so the same report drawn on a phone and
/// read on a Mac describes the same place. The conversion is one scale factor
/// and it happens here, at the one place that knows both sizes.
final class FrozenFrameUIView: AmuxView {
    var onDrawArea: (@MainActor (Area) -> Void)?

    private var image: CGImage?
    private var extent: CGSize = CGSize(width: 390, height: 844)
    private var imageScale: CGFloat = 1
    private var marks: [MarkLine] = []
    private var dragStart: CGPoint?
    private var dragCurrent: CGPoint?

    private let imageView = UIImageView()
    private let missingLabel: AmuxLabel
    private let overlayCanvas: MarkCanvasView

    override init(design: Design = .app, frame: CGRect = .zero) {
        self.missingLabel = AmuxLabel(
            String(localized: "The screen could not be photographed."),
            role: .detail,
            ink: design.inkMuted,
            alignment: .center,
            design: design
        )
        self.overlayCanvas = MarkCanvasView(design: design)
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        layer.cornerRadius = 12
        layer.cornerCurve = .continuous
        layer.borderWidth = design.metrics.hairline
        clipsToBounds = true

        imageView.translatesAutoresizingMaskIntoConstraints = false
        imageView.contentMode = .scaleAspectFit
        imageView.isAccessibilityElement = false
        addPinnedSubview(imageView)

        missingLabel.isHidden = true
        addPinnedSubview(missingLabel, inset: Space.m)

        overlayCanvas.translatesAutoresizingMaskIntoConstraints = false
        overlayCanvas.backgroundColor = .clear
        overlayCanvas.isOpaque = false
        overlayCanvas.isUserInteractionEnabled = false
        addPinnedSubview(overlayCanvas)

        let pan = UIPanGestureRecognizer(target: self, action: #selector(handlePan(_:)))
        addGestureRecognizer(pan)

        isAccessibilityElement = true
        accessibilityIdentifier = "report.frame"
        accessibilityValue = "0 marked"
        setAmuxReport("report.frame", value: "0 marked")
        applyAppearance()
    }

    func setImage(_ cgImage: CGImage?) {
        self.image = cgImage
        if let cgImage {
            imageView.image = UIImage(cgImage: cgImage, scale: imageScale, orientation: .up)
            imageView.isHidden = false
            missingLabel.isHidden = true
        } else {
            imageView.image = nil
            imageView.isHidden = true
            missingLabel.isHidden = false
        }
    }

    func update(extent: CGSize, scale: CGFloat, marks: [MarkLine]) {
        self.extent = extent
        if self.imageScale != scale {
            self.imageScale = scale
            if let image {
                imageView.image = UIImage(cgImage: image, scale: scale, orientation: .up)
            }
        }
        self.marks = marks
        let value = "\(marks.count) marked"
        accessibilityValue = value
        setAmuxReport("report.frame", value: value)
        syncOverlay()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
        overlayCanvas.setNeedsDisplay()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        syncOverlay()
    }

    private func syncOverlay() {
        let factor = bounds.width / max(1, extent.width)
        overlayCanvas.factor = factor
        overlayCanvas.marks = marks
        if let start = dragStart, let current = dragCurrent {
            overlayCanvas.drawing = CGRect(from: start, to: current)
        } else {
            overlayCanvas.drawing = nil
        }
        overlayCanvas.setNeedsDisplay()
    }

    @objc private func handlePan(_ gesture: UIPanGestureRecognizer) {
        let point = gesture.location(in: self)
        switch gesture.state {
        case .began:
            dragStart = point
            dragCurrent = point
            syncOverlay()
        case .changed:
            if dragStart == nil { dragStart = point }
            dragCurrent = point
            syncOverlay()
        case .ended:
            defer {
                dragStart = nil
                dragCurrent = nil
                syncOverlay()
            }
            guard let start = dragStart else { return }
            let rectangle = CGRect(from: start, to: point).intersection(bounds)
            let factor = bounds.width / max(1, extent.width)
            // A tap that slipped is not a box. Anything under a few points
            // across marks nothing anybody could point at.
            guard rectangle.width > 6, rectangle.height > 6, factor > 0 else { return }
            let area = Area(
                x: Double(rectangle.minX / factor),
                y: Double(rectangle.minY / factor),
                width: Double(rectangle.width / factor),
                height: Double(rectangle.height / factor)
            )
            onDrawArea?(area)
        case .cancelled, .failed:
            dragStart = nil
            dragCurrent = nil
            syncOverlay()
        default:
            break
        }
    }

    private final class MarkCanvasView: AmuxView {
        var factor: CGFloat = 1
        var marks: [MarkLine] = []
        var drawing: CGRect?

        override func draw(_ rect: CGRect) {
            guard let ctx = UIGraphicsGetCurrentContext() else { return }
            let accent = design.accent.uiColor.resolvedColor(with: traitCollection)
            let onAccent = design.onAccent.uiColor.resolvedColor(with: traitCollection)
            let badgeFont = design.uiFont(.monoSmall, traits: traitCollection)

            for (index, mark) in marks.enumerated() {
                let box = CGRect(
                    x: CGFloat(mark.area.x) * factor,
                    y: CGFloat(mark.area.y) * factor,
                    width: CGFloat(mark.area.width) * factor,
                    height: CGFloat(mark.area.height) * factor
                )
                drawBox(
                    in: ctx,
                    rect: box,
                    number: index + 1,
                    hidden: mark.hidden,
                    accent: accent,
                    onAccent: onAccent,
                    badgeFont: badgeFont
                )
            }
            if let drawing {
                drawBox(
                    in: ctx,
                    rect: drawing,
                    number: nil,
                    hidden: false,
                    accent: accent,
                    onAccent: onAccent,
                    badgeFont: badgeFont
                )
            }
        }

        private func drawBox(
            in ctx: CGContext,
            rect: CGRect,
            number: Int?,
            hidden: Bool,
            accent: UIColor,
            onAccent: UIColor,
            badgeFont: UIFont
        ) {
            let strokeWidth: CGFloat = 2
            let path = UIBezierPath(roundedRect: rect, cornerRadius: 6)
            if hidden {
                ctx.setFillColor(UIColor.black.cgColor)
                ctx.addPath(path.cgPath)
                ctx.fillPath()
            }
            let insetRect = rect.insetBy(dx: strokeWidth / 2, dy: strokeWidth / 2)
            let strokePath = UIBezierPath(roundedRect: insetRect, cornerRadius: max(0, 6 - strokeWidth / 2))
            ctx.setStrokeColor(accent.cgColor)
            ctx.setLineWidth(strokeWidth)
            ctx.addPath(strokePath.cgPath)
            ctx.strokePath()

            if let number {
                let text = NSString(string: "\(number)")
                let attrs: [NSAttributedString.Key: Any] = [
                    .font: badgeFont,
                    .foregroundColor: onAccent,
                ]
                let measured = text.size(withAttributes: attrs)
                let pillSize = CGSize(width: ceil(measured.width) + 14, height: ceil(measured.height) + 4)
                let pillRect = CGRect(
                    x: rect.minX - 2,
                    y: rect.maxY - pillSize.height + 11,
                    width: pillSize.width,
                    height: pillSize.height
                )
                let pillPath = UIBezierPath(roundedRect: pillRect, cornerRadius: pillSize.height / 2)
                ctx.setFillColor(accent.cgColor)
                ctx.addPath(pillPath.cgPath)
                ctx.fillPath()

                let textRect = CGRect(
                    x: pillRect.minX + (pillRect.width - measured.width) / 2,
                    y: pillRect.minY + (pillRect.height - measured.height) / 2,
                    width: measured.width,
                    height: measured.height
                )
                text.draw(in: textRect, withAttributes: attrs)
            }
        }
    }
}

extension CGRect {
    /// The rectangle two points bound, whichever way round they were given.
    init(from: CGPoint, to: CGPoint) {
        self.init(
            x: Swift.min(from.x, to.x),
            y: Swift.min(from.y, to.y),
            width: abs(to.x - from.x),
            height: abs(to.y - from.y)
        )
    }
}
