import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxReview
import AmuxValues
import AmuxWords
import UIKit

/// Everything a review changed, over the page: each folder over its files,
/// and a file opened to the definitions its change touches. Choosing any of
/// them goes there. The search at the bottom looks through the change alone.
public final class ReviewMapSheetController: AmuxViewController {
    private let chat: ChatMirror
    private let id: ChatId
    private let phone: PhoneDoing
    /// The file at the top of the page behind.
    private let reading: String?

    /// Files whose definitions show where they otherwise would not, or the
    /// other way.
    private var turned: Set<String> = []
    private var words = ""
    private var rev: UInt64?
    private var searching = false
    private var focused = false
    private var didScrollToReading = false
    private struct RenderState: Equatable {
        let hasQuery: Bool
        let category: UIContentSizeCategory
        let found: ReviewFound?
        let mapFiles: [ReviewMapFile]
        let turned: Set<String>
    }
    private var lastRenderState: RenderState?
    private var needsReloadData = false

    private enum ListItem: Hashable {
        case folder(index: Int, path: String)
        case file(ReviewMapFile, open: Bool?)
        case definition(path: String, ReviewOutlineEntry)
        case nothing
        case heading(id: String, title: String, count: String?)
        case foundFile(ReviewFoundFile)
        case foundDefinition(ReviewFoundDefinition)
        case foundLinePath(index: Int, path: String)
        case foundLine(index: Int, ReviewFoundLine)
    }

    private lazy var groundView = GroundView(design: design)
    private lazy var collectionView: UICollectionView = {
        let layout = UICollectionViewCompositionalLayout { _, _ in
            let itemSize = NSCollectionLayoutSize(
                widthDimension: .fractionalWidth(1.0),
                heightDimension: .estimated(46)
            )
            let item = NSCollectionLayoutItem(layoutSize: itemSize)
            let group = NSCollectionLayoutGroup.vertical(layoutSize: itemSize, subitems: [item])
            return NSCollectionLayoutSection(group: group)
        }
        let cv = UICollectionView(frame: .zero, collectionViewLayout: layout)
        cv.translatesAutoresizingMaskIntoConstraints = false
        cv.backgroundColor = .clear
        cv.alwaysBounceVertical = true
        cv.keyboardDismissMode = .onDrag
        return cv
    }()
    private var dataSource: UICollectionViewDiffableDataSource<Int, ListItem>!
    private lazy var searchBar = SearchBarView(
        prompt: ChatWords.reviewSearch, identifier: "review.map.search", design: design)
    private lazy var titleLabel = AmuxLabel(
        String(localized: "Changes"), role: .bodyEmphasis, ink: design.ink,
        lines: 1, alignment: .center, design: design)
    private lazy var subtitleLabel = AmuxLabel(
        "", role: .caption, ink: design.inkMuted, monospacedDigits: true,
        lines: 1, alignment: .center, design: design)
    private var readingItem: ListItem?

    public init(
        chat: ChatMirror,
        id: ChatId,
        phone: PhoneDoing,
        reading: String?,
        design: Design = .app
    ) {
        self.chat = chat
        self.id = id
        self.phone = phone
        self.reading = reading
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
    }

    private var hasQuery: Bool { !words.trimmingCharacters(in: .whitespaces).isEmpty }

    public override func viewDidLoad() {
        super.viewDidLoad()
        sheetPresentationController?.prefersGrabberVisible = false

        view.addPinnedSubview(groundView)
        setupNavigation()
        setupHierarchy()
        applyAppearance()
        setNeedsUpdateProperties()
    }

