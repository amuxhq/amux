import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// The card floating at the top right of a chat: where the agent works and
/// what it changed, then what it has under way, each part under a heading
/// that folds it.
@MainActor
public final class ChatCardView: MacView, WrappedTextHost {
    private var card: CardView
    private var openFolder: Offer
    private let desk: DeskDoing

    private let clipSurface: MacSurfaceView
    private let scrollView = CardScrollView()
    private let rowsStack = MacVStackView(
        spacing: 0,
        alignment: .width,
        insets: NSEdgeInsets(top: 4, left: 4, bottom: 4, right: 4)
    )
    private var heightConstraint: NSLayoutConstraint?
    private var cachedHeightWidth: CGFloat = 0
    private var cachedPreferredHeight: CGFloat?
    private var lastCard: CardView?
    private var lastOpenFolder: Offer?
    private let stoppingAlert = AlertSlot()

    public var onHeightChanged: (@MainActor () -> Void)?

    public init(card: CardView, openFolder: Offer = .hidden, desk: DeskDoing = DeskDoing()) {
        self.card = card
        self.openFolder = openFolder
        self.desk = desk
        self.clipSurface = MacSurfaceView(
            fill: Palette.nsCard,
            border: Palette.nsLine,
            borderWidth: 1,
            cornerRadius: Radius.panel,
            clipsToBounds: true
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.masksToBounds = false
        elevation = .floating

        addPinnedSubview(clipSurface)
        scrollView.setContent(rowsStack)
        clipSurface.addPinnedSubview(scrollView)

        let constraint = heightAnchor.constraint(equalToConstant: 38)
        constraint.priority = .defaultHigh
        constraint.isActive = true
        heightConstraint = constraint

        rebuildRows()
        syncStoppingAlert()
    }

    public func update(card: CardView, openFolder: Offer = .hidden) {
        let changed = card != lastCard || openFolder != lastOpenFolder
        self.card = card
        self.openFolder = openFolder
        if changed {
            rebuildRows()
            syncStoppingAlert()
        }
    }

    public func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        if let cached = cachedPreferredHeight, abs(cachedHeightWidth - width) <= 0.5 {
            return cached
        }
        let measured = max(38, rowsStack.fittingHeight(forWidth: width))
        cachedHeightWidth = width
        cachedPreferredHeight = measured
        return measured
    }

    func wrappedTextChanged() {
        cachedPreferredHeight = nil
        cachedHeightWidth = 0
        needsLayout = true
    }

    public override func layout() {
        super.layout()
        if bounds.width > 1, abs(bounds.width - cachedHeightWidth) > 0.5 {
            refreshPreferredHeight()
        }
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil && isSurfaceActive {
            syncStoppingAlert()
        } else {
            // A sheet left on a window this card no longer shows would answer for a chat that is gone.
            stoppingAlert.dismiss()
        }
    }

