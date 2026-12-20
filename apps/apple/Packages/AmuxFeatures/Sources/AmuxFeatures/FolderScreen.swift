import AmuxCore
import AmuxDesign
import AmuxWords
import UIKit

/// Whose files a page shows, and what is said of them.
public struct FilesSubject: Equatable, Sendable {
    /// The device they are on.
    public var device: String
    /// An agent's folder rather than a device's own: what it changed is
    /// marked, and lines go into its message.
    public var agent: Bool
    /// The branch the agent's folder is on, said at the top of its
    /// repository.
    public var branch: String?

    public init(device: String, agent: Bool, branch: String? = nil) {
        self.device = device
        self.agent = agent
        self.branch = branch
    }
}

/// What a page of a device's files asks of whoever pushed it.
public enum FilesAction: Equatable, Sendable {
    /// A folder in the one shown, or found by a search.
    case folder(String)
    /// A folder above the page, from its trail.
    case above(String)
    case file(FileLink)
    /// Start an agent in a folder, which is in a repository or is not.
    case newAgent(String, inRepository: Bool)
}

/// One folder on a device. Its rows push the folders and files in it, the
/// trail under the bar goes to the folders above, and the search at the foot
/// looks through all of a repository; outside one it narrows the rows here.
public final class FolderScreenController: AmuxViewController, UICollectionViewDataSource {
    private let files: FilesModel
    /// The folder, as it was asked for: an empty path is the one the files
    /// start at.
    private let path: String
    private let subject: FilesSubject
    private let action: @MainActor (FilesAction) -> Void

    private var words: String
    private var searching: Bool
    /// What the words before these found, until these have an answer.
    private var lastFound: FilesFound?
    private var displayedRows: [FolderListItem] = []
    private var lastRenderedPage: FolderPage?
    private var lastRenderedCategory: UIContentSizeCategory?

    // Subviews
    private lazy var groundView = GroundView(design: design)
    private lazy var trailView = FileTrailView(design: design) { [weak self] crumb in
        self?.action(.above(crumb.path))
    }
    private let refreshControl = UIRefreshControl()
    private lazy var collectionView: UICollectionView = {
        let cv = UICollectionView(frame: .zero, collectionViewLayout: makeLayout())
        cv.translatesAutoresizingMaskIntoConstraints = false
        cv.backgroundColor = .clear
        cv.alwaysBounceVertical = true
        cv.showsVerticalScrollIndicator = false
        cv.dataSource = self
        cv.refreshControl = refreshControl
        cv.register(FolderRowCell.self, forCellWithReuseIdentifier: FolderRowCell.reuseID)
        cv.register(FolderLoadingCell.self, forCellWithReuseIdentifier: FolderLoadingCell.reuseID)
        cv.register(FolderProblemCell.self, forCellWithReuseIdentifier: FolderProblemCell.reuseID)
        cv.register(FolderNoteCell.self, forCellWithReuseIdentifier: FolderNoteCell.reuseID)
        return cv
    }()
    private lazy var foundListView = FilesFoundListView(subject: subject, design: design) { [weak self] act in
        guard let self else { return }
        switch act {
        case .open(let file):
            file.folder ? self.action(.folder(file.path)) : self.action(.file(FileLink(path: file.path)))
        case .line(let file, let line):
            self.action(.file(FileLink(path: file, line: line)))
        case .more(let file):
            self.files.showAllFound(file)
        }
    }
    private lazy var searchBar = SearchBarView(
        prompt: FilesWords.search(repository: repository), identifier: "files.search", design: design)

    // Navigation chrome
    private lazy var navTitleView = NavTitleView(title: "", subtitle: "", identifier: "folder.title", design: design)
    private lazy var moreBarButton: UIBarButtonItem = {
        let item = UIBarButtonItem(image: AmuxIcon.ellipsis.uiImage(size: 22), menu: nil)
        item.tintColor = design.ink.uiColor
        item.accessibilityIdentifier = "folder.more"
        item.accessibilityLabel = String(localized: "More")
        return item
    }()

    private enum FolderListItem {
        case loading
        case problem(FilesProblem)
        case row(FolderRow, showDivider: Bool)
        case note(String)
    }

    /// `searching` opens on the search, with `words` in it.
    public init(
        files: FilesModel,
        path: String,
        subject: FilesSubject,
        searching: Bool = false,
        words: String = "",
        action: @escaping @MainActor (FilesAction) -> Void,
        design: Design = .app
    ) {
        self.files = files
        self.path = path
        self.subject = subject
        self.searching = searching
        self.words = words
        self.action = action
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.backButtonDisplayMode = .minimal
    }

    private var page: FolderPage? { files.folders[path] }
    private var found: FilesFound? { files.found.flatMap { $0.words == words ? $0 : nil } }
    /// Until the device answers, an agent's folder is taken for a
    /// repository's, which it mostly is.
    private var repository: Bool { page?.repository ?? subject.agent }