    public override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if !didScrollToReading, !hasQuery, let readingItem,
           let indexPath = dataSource.indexPath(for: readingItem)
        {
            didScrollToReading = true
            collectionView.scrollToItem(at: indexPath, at: .centeredVertically, animated: false)
        }
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let barHeight = searchBar.bounds.height
        if collectionView.contentInset.bottom != barHeight + Space.m {
            collectionView.contentInset.bottom = barHeight + Space.m
            collectionView.verticalScrollIndicatorInsets.bottom = barHeight
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        let appearance = UINavigationBarAppearance()
        appearance.configureWithOpaqueBackground()
        appearance.backgroundColor = design.ground.uiColor
        appearance.shadowColor = nil
        navigationItem.standardAppearance = appearance
        navigationItem.scrollEdgeAppearance = appearance
        navigationItem.compactAppearance = appearance
        lastRenderState = nil
        needsReloadData = true
        setNeedsUpdateProperties()
    }

    private func setupNavigation() {
        let titleStack = VStackView(spacing: 0, alignment: .center, arrangedSubviews: [titleLabel, subtitleLabel])
        titleStack.maximumContentSizeCategory = .extraLarge
        titleStack.isAccessibilityElement = true
        titleStack.accessibilityTraits = [.header]
        navigationItem.titleView = titleStack

        navigationItem.leftBarButtonItem = makeNavIconButton(
            icon: .x,
            identifier: "review.map.close",
            label: String(localized: "Close"),
            design: design
        ) { [weak self] in
            self?.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
        }
    }

    private func setupHierarchy() {
        view.addPinnedSubview(collectionView)
        setContentScrollView(collectionView, for: [.top, .bottom])
        let hostReg = UICollectionView.CellRegistration<ReviewMapHostCell, ListItem> { [weak self] cell, _, item in
            guard let self else { return }
            cell.setContent(self.makeView(for: item))
        }
        dataSource = UICollectionViewDiffableDataSource<Int, ListItem>(collectionView: collectionView) {
            collectionView, indexPath, item in
            collectionView.dequeueConfiguredReusableCell(using: hostReg, for: indexPath, item: item)
        }

        view.addSubview(searchBar)
        NSLayoutConstraint.activate([
            searchBar.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            searchBar.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            searchBar.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])

        searchBar.onTextChanged = { [weak self] next in
            guard let self else { return }
            self.words = next
            self.sendSearchIfNeeded(next)
            self.setNeedsUpdateProperties()
        }
        searchBar.onFocusChanged = { [weak self] isFocused in
            guard let self else { return }
            self.focused = isFocused
            if isFocused { self.searching = true }
            self.searchBar.setSearching(self.searching || self.focused)
        }
        searchBar.onClose = { [weak self] in
            guard let self else { return }
            self.words = ""
            self.searching = false
            self.focused = false
            self.searchBar.setSearching(false, text: "")
            self.sendSearchIfNeeded("")
            self.setNeedsUpdateProperties()
        }
    }