    public override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        if active && window != nil {
            syncStoppingAlert()
        } else {
            stoppingAlert.dismiss()
        }
    }

    private func refreshPreferredHeight() {
        let width = bounds.width > 1 ? bounds.width : ChatColumn.card
        cachedPreferredHeight = nil
        let next = preferredHeight(forWidth: width)
        if let heightConstraint, abs(heightConstraint.constant - next) > 0.5 {
            heightConstraint.constant = next
            invalidateIntrinsicContentSize()
            onHeightChanged?()
        }
    }

    public override var intrinsicContentSize: NSSize {
        NSSize(width: NSView.noIntrinsicMetric, height: heightConstraint?.constant ?? 38)
    }

    private func syncStoppingAlert() {
        guard let question = card.stopping else { return stoppingAlert.dismiss() }
        let desk = self.desk
        stoppingAlert.show(
            String(describing: question), on: window,
            title: question.job.map { String(localized: "Stop \($0)?") } ?? String(localized: "Stop this agent?"),
            message: String(localized: "It can’t be had back."),
            style: .warning,
            buttons: [
                .init(title: String(localized: "Stop"), role: .destructive) { desk.press(question.stop) },
                .init(title: String(localized: "Cancel"), role: .cancel) { desk.press(question.keep) },
            ])
    }

    private func rebuildRows() {
        lastCard = card
        lastOpenFolder = openFolder
        var rows = Rows(kept: keptRows)
        rows.add("head", Head(worksIn: card.worksIn, open: openFolder)) { makeHeadRow() }
        if card.worksIn.reviews {
            rows.add("changes", card.worksIn) { makeChangesRow() }
        }
        if let parent = card.parent {
            rows.add("parent", parent) { makeStartedByRow(parent) }
        }
        if let notDone = card.notDone {
            rows.add("not done", notDone) { NotDoneRowView(notDone: notDone, desk: desk) }
        }
        if card.stopAgent.shown {
            rows.add("stop", card.stopAgent) {
                CardRowView(
                    icon: .square,
                    content: [MacLabel("Stop This Agent", size: .body, color: Palette.nsText, lines: 1)],
                    enabled: card.stopAgent.ready != nil,
                    help: card.stopAgent.why.map(ChatWords.why),
                    open: { [desk, offer = card.stopAgent] in desk.press(offer) }
                )
            }
        }

        for (at, line) in card.sections.enumerated() {
            // Under another folded heading and folded too, the two read
            // as one list, with no rule between them.
            let follows = line.folded && at > 0 && card.sections[at - 1].folded
            if !follows {
                rows.add("rule \(line.section)", true) { makeSectionDivider() }
            }
            let current = line.section == .tasks ? card.tasks?.current : nil
            rows.add("section \(line.section)", SectionHead(line: line, count: count(line), current: current)) {
                SectionHeadView(
                    title: Self.title(line.section),
                    count: count(line),
                    urgent: line.urgent,
                    current: current,
                    folded: line.folded,
                    fold: line.fold,
                    desk: desk
                )
            }
            if !line.folded {
                addSection(line.section, to: &rows)
            }
        }
        rows.show(in: rowsStack)
        keptRows = rows.now
        refreshPreferredHeight()
    }

    private var keptRows: [String: Rows.Row] = [:]

    private struct Head: Equatable {
        let worksIn: WorksIn
        let open: Offer
    }

    private struct SectionHead: Equatable {
        let line: SectionLine
        let count: String
        let current: String?
    }

    private struct TaskRow: Equatable {
        let task: TaskLine
        let current: String
    }

    /// The rows as they are to be, taking each one that says the same as
    /// before from those on show: a row made anew loses the pointer over it,
    /// and what it opened.
    private struct Rows {
        struct Row {
            let says: any Equatable
            let view: NSView
        }

        let kept: [String: Row]
        private(set) var now: [String: Row] = [:]
        private var order: [NSView] = []

        init(kept: [String: Row]) { self.kept = kept }

        mutating func add<Says: Equatable>(_ name: String, _ says: Says, make: () -> NSView) {
            // Two servers may go by one name.
            var name = name
            while now[name] != nil { name += "+" }
            let row =
                if let old = kept[name], old.says as? Says == says { old } else { Row(says: says, view: make()) }
            now[name] = row
            order.append(row.view)
        }

        func show(in stack: MacVStackView) {
            let staying = Set(order.map(ObjectIdentifier.init))
            for view in stack.arrangedSubviews where !staying.contains(ObjectIdentifier(view)) {
                stack.removeArrangedSubview(view)
                view.removeFromSuperview()
            }
            for (at, view) in order.enumerated() {
                let shown = stack.arrangedSubviews
                if at >= shown.count || shown[at] !== view { stack.insertArrangedSubview(view, at: at) }
            }
        }
    }

    private func makeSectionDivider() -> NSView {
        let wrap = NSView()
        wrap.translatesAutoresizingMaskIntoConstraints = false
        let line = MacHairlineView(axis: .horizontal, color: Palette.nsLine, thickness: 1)
        wrap.addPinnedSubview(line, insets: NSEdgeInsets(top: 4, left: 8, bottom: 4, right: 8))
        return wrap
    }

    private func addSection(_ section: AmuxAppCore.Section, to rows: inout Rows) {
        switch section {
        case .tasks:
            if let tasks = card.tasks {
                for (at, task) in tasks.entries.enumerated() {
                    rows.add("task \(at)", TaskRow(task: task, current: tasks.current)) {
                        TaskRowView(task: task, current: tasks.current)
                    }
                }
            }
        case .background:
            for server in card.servers {
                rows.add("server \(server.name)", server) { ServerRowView(server: server) }
            }
            for job in card.jobs {
                rows.add("job \(job.startedAtMs) \(job.words)", job) { BackgroundRowView(job: job, desk: desk) }
            }
        case .subagents:
            for subagent in card.subagents {
                rows.add("subagent \(subagent.card.agent)", subagent) {
                    SubagentRowView(subagent: subagent, desk: desk)
                }
            }
            if !card.over.isEmpty {
                rows.add("over", card.over) { OverRowView(over: card.over, desk: desk) }
            }
        }
    }

    private static func title(_ section: AmuxAppCore.Section) -> String {
        switch section {
        case .tasks: "Tasks"
        case .background: "Background"
        case .subagents: "Subagents"
        }
    }

    /// Of tasks, how many of all are done; of the rest, how many lines.
    private func count(_ line: SectionLine) -> String {
        if line.section == .tasks, let tasks = card.tasks { return "\(line.count)/\(tasks.total)" }
        return "\(line.count)"
    }

    // MARK: - The top rows

    private func makeHeadRow() -> NSView {
        var items: [NSView] = []
        if card.worksIn.repository {
            let name = card.worksIn.branch
            items.append(CardIconView(.gitBranch))
            let branchLabel = MacLabel(
                name ?? "No branch",
                size: .body,
                color: name == nil ? Palette.nsTextTertiary : Palette.nsText,
                lines: 1,
                lineBreakMode: .byTruncatingMiddle
            )
            branchLabel.toolTip = name ?? "This folder is at a commit, not on a branch"
            branchLabel.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
            items.append(branchLabel)
            if let base = card.worksIn.base {
                let baseLabel = MacLabel("from \(base)", size: .body, color: Palette.nsTextTertiary, lines: 1)
                baseLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
                items.append(baseLabel)
            }
        } else {
            items.append(CardIconView(.folder))
            let folderLabel = MacLabel(
                folderName, size: .body, color: Palette.nsText, lines: 1, lineBreakMode: .byTruncatingMiddle)
            folderLabel.toolTip = card.worksIn.folder
            folderLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            items.append(folderLabel)
        }
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.constrainMinSize(width: 4)
        items.append(spacer)
        if openFolder.shown {
            items.append(
                EditorButtonView(
                    folder: card.worksIn.folder,
                    branch: card.worksIn.branch,
                    open: openFolder,
                    desk: desk
                ))
        }
        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: items
        )
        row.constrainSize(height: CardRowView.height)
        return row
    }

    private var folderName: String {
        let folder = card.worksIn.folder
        return folder.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? folder
    }

    private func makeChangesRow() -> NSView {
        if let changes = card.worksIn.changes {
            let title = MacLabel(
                changes.files == 1 ? "1 file changed" : "\(changes.files) files changed",
                size: .body, color: Palette.nsText, lines: 1
            )
            title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            let spacer = NSView()
            spacer.translatesAutoresizingMaskIntoConstraints = false
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
            spacer.constrainMinSize(width: 4)

            var counts: [NSView] = []
            if changes.added > 0 {
                let added = MacLabel("+\(changes.added)", size: .body, digits: true, color: Palette.nsAdded, lines: 1)
                added.setContentHuggingPriority(.required, for: .horizontal)
                added.setContentCompressionResistancePriority(.required, for: .horizontal)
                counts.append(added)
            }
            if changes.removed > 0 {
                let removed = MacLabel(
                    "−\(changes.removed)", size: .body, digits: true, color: Palette.nsRemoved, lines: 1)
                removed.setContentHuggingPriority(.required, for: .horizontal)
                removed.setContentCompressionResistancePriority(.required, for: .horizontal)
                counts.append(removed)
            }
            let countsRow = MacHStackView(spacing: 4, alignment: .centerY, arrangedSubviews: counts)
            return CardRowView(
                icon: .review,
                content: [title, spacer, countsRow],
                enabled: card.worksIn.review.ready != nil,
                help: "Review changes",
                open: { [desk, offer = card.worksIn.review] in desk.press(offer) }
            )
        } else {
            let empty = MacLabel("No changes yet", size: .body, color: Palette.nsTextTertiary, lines: 1)
            return CardRowView(icon: .review, content: [empty], open: nil)
        }
    }

    private func makeStartedByRow(_ parent: RelatedAgent) -> NSView {
        let prefix = MacLabel("Started by", size: .body, color: Palette.nsTextSecondary, lines: 1)
        prefix.setContentHuggingPriority(.required, for: .horizontal)
        prefix.setContentCompressionResistancePriority(.required, for: .horizontal)
        let name = MacLabel(
            parent.card.name.isEmpty ? String(localized: "New agent") : parent.card.name,
            size: .body, color: Palette.nsText, lines: 1
        )
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return CardRowView(
            icon: .arrowUpLeft,
            content: [prefix, name],
            enabled: parent.go.ready != nil,
            help: "Open the agent that started it",
            open: { [desk, offer = parent.go] in desk.press(offer) }
        )
    }
}

