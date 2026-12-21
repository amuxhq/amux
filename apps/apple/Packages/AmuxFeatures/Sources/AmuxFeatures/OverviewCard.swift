import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// The overview: the Mac's chat card, on the phone. Where the agent works
/// and what it changed, then what it has under way, each kind under a
/// heading of its own and there only with something in it: its task list,
/// its background jobs and the tool servers it is without, the agents it
/// started, and the terminals open in its folder.
///
/// It stands where the reply box does, as tall as what it says, and scrolls
/// inside itself once that is more than the screen.
public final class OverviewCardView: AmuxView, UIScrollViewDelegate, UIContextMenuInteractionDelegate {
    private var chat: ChatMirror
    private var card: CardView
    private let phone: PhoneDoing
    private var room: CGFloat?
    private let close: @MainActor () -> Void

    private var showsDone = false
    private var showsOver = false
    private var explained: String?
    private var more = false

    private let shadowView = UIView()
    private let cardSurface = UIView()
    private let scrollView = UIScrollView()
    private let rowsStack = VStackView(spacing: 0)
    private let fade = FadeOutView()
    private var scrollHeightConstraint: NSLayoutConstraint!
    private var lastContentWidth: CGFloat = 0
    private var ageLabels: [JobAgeLabel] = []
    private var isActive = true

    private var agentCard: FleetCard? { chat.parts.agent.card }
    private var shells: [AmuxAppCore.TerminalItem] { chat.parts.terminals?.shells ?? [] }
    private var host: String { chat.hostName ?? agentCard?.host ?? "" }

    private var sectionNames: [String] {
        var names: [String] = []
        if card.tasks != nil { names.append("tasks") }
        if !card.servers.isEmpty || !card.jobs.isEmpty { names.append("background") }
        if !card.subagents.isEmpty { names.append("subagents") }
        if !shells.isEmpty { names.append("tools") }
        return names
    }