    private func sendSearchIfNeeded(_ now: String) {
        guard let rev, let page = chat.parts.review?.page, now != page.search.words.text else { return }
        phone.act(fieldTyped(field: .reviewSearch(id), words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    public override func updateProperties() {
        super.updateProperties()
        let page = chat.parts.review?.page
        let mapFiles = chat.parts.reviewMap

        if let search = page?.search, search.rev != rev {
            rev = search.rev
            words = search.words.text
            if !words.isEmpty { searching = true }
            searchBar.setSearching(searching || focused, text: words)
        }

        if let header = page?.header {
            let counts = ChatWords.reviewCounts(header)
            subtitleLabel.text = counts
            subtitleLabel.isHidden = false
            navigationItem.titleView?.accessibilityLabel = "\(String(localized: "Changes")), \(counts)"
        } else {
            subtitleLabel.isHidden = true
            navigationItem.titleView?.accessibilityLabel = String(localized: "Changes")
        }

        view.setAmuxReport("review.map", value: hasQuery ? "search" : "map")

        let state = RenderState(
            hasQuery: hasQuery,
            category: traitCollection.preferredContentSizeCategory,
            found: hasQuery ? page?.found : nil,
            mapFiles: hasQuery ? [] : mapFiles,
            turned: hasQuery ? [] : turned
        )
        let categoryChanged = lastRenderState.map { $0.category != state.category } ?? false
        guard state != lastRenderState else { return }
        lastRenderState = state
        let reload = needsReloadData || categoryChanged
        needsReloadData = false

        rebuildContent(page: page, mapFiles: mapFiles, reloadCells: reload)
    }

    private func leave(path: String, row: String?) {
        dismiss(animated: !AmuxEnvironment.current.motionDisabled)
        phone.act(.review(id, .goTo(path: path, row: row)))
    }

    // MARK: - The map & results

    private func opens(_ file: ReviewMapFile) -> Bool { (file.path == reading) != turned.contains(file.path) }

    private func mapItems(from files: [ReviewMapFile]) -> [ListItem] {
        var items: [ListItem] = []
        var folder = ""
        for (index, file) in files.enumerated() {
            let cut = file.path.lastIndex(of: "/")
            let here = cut.map { String(file.path[..<$0]) } ?? ""
            if here != folder {
                folder = here
                if !here.isEmpty { items.append(.folder(index: index, path: here)) }
            }
            let open = file.outline.isEmpty ? nil : opens(file)
            let fileItem: ListItem = .file(file, open: open)
            if file.path == reading { readingItem = fileItem }
            items.append(fileItem)
            if open == true {
                items += file.outline.map { .definition(path: file.path, $0) }
            }
        }
        return items
    }

    private func rebuildContent(page: ReviewPageView?, mapFiles: [ReviewMapFile], reloadCells: Bool = false) {
        readingItem = nil
        let items: [ListItem]
        if hasQuery {
            if let found = page?.found {
                items = resultItems(found)
            } else {
                items = []
            }
        } else {
            items = mapItems(from: mapFiles)
        }
        var snapshot = NSDiffableDataSourceSnapshot<Int, ListItem>()
        snapshot.appendSections([0])
        snapshot.appendItems(items, toSection: 0)
        if reloadCells {
            dataSource.applySnapshotUsingReloadData(snapshot)
        } else {
            dataSource.apply(snapshot, animatingDifferences: false)
        }
    }

    private func makeView(for item: ListItem) -> UIView {
        switch item {
        case .folder(_, let path):
            return makeFolderRow(path)
        case .file(let file, let open):
            return makeFileRow(file, open: open)
        case .definition(let path, let entry):
            return makeDefinitionRow(entry, of: path)
        case .nothing:
            let label = AmuxLabel(ChatWords.reviewNothingFound, role: .body, ink: design.inkMuted, design: design)
            label.accessibilityIdentifier = "review.map.nothing"
            label.accessibilityLabel = ChatWords.reviewNothingFound
            let wrap = UIView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(
                label,
                insets: UIEdgeInsets(
                    top: 18, left: design.metrics.gutter,
                    bottom: 0, right: design.metrics.gutter)
            )
            return wrap
        case .heading(_, let title, let count):
            return ListHeadingView(title: title, count: count, design: design)
        case .foundFile(let file):
            return makeFoundFileRow(file)
        case .foundDefinition(let entry):
            return makeFoundDefinitionRow(entry)
        case .foundLinePath(_, let path):
            let pathLabel = AmuxLabel(path, role: .caption, ink: design.inkFaint, lines: 1, design: design)
            pathLabel.lineBreakMode = .byTruncatingHead
            let wrap = UIView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(
                pathLabel,
                insets: UIEdgeInsets(
                    top: 8, left: design.metrics.gutter,
                    bottom: 0, right: design.metrics.gutter)
            )
            return wrap
        case .foundLine(_, let line):
            return makeFoundLineRow(line)
        }
    }

    private func makeFolderRow(_ path: String) -> UIView {
        let label = AmuxLabel(path, role: .caption, ink: design.inkMuted, lines: 1, design: design)
        label.lineBreakMode = .byTruncatingHead
        label.accessibilityTraits = [.header]
        let wrapper = UIView()
        wrapper.translatesAutoresizingMaskIntoConstraints = false
        wrapper.addPinnedSubview(
            label,
            insets: UIEdgeInsets(
                top: 16, left: design.metrics.gutter,
                bottom: 4, right: design.metrics.gutter)
        )
        return wrapper
    }

    private func makeFileRow(_ file: ReviewMapFile, open: Bool?) -> UIView {
        let name = (file.path as NSString).lastPathComponent
        let here = file.path == reading
        let accessible = traitCollection.preferredContentSizeCategory.isAccessibilityCategory
        let summary = [
            ReviewWords.delta(file.added, file.removed),
            file.comments > 0 ? ChatWords.comments(Int(file.comments)) : nil,
            file.read ? String(localized: "Read") : nil,
        ].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ", ")

        let chevron = AmuxIconView(.chevronRight, size: 16, tint: design.inkFaint.uiColor)
        if open == true {
            chevron.transform = CGAffineTransform(rotationAngle: .pi / 2)
        }
        let chevronSlot = UIView()
        chevronSlot.translatesAutoresizingMaskIntoConstraints = false
        chevronSlot.constrainSize(width: 40, height: 46)
        chevronSlot.addSubview(chevron)
        chevron.center(in: chevronSlot)

        let toggleBtn = AmuxButton(
            identifier: "review.map.open",
            label: file.path,
            style: .control,
            design: design,
            content: chevronSlot
        )
        toggleBtn.enforceMinimumTouchTarget = false
        toggleBtn.constrainSize(width: 40, height: 46)
        toggleBtn.alpha = open == nil ? 0 : 1
        toggleBtn.isEnabled = open != nil
        toggleBtn.isAccessibilityElement = open != nil
        toggleBtn.accessibilityValue = open == true ? "open" : "closed"
        toggleBtn.accessibilityHint = open == true
            ? String(localized: "Hide what changed in it")
            : String(localized: "Show what changed in it")
        toggleBtn.onTap(owner: self) { controller in
            controller.turned.formSymmetricDifference([file.path])
            controller.lastRenderState = nil
            controller.setNeedsUpdateProperties()
        }

        let nameLabel = UILabel()
        nameLabel.translatesAutoresizingMaskIntoConstraints = false
        nameLabel.numberOfLines = accessible ? 3 : 1
        nameLabel.lineBreakMode = .byTruncatingMiddle
        let nameFont = design.uiFont(.body, traits: traitCollection)
        let nameColor = (file.read ? design.inkMuted : design.ink).uiColor
        var nameAttrs: [NSAttributedString.Key: Any] = [
            .font: nameFont,
            .foregroundColor: nameColor,
        ]
        if file.status == .deleted {
            nameAttrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
        }
        nameLabel.attributedText = NSAttributedString(string: name, attributes: nameAttrs)

        var metaViews: [UIView] = []
        if file.read {
            metaViews.append(AmuxIconView(.check, size: 16, tint: design.inkFaint.uiColor))
        }
        if file.comments > 0 {
            let icon = AmuxIconView(.messageSquareText, size: 15, tint: design.accent.uiColor)
            let count = AmuxLabel("\(file.comments)", role: .caption, ink: design.accent, monospacedDigits: true, lines: 1, design: design)
            metaViews.append(HStackView(spacing: 3, alignment: .center, arrangedSubviews: [icon, count]))
        }
        let delta = DeltaView(added: file.added, removed: file.removed, role: .detail, design: design)
        if !delta.isHidden { metaViews.append(delta) }
        let metaRow = HStackView(spacing: 10, alignment: .center, arrangedSubviews: metaViews)
        metaRow.setContentCompressionResistancePriority(.required, for: .horizontal)
        metaRow.setContentHuggingPriority(.required, for: .horizontal)

        let bodyStack = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 8, left: 0, bottom: 8, right: 12),
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .leading,
            accessibilitySpacing: 2,
            arrangedSubviews: metaViews.isEmpty ? [nameLabel] : [nameLabel, metaRow]
        )

        let fileBtn = AmuxButton(
            identifier: "review.map.file",
            label: file.path,
            style: .push,
            design: design,
            content: bodyStack
        )
        fileBtn.constrainMinSize(height: 46)
        fileBtn.accessibilityValue = here ? "reading" : (summary.isEmpty ? nil : summary)
        fileBtn.onTap(owner: self) { controller in
            controller.leave(path: file.path, row: nil)
        }

        let row = HStackView(spacing: 0, alignment: .center, arrangedSubviews: [toggleBtn, fileBtn])
        let card = UIView()
        card.translatesAutoresizingMaskIntoConstraints = false
        if here {
            card.backgroundColor = design.sunken.uiColor
            card.layer.cornerRadius = 12
            card.layer.cornerCurve = .continuous
        }
        card.addPinnedSubview(row)

        let outer = UIView()
        outer.translatesAutoresizingMaskIntoConstraints = false
        outer.addPinnedSubview(card, insets: UIEdgeInsets(top: 0, left: 8, bottom: 0, right: 8))
        return outer
    }