/// Flipped vertical scroll view for `ChatCardView`.
@MainActor
private final class CardScrollView: NSScrollView {
    private let flippedDocument = FlippedDocument()

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        drawsBackground = false
        borderType = .noBorder
        hasVerticalScroller = true
        hasHorizontalScroller = false
        autohidesScrollers = true
        scrollerStyle = .overlay
        verticalScrollElasticity = .automatic
        documentView = flippedDocument
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    func setContent(_ content: NSView) {
        flippedDocument.addPinnedSubview(content)
        flippedDocument.translatesAutoresizingMaskIntoConstraints = false
        // Gives way to the width the rows are measured at, which the scroll
        // view may not have been given yet.
        let trailing = flippedDocument.trailingAnchor.constraint(equalTo: contentView.trailingAnchor)
        trailing.priority = .init(999)
        NSLayoutConstraint.activate([
            flippedDocument.topAnchor.constraint(equalTo: contentView.topAnchor),
            flippedDocument.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
            trailing,
        ])
    }

    private final class FlippedDocument: NSView {
        override var isFlipped: Bool { true }
    }
}

/// A row's icon, in the column every row's stands in.
@MainActor
private final class CardIconView: MacView {
    init(_ icon: AmuxIcon, size: CGFloat = 14, tint: NSColor = Palette.nsTextSecondary) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: 14, height: size)
        let view = MacIconView(icon, size: size, tint: tint, optical: false)
        addSubview(view)
        view.center(in: self)
    }
}