    private var titleName: String {
        if let page { return page.name == "~" ? FolderWords.home : page.name }
        return path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init)
            ?? (subject.agent ? FilesWords.files : FolderWords.home)
    }

    /// The device, with the branch before it at the top of a repository.
    private var about: String {
        guard let branch = subject.branch, page?.repository == true, page?.crumbs.count == 1 else {
            return subject.device
        }
        return "\(branch) · \(subject.device)"
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        view.addPinnedSubview(groundView)

        navTitleView.accessibilityTraits = [.header]
        navigationItem.titleView = navTitleView
        navigationItem.rightBarButtonItem = moreBarButton

        refreshControl.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            Task {
                await self.files.refresh()
                self.refreshControl.endRefreshing()
            }
        }, for: .valueChanged)

        let topBody = VStackView(spacing: 0, alignment: .fill, arrangedSubviews: [trailView, collectionView])
        trailView.isHidden = true

        view.addSubview(topBody)
        view.addSubview(foundListView)
        view.addSubview(searchBar)
        setContentScrollView(collectionView, for: [.top, .bottom])

        NSLayoutConstraint.activate([
            topBody.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            topBody.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            topBody.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            topBody.bottomAnchor.constraint(equalTo: view.bottomAnchor),

            foundListView.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            foundListView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            foundListView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            foundListView.bottomAnchor.constraint(equalTo: view.bottomAnchor),

            searchBar.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            searchBar.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            searchBar.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])

        searchBar.setSearching(searching, text: words)
        searchBar.onTextChanged = { [weak self] next in
            guard let self else { return }
            self.words = next
            if self.searching { self.search() }
            self.setNeedsUpdateProperties()
        }
        searchBar.onFocusChanged = { [weak self] focused in
            guard let self else { return }
            if focused, !self.searching {
                self.searching = true
                self.search()
                self.setNeedsUpdateProperties()
            }
        }
        searchBar.onClose = { [weak self] in
            self?.closeSearch()
        }

        setNeedsUpdateProperties()
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        if page == nil { files.browse(path) }
        if searching { search() }
        navigationController?.setNavigationBarHidden(searching, animated: animated && !AmuxEnvironment.current.motionDisabled)
    }

    public override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        if searching {
            navigationController?.setNavigationBarHidden(false, animated: animated && !AmuxEnvironment.current.motionDisabled)
        }
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let barHeight = searchBar.bounds.height
        let inset = barHeight + Space.m
        if collectionView.contentInset.bottom != inset {
            collectionView.contentInset.bottom = inset
            collectionView.verticalScrollIndicatorInsets.bottom = barHeight
        }
        foundListView.setBottomInset(inset)
    }

    public override func applyAppearance() {
        super.applyAppearance()
        lastRenderedCategory = nil
        setNeedsUpdateProperties()
    }

    public override func updateProperties() {
        super.updateProperties()
        let currentPage = files.folders[path]
        let currentFound = files.found.flatMap { $0.words == words ? $0 : nil }
        if let currentFound { lastFound = currentFound }

        view.setAmuxReport("folder", value: searching ? "search" : currentPage?.shown ?? "reading")

        // Navigation bar
        let name = titleName
        let subtitle = about
        navTitleView.update(title: name, subtitle: subtitle)
        navTitleView.accessibilityLabel = name
        navTitleView.accessibilityValue = subtitle
        updateMoreMenu(page: currentPage)

        if let nav = navigationController, nav.isNavigationBarHidden != searching {
            nav.setNavigationBarHidden(searching, animated: !AmuxEnvironment.current.motionDisabled)
        }

        // Search bar prompt
        let prompt = FilesWords.search(repository: currentPage?.repository ?? subject.agent)
        if searchBar.field.placeholder != prompt {
            searchBar.field.placeholder = prompt
            searchBar.field.accessibilityLabel = prompt
        }
        searchBar.setSearching(searching)

        // Toggle search results vs folder rows
        foundListView.isHidden = !searching
        collectionView.isHidden = searching
        let crumbs = currentPage?.crumbs ?? []
        trailView.isHidden = searching || crumbs.count <= 1
        if !trailView.isHidden {
            trailView.update(crumbs: crumbs)
        }

        if searching {
            foundListView.update(found: currentFound ?? lastFound, words: words)
        } else {
            updateFolderRows(page: currentPage)
        }
    }

    private func search() {
        files.search(words, from: page?.path ?? path)
    }

    private func closeSearch() {
        searching = false
        words = ""
        lastFound = nil
        searchBar.setSearching(false, text: "")
        files.search(nil)
        setNeedsUpdateProperties()
    }

    private func updateMoreMenu(page: FolderPage?) {
        var actions: [UIMenuElement] = [
            UIAction(
                title: FilesWords.refresh,
                image: AmuxIcon.refreshCw.uiImage(size: 20)
            ) { [weak self] _ in
                guard let self else { return }
                Task { await self.files.refresh() }
            },
        ]
        if let page {
            actions.append(
                UIAction(
                    title: String(localized: "Copy Path"),
                    image: AmuxIcon.copy.uiImage(size: 20)
                ) { _ in
                    UIPasteboard.general.string = page.path
                }
            )
            if !subject.agent {
                actions.append(
                    UIAction(
                        title: FilesWords.newAgentHere,
                        image: AmuxIcon.plus.uiImage(size: 20)
                    ) { [weak self] _ in
                        self?.action(.newAgent(page.path, inRepository: page.repository))
                    }
                )
            }
        }
        moreBarButton.menu = UIMenu(children: actions)
    }

    private func updateFolderRows(page: FolderPage?) {
        let category = traitCollection.preferredContentSizeCategory
        guard page != lastRenderedPage || category != lastRenderedCategory else { return }
        lastRenderedPage = page
        lastRenderedCategory = category

        if let page {
            if page.rows.count == 1, case .problem(let problem) = page.rows[0].of {
                displayedRows = [.problem(problem)]
            } else {
                displayedRows = page.rows.enumerated().map { index, row in
                    switch row.of {
                    case .folder, .file, .other:
                        return .row(row, showDivider: index > 0)
                    case .loading:
                        return .loading
                    case .empty, .cut, .problem:
                        return .note(FilesWords.about(row.of, on: subject.device) ?? "")
                    }
                }
            }
        } else {
            displayedRows = [.loading]
        }
        collectionView.reloadData()
    }

    // MARK: - Collection view

    private func makeLayout() -> UICollectionViewCompositionalLayout {
        let itemSize = NSCollectionLayoutSize(
            widthDimension: .fractionalWidth(1.0),
            heightDimension: .estimated(48)
        )
        let item = NSCollectionLayoutItem(layoutSize: itemSize)
        let group = NSCollectionLayoutGroup.vertical(layoutSize: itemSize, subitems: [item])
        let section = NSCollectionLayoutSection(group: group)
        return UICollectionViewCompositionalLayout(section: section)
    }

    public func collectionView(_ collectionView: UICollectionView, numberOfItemsInSection section: Int) -> Int {
        displayedRows.count
    }

    public func collectionView(
        _ collectionView: UICollectionView, cellForItemAt indexPath: IndexPath
    ) -> UICollectionViewCell {
        switch displayedRows[indexPath.item] {
        case .loading:
            let cell = collectionView.dequeueReusableCell(
                withReuseIdentifier: FolderLoadingCell.reuseID, for: indexPath
            ) as! FolderLoadingCell
            cell.configure(design: design)
            return cell
        case .problem(let problem):
            let cell = collectionView.dequeueReusableCell(
                withReuseIdentifier: FolderProblemCell.reuseID, for: indexPath
            ) as! FolderProblemCell
            cell.configure(problem: problem, device: subject.device, folder: true, design: design)
            return cell
        case .note(let text):
            let cell = collectionView.dequeueReusableCell(
                withReuseIdentifier: FolderNoteCell.reuseID, for: indexPath
            ) as! FolderNoteCell
            cell.configure(text: text, design: design)
            return cell
        case .row(let row, let showDivider):
            let cell = collectionView.dequeueReusableCell(
                withReuseIdentifier: FolderRowCell.reuseID, for: indexPath
            ) as! FolderRowCell
            cell.configure(
                row: row,
                marks: subject.agent,
                showDivider: showDivider,
                design: design,
                onTap: { [weak self] in
                    guard let self else { return }
                    switch row.of {
                    case .folder: self.action(.folder(row.path))
                    case .file: self.action(.file(FileLink(path: row.path)))
                    default: break
                    }
                },
                contextMenu: { [weak self] in
                    self?.contextMenu(for: row)
                }
            )
            return cell
        }
    }

    private func contextMenu(for row: FolderRow) -> UIMenu? {
        switch row.of {
        case .folder:
            var items: [UIMenuElement] = []
            if !subject.agent {
                items.append(UIAction(
                    title: FilesWords.newAgentHere,
                    image: AmuxIcon.plus.uiImage(size: 20)
                ) { [weak self] _ in
                    guard let self else { return }
                    self.action(.newAgent(row.path, inRepository: self.files.isInRepository(row.path) ?? false))
                })
            }
            items.append(UIAction(
                title: String(localized: "Copy Path"),
                image: AmuxIcon.copy.uiImage(size: 20)
            ) { _ in
                UIPasteboard.general.string = row.path
            })
            return UIMenu(children: items)
        case .file:
            return UIMenu(children: [
                UIAction(
                    title: String(localized: "Copy Path"),
                    image: AmuxIcon.copy.uiImage(size: 20)
                ) { _ in
                    UIPasteboard.general.string = row.path
                },
            ])
        default:
            return nil
        }
    }
}

