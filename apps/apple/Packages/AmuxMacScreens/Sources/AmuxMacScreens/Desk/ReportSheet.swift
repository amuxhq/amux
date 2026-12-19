import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// A report of a problem: offered after a screenshot, or written, with what
/// was wrong, the marks drawn round parts of the screen, and how sending it
/// went.
final class ReportSheetView: MacView {
    private let desk: DeskDoing
    private var report: ReportView

    private let offeredContainer = MacVStackView(
        spacing: 14,
        alignment: .leading,
        insets: NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20)
    )
    private let notNowButton = MacPillButton("Not Now", style: .quiet)
    private let reportButton = MacPillButton("Report…", style: .accent)

    private var openForm: OpenReportFormView?

    init(report: ReportView, desk: DeskDoing) {
        self.report = report
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 440).isActive = true

        buildOfferedView()
        update(report: report)
        applyAppearance()
    }

    private func buildOfferedView() {
        let title = MacLabel("Report a problem?", size: .title, weight: .semibold, color: Palette.nsText, lines: 0)
        let detail = MacLabel(
            "Send the screenshot you just took, with a note of what went wrong.",
            size: .body,
            color: Palette.nsTextSecondary,
            lines: 0
        )

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let buttons = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [spacer, notNowButton, reportButton]
        )

        offeredContainer.addArrangedSubview(title)
        offeredContainer.addArrangedSubview(detail)
        offeredContainer.addArrangedSubview(buttons)
        addPinnedSubview(offeredContainer)

        title.pinHorizontal(to: offeredContainer, leading: 20, trailing: 20)
        detail.pinHorizontal(to: offeredContainer, leading: 20, trailing: 20)
        buttons.pinHorizontal(to: offeredContainer, leading: 20, trailing: 20)
    }

    func update(report: ReportView) {
        self.report = report
        switch report {
        case .offered(let take, let no):
            offeredContainer.isHidden = false
            openForm?.isHidden = true
            notNowButton.isHidden = !no.shown
            notNowButton.isEnabled = no.ready != nil
            notNowButton.toolTip = no.why.map(ChatWords.why)
            notNowButton.onClick = { [weak self] in self?.desk.press(no) }

            reportButton.isHidden = !take.shown
            reportButton.isEnabled = take.ready != nil
            reportButton.toolTip = take.why.map(ChatWords.why)
            reportButton.onClick = { [weak self] in self?.desk.press(take) }

        case .open(let open):
            offeredContainer.isHidden = true
            if let openForm {
                openForm.isHidden = false
                openForm.update(report: open)
            } else {
                let form = OpenReportFormView(report: open, desk: desk)
                openForm = form
                addPinnedSubview(form)
            }
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsRaised)
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let isEscape = (event.keyCode == 53 && mods.isEmpty)
            || (mods == .command && event.charactersIgnoringModifiers == ".")
        let isReturn = (event.keyCode == 36 || event.keyCode == 76) && mods.isEmpty

        switch report {
        case .offered(let take, let no):
            if isEscape, no.ready != nil {
                desk.press(no)
                return true
            }
            if isReturn, take.ready != nil {
                desk.press(take)
                return true
            }
        case .open(let open):
            if isEscape, open.close.ready != nil {
                desk.press(open.close)
                return true
            }
            if isReturn, open.send.ready != nil {
                desk.press(open.send)
                return true
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    override func cancelOperation(_ sender: Any?) {
        switch report {
        case .offered(_, let no):
            if no.ready != nil { desk.press(no) }
        case .open(let open):
            if open.close.ready != nil { desk.press(open.close) }
        }
    }
}

private final class OpenReportFormView: MacView {
    private let desk: DeskDoing
    private var report: OpenReport
    private var showingDiscardAlert = false

    private let noteField: GivenFieldView
    private let frameView: FrozenFrameView
    private let marksStack = MacVStackView(spacing: 10, alignment: .leading)
    private var markRows: [UInt32: MarkRowView] = [:]
    private let recordsLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0)
    private let sendingView = WaitingWordsView("Sending…")
    private let statusLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0, selectable: true)
    private let closeButton = MacPillButton("Cancel", style: .quiet)
    private let sendButton = MacPillButton("Send", style: .accent)

    init(report: OpenReport, desk: DeskDoing) {
        self.report = report
        self.desk = desk
        self.noteField = GivenFieldView(field: .reportNote, given: report.note, prompt: "What went wrong?", desk: desk)
        self.frameView = FrozenFrameView(size: report.size, marks: report.marks, desk: desk)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let title = MacLabel("Report a problem", size: .title, weight: .semibold, color: Palette.nsText, lines: 1)

        noteField.onSubmit = { [weak self] in
            guard let self, self.report.send.ready != nil else { return }
            self.desk.press(self.report.send)
        }

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        closeButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.report.close)
        }
        sendButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.report.send)
        }

        let buttons = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [spacer, closeButton, sendButton]
        )

        let root = MacVStackView(
            spacing: 14,
            alignment: .leading,
            insets: NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20),
            arrangedSubviews: [title, noteField, frameView, marksStack, recordsLabel, sendingView, statusLabel, buttons]
        )
        addPinnedSubview(root)

        for view in [title, noteField, frameView, marksStack, recordsLabel, sendingView, statusLabel, buttons] as [NSView] {
            view.pinHorizontal(to: root, leading: 20, trailing: 20)
        }

        update(report: report)
    }

    func update(report: OpenReport) {
        self.report = report
        noteField.update(given: report.note)
        frameView.update(size: report.size, marks: report.marks)

        // Reuse mark rows by id so typing into a mark's note preserves focus.
        let activeIds = Set(report.marks.map(\.id))
        for (id, row) in markRows where !activeIds.contains(id) {
            marksStack.removeArrangedSubview(row)
            row.removeFromSuperview()
            markRows.removeValue(forKey: id)
        }
        for (index, mark) in report.marks.enumerated() {
            let row: MarkRowView
            if let existing = markRows[mark.id] {
                existing.update(number: index + 1, mark: mark)
                row = existing
            } else {
                let created = MarkRowView(number: index + 1, mark: mark, desk: desk)
                markRows[mark.id] = created
                row = created
            }
            if marksStack.arrangedSubviews.count <= index || marksStack.arrangedSubviews[index] !== row {
                marksStack.removeArrangedSubview(row)
                marksStack.insertArrangedSubview(row, at: min(index, marksStack.arrangedSubviews.count))
                row.pinHorizontal(to: marksStack)
            }
        }
        marksStack.isHidden = report.marks.isEmpty

        recordsLabel.stringValue = switch report.records {
        case .onTheirWay: "amux’s records of this Mac are being gathered to go with it."
        case .here: "amux’s records of this Mac go with it. Never your chats, code, or file names."
        case .missing: "Only the screen goes with it: amux’s records couldn’t be gathered."
        }

        switch report.standing {
        case .writing:
            sendingView.isHidden = true
            statusLabel.isHidden = true
        case .sending:
            sendingView.isHidden = false
            statusLabel.isHidden = true
        case .notSent(let why):
            sendingView.isHidden = true
            statusLabel.isHidden = false
            statusLabel.textColor = Palette.nsFailure
            statusLabel.stringValue = "It wasn’t sent: \(NoticeWords.notTaken(why)) A copy is kept on this Mac."
        case .sent(let reference):
            sendingView.isHidden = true
            statusLabel.isHidden = false
            statusLabel.textColor = Palette.nsTextSecondary
            statusLabel.stringValue = "Sent. Mention \(reference) if you write about it."
        }

        closeButton.title = if case .sent = report.standing { "Done" } else { "Cancel" }
        closeButton.isHidden = !report.close.shown
        closeButton.isEnabled = report.close.ready != nil
        closeButton.toolTip = report.close.why.map(ChatWords.why)

        sendButton.isHidden = !report.send.shown
        sendButton.isEnabled = report.send.ready != nil
        sendButton.toolTip = report.send.why.map(ChatWords.why)

        if let question = report.question {
            presentDiscardAlertIfNeeded(question)
        } else {
            showingDiscardAlert = false
        }
    }

    private func presentDiscardAlertIfNeeded(_ question: ThrowAwayQuestion) {
        guard !showingDiscardAlert else { return }
        showingDiscardAlert = true
        let alert = NSAlert()
        alert.messageText = "Throw away this report?"
        alert.informativeText = "What you wrote isn’t sent."
        alert.alertStyle = .warning
        let keep = alert.addButton(withTitle: "Keep Writing")
        keep.keyEquivalent = "\u{1b}"
        let throwAway = alert.addButton(withTitle: "Throw Away")
        throwAway.hasDestructiveAction = true

        let finish: @MainActor (NSApplication.ModalResponse) -> Void = { [weak self] response in
            guard let self else { return }
            self.showingDiscardAlert = false
            if response == .alertSecondButtonReturn {
                self.desk.press(question.yes)
            } else {
                self.desk.press(question.no)
            }
        }

        if let window {
            alert.beginSheetModal(for: window) { response in
                MainActor.assumeIsolated { finish(response) }
            }
        } else {
            finish(alert.runModal())
        }
    }
}