/// A row of the card: an icon and words, lit under the pointer where it opens
/// something.
@MainActor
private final class CardRowView: MacView {
    static let height: CGFloat = 30

    init(
        icon: AmuxIcon,
        content: [NSView],
        enabled: Bool = true,
        help: String? = nil,
        open: (@MainActor () -> Void)?
    ) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [CardIconView(icon)] + content
        )
        row.constrainSize(height: Self.height)
        if let open {
            let button = MacButton(label: help ?? "", help: help, cornerRadius: Radius.row, content: row)
            button.isEnabled = enabled
            button.onClick = open
            addPinnedSubview(button)
        } else {
            addPinnedSubview(row)
        }
    }
}

/// What was asked of the agent and not done, until put away.
@MainActor
private final class NotDoneRowView: MacView {
    init(notDone: NotDoneView, desk: DeskDoing) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let icon = CardIconView(.triangleAlert, size: 13, tint: Palette.nsCaution)
        let text = MacLabel(Self.words(for: notDone), size: .meta, color: Palette.nsText, lines: 0, lineBreakMode: .byWordWrapping)
        text.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        text.setContentHuggingPriority(.defaultLow, for: .horizontal)

        var actions: [NSView] = []
        if notDone.putAway.shown {
            let closeIcon = MacIconView(.x, size: 11, tint: Palette.nsTextSecondary, optical: false)
            let holder = NSView()
            holder.translatesAutoresizingMaskIntoConstraints = false
            holder.addSubview(closeIcon)
            closeIcon.center(in: holder)
            holder.constrainSize(width: 18, height: 18)
            let button = MacButton(label: "Dismiss", help: "Dismiss", cornerRadius: Radius.row, content: holder)
            button.apply(notDone.putAway, desk: desk, defaultHelp: "Dismiss")
            actions.append(button)
        }
        addPinnedSubview(
            MacNoticeRow(
                mark: icon, words: text, line: text, actions: actions,
                insets: NSEdgeInsets(top: 6, left: 8, bottom: 6, right: 8)))
    }

    private static func words(for notDone: NotDoneView) -> String {
        let asked = switch notDone.asked {
        case .stop: String(localized: "The agent didn’t stop")
        case .set(.model(let model)): String(localized: "The model didn’t change to \(model)")
        case .set(.effort(let effort)): String(localized: "The effort didn’t change to \(effort)")
        case .set: String(localized: "The setting didn’t change")
        }
        guard let detail = notDone.why?.detail, !detail.isEmpty else { return asked }
        return "\(asked): \(detail)"
    }
}