// MARK: - Folder collection cells

private final class FolderRowCell: UICollectionViewCell, UIContextMenuInteractionDelegate {
    static let reuseID = "FolderRowCell"
    private static let indent: CGFloat = 34

    private var design: Design = .app
    private var built = false
    private var iconView: AmuxIconView!
    private var nameLabel: AmuxLabel!
    private var changedDot: UIView!
    private var deltaView: DeltaView!
    private var chevronWrap: UIView!
    private var innerStack: HStackView!
    private var rowButton: AmuxButton!
    private var divider: HairlineView!
    private var menuProvider: (() -> UIMenu?)?

    override init(frame: CGRect) {
        super.init(frame: frame)
        addInteraction(UIContextMenuInteraction(delegate: self))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    private func buildIfNeeded(design: Design) {
        guard !built else { return }
        built = true
        self.design = design

        let icon = AmuxIconView(.file, size: 20, fixed: true, tint: design.inkMuted.uiColor)
        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: Self.indent)
        iconSlot.addSubview(icon)
        NSLayoutConstraint.activate([
            icon.leadingAnchor.constraint(equalTo: iconSlot.leadingAnchor),
            icon.centerYAnchor.constraint(equalTo: iconSlot.centerYAnchor),
        ])
        iconView = icon

        let name = AmuxLabel("", role: .body, ink: design.ink, lines: 1, design: design)
        name.lineBreakMode = .byTruncatingMiddle
        nameLabel = name

        let dot = UIView()
        dot.translatesAutoresizingMaskIntoConstraints = false
        dot.backgroundColor = design.inkFaint.uiColor
        dot.layer.cornerRadius = 3
        dot.constrainSize(width: 6, height: 6)
        dot.accessibilityLabel = String(localized: "Changed inside")
        dot.isHidden = true
        changedDot = dot

        let spacer = UIView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        let nameRow = HStackView(spacing: 8, alignment: .center, arrangedSubviews: [name, dot, spacer])

        let delta = DeltaView(added: 0, removed: 0, role: .detail, design: design)
        delta.isHidden = true
        deltaView = delta

        let middleStack = HStackView(
            spacing: 10,
            alignment: .center,
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .leading,
            accessibilitySpacing: 2,
            arrangedSubviews: [nameRow, delta]
        )

        let chevron = AmuxIconView(.chevronRight, size: 14, tint: design.inkFaint.uiColor)
        let wrap = UIView()
        wrap.translatesAutoresizingMaskIntoConstraints = false
        wrap.addPinnedSubview(chevron, insets: UIEdgeInsets(top: 0, left: 10, bottom: 0, right: 0))
        wrap.isHidden = true
        chevronWrap = wrap

        let inner = HStackView(
            spacing: 0,
            alignment: .center,
            arrangedSubviews: [iconSlot, middleStack, wrap]
        )
        inner.constrainMinSize(height: 48)
        innerStack = inner

        let button = AmuxButton(
            identifier: "folder.row",
            label: "",
            style: .push,
            design: design,
            content: inner
        )
        contentView.addPinnedSubview(button)
        rowButton = button

        let rule = HairlineView(axis: .horizontal, design: design)
        contentView.addSubview(rule)
        NSLayoutConstraint.activate([
            rule.topAnchor.constraint(equalTo: contentView.topAnchor),
            rule.leadingAnchor.constraint(
                equalTo: contentView.leadingAnchor, constant: design.metrics.gutter + Self.indent),
            rule.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
        ])
        divider = rule
    }