/// The screen as it froze, at the sheet's width, with the parts drawn
/// round on it, each by its number; dragging across it draws round
/// another.
private final class FrozenFrameView: MacView {
    private let desk: DeskDoing
    private var frameSize: FrameSize
    private var marks: [MarkLine]
    private var aspectConstraint: NSLayoutConstraint?

    private var dragStart: CGPoint?
    private var drawingRect: CGRect?

    init(size: FrameSize, marks: [MarkLine], desk: DeskDoing) {
        self.frameSize = size
        self.marks = marks
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(true)
        setAccessibilityRole(.image)
        setAccessibilityLabel("The screen as it was")
        toolTip = "Drag across what is wrong to mark it"
        updateAspectConstraint()
    }

    private var extent: CGSize {
        switch frameSize {
        case .cells(let width, let height): CGSize(width: Double(width), height: Double(height))
        case .points(let width, let height, _): CGSize(width: width, height: height)
        }
    }

    func update(size: FrameSize, marks: [MarkLine]) {
        let sizeChanged = size != frameSize
        self.frameSize = size
        self.marks = marks
        if sizeChanged {
            updateAspectConstraint()
        }
        needsDisplay = true
    }

    private func updateAspectConstraint() {
        aspectConstraint?.isActive = false
        let ratio = max(0.2, extent.height / max(1, extent.width))
        let c = heightAnchor.constraint(equalTo: widthAnchor, multiplier: ratio)
        c.isActive = true
        aspectConstraint = c
    }