/// A section's heading, which folds it: its name, then at the end what a
/// fold must not hide, the current task, and the count.
@MainActor
private final class SectionHeadView: MacView {
    init(
        title: String,
        count: String,
        urgent: Urgent?,
        current: String?,
        folded: Bool,
        fold: Offer,
        desk: DeskDoing
    ) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let titleLabel = MacLabel(title, size: .meta, weight: .medium, color: Palette.nsTextTertiary, lines: 1)
        titleLabel.setContentHuggingPriority(.required, for: .horizontal)
        titleLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.constrainMinSize(width: 8)

        var items: [NSView] = [titleLabel, spacer]
        if folded {
            if let urgent {
                items.append(Self.urgentIcon(urgent))
            }
            if let current, !current.isEmpty {
                let currentLabel = MacLabel(current, size: .meta, color: Palette.nsTextSecondary, lines: 1)
                currentLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
                items.append(currentLabel)
            }
        }
        let countLabel = MacLabel(count, size: .meta, digits: true, color: Palette.nsTextTertiary, lines: 1)
        countLabel.setContentHuggingPriority(.required, for: .horizontal)
        countLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        items.append(countLabel)

        let chevron = MacIconView(
            folded ? .chevronRight : .chevronDown, size: 11, tint: Palette.nsTextQuaternary, optical: false)
        items.append(chevron)

        let row = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: items
        )
        row.constrainSize(height: 26)
        let label = count.isEmpty ? title : "\(title), \(count)"
        let button = MacButton(label: label, cornerRadius: Radius.row, content: row)
        button.setAccessibilityHelp(folded ? "Shows them" : "Folds them away")
        button.isEnabled = fold.ready != nil
        button.onClick = { desk.press(fold) }
        addPinnedSubview(button)
    }

    private static func urgentIcon(_ urgent: Urgent) -> NSView {
        switch urgent {
        case .waiting:
            let icon = MacIconView(.needsYou, size: 13, tint: Palette.nsYou, optical: false)
            icon.toolTip = "A subagent is waiting on you"
            icon.setAccessibilityElement(true)
            icon.setAccessibilityLabel("A subagent is waiting on you")
            return icon
        case .failed:
            let icon = MacIconView(.failed, size: 13, tint: Palette.nsFailure, optical: false)
            icon.toolTip = "A subagent failed"
            icon.setAccessibilityElement(true)
            icon.setAccessibilityLabel("A subagent failed")
            return icon
        case .server:
            let icon = MacIconView(.triangleAlert, size: 13, tint: Palette.nsFailure, optical: false)
            icon.toolTip = "A tool server failed"
            icon.setAccessibilityElement(true)
            icon.setAccessibilityLabel("A tool server failed")
            return icon
        }
    }
}