    func configure(
        row: FolderRow,
        marks: Bool,
        showDivider: Bool,
        design: Design,
        onTap: @escaping @MainActor () -> Void,
        contextMenu: @escaping () -> UIMenu?
    ) {
        buildIfNeeded(design: design)
        menuProvider = contextMenu

        let isFolder: Bool = if case .folder = row.of { true } else { false }
        let isInteractive: Bool = switch row.of {
        case .folder, .file: true
        default: false
        }
        let isPlain: Bool = if case .other = row.of { false } else { !row.ignored }
        let accessible = traitCollection.preferredContentSizeCategory.isAccessibilityCategory
        let vPad = UIFontMetrics(forTextStyle: .body).scaledValue(for: 5, compatibleWith: traitCollection)

        iconView.icon = isFolder ? .folder : .file
        iconView.tintColor = isPlain ? design.inkMuted.uiColor : design.inkFaint.uiColor
        nameLabel.text = row.name
        nameLabel.ink = isPlain ? design.ink : design.inkFaint
        nameLabel.numberOfLines = accessible ? 3 : 1
        changedDot.isHidden = !(marks && row.changedInside)
        if marks, let changed = row.changed {
            deltaView.update(added: changed.added, removed: changed.removed)
        } else {
            deltaView.update(added: 0, removed: 0)
        }
        chevronWrap.isHidden = !isFolder
        innerStack.directionalLayoutMargins = NSDirectionalEdgeInsets(
            top: vPad, leading: design.metrics.gutter,
            bottom: vPad, trailing: design.metrics.gutter)

        rowButton.isUserInteractionEnabled = isInteractive
        rowButton.accessibilityLabel = row.name
        if isInteractive {
            let value: String = switch row.of {
            case .folder: "folder"
            case .file: row.changed.map { ReviewWords.delta($0.added, $0.removed) } ?? "file"
            default: ""
            }
            rowButton.accessibilityIdentifier = "folder.row"
            rowButton.accessibilityTraits = [.button]
            rowButton.accessibilityValue = value
            rowButton.onTap = onTap
        } else {
            rowButton.accessibilityIdentifier = nil
            rowButton.accessibilityTraits = []
            rowButton.accessibilityValue = nil
            rowButton.onTap = nil
        }

        divider.isHidden = !showDivider
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard let menu = menuProvider?() else { return nil }
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { _ in menu }
    }
}