    override func applyAppearance() {
        super.applyAppearance()
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext, bounds.width > 0, bounds.height > 0 else { return }
        let scale = bounds.width / max(1, extent.width)

        let bg = CGPath(roundedRect: bounds, cornerWidth: 6, cornerHeight: 6, transform: nil)
        context.setFillColor(resolvedCGColor(Palette.nsWell))
        context.addPath(bg)
        context.fillPath()

        let accent = resolvedCGColor(Palette.nsAccent)
        let badgeInk = Palette.nsOnPrimary

        for (index, mark) in marks.enumerated() {
            let area = mark.area
            let rect = CGRect(
                x: area.x * scale,
                y: area.y * scale,
                width: area.width * scale,
                height: area.height * scale
            )
            if mark.hidden {
                context.setFillColor(NSColor.black.cgColor)
                context.fill(rect)
            }
            context.setStrokeColor(accent)
            context.setLineWidth(2)
            context.stroke(rect.insetBy(dx: 1, dy: 1))

            let badgeRect = CGRect(x: rect.minX - 6, y: rect.minY - 6, width: 16, height: 16)
            context.setFillColor(accent)
            context.fillEllipse(in: badgeRect)

            let text = NSAttributedString(
                string: "\(index + 1)",
                attributes: [
                    .font: Faces.ui(.meta, weight: .semibold, digits: true),
                    .foregroundColor: badgeInk,
                ]
            )
            let textSize = text.size()
            let textOrigin = CGPoint(
                x: badgeRect.midX - textSize.width / 2,
                y: badgeRect.midY - textSize.height / 2
            )
            text.draw(at: textOrigin)
        }

        if let drawing = drawingRect {
            context.saveGState()
            context.setStrokeColor(accent)
            context.setLineWidth(2)
            context.setLineDash(phase: 0, lengths: [4, 3])
            context.stroke(drawing.insetBy(dx: 1, dy: 1))
            context.restoreGState()
        }
    }