/// One of the agent's tasks, wrapping rather than cut: its words are all the
/// row has to say.
@MainActor
private final class TaskRowView: MacView {
    init(task: TaskLine, current: String) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let glyph: AmuxIcon = switch task.mark {
        case .done: .circleCheck
        case .current: .circleDot
        case .todo: .circle
        }
        let iconTint: NSColor =
            task.mark == .current
            ? Palette.nsText
            : task.mark == .done ? Palette.nsTextTertiary : Palette.nsTextQuaternary
        let textTint: NSColor =
            task.mark == .current
            ? Palette.nsText
            : task.mark == .done ? Palette.nsTextTertiary : Palette.nsTextSecondary
        let icon = CardIconView(glyph, size: 14, tint: iconTint)
        let iconWrap = NSView()
        iconWrap.translatesAutoresizingMaskIntoConstraints = false
        iconWrap.addSubview(icon)
        NSLayoutConstraint.activate([
            icon.topAnchor.constraint(equalTo: iconWrap.topAnchor, constant: 1.5),
            icon.leadingAnchor.constraint(equalTo: iconWrap.leadingAnchor),
            icon.trailingAnchor.constraint(equalTo: iconWrap.trailingAnchor),
            icon.bottomAnchor.constraint(lessThanOrEqualTo: iconWrap.bottomAnchor),
        ])
        let words = task.mark == .current && !current.isEmpty ? current : task.subject
        let label = MacLabel(
            words,
            size: .body,
            weight: task.mark == .current ? .medium : .regular,
            color: textTint,
            lines: 0,
            lineBreakMode: .byWordWrapping
        )
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 8,
            alignment: .top,
            insets: NSEdgeInsets(top: 5, left: 8, bottom: 5, right: 8),
            arrangedSubviews: [iconWrap, label]
        )
        addPinnedSubview(row)

        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel(words)
        setAccessibilityValue(task.mark == .done ? "Done" : task.mark == .current ? "Under way" : "To do")
    }
}

/// A command the agent left running, or a watch its provider keeps, and how
/// long it has run; under the pointer, Stop, which ends it alone. Clicked,
/// it goes to the step that started it.
@MainActor
private final class BackgroundRowView: MacView {
    private let job: JobLine
    private let desk: DeskDoing
    private var hovering = false
    private var trackingArea: NSTrackingArea?
    private var timer: Timer?

    private let elapsedLabel = MacLabel("", size: .body, digits: true, color: Palette.nsTextTertiary, lines: 1)
    private let stoppingLabel = MacLabel(ChatWords.stoppingJob, size: .body, color: Palette.nsTextTertiary, lines: 1)
    private let stopButton: MacButton

    init(job: JobLine, desk: DeskDoing) {
        self.job = job
        self.desk = desk
        let stopRow = MacHStackView(
            spacing: 4,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 6),
            arrangedSubviews: [
                MacIconView(.square, size: 10, tint: Palette.nsText, optical: false),
                MacLabel("Stop", size: .meta, color: Palette.nsText, lines: 1),
            ]
        )
        self.stopButton = MacButton(label: "Stop", help: ChatWords.stopJobLeaves, cornerRadius: 6, content: stopRow)
        stopButton.normalFill = Palette.nsWell
        stopButton.hoverFill = Palette.nsPressed
        stopButton.constrainSize(height: 22)
        stopButton.disabledAlpha = 0.4
        stopButton.isEnabled = job.stop.ready != nil
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.row
        layer?.cornerCurve = .continuous

        stopButton.onClick = { desk.press(job.stop) }

        let isCommand = job.kind == .shell || job.kind == .unspecified
        let titleLabel = MacLabel(
            ChatWords.firstLine(job.words),
            size: isCommand ? .small : .body,
            mono: isCommand,
            color: job.stopping ? Palette.nsTextTertiary : Palette.nsText,
            lines: 1
        )
        titleLabel.toolTip = job.words
        titleLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.constrainMinSize(width: 4)