private final class FolderLoadingCell: UICollectionViewCell {
    static let reuseID = "FolderLoadingCell"
    private var loadingView: FilesLoadingView?

    func configure(design: Design) {
        if loadingView == nil {
            let view = FilesLoadingView(design: design)
            contentView.addPinnedSubview(view)
            loadingView = view
        }
    }
}

private final class FolderProblemCell: UICollectionViewCell {
    static let reuseID = "FolderProblemCell"
    private var noteView: FilesProblemNoteView?

    func configure(problem: FilesProblem, device: String, folder: Bool, design: Design) {
        noteView?.removeFromSuperview()
        let view = FilesProblemNoteView(problem: problem, device: device, folder: folder, design: design)
        contentView.addPinnedSubview(view)
        noteView = view
    }
}

private final class FolderNoteCell: UICollectionViewCell {
    static let reuseID = "FolderNoteCell"
    private var label: AmuxLabel?

    func configure(text: String, design: Design) {
        if let label {
            label.text = text
            return
        }
        let next = AmuxLabel(text, role: .body, ink: design.inkMuted, design: design)
        next.accessibilityIdentifier = "folder.note"
        contentView.addPinnedSubview(
            next,
            insets: UIEdgeInsets(
                top: 13, left: design.metrics.gutter,
                bottom: 13, right: design.metrics.gutter)
        )
        label = next
    }
}

// MARK: - Shared files subviews

/// Where a page is, from the folder at the top down: the last is the page
/// itself, and any before it goes there.
final class FileTrailView: AmuxView {
    private let scrollView = UIScrollView()
    private let stack: HStackView
    private let onGo: @MainActor (FileCrumb) -> Void
    private var lastCrumbs: [FileCrumb] = []

    init(design: Design = .app, go: @escaping @MainActor (FileCrumb) -> Void) {
        self.onGo = go
        self.stack = HStackView(
            spacing: 2,
            alignment: .center,
            insets: UIEdgeInsets(
                top: 0, left: design.metrics.gutter - 4,
                bottom: 0, right: design.metrics.gutter - 4)
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = design.ground.uiColor
        maximumContentSizeCategory = .accessibilityLarge

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.alwaysBounceVertical = false
        scrollView.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor),
            stack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.trailingAnchor),
            stack.heightAnchor.constraint(equalTo: scrollView.frameLayoutGuide.heightAnchor),
        ])
        addPinnedSubview(scrollView)
        constrainMinSize(height: 36)
    }

    func update(crumbs: [FileCrumb]) {
        guard crumbs != lastCrumbs else { return }
        lastCrumbs = crumbs
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
        for (index, crumb) in crumbs.enumerated() {
            let isLast = index == crumbs.count - 1
            if index > 0 {
                let chevron = AmuxIconView(.chevronRight, size: 11, tint: design.inkFaint.uiColor)
                stack.addArrangedSubview(chevron)
            }
            let label = AmuxLabel(
                crumb.name, role: .detail, ink: isLast ? design.ink : design.inkMuted,
                lines: 1, design: design)
            let button = AmuxButton(
                identifier: "files.crumb",
                label: crumb.name,
                style: .control,
                design: design
            )
            button.setContent(label, insets: UIEdgeInsets(top: 0, left: 4, bottom: 0, right: 4))
            button.constrainMinSize(height: 36)
            button.isEnabled = !isLast
            button.isUserInteractionEnabled = !isLast
            button.onTap = { [weak self] in self?.onGo(crumb) }
            stack.addArrangedSubview(button)
        }
        setNeedsLayout()
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.scrollView.layoutIfNeeded()
            let maxOffset = max(0, self.scrollView.contentSize.width - self.scrollView.bounds.width)
            if maxOffset > 0 {
                self.scrollView.setContentOffset(CGPoint(x: maxOffset, y: 0), animated: false)
            }
        }
    }
}

/// The device has not answered yet.
final class FilesLoadingView: AmuxView {
    override init(design: Design = .app, frame: CGRect = .zero) {
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        let mark = StateMarkView(state: .working, design: design)
        let label = AmuxLabel(FilesWords.loading, role: .body, ink: design.inkMuted, design: design)
        let row = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(
                top: 13, left: design.metrics.gutter,
                bottom: 13, right: design.metrics.gutter),
            arrangedSubviews: [mark, label, UIView()]
        )
        addPinnedSubview(row)
        isAccessibilityElement = true
        accessibilityIdentifier = "files.loading"
        accessibilityLabel = FilesWords.loading
    }
}