    public init(
        chat: ChatMirror,
        card: CardView,
        phone: PhoneDoing,
        room: CGFloat? = nil,
        close: @escaping @MainActor () -> Void = {},
        design: Design = .app
    ) {
        self.chat = chat
        self.card = card
        self.phone = phone
        self.room = room
        self.close = close
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear

        shadowView.translatesAutoresizingMaskIntoConstraints = false
        shadowView.backgroundColor = .clear
        shadowView.layer.shadowColor = UIColor.black.cgColor
        shadowView.layer.shadowOpacity = 0.16
        shadowView.layer.shadowRadius = 24
        shadowView.layer.shadowOffset = CGSize(width: 0, height: 12)
        addPinnedSubview(shadowView)

        cardSurface.translatesAutoresizingMaskIntoConstraints = false
        cardSurface.backgroundColor = design.raised.uiColor
        cardSurface.layer.cornerRadius = design.metrics.floatRadius
        cardSurface.layer.cornerCurve = .continuous
        cardSurface.layer.borderWidth = design.metrics.hairline
        cardSurface.clipsToBounds = true
        shadowView.addPinnedSubview(cardSurface)

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.alwaysBounceVertical = false
        scrollView.delegate = self
        cardSurface.addPinnedSubview(fade)
        fade.addPinnedSubview(scrollView)

        scrollHeightConstraint = scrollView.heightAnchor.constraint(equalToConstant: 44)
        scrollHeightConstraint.priority = .defaultHigh
        scrollHeightConstraint.isActive = true

        rowsStack.isLayoutMarginsRelativeArrangement = true
        rowsStack.directionalLayoutMargins = NSDirectionalEdgeInsets(
            top: Space.s, leading: 0, bottom: Space.s, trailing: 0)
        scrollView.addSubview(rowsStack)
        NSLayoutConstraint.activate([
            rowsStack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor),
            rowsStack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor),
            rowsStack.leadingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.leadingAnchor),
            rowsStack.trailingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.trailingAnchor),
            rowsStack.widthAnchor.constraint(equalTo: scrollView.frameLayoutGuide.widthAnchor),
        ])

        updateSurfaceColors()
        rebuild()
    }

    public func update(chat: ChatMirror, card: CardView, room: CGFloat?) {
        let changed = self.chat !== chat || self.card != card || self.room != room
        self.chat = chat
        self.card = card
        self.room = room
        if changed {
            rebuild()
        }
    }

    public func setActive(_ active: Bool) {
        guard isActive != active else { return }
        isActive = active
        for label in ageLabels {
            label.setActive(active)
        }
    }

    private func updateSurfaceColors() {
        cardSurface.backgroundColor = design.raised.uiColor
        cardSurface.layer.borderColor = design.hairline.uiColor.resolvedColor(with: traitCollection).cgColor
    }

    public override func applyAppearance() {
        super.applyAppearance()
        updateSurfaceColors()
        rebuild()
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        shadowView.layer.shadowPath = UIBezierPath(
            roundedRect: bounds, cornerRadius: design.metrics.floatRadius).cgPath
        let width = bounds.width
        if width > 0, abs(width - lastContentWidth) > 0.5 {
            lastContentWidth = width
            updateHeight(forWidth: width)
        }
    }

    public override func systemLayoutSizeFitting(
        _ targetSize: CGSize,
        withHorizontalFittingPriority horizontalFittingPriority: UILayoutPriority,
        verticalFittingPriority: UILayoutPriority
    ) -> CGSize {
        let width = targetSize.width > 0 ? targetSize.width : 346
        let contentH = measuredContentHeight(forWidth: width)
        let cap = min(room ?? .greatestFiniteMagnitude, targetSize.height > 0 ? targetSize.height : .greatestFiniteMagnitude)
        return CGSize(width: width, height: min(contentH, cap))
    }

    private func measuredContentHeight(forWidth width: CGFloat) -> CGFloat {
        let fitted = rowsStack.systemLayoutSizeFitting(
            CGSize(width: width, height: UIView.layoutFittingCompressedSize.height),
            withHorizontalFittingPriority: .required,
            verticalFittingPriority: .fittingSizeLevel
        )
        return ceil(fitted.height)
    }

    private func updateHeight(forWidth width: CGFloat) {
        let contentH = measuredContentHeight(forWidth: width)
        let cap = room ?? .greatestFiniteMagnitude
        let clamped = min(contentH, cap)
        if abs(scrollHeightConstraint.constant - clamped) > 0.5 {
            scrollHeightConstraint.constant = clamped
        }
        scrollView.alwaysBounceVertical = contentH > clamped + 1
        updateMoreState()
    }

    public func scrollViewDidScroll(_ scrollView: UIScrollView) {
        updateMoreState()
    }

    private func updateMoreState() {
        let hasMore = scrollView.contentOffset.y + scrollView.bounds.height < scrollView.contentSize.height - 6
        if hasMore != more {
            more = hasMore
            fade.fades = hasMore
        }
    }

    // MARK: - Rebuild rows

    private func rebuild() {
        for label in ageLabels { label.stop() }
        ageLabels.removeAll(keepingCapacity: true)
        for subview in rowsStack.arrangedSubviews {
            rowsStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }

        setAmuxReport("chat.overview", value: sectionNames.joined(separator: " "))

        rowsStack.addArrangedSubview(makeHeadRow())
        if card.worksIn.reviews { rowsStack.addArrangedSubview(makeChangesRow()) }
        if !card.worksIn.folder.isEmpty, agentCard?.native != true {
            rowsStack.addArrangedSubview(makeFilesRow())
        }
        if let parent = card.parent {
            rowsStack.addArrangedSubview(makeStartedByRow(parent))
        }
        if let tasks = card.tasks {
            addTasksSection(tasks)
        }
        if !card.servers.isEmpty || !card.jobs.isEmpty {
            addBackgroundSection()
        }
        if !card.subagents.isEmpty || !card.over.isEmpty {
            addSubagentsSection()
        }
        if !shells.isEmpty {
            addTerminalsSection()
        }

        let width = bounds.width > 0 ? bounds.width : 346
        updateHeight(forWidth: width)
        setNeedsLayout()
    }

    private var isAccessibilitySize: Bool {
        traitCollection.preferredContentSizeCategory.isAccessibilityCategory
    }

    // MARK: - Where it works

    private var headIcon: AmuxIcon {
        card.worksIn.repository ? .gitBranch : .folder
    }

    private var headName: String {
        if card.worksIn.repository {
            return card.worksIn.branch ?? String(localized: "No branch")
        }
        let folder = (card.worksIn.folder as NSString).lastPathComponent
        return folder.isEmpty ? chat.parts.agent.name : folder
    }

    private var headPlace: String {
        if card.worksIn.repository {
            return ChatWords.workplace(base: card.worksIn.base, place: agentCard?.place ?? "", device: host)
        }
        return ChatWords.workplace(base: nil, place: "", device: host)
    }

    private func makeHeadRow() -> UIView {
        let nameLabel = AmuxLabel(
            headName, role: .bodyEmphasis, ink: design.ink,
            lines: isAccessibilitySize ? 0 : 1, design: design)
        nameLabel.lineBreakMode = .byTruncatingMiddle
        let placeLabel = AmuxLabel(
            headPlace, role: .caption, ink: design.inkMuted,
            lines: isAccessibilitySize ? 0 : 1, design: design)
        placeLabel.lineBreakMode = .byTruncatingTail
        let textStack = VStackView(spacing: 1, alignment: .leading, arrangedSubviews: [nameLabel, placeLabel])
        let row = makeCardRow(icon: headIcon, height: 60, content: textStack)
        row.addInteraction(UIContextMenuInteraction(delegate: self))
        row.isAccessibilityElement = true
        row.accessibilityTraits = [.header]
        row.accessibilityIdentifier = "chat.overview.branch"
        row.accessibilityLabel = headPlace
        row.accessibilityValue = headName
        return row
    }

    public func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
            guard let self else { return UIMenu(children: []) }
            var actions: [UIAction] = []
            if self.card.worksIn.repository, let name = self.card.worksIn.branch {
                actions.append(UIAction(
                    title: String(localized: "Copy Branch"),
                    image: AmuxIcon.copy.uiImage(size: 18)
                ) { [weak self] _ in
                    self?.phone.copy(name)
                })
            }
            if !self.card.worksIn.folder.isEmpty {
                let folder = self.card.worksIn.folder
                actions.append(UIAction(
                    title: String(localized: "Copy Folder Path"),
                    image: AmuxIcon.folder.uiImage(size: 18)
                ) { [weak self] _ in
                    self?.phone.copy(folder)
                })
            }
            return UIMenu(children: actions)
        }
    }

    // MARK: - Changes and lineage

    private func makeChangesRow() -> UIView {
        if let changes = card.worksIn.changes {
            let label = AmuxLabel(
                ChatWords.filesChanged(changes.files), role: .body, ink: design.ink,
                lines: isAccessibilitySize ? 0 : 1, design: design)
            var countViews: [UIView] = []
            if changes.added > 0 {
                let added = AmuxLabel(
                    "+\(changes.added)", role: .detail, ink: design.added,
                    monospacedDigits: true, lines: 1, design: design)
                added.setContentHuggingPriority(.required, for: .horizontal)
                added.setContentCompressionResistancePriority(.required, for: .horizontal)
                countViews.append(added)
            }
            if changes.removed > 0 {
                let removed = AmuxLabel(
                    "\u{2212}\(changes.removed)", role: .detail, ink: design.removed,
                    monospacedDigits: true, lines: 1, design: design)
                removed.setContentHuggingPriority(.required, for: .horizontal)
                removed.setContentCompressionResistancePriority(.required, for: .horizontal)
                countViews.append(removed)
            }
            let countsStack = HStackView(spacing: 6, alignment: .center, arrangedSubviews: countViews)
            let row = makeCardRow(icon: .review, opens: true, content: label, end: countsStack)
            let button = AmuxButton(
                identifier: "chat.overview.changes",
                label: ChatWords.changes(
                    files: Int(changes.files), added: changes.added, removed: changes.removed),
                style: .row(),
                design: design,
                content: row
            )
            button.accessibilityHint = String(localized: "Opens the review")
            button.accessibilityValue = ChatWords.counts(added: changes.added, removed: changes.removed)
            button.setAmuxReport(
                "chat.overview.changes",
                label: ChatWords.filesChanged(changes.files),
                value: ChatWords.counts(added: changes.added, removed: changes.removed))
            let reviewOffer = card.worksIn.review
            button.onTap = { [weak self] in
                self?.close()
                self?.phone.press(reviewOffer)
            }
            return button
        } else {
            let label = AmuxLabel(
                String(localized: "No changes yet"), role: .body, ink: design.inkFaint, design: design)
            let row = makeCardRow(icon: .review, quiet: true, content: label)
            row.isAccessibilityElement = true
            row.accessibilityIdentifier = "chat.overview.changes.none"
            row.accessibilityLabel = String(localized: "No changes yet")
            return row
        }
    }

    private func makeFilesRow() -> UIView {
        let label = AmuxLabel(
            FilesWords.files, role: .body, ink: design.ink,
            lines: isAccessibilitySize ? 0 : 1, design: design)
        let row = makeCardRow(icon: .folder, opens: true, content: label)
        let button = AmuxButton(
            identifier: "chat.overview.files",
            label: FilesWords.files,
            style: .row(),
            design: design,
            content: row
        )
        let chatId = chat.id
        button.onTap = { [weak self] in
            self?.close()
            self?.phone.send(.open(.tool(chatId, .folder(""))))
        }
        return button
    }

    private func makeStartedByRow(_ parent: RelatedAgent) -> UIView {
        let name = named(parent.card)
        let attr = NSMutableAttributedString(
            string: String(localized: "Started by "),
            attributes: [
                .font: design.uiFont(.body, traits: traitCollection),
                .foregroundColor: design.inkMuted.uiColor,
            ])
        attr.append(NSAttributedString(
            string: name,
            attributes: [
                .font: design.uiFont(.body, traits: traitCollection),
                .foregroundColor: design.ink.uiColor,
            ]))
        let label = UILabel()
        label.translatesAutoresizingMaskIntoConstraints = false
        label.attributedText = attr
        label.numberOfLines = isAccessibilitySize ? 0 : 1
        label.lineBreakMode = .byTruncatingTail

        let needsMark: UIView? = waits(parent.card) ? NeedsYouMarkView(design: design) : nil
        let row = makeCardRow(icon: .arrowUpLeft, opens: true, content: label, end: needsMark)
        let button = AmuxButton(
            identifier: "chat.overview.parent",
            label: name,
            style: .row(),
            design: design,
            content: row
        )
        button.accessibilityValue = waits(parent.card) ? "needs-you" : nil
        let goOffer = parent.go
        button.onTap = { [weak self] in
            self?.close()
            self?.phone.press(goOffer)
        }
        return button
    }

    private func waits(_ card: FleetCard) -> Bool {
        card.attention == .needsYou || card.familyAttention == .needsYou
    }

    private func named(_ card: FleetCard) -> String {
        card.name.isEmpty ? String(localized: "New agent") : card.name
    }

    // MARK: - Tasks

    private func addTasksSection(_ tasks: TasksView) {
        let done = tasks.entries.enumerated().filter { $0.element.mark == .done }
        rowsStack.addArrangedSubview(makeHeading(
            String(localized: "Tasks"),
            count: String(localized: "\(Int(tasks.done)) of \(Int(tasks.total))")))

        let barWrapper = UIView()
        barWrapper.translatesAutoresizingMaskIntoConstraints = false
        let bar = TaskBarView(marks: tasks.entries.map(\.mark), design: design)
        barWrapper.addPinnedSubview(
            bar,
            insets: UIEdgeInsets(top: Space.s, left: CardRowMetrics.margin, bottom: Space.xs + 2, right: CardRowMetrics.margin))
        rowsStack.addArrangedSubview(barWrapper)

        if !done.isEmpty {
            rowsStack.addArrangedSubview(makeFoldRow(
                icon: .circleCheck,
                words: String(localized: "\(done.count) done"),
                open: showsDone,
                id: "chat.overview.done"
            ) { [weak self] in
                guard let self else { return }
                Motion.animateStandard {
                    self.showsDone.toggle()
                    self.rebuild()
                }
            })
            if showsDone {
                for item in done {
                    rowsStack.addArrangedSubview(makeTaskRow(item.offset, item.element, current: tasks.current))
                }
            }
        }
        for item in tasks.entries.enumerated() where item.element.mark != .done {
            rowsStack.addArrangedSubview(makeTaskRow(item.offset, item.element, current: tasks.current))
        }
    }

    private func makeTaskRow(_ index: Int, _ task: TaskLine, current: String) -> UIView {
        let now = task.mark == .current
        let words = now && !current.isEmpty ? current : task.subject
        let icon: AmuxIcon = task.mark == .done ? .circleCheck : (now ? .circleDot : .circle)
        let iconView = AmuxIconView(
            icon, size: 20, tint: (now ? design.accent : design.inkFaint).uiColor)
        let iconCol = makeIconColumn(iconView)
        let label = AmuxLabel(
            words, role: .body,
            ink: now ? design.ink : (task.mark == .done ? design.inkFaint : design.inkMuted),
            weight: now ? .medium : .regular,
            lines: 0, design: design)
        let row = HStackView(
            spacing: CardRowMetrics.gap,
            alignment: .top,
            insets: UIEdgeInsets(top: 9, left: CardRowMetrics.margin, bottom: 9, right: CardRowMetrics.margin),
            arrangedSubviews: [iconCol, label]
        )
        row.isAccessibilityElement = true
        row.accessibilityIdentifier = "chat.tasks.\(index)"
        row.accessibilityLabel = words
        row.accessibilityValue = ChatWords.taskMark(task.mark)
        row.setAmuxReport("chat.tasks.\(index)", label: words, value: "\(task.mark)")
        return row
    }

    // MARK: - Background

    private func addBackgroundSection() {
        rowsStack.addArrangedSubview(makeHeading(
            String(localized: "Background"),
            count: card.jobs.isEmpty ? "" : "\(card.jobs.count)"))
        for server in card.servers {
            addServerRows(server)
        }
        for (index, job) in card.jobs.enumerated() {
            rowsStack.addArrangedSubview(makeJobRow(job, index: index))
            if let question = card.stopping, question.job == job.words {
                rowsStack.addArrangedSubview(makeConfirmStopWell(question, words: job.words))
            }
        }
    }

    private func addServerRows(_ server: ServerView) {
        let open = explained == server.name
        let title = ChatWords.failed(server)
        let label = AmuxLabel(
            title, role: .body, ink: server.needsAuth ? design.ink : design.removed,
            lines: isAccessibilitySize ? 0 : 1, design: design)
        let row = makeCardRow(
            icon: server.needsAuth ? .lock : .triangleAlert,
            ink: server.needsAuth ? nil : design.removed.uiColor,
            turn: server.error.isEmpty ? nil : open,
            content: label)
        let id = "chat.overview.server.\(server.name)"
        if server.error.isEmpty {
            row.isAccessibilityElement = true
            row.accessibilityIdentifier = id
            row.accessibilityLabel = title
            rowsStack.addArrangedSubview(row)
        } else {
            let button = AmuxButton(
                identifier: id, label: title, style: .row(), design: design, content: row)
            button.accessibilityHint = String(localized: "Shows what went wrong")
            let name = server.name
            button.onTap = { [weak self] in
                guard let self else { return }
                Motion.animateStandard {
                    self.explained = open ? nil : name
                    self.rebuild()
                }
            }
            rowsStack.addArrangedSubview(button)
            if open {
                let errorView = UITextView()
                errorView.translatesAutoresizingMaskIntoConstraints = false
                errorView.isEditable = false
                errorView.isSelectable = true
                errorView.isScrollEnabled = false
                errorView.backgroundColor = .clear
                errorView.textContainerInset = .zero
                errorView.textContainer.lineFragmentPadding = 0
                errorView.font = design.uiFont(.monoSmall, traits: traitCollection)
                errorView.textColor = design.inkMuted.uiColor
                errorView.text = server.error
                rowsStack.addArrangedSubview(wrapInWell(errorView))
            }
        }
    }

    private func makeJobRow(_ job: JobLine, index: Int) -> UIView {
        let command = job.kind == .shell || job.kind == .unspecified
        let stopTitle = Self.stopJobTitle(job.words)
        let confirming = card.stopping?.job == job.words

        let titleLabel = AmuxLabel(
            ChatWords.firstLine(job.words),
            role: command ? .mono : .body,
            ink: job.stopping ? design.inkFaint : design.ink,
            lines: isAccessibilitySize ? 0 : 1, design: design)

        var endViews: [UIView] = []
        if job.stopping {
            let stopping = AmuxLabel(
                ChatWords.stoppingJob, role: .detail, ink: design.inkFaint, lines: 1, design: design)
            stopping.setContentHuggingPriority(.required, for: .horizontal)
            stopping.setContentCompressionResistancePriority(.required, for: .horizontal)
            endViews.append(stopping)
        } else {
            let age = JobAgeLabel(startedAtMs: job.startedAtMs, index: index, design: design)
            ageLabels.append(age)
            endViews.append(age)
        }
        if job.stop.ready != nil {
            let square = UIView()
            square.translatesAutoresizingMaskIntoConstraints = false
            square.backgroundColor = design.ink.uiColor
            square.layer.cornerRadius = 2.5
            square.layer.cornerCurve = .continuous
            square.constrainSize(width: 11, height: 11)

            let circle = UIView()
            circle.translatesAutoresizingMaskIntoConstraints = false
            circle.backgroundColor = design.ink.uiColor.withAlphaComponent(0.07)
            circle.layer.cornerRadius = 16
            circle.constrainSize(width: 32, height: 32)
            circle.addSubview(square)
            square.center(in: circle)

            let stopBtn = AmuxButton(
                identifier: "chat.overview.job.\(index).stop",
                label: stopTitle,
                style: .control,
                design: design,
                content: circle
            )
            stopBtn.constrainSize(width: 32, height: 32)
            let stopOffer = job.stop
            let keepOffer = card.stopping?.keep
            stopBtn.onTap = { [weak self] in
                guard let self else { return }
                if confirming, let keepOffer {
                    self.phone.press(keepOffer)
                } else {
                    self.phone.press(stopOffer)
                }
            }
            endViews.append(stopBtn)
        }
        let endStack = HStackView(spacing: Space.s, alignment: .center, arrangedSubviews: endViews)
        let row = makeCardRow(
            icon: job.kind == .monitor ? .eye : .terminal,
            content: titleLabel, end: endStack)
        row.setAmuxReport("chat.overview.job.\(index)", label: job.words)

        if let error = job.refused {
            let errLabel = AmuxLabel(
                ChatWords.firstLine(error), role: .caption, ink: design.removed, lines: 0, design: design)
            let errWrap = UIView()
            errWrap.translatesAutoresizingMaskIntoConstraints = false
            errWrap.addPinnedSubview(
                errLabel,
                insets: UIEdgeInsets(
                    top: 0,
                    left: CardRowMetrics.margin + CardRowMetrics.icon + CardRowMetrics.gap,
                    bottom: Space.s,
                    right: CardRowMetrics.margin))
            return VStackView(spacing: 0, arrangedSubviews: [row, errWrap])
        }
        return row
    }

    private static func stopJobTitle(_ words: String) -> String {
        String(localized: "Stop \(ChatWords.firstLine(words))?")
    }

    private func makeConfirmStopWell(_ question: StopQuestion, words: String) -> UIView {
        let title = AmuxLabel(Self.stopJobTitle(words), role: .bodyEmphasis, ink: design.ink, design: design)
        let detail = AmuxLabel(ChatWords.stopJobLeaves, role: .detail, ink: design.inkMuted, design: design)
        let textGroup = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: [title, detail])

        let stopBtn = ActionButton(
            String(localized: "Stop"), kind: .destructive, fill: true,
            identifier: "chat.overview.stop", design: design
        ) { [weak self] in
            self?.phone.press(question.stop)
        }
        let cancelBtn = ActionButton(
            String(localized: "Cancel"), kind: .outline, fill: true,
            identifier: "chat.overview.stop-cancel", design: design
        ) { [weak self] in
            self?.phone.press(question.keep)
        }
        let buttons = ButtonPairView([stopBtn, cancelBtn])
        let inner = VStackView(spacing: 12, arrangedSubviews: [textGroup, buttons])
        return wrapInWell(inner)
    }

    // MARK: - Subagents

    private func addSubagentsSection() {
        rowsStack.addArrangedSubview(makeHeading(
            String(localized: "Subagents"),
            count: card.subagents.isEmpty ? "" : "\(card.subagents.count)"))
        for child in card.subagents {
            rowsStack.addArrangedSubview(makeAgentRow(child, standing: child.standing ?? .running))
        }
        if !card.over.isEmpty {
            rowsStack.addArrangedSubview(makeFoldRow(
                icon: .settled,
                words: String(localized: "\(card.over.count) finished"),
                open: showsOver,
                id: "chat.overview.over"
            ) { [weak self] in
                guard let self else { return }
                Motion.animateStandard {
                    self.showsOver.toggle()
                    self.rebuild()
                }
            })
            if showsOver {
                for child in card.over {
                    rowsStack.addArrangedSubview(makeAgentRow(child, standing: .over))
                }
            }
        }
    }

    private func makeAgentRow(_ child: RelatedAgent, standing: ChildStanding) -> UIView {
        let label = AmuxLabel(
            named(child.card), role: .body,
            ink: standing == .over ? design.inkMuted : design.ink,
            lines: isAccessibilitySize ? 0 : 1, design: design)
        let end: UIView? = switch standing {
        case .waiting: NeedsYouMarkView(design: design)
        case .failed: AmuxIconView(.failed, size: 19, tint: design.removed.uiColor)
        case .away: AmuxIconView(.offline, size: 19, tint: design.inkFaint.uiColor)
        case .running, .over: nil
        }
        let row = makeCardRow(mark: child.card, opens: true, content: label, end: end)
        let id = "chat.family.\(child.card.name)"
        let value = standing == .waiting ? "needs-you" : "\(standing)"
        let button = AmuxButton(
            identifier: id,
            label: "\(named(child.card)), \(ChatWords.childState(child.card))",
            style: .row(),
            design: design,
            content: row
        )
        button.accessibilityValue = value
        button.setAmuxReport(id, label: child.card.name, value: value)
        let goOffer = child.go
        button.onTap = { [weak self] in
            self?.close()
            self?.phone.press(goOffer)
        }
        return button
    }

    // MARK: - Terminals

    private func addTerminalsSection() {
        rowsStack.addArrangedSubview(makeHeading(String(localized: "Terminals"), count: "\(shells.count)"))
        for (index, shell) in shells.enumerated() {
            let isCommand = !shell.command.isEmpty && (shell.state == .running || shell.exitCode != nil)
            let title = isCommand
                ? ChatWords.firstLine(shell.command)
                : (shell.name.isEmpty ? (shell.cwd as NSString).lastPathComponent : shell.name)
            let failed: Bool = switch shell.state {
            case .running: false
            case .prompt: shell.exitCode.map { $0 != 0 } ?? false
            case .exited: (shell.exitCode ?? 0) != 0
            }
            let exited: Bool = switch shell.state {
            case .running: false
            case .prompt: shell.exitCode == 0
            case .exited: (shell.exitCode ?? 0) == 0
            }
            let label = AmuxLabel(
                title, role: isCommand ? .mono : .body, ink: design.ink,
                lines: isAccessibilitySize ? 0 : 1, design: design)
            var end: UIView?
            if failed {
                end = AmuxLabel(String(localized: "failed"), role: .detail, ink: design.removed, lines: 1, design: design)
            } else if exited {
                end = AmuxLabel(String(localized: "exited"), role: .detail, ink: design.inkFaint, lines: 1, design: design)
            }
            let row = makeCardRow(icon: .terminal, opens: true, content: label, end: end)
            let button = AmuxButton(
                identifier: "chat.overview.terminal.\(index)",
                label: title,
                style: .row(),
                design: design,
                content: row
            )
            let showOffer = shell.show
            button.onTap = { [weak self] in
                self?.close()
                self?.phone.press(showOffer)
            }
            rowsStack.addArrangedSubview(button)
        }
    }

    // MARK: - Shared Card Building Blocks

    private func makeFoldRow(
        icon: AmuxIcon, words: String, open: Bool, id: String, toggle: @escaping @MainActor () -> Void
    ) -> UIView {
        let label = AmuxLabel(words, role: .body, ink: design.inkFaint, design: design)
        let row = makeCardRow(icon: icon, quiet: true, turn: open, content: label)
        let button = AmuxButton(
            identifier: id, label: words, style: .row(), design: design, content: row)
        button.accessibilityValue = open ? "open" : "folded"
        button.accessibilityHint = open ? String(localized: "Folds them away") : String(localized: "Shows them")
        button.onTap = toggle
        return button
    }

    private func makeIconColumn(_ view: UIView) -> UIView {
        let scaled = UIFontMetrics(forTextStyle: .body).scaledValue(
            for: CardRowMetrics.icon, compatibleWith: traitCollection)
        let slot = UIView()
        slot.translatesAutoresizingMaskIntoConstraints = false
        slot.widthAnchor.constraint(equalToConstant: scaled).isActive = true
        slot.addSubview(view)
        view.center(in: slot)
        slot.heightAnchor.constraint(greaterThanOrEqualTo: view.heightAnchor).isActive = true
        return slot
    }

    private func makeCardRow(
        icon: AmuxIcon? = nil,
        mark: FleetCard? = nil,
        ink: UIColor? = nil,
        quiet: Bool = false,
        opens: Bool = false,
        turn: Bool? = nil,
        height: CGFloat = 44,
        content: UIView,
        end: UIView? = nil
    ) -> UIView {
        let leadingView: UIView
        if let mark, ProviderMarks.has(mark.provider) {
            let mv = ProviderMarkUIView(
                provider: mark.provider, name: mark.providerName, size: 17,
                ink: design.ink.uiColor, design: design)
            mv.isAccessibilityElement = false
            leadingView = mv
        } else {
            leadingView = AmuxIconView(
                icon ?? .agent, size: 20,
                tint: ink ?? (quiet ? design.inkFaint : design.inkMuted).uiColor)
        }
        let iconCol = makeIconColumn(leadingView)
        content.setContentHuggingPriority(.defaultLow, for: .horizontal)

        var items: [UIView] = [iconCol, content]
        if let end {
            end.setContentHuggingPriority(.required, for: .horizontal)
            end.setContentCompressionResistancePriority(.required, for: .horizontal)
            items.append(end)
        }
        if opens || turn != nil {
            let chev = AmuxIconView(
                turn == nil ? .chevronRight : .chevronDown, size: 16,
                tint: design.inkFaint.uiColor)
            if turn == true {
                chev.transform = CGAffineTransform(rotationAngle: .pi)
            }
            items.append(chev)
        }

        let pad = UIFontMetrics(forTextStyle: .body).scaledValue(for: 5, compatibleWith: traitCollection)
        let row = HStackView(
            spacing: CardRowMetrics.gap,
            alignment: .center,
            insets: UIEdgeInsets(top: pad, left: CardRowMetrics.margin, bottom: pad, right: CardRowMetrics.margin),
            arrangedSubviews: items
        )
        row.constrainMinSize(height: height)
        return row
    }

    private func makeHeading(_ title: String, count: String) -> UIView {
        let hairline = HairlineView(axis: .horizontal, design: design)
        let titleLabel = AmuxLabel(title, role: .caption, ink: design.inkMuted, weight: .medium, lines: 1, design: design)
        let countLabel = AmuxLabel(count, role: .caption, ink: design.inkFaint, monospacedDigits: true, lines: 1, design: design)
        countLabel.setContentHuggingPriority(.required, for: .horizontal)
        let labels = HStackView(spacing: Space.s, alignment: .center, arrangedSubviews: [titleLabel, UIView(), countLabel])

        let container = UIView()
        container.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(hairline)
        container.addSubview(labels)
        NSLayoutConstraint.activate([
            hairline.topAnchor.constraint(equalTo: container.topAnchor, constant: Space.s),
            hairline.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: CardRowMetrics.margin),
            hairline.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -CardRowMetrics.margin),
            labels.topAnchor.constraint(equalTo: hairline.bottomAnchor, constant: 14),
            labels.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: CardRowMetrics.margin),
            labels.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -CardRowMetrics.margin),
            labels.bottomAnchor.constraint(equalTo: container.bottomAnchor, constant: -2),
        ])
        container.isAccessibilityElement = true
        container.accessibilityTraits = [.header]
        container.accessibilityLabel = count.isEmpty ? title : "\(title), \(count)"
        return container
    }

    private func wrapInWell(_ view: UIView) -> UIView {
        let well = UIView()
        well.translatesAutoresizingMaskIntoConstraints = false
        well.backgroundColor = design.ink.uiColor.withAlphaComponent(0.05)
        well.layer.cornerRadius = design.metrics.cardRadius
        well.layer.cornerCurve = .continuous
        well.addPinnedSubview(view, inset: 14)

        let outer = UIView()
        outer.translatesAutoresizingMaskIntoConstraints = false
        outer.addPinnedSubview(well, insets: UIEdgeInsets(top: 0, left: 14, bottom: Space.s, right: 14))
        return outer
    }
}