        elapsedLabel.setContentHuggingPriority(.required, for: .horizontal)
        elapsedLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        stoppingLabel.setContentHuggingPriority(.required, for: .horizontal)
        stoppingLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        let topRow = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            arrangedSubviews: [
                CardIconView(job.kind == .monitor ? .eye : .terminal),
                titleLabel,
                spacer,
                stoppingLabel,
                stopButton,
                elapsedLabel,
            ]
        )
        topRow.constrainSize(height: CardRowView.height)

        var rows: [NSView] = [topRow]
        if let refused = job.refused {
            let refusedLabel = MacLabel(
                ChatWords.firstLine(refused), size: .meta, color: Palette.nsFailure, lines: 2)
            refusedLabel.cell?.wraps = true
            let wrap = NSView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(refusedLabel, insets: NSEdgeInsets(top: 0, left: 22, bottom: 6, right: 0))
            rows.append(wrap)
        }
        let stack = MacVStackView(
            spacing: 0,
            alignment: .width,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: rows
        )
        addPinnedSubview(stack)
        syncEndState()
        refreshElapsed()
    }

    isolated deinit {
        timer?.invalidate()
        timer = nil
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil && isSurfaceActive {
            startTimerIfNeeded()
        } else {
            timer?.invalidate()
            timer = nil
        }
    }

    override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        if active && window != nil {
            refreshElapsed()
            startTimerIfNeeded()
        } else {
            timer?.invalidate()
            timer = nil
        }
    }

    private func startTimerIfNeeded() {
        guard !job.stopping, timer == nil else { return }
        timer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.refreshElapsed() }
        }
    }

    private func refreshElapsed() {
        elapsedLabel.stringValue = ChatWords.ran(since: job.startedAtMs, now: Date())
    }

    private func syncEndState() {
        if job.stopping {
            stoppingLabel.isHidden = false
            stopButton.isHidden = true
            elapsedLabel.isHidden = true
        } else if job.stop.shown && hovering {
            stoppingLabel.isHidden = true
            stopButton.isHidden = false
            elapsedLabel.isHidden = true
        } else {
            stoppingLabel.isHidden = true
            stopButton.isHidden = true
            elapsedLabel.isHidden = false
        }
        applyAppearance()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        hovering = true
        syncEndState()
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        hovering = false
        syncEndState()
    }

    override func mouseUp(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        if bounds.contains(point) {
            desk.press(job.show)
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = hovering ? resolvedCGColor(Palette.nsHover) : nil
    }
}

/// A tool server the agent is without, opening what the provider said in a
/// native `NSPopover`.
@MainActor
private final class ServerRowView: MacView {
    private let server: ServerView
    private var popover: NSPopover?

    init(server: ServerView) {
        self.server = server
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let tint = server.needsAuth ? Palette.nsText : Palette.nsFailure
        let icon: NSView = server.needsAuth
            ? CardIconView(.lock)
            : CardIconView(.triangleAlert, size: 14, tint: Palette.nsFailure)
        let title = MacLabel(ChatWords.failed(server), size: .body, color: tint, lines: 1)
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.constrainMinSize(width: 4)

        var items: [NSView] = [icon, title, spacer]
        if !server.error.isEmpty {
            let details = MacLabel("Details", size: .body, color: Palette.nsTextTertiary, lines: 1)
            details.setContentHuggingPriority(.required, for: .horizontal)
            details.setContentCompressionResistancePriority(.required, for: .horizontal)
            items.append(details)
        }
        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: items
        )
        row.constrainSize(height: CardRowView.height)
        let button = MacButton(label: ChatWords.failed(server), cornerRadius: Radius.row, content: row)
        button.isEnabled = !server.error.isEmpty
        button.onClick(owner: self) { view in view.showDetails() }
        addPinnedSubview(button)
    }

    isolated deinit {
        popover?.close()
        popover = nil
    }

    private func showDetails() {
        guard !server.error.isEmpty else { return }
        if let popover, popover.isShown {
            popover.performClose(nil)
            return
        }
        let textView = NSTextView()
        textView.isEditable = false
        textView.isSelectable = true
        textView.drawsBackground = false
        textView.font = Faces.mono(.small)
        textView.textColor = Palette.nsText
        textView.textContainerInset = NSSize(width: 14, height: 14)
        textView.string = server.error
        textView.isHorizontallyResizable = false
        textView.isVerticallyResizable = true
        textView.textContainer?.widthTracksTextView = true
        textView.frame = NSRect(x: 0, y: 0, width: 360, height: 100)
        textView.layoutManager?.ensureLayout(for: textView.textContainer!)
        let used = textView.layoutManager?.usedRect(for: textView.textContainer!).height ?? 60
        let height = min(320, max(48, ceil(used + 28)))

        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 360, height: height))
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.documentView = textView

        let controller = NSViewController()
        controller.view = scroll
        controller.preferredContentSize = NSSize(width: 360, height: height)

        let popover = NSPopover()
        popover.behavior = .transient
        popover.contentViewController = controller
        popover.contentSize = NSSize(width: 360, height: height)
        self.popover = popover
        popover.show(relativeTo: bounds, of: self, preferredEdge: .minX)
    }
}