/// Why there is nothing to show, where it would have been.
final class FilesProblemNoteView: AmuxView {
    init(problem: FilesProblem, device: String, folder: Bool, design: Design = .app) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        let words = FilesWords.problem(problem, on: device, folder: folder)
        var views: [UIView] = [
            AmuxLabel(words, role: .bodyEmphasis, ink: design.ink, design: design),
        ]
        if let detail = FilesWords.detail(problem) {
            views.append(AmuxLabel(detail, role: .body, ink: design.inkMuted, design: design))
        }
        let stack = VStackView(
            spacing: 6,
            alignment: .fill,
            insets: UIEdgeInsets(
                top: Space.m, left: design.metrics.gutter,
                bottom: 0, right: design.metrics.gutter),
            arrangedSubviews: views
        )
        addPinnedSubview(stack)
        isAccessibilityElement = true
        accessibilityIdentifier = "files.problem"
        accessibilityLabel = [words, FilesWords.detail(problem)].compactMap { $0 }.joined(separator: ", ")
    }
}

/// What a search found: the files whose names match, then the lines that do
/// under the file each is in. With nothing typed, what the agent changed and
/// what was opened lately.
final class FilesFoundListView: AmuxView {
    enum Act {
        case open(FoundFile)
        case line(String, UInt32)
        /// Every line found in a file, rather than the first few.
        case more(String)
    }

    private enum RowItem: Hashable {
        case heading(id: String, title: String, count: String?)
        case file(section: String, index: Int, file: FoundFile, showRule: Bool)
        case textHeader(path: String, name: String, place: String, total: UInt32)
        case textLine(path: String, line: FoundTextLine)
        case textMore(path: String, more: UInt32)
        case problem(FilesProblem)
        case loading
        case nothing
    }

    private let subject: FilesSubject
    private let onAct: @MainActor (Act) -> Void
    private lazy var collectionView: UICollectionView = {
        let layout = UICollectionViewCompositionalLayout { _, _ in
            let itemSize = NSCollectionLayoutSize(
                widthDimension: .fractionalWidth(1.0),
                heightDimension: .estimated(48)
            )
            let item = NSCollectionLayoutItem(layoutSize: itemSize)
            let group = NSCollectionLayoutGroup.vertical(layoutSize: itemSize, subitems: [item])
            return NSCollectionLayoutSection(group: group)
        }
        let cv = UICollectionView(frame: .zero, collectionViewLayout: layout)
        cv.translatesAutoresizingMaskIntoConstraints = false
        cv.backgroundColor = .clear
        cv.alwaysBounceVertical = true
        cv.showsVerticalScrollIndicator = false
        cv.keyboardDismissMode = .onDrag
        return cv
    }()
    private var dataSource: UICollectionViewDiffableDataSource<Int, RowItem>!
    private var lastRenderedFound: FilesFound?
    private var lastRenderedWords: String?
    private var lastRenderedCategory: UIContentSizeCategory?

    init(subject: FilesSubject, design: Design = .app, act: @escaping @MainActor (Act) -> Void) {
        self.subject = subject
        self.onAct = act
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(collectionView)
        configureDataSource()
    }

    private func configureDataSource() {
        let fileReg = UICollectionView.CellRegistration<FoundFileCell, RowItem> { [weak self] cell, _, item in
            guard let self, case .file(_, _, let file, let showRule) = item else { return }
            cell.configure(file: file, showRule: showRule, design: self.design) { [weak self] in
                self?.onAct(.open(file))
            }
        }
        let lineReg = UICollectionView.CellRegistration<FoundLineCell, RowItem> { [weak self] cell, _, item in
            guard let self, case .textLine(let path, let line) = item else { return }
            cell.configure(line: line, design: self.design) { [weak self] in
                self?.onAct(.line(path, line.line))
            }
        }
        let hostReg = UICollectionView.CellRegistration<FoundHostCell, RowItem> { [weak self] cell, _, item in
            guard let self else { return }
            switch item {
            case .heading(_, let title, let count):
                cell.setContent(ListHeadingView(title: title, count: count, design: self.design))
            case .textHeader(_, let name, let place, let total):
                cell.setContent(self.makeTextHeader(name: name, place: place, total: total))
            case .textMore(let path, let more):
                cell.setContent(self.makeMoreButton(path: path, more: more))
            case .problem(let problem):
                cell.setContent(
                    FilesProblemNoteView(problem: problem, device: self.subject.device, folder: true, design: self.design)
                )
            case .loading:
                cell.setContent(FilesLoadingView(design: self.design))
            case .nothing:
                let nothing = AmuxLabel(FilesWords.nothing, role: .body, ink: self.design.inkMuted, design: self.design)
                nothing.accessibilityIdentifier = "files.nothing"
                let wrap = UIView()
                wrap.translatesAutoresizingMaskIntoConstraints = false
                wrap.addPinnedSubview(
                    nothing,
                    insets: UIEdgeInsets(
                        top: Space.l, left: self.design.metrics.gutter,
                        bottom: 0, right: self.design.metrics.gutter)
                )
                cell.setContent(wrap)
            case .file, .textLine:
                break
            }
        }

        dataSource = UICollectionViewDiffableDataSource<Int, RowItem>(collectionView: collectionView) {
            collectionView, indexPath, item in
            switch item {
            case .file:
                return collectionView.dequeueConfiguredReusableCell(using: fileReg, for: indexPath, item: item)
            case .textLine:
                return collectionView.dequeueConfiguredReusableCell(using: lineReg, for: indexPath, item: item)
            default:
                return collectionView.dequeueConfiguredReusableCell(using: hostReg, for: indexPath, item: item)
            }
        }
    }