// MARK: - Card Parts

private enum CardRowMetrics {
    static let margin: CGFloat = 18
    static let icon: CGFloat = 20
    static let gap: CGFloat = 12
}

private final class TaskBarView: AmuxView {
    private let marks: [TaskMark]

    init(marks: [TaskMark], design: Design = .app) {
        self.marks = marks
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        backgroundColor = .clear
        constrainSize(height: 4)
        layer.cornerRadius = 2
        clipsToBounds = true
    }

    override func draw(_ rect: CGRect) {
        guard !marks.isEmpty, let ctx = UIGraphicsGetCurrentContext() else { return }
        let pieces = marks.count <= 24
        let gap: CGFloat = pieces ? 3 : 0
        let totalGap = gap * CGFloat(max(0, marks.count - 1))
        let pieceW = max(0, (rect.width - totalGap) / CGFloat(marks.count))
        let accent = design.accent.uiColor.resolvedColor(with: traitCollection)
        let accentTrack = accent.withAlphaComponent(0.26)
        let hairline = design.hairline.uiColor.resolvedColor(with: traitCollection)
        let corner: CGFloat = pieces ? 2 : 0

        for (index, mark) in marks.enumerated() {
            let x = CGFloat(index) * (pieceW + gap)
            let box = CGRect(x: x, y: 0, width: pieceW, height: rect.height)
            let bg = (mark == .current ? accentTrack : hairline).cgColor
            ctx.saveGState()
            UIBezierPath(roundedRect: box, cornerRadius: corner).addClip()
            ctx.setFillColor(bg)
            ctx.fill(box)
            let fillW: CGFloat = mark == .done ? pieceW : (mark == .current ? pieceW / 2 : 0)
            if fillW > 0 {
                ctx.setFillColor(accent.cgColor)
                ctx.fill(CGRect(x: x, y: 0, width: fillW, height: rect.height))
            }
            ctx.restoreGState()
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        setNeedsDisplay()
    }
}

private final class NeedsYouMarkView: AmuxView {
    init(design: Design = .app) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        isAccessibilityElement = false
        constrainSize(width: 28, height: 28)
        layer.cornerRadius = 14
        backgroundColor = design.accent.uiColor.withAlphaComponent(0.14)
        let icon = AmuxIconView(.needsYou, size: 17, tint: design.accent.uiColor)
        addSubview(icon)
        icon.center(in: self)
    }
}