    override func mouseDown(with event: NSEvent) {
        dragStart = convert(event.locationInWindow, from: nil)
        drawingRect = nil
    }

    override func mouseDragged(with event: NSEvent) {
        guard let start = dragStart else { return }
        let current = convert(event.locationInWindow, from: nil)
        guard hypot(current.x - start.x, current.y - start.y) >= 4 else { return }
        drawingRect = CGRect(origin: start, size: .zero)
            .union(CGRect(origin: current, size: .zero))
            .intersection(bounds)
        needsDisplay = true
    }

    override func mouseUp(with event: NSEvent) {
        defer {
            dragStart = nil
            drawingRect = nil
            needsDisplay = true
        }
        guard let drawn = drawingRect, bounds.width > 0 else { return }
        let scale = bounds.width / max(1, extent.width)
        guard scale > 0 else { return }
        let area = Area(
            x: drawn.minX / scale,
            y: drawn.minY / scale,
            width: drawn.width / scale,
            height: drawn.height / scale
        )
        desk.act(.reports(.mark(area)))
    }
}

/// A mark's number, beside its note.
private final class MarkBadgeView: MacView {
    private let label = MacLabel("", size: .meta, weight: .semibold, digits: true, color: Palette.nsOnPrimary, lines: 1, alignment: .center)

    init(number: Int) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(width: 16, height: 16)
        layer?.cornerRadius = 8
        addSubview(label)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: centerXAnchor),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
            label.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 4),
            label.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -4),
        ])
        update(number: number)
        applyAppearance()
    }

    func update(number: Int) {
        label.stringValue = "\(number)"
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsAccent)
    }
}

/// One part of the screen drawn round: what is wrong there, whether it is
/// blacked out, and its removal.
private final class MarkRowView: MacView {
    private let desk: DeskDoing
    private var mark: MarkLine

    private let badge: MarkBadgeView
    private let noteField: GivenFieldView
    private let hideCheckbox: MacCheckboxView
    private let removeButton: MacButton

    init(number: Int, mark: MarkLine, desk: DeskDoing) {
        self.mark = mark
        self.desk = desk
        self.badge = MarkBadgeView(number: number)
        self.noteField = GivenFieldView(field: .reportMark(mark.id), given: mark.note, prompt: "What’s wrong here?", desk: desk)
        self.hideCheckbox = MacCheckboxView(title: "Black out", isOn: mark.hidden)

        let icon = MacIconView(.x, size: 11, tint: Palette.nsTextSecondary, optical: false)
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(icon)
        icon.center(in: holder)
        self.removeButton = MacButton(label: "Remove", help: "Remove", cornerRadius: Radius.tag, content: holder)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        noteField.setContentHuggingPriority(.defaultLow, for: .horizontal)
        noteField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        hideCheckbox.setContentHuggingPriority(.required, for: .horizontal)
        removeButton.constrainSize(width: 20, height: 20)

        hideCheckbox.onToggle = { [weak self] _ in
            guard let self else { return }
            self.desk.press(self.mark.hide)
        }
        removeButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.mark.remove)
        }

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [badge, noteField, hideCheckbox, removeButton]
        )
        addPinnedSubview(row)
        update(number: number, mark: mark)
    }

    func update(number: Int, mark: MarkLine) {
        self.mark = mark
        badge.update(number: number)
        noteField.update(given: mark.note)
        hideCheckbox.isOn = mark.hidden
        hideCheckbox.isEnabled = mark.hide.ready != nil
        hideCheckbox.toolTip = mark.hide.why.map(ChatWords.why)

        removeButton.isHidden = !mark.remove.shown
        removeButton.isEnabled = mark.remove.ready != nil
        removeButton.toolTip = mark.remove.why.map(ChatWords.why) ?? "Remove"
    }
}