/// An agent this one started. One simply running carries no mark.
@MainActor
private final class SubagentRowView: MacView {
    init(subagent: RelatedAgent, desk: DeskDoing) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let markBox = NSView()
        markBox.translatesAutoresizingMaskIntoConstraints = false
        markBox.constrainSize(width: 14, height: 14)
        let agentIcon: MacIconView =
            if let glyph = ProviderMark.glyph(subagent.card.provider) {
                MacIconView(glyph, size: 12, tint: Palette.nsText, brand: true, optical: false)
            } else {
                MacIconView(.agent, size: 13, tint: Palette.nsTextSecondary, optical: false)
            }
        markBox.addSubview(agentIcon)
        agentIcon.center(in: markBox)

        let name = subagent.card.name.isEmpty ? String(localized: "New agent") : subagent.card.name
        let title = MacLabel(name, size: .body, color: Palette.nsText, lines: 1)
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.constrainMinSize(width: 4)

        var items: [NSView] = [markBox, title, spacer]
        switch subagent.standing {
        case .waiting:
            items.append(NeedsYouMarkView())
        case .failed:
            items.append(MacIconView(.failed, size: 14, tint: Palette.nsFailure, optical: false))
        case .away:
            items.append(MacIconView(.offline, size: 14, tint: Palette.nsTextTertiary, optical: false))
        case .running, .over, nil:
            break
        }

        let word: String = switch subagent.standing {
        case .waiting: "Waiting on you"
        case .failed: "Failed"
        case .away: "Its device is away"
        case .running, .over, nil: "Running"
        }

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            // The mark is round, so its edge sits further out than a glyph's.
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: subagent.standing == .waiting ? 4 : 8),
            arrangedSubviews: items
        )
        row.constrainSize(height: CardRowView.height)
        let button = MacButton(label: name, help: word, cornerRadius: Radius.row, content: row)
        button.setAccessibilityValue(word)
        button.isEnabled = subagent.go.ready != nil
        button.onClick = { desk.press(subagent.go) }
        addPinnedSubview(button)
    }
}

/// The agents it started that are over, one line between them, each opened
/// from its menu.
@MainActor
private final class OverRowView: MacView {
    init(over: [RelatedAgent], desk: DeskDoing) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let title = over.count == 1 ? "1 finished" : "\(over.count) finished"
        let label = MacLabel(title, size: .body, color: Palette.nsTextSecondary, lines: 1)
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [CardIconView(.circleCheck), label, spacer]
        )
        row.constrainSize(height: CardRowView.height)
        let menuButton = MacMenuButton(label: title, cornerRadius: Radius.row, content: row) {
            let menu = NSMenu()
            for agent in over {
                let name = agent.card.name.isEmpty ? String(localized: "New agent") : agent.card.name
                if let item = desk.menuItem(name, offer: agent.go) {
                    menu.addItem(item)
                }
            }
            return menu.items.isEmpty ? nil : menu
        }
        addPinnedSubview(menuButton)
    }
}

/// The fleet's mark for an agent waiting on the person, in its tinted circle.
@MainActor
final class NeedsYouMarkView: MacView {
    static let size: CGFloat = 22

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: Self.size, height: Self.size)
        layer?.cornerRadius = Self.size / 2
        let icon = MacIconView(.needsYou, size: 14, tint: Palette.nsYou, optical: false)
        addSubview(icon)
        icon.center(in: self)
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsYou.withAlphaComponent(0.14))
    }
}