private final class JobAgeLabel: AmuxView {
    private let startedAtMs: Int64
    private let index: Int
    private let label: AmuxLabel
    private var timerTask: Task<Void, Never>?
    private var isActive = true

    init(startedAtMs: Int64, index: Int, design: Design = .app) {
        self.startedAtMs = startedAtMs
        self.index = index
        self.label = AmuxLabel("", role: .detail, ink: design.inkFaint, monospacedDigits: true, lines: 1, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        label.setContentHuggingPriority(.required, for: .horizontal)
        label.setContentCompressionResistancePriority(.required, for: .horizontal)
        addPinnedSubview(label)
        setAmuxReport("chat.overview.job.\(index).age.volatile")
        refresh()
    }

    deinit {
        timerTask?.cancel()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        syncTimer()
    }

    func setActive(_ active: Bool) {
        guard isActive != active else { return }
        isActive = active
        if active { refresh() }
        syncTimer()
    }

    func stop() {
        isActive = false
        timerTask?.cancel()
        timerTask = nil
    }

    private func syncTimer() {
        if isActive, window != nil, !AmuxEnvironment.current.photographed {
            guard timerTask == nil else { return }
            timerTask = Task { @MainActor [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(1))
                    guard !Task.isCancelled, let self else { break }
                    self.refresh()
                }
            }
        } else {
            timerTask?.cancel()
            timerTask = nil
        }
    }