    func setBottomInset(_ bottom: CGFloat) {
        if collectionView.contentInset.bottom != bottom {
            collectionView.contentInset.bottom = bottom
            collectionView.verticalScrollIndicatorInsets.bottom = bottom
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        let previousFound = lastRenderedFound
        let previousWords = lastRenderedWords
        lastRenderedCategory = nil
        if let previousWords, previousFound != nil || !previousWords.isEmpty {
            update(found: previousFound, words: previousWords, reloadCells: true)
        }
    }

    func update(found: FilesFound?, words: String, reloadCells: Bool = false) {
        setAmuxReport("files.found", value: found?.words)
        let category = traitCollection.preferredContentSizeCategory
        let categoryChanged = category != lastRenderedCategory
        guard reloadCells || found != lastRenderedFound || words != lastRenderedWords || categoryChanged else {
            return
        }
        let forceReload = reloadCells || (lastRenderedCategory != nil && categoryChanged)
        lastRenderedFound = found
        lastRenderedWords = words
        lastRenderedCategory = category

        var items: [RowItem] = []
        if let found {
            if found.words.isEmpty {
                appendFileSection(id: "changed", title: FilesWords.changed, files: found.files, to: &items)
            } else {
                let more = found.filesTotal > UInt32(found.files.count)
                appendFileSection(
                    id: "files",
                    title: FilesWords.files,
                    files: found.files,
                    count: more ? FilesWords.count(found.filesTotal, more: found.filesMore) : nil,
                    to: &items
                )
            }
            appendFileSection(id: "lately", title: FilesWords.lately, files: found.lately, to: &items)
            if !found.text.isEmpty {
                items.append(.heading(
                    id: "inFiles",
                    title: FilesWords.inFiles,
                    count: FilesWords.count(found.linesTotal, more: found.linesMore)
                ))
                for file in found.text {
                    let total = UInt32(file.lines.count) + file.more
                    items.append(.textHeader(path: file.path, name: file.name, place: file.place, total: total))
                    for line in file.lines {
                        items.append(.textLine(path: file.path, line: line))
                    }
                    if file.more > 0 {
                        items.append(.textMore(path: file.path, more: file.more))
                    }
                }
            }
            if let problem = found.problem {
                items.append(.problem(problem))
            } else if found.searching {
                items.append(.loading)
            } else if !found.words.isEmpty && found.files.isEmpty && found.text.isEmpty {
                items.append(.nothing)
            }
        } else if !words.isEmpty {
            items.append(.loading)
        }

        var snapshot = NSDiffableDataSourceSnapshot<Int, RowItem>()
        snapshot.appendSections([0])
        snapshot.appendItems(items, toSection: 0)
        if forceReload {
            dataSource.applySnapshotUsingReloadData(snapshot)
        } else {
            dataSource.apply(snapshot, animatingDifferences: false)
        }
    }

    private func appendFileSection(
        id: String, title: String, files: [FoundFile], count: String? = nil, to items: inout [RowItem]
    ) {
        guard !files.isEmpty else { return }
        items.append(.heading(id: id, title: title, count: count))
        for (index, file) in files.enumerated() {
            items.append(.file(section: id, index: index, file: file, showRule: index > 0))
        }
    }

    private func makeTextHeader(name: String, place: String, total: UInt32) -> UIView {
        let nameLabel = AmuxLabel(name, role: .detail, ink: design.ink, lines: 1, design: design)
        nameLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        nameLabel.setContentHuggingPriority(.required, for: .horizontal)
        let placeLabel = AmuxLabel(place, role: .caption, ink: design.inkFaint, lines: 1, design: design)
        placeLabel.lineBreakMode = .byTruncatingHead
        let countLabel = AmuxLabel(
            total.formatted(),
            role: .caption, ink: design.inkFaint, monospacedDigits: true, lines: 1, design: design)
        countLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        countLabel.setContentHuggingPriority(.required, for: .horizontal)

        let header = HStackView(
            spacing: 8,
            alignment: .firstBaseline,
            insets: UIEdgeInsets(
                top: 12, left: design.metrics.gutter,
                bottom: 4, right: design.metrics.gutter),
            arrangedSubviews: [nameLabel, placeLabel, countLabel]
        )
        header.isAccessibilityElement = true
        header.accessibilityTraits = [.header]
        header.accessibilityLabel = [name, place, total.formatted()]
            .filter { !$0.isEmpty }.joined(separator: ", ")
        return header
    }

    private func makeMoreButton(path: String, more: UInt32) -> UIView {
        let moreLabel = AmuxLabel(FilesWords.moreFound(more), role: .detail, ink: design.inkMuted, design: design)
        let button = AmuxButton(
            identifier: "files.found.more",
            label: path,
            style: .push,
            design: design
        )
        button.setContent(
            moreLabel,
            insets: UIEdgeInsets(
                top: 8, left: design.metrics.gutter + 44,
                bottom: 8, right: design.metrics.gutter)
        )
        button.constrainMinSize(height: 40)
        button.onTap(owner: self) { view in view.onAct(.more(path)) }
        return button
    }
}

private final class FoundFileCell: UICollectionViewCell {
    private var built = false
    private let nameLabel = UILabel()
    private let placeLabel = UILabel()
    private var deltaView: DeltaView!
    private var chevronView: AmuxIconView!
    private var button: AmuxButton!
    private var rule: HairlineView!