    private func makeDefinitionRow(_ entry: ReviewOutlineEntry, of path: String) -> UIView {
        let label = UILabel()
        label.translatesAutoresizingMaskIntoConstraints = false
        label.numberOfLines = 1
        label.lineBreakMode = .byTruncatingTail
        let font = design.uiFont(.detail, traits: traitCollection)
        let attributed = NSMutableAttributedString()
        if !entry.word.isEmpty {
            attributed.append(NSAttributedString(
                string: entry.word + " ",
                attributes: [.font: font, .foregroundColor: design.inkFaint.uiColor]
            ))
        }
        var nameAttrs: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: design.inkMuted.uiColor,
        ]
        if entry.gone {
            nameAttrs[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
        }
        attributed.append(NSAttributedString(string: entry.name, attributes: nameAttrs))
        label.attributedText = attributed

        let delta = DeltaView(added: entry.added, removed: entry.removed, role: .caption, design: design)
        let row = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 8, left: 48, bottom: 8, right: 20),
            arrangedSubviews: delta.isHidden ? [label] : [label, delta]
        )
        let btn = AmuxButton(
            identifier: "review.map.definition",
            label: entry.name,
            style: .push,
            design: design,
            content: row
        )
        btn.constrainMinSize(height: 40)
        let deltaWords = ReviewWords.delta(entry.added, entry.removed)
        btn.accessibilityValue = deltaWords.isEmpty ? nil : deltaWords
        btn.onTap(owner: self) { controller in
            controller.leave(path: path, row: entry.target)
        }
        return btn
    }

    // MARK: - Search results

    private func resultItems(_ found: ReviewFound) -> [ListItem] {
        if found.files.isEmpty, found.definitions.isEmpty, found.lines.isEmpty {
            return [.nothing]
        }
        var items: [ListItem] = []
        if !found.files.isEmpty {
            items.append(.heading(id: "files", title: ChatWords.reviewFoundFiles, count: nil))
            items += found.files.map { .foundFile($0) }
        }
        if !found.definitions.isEmpty {
            items.append(.heading(id: "definitions", title: ChatWords.reviewFoundDefinitions, count: nil))
            items += found.definitions.map { .foundDefinition($0) }
        }
        if !found.lines.isEmpty {
            items.append(.heading(id: "lines", title: ChatWords.reviewFoundLines, count: "\(found.count)"))
            for (at, line) in found.lines.enumerated() {
                if at == 0 || found.lines[at - 1].path != line.path {
                    items.append(.foundLinePath(index: at, path: line.path))
                }
                items.append(.foundLine(index: at, line))
            }
        }
        return items
    }

    private func makeFoundFileRow(_ file: ReviewFoundFile) -> UIView {
        let nameLabel = UILabel()
        nameLabel.translatesAutoresizingMaskIntoConstraints = false
        nameLabel.numberOfLines = 1
        nameLabel.attributedText = LitText.attributed(file.name, role: .body, design: design, traits: traitCollection)

        let folderLabel = UILabel()
        folderLabel.translatesAutoresizingMaskIntoConstraints = false
        folderLabel.numberOfLines = 1
        folderLabel.lineBreakMode = .byTruncatingHead
        folderLabel.attributedText = LitText.attributed(
            file.folder, role: .caption, ink: design.inkFaint, design: design, traits: traitCollection)

        let wordsStack = VStackView(spacing: 1, alignment: .fill, arrangedSubviews: [nameLabel, folderLabel])
        let delta = DeltaView(added: file.added, removed: file.removed, role: .detail, design: design)
        let content = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 8, left: 0, bottom: 8, right: 0),
            arrangedSubviews: delta.isHidden ? [wordsStack] : [wordsStack, delta]
        )
        return makeResultRow(path: file.path, target: nil, key: "f/\(file.path)", label: file.path, content: content)
    }

    private func makeFoundDefinitionRow(_ entry: ReviewFoundDefinition) -> UIView {
        var headViews: [UIView] = []
        if !entry.word.isEmpty {
            let word = AmuxLabel(entry.word, role: .body, ink: design.inkFaint, lines: 1, design: design)
            word.setContentHuggingPriority(.required, for: .horizontal)
            headViews.append(word)
        }
        let nameLabel = UILabel()
        nameLabel.translatesAutoresizingMaskIntoConstraints = false
        nameLabel.numberOfLines = 1
        nameLabel.attributedText = LitText.attributed(entry.name, role: .body, design: design, traits: traitCollection)
        headViews.append(nameLabel)
        let headRow = HStackView(spacing: 5, alignment: .firstBaseline, arrangedSubviews: headViews)

        let pathLabel = AmuxLabel(entry.path, role: .caption, ink: design.inkFaint, lines: 1, design: design)
        pathLabel.lineBreakMode = .byTruncatingHead

        let wordsStack = VStackView(spacing: 1, alignment: .fill, arrangedSubviews: [headRow, pathLabel])
        let delta = DeltaView(added: entry.added, removed: entry.removed, role: .detail, design: design)
        let content = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 8, left: 0, bottom: 8, right: 0),
            arrangedSubviews: delta.isHidden ? [wordsStack] : [wordsStack, delta]
        )
        return makeResultRow(path: entry.path, target: entry.target, key: entry.target, label: entry.path, content: content)
    }

    private func makeFoundLineRow(_ line: ReviewFoundLine) -> UIView {
        let sign = AmuxLabel(
            line.added ? "+" : "\u{2212}",
            role: .monoSmall,
            ink: line.added ? design.added : design.removed,
            lines: 1,
            design: design
        )
        sign.setContentHuggingPriority(.required, for: .horizontal)
        let textLabel = UILabel()
        textLabel.translatesAutoresizingMaskIntoConstraints = false
        textLabel.numberOfLines = 1
        textLabel.attributedText = LitText.attributed(line.text, role: .monoSmall, design: design, traits: traitCollection)
        let content = HStackView(spacing: 8, alignment: .center, arrangedSubviews: [sign, textLabel])
        content.constrainMinSize(height: 40)
        return makeResultRow(path: line.path, target: line.target, key: line.target, label: line.path, content: content)
    }

    private func makeResultRow(
        path: String, target: String?, key: String, label: String, content: UIView
    ) -> UIView {
        let btn = AmuxButton(
            identifier: "review.map.result",
            label: label,
            style: .push,
            design: design
        )
        btn.setContent(
            content,
            insets: UIEdgeInsets(
                top: 0, left: design.metrics.gutter,
                bottom: 0, right: design.metrics.gutter)
        )
        btn.constrainMinSize(height: 44)
        btn.accessibilityValue = key
        btn.onTap(owner: self) { controller in
            controller.leave(path: path, row: target)
        }
        return btn
    }
}

private final class ReviewMapHostCell: UICollectionViewCell {
    func setContent(_ view: UIView) {
        for subview in contentView.subviews { subview.removeFromSuperview() }
        contentView.addPinnedSubview(view)
    }
}