    private func refresh() {
        let now = AmuxEnvironment.current.photographedAt ?? Date()
        label.text = ChatWords.ran(since: startedAtMs, now: now)
    }
}

/// Holds the card's scrolling rows and fades their foot while more lie
/// below. The mask is sized in this view's own layout, where its bounds are
/// final: sized from the card's, it was laid out before the rows' view and
/// hid every row of a card shown for the first time. It sits outside the
/// scroll view, whose mask would move with the rows as they scroll.
private final class FadeOutView: UIView {
    var fades = false {
        didSet { if fades != oldValue { setNeedsLayout() } }
    }

    private let gradient = CAGradientLayer()

    override init(frame: CGRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        gradient.startPoint = CGPoint(x: 0.5, y: 0)
        gradient.endPoint = CGPoint(x: 0.5, y: 1)
        layer.mask = gradient
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func layoutSubviews() {
        super.layoutSubviews()
        let h = bounds.height
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        gradient.frame = bounds
        if fades, h > 56 {
            gradient.colors = [UIColor.black.cgColor, UIColor.black.cgColor, UIColor.clear.cgColor]
            gradient.locations = [0, NSNumber(value: Double((h - 56) / h)), 1]
        } else {
            gradient.colors = [UIColor.black.cgColor, UIColor.black.cgColor]
            gradient.locations = [0, 1]
        }
        CATransaction.commit()
    }
}