    private func buildIfNeeded(design: Design) {
        guard !built else { return }
        built = true

        nameLabel.translatesAutoresizingMaskIntoConstraints = false
        nameLabel.lineBreakMode = .byTruncatingMiddle
        placeLabel.translatesAutoresizingMaskIntoConstraints = false
        placeLabel.numberOfLines = 1
        placeLabel.lineBreakMode = .byTruncatingMiddle

        let textStack = VStackView(spacing: 1, alignment: .fill, arrangedSubviews: [nameLabel, placeLabel])
        let delta = DeltaView(added: 0, removed: 0, role: .detail, design: design)
        delta.isHidden = true
        deltaView = delta

        let chev = AmuxIconView(.chevronRight, size: 14, tint: design.inkFaint.uiColor)
        chev.isHidden = true
        chevronView = chev

        let inner = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(
                top: 6, left: design.metrics.gutter,
                bottom: 6, right: design.metrics.gutter),
            arrangedSubviews: [textStack, delta, chev]
        )
        let btn = AmuxButton(
            identifier: "files.found.file",
            label: "",
            style: .push,
            design: design,
            content: inner
        )
        btn.constrainMinSize(height: 52)
        contentView.addPinnedSubview(btn)
        button = btn

        let hairline = HairlineView(axis: .horizontal, design: design)
        contentView.addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.topAnchor.constraint(equalTo: contentView.topAnchor),
            hairline.leadingAnchor.constraint(equalTo: contentView.leadingAnchor, constant: design.metrics.gutter),
            hairline.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
        ])
        rule = hairline
    }

    func configure(file: FoundFile, showRule: Bool, design: Design, onTap: @escaping @MainActor () -> Void) {
        buildIfNeeded(design: design)
        let accessible = traitCollection.preferredContentSizeCategory.isAccessibilityCategory
        nameLabel.numberOfLines = accessible ? 3 : 1
        nameLabel.attributedText = LitText.attributed(file.name, role: .body, design: design, traits: traitCollection)

        let hasPlace = !file.place.allSatisfy { $0.text.isEmpty }
        placeLabel.isHidden = !hasPlace
        if hasPlace {
            placeLabel.attributedText = LitText.attributed(
                file.place, role: .caption, ink: design.inkMuted, design: design, traits: traitCollection)
        }
        if let changed = file.changed {
            deltaView.update(added: changed.added, removed: changed.removed)
        } else {
            deltaView.update(added: 0, removed: 0)
        }
        chevronView.isHidden = !file.folder
        button.accessibilityLabel = file.path
        button.onTap = onTap
        rule.isHidden = !showRule
    }
}

private final class FoundLineCell: UICollectionViewCell {
    private var built = false
    private var numberLabel: AmuxLabel!
    private let textLabel = UILabel()
    private var button: AmuxButton!

    private func buildIfNeeded(design: Design) {
        guard !built else { return }
        built = true

        let num = AmuxLabel("", role: .monoSmall, ink: design.inkFaint, lines: 1, alignment: .right, design: design)
        num.constrainMinSize(width: 34)
        num.setContentHuggingPriority(.required, for: .horizontal)
        numberLabel = num

        textLabel.translatesAutoresizingMaskIntoConstraints = false
        textLabel.numberOfLines = 1
        textLabel.lineBreakMode = .byTruncatingTail

        let inner = HStackView(
            spacing: 10,
            alignment: .firstBaseline,
            insets: UIEdgeInsets(
                top: 8, left: design.metrics.gutter,
                bottom: 8, right: design.metrics.gutter),
            arrangedSubviews: [num, textLabel]
        )
        let btn = AmuxButton(
            identifier: "files.found.line",
            label: "",
            style: .push,
            design: design,
            content: inner
        )
        btn.constrainMinSize(height: 40)
        contentView.addPinnedSubview(btn)
        button = btn
    }

    func configure(line: FoundTextLine, design: Design, onTap: @escaping @MainActor () -> Void) {
        buildIfNeeded(design: design)
        numberLabel.text = "\(line.line)"
        textLabel.attributedText = LitText.attributed(line.runs, role: .monoSmall, design: design, traits: traitCollection)
        button.accessibilityLabel = line.runs.map(\.text).joined()
        button.accessibilityValue = "\(line.line)"
        button.onTap = onTap
    }
}

private final class FoundHostCell: UICollectionViewCell {
    func setContent(_ view: UIView) {
        for subview in contentView.subviews { subview.removeFromSuperview() }
        contentView.addPinnedSubview(view)
    }
}
