import AmuxCore
import AmuxDesign
import AmuxWords
import UIKit

/// What a file's page asks of whoever pushed it.
public struct FileActions {
    /// A file this one links to.
    let open: (FileLink) -> Void
    /// A folder above it, from its trail.
    let folder: (String) -> Void
    /// Names the lines in the agent's message; nil where there is no agent
    /// to write to.
    let addToMessage: ((FilePage, ClosedRange<Int>) -> Void)?
    /// The file in the agent's review, by its path on the device.
    let review: ((FilePage) -> Void)?

    public init(
        open: @escaping (FileLink) -> Void = { _ in },
        folder: @escaping (String) -> Void = { _ in },
        addToMessage: ((FilePage, ClosedRange<Int>) -> Void)? = nil,
        review: ((FilePage) -> Void)? = nil
    ) {
        self.open = open
        self.folder = folder
        self.addToMessage = addToMessage
        self.review = review
    }
}

/// A file on a device, read there when the page opens: code as coloured,
/// numbered lines opened on the one that was named, prose as the chat draws
/// it, a picture as itself. Lines wrap, since a phone has no room to scroll
/// both ways, and two fingers set their size.
///
/// A tap on a line's number picks it and a tap on another stretches to it;
/// the foot then puts them in the agent's message.
public final class FileScreenController: AmuxViewController {
    private let file: OpenFile
    /// What the agent changed in it.
    private var marks: FileMarks?
    private let subject: FilesSubject
    private var actions: FileActions
    private let highlighting: CodeHighlighting

    /// The function or type being read.
    private var scope: String?
    private var didStartRead = false
    private let previewCoordinator = AttachmentPreviewCoordinator()
    private var lastProseSignature: Int?
    private var lastImageDataCount: Int?
    private var lastProblemShown: FilesProblem?

    // Subviews
    private lazy var groundView = GroundView(design: design)
    private lazy var trailView = FileTrailView(design: design) { [weak self] crumb in
        self?.actions.folder(crumb.path)
    }

    // About header (notReadAgain, Preview/Source switcher, cut notice)
    private lazy var aboutStack = VStackView(
        spacing: Space.s,
        alignment: .fill,
        insets: UIEdgeInsets(
            top: Space.s, left: design.metrics.gutter,
            bottom: Space.s, right: design.metrics.gutter)
    )
    private lazy var notReadAgainLabel: AmuxLabel = {
        let label = AmuxLabel("", role: .caption, ink: design.removed, design: design)
        label.accessibilityIdentifier = "file.notReadAgain"
        return label
    }()
    private lazy var sourceSegmented: UISegmentedControl = {
        let control = UISegmentedControl(items: [
            String(localized: "Preview"),
            String(localized: "Source"),
        ])
        control.translatesAutoresizingMaskIntoConstraints = false
        control.accessibilityIdentifier = "file.view"
        control.addAction(UIAction { [weak self, weak control] _ in
            guard let self, let control else { return }
            let showSource = control.selectedSegmentIndex == 1
            self.file.source = showSource
            control.accessibilityValue = showSource ? "source" : "preview"
            self.setNeedsUpdateProperties()
        }, for: .valueChanged)
        return control
    }()
    private lazy var cutLabel: AmuxLabel = {
        let label = AmuxLabel("", role: .caption, ink: design.inkMuted, design: design)
        label.accessibilityIdentifier = "file.cut"
        return label
    }()

    // Content modes
    private let bodyContainer = UIView()
    private lazy var fileTextView: FileTextView = {
        let tv = FileTextView()
        tv.onPinch = { [weak self] _ in self?.setNeedsUpdateProperties() }
        return tv
    }()

    private let proseScrollView = UIScrollView()
    private let proseRefresh = UIRefreshControl()
    private lazy var proseHostView: FileProseHostView = {
        let view = FileProseHostView()
        view.onPinch = { [weak self] _ in self?.setNeedsUpdateProperties() }
        return view
    }()

    private let imageContainer = UIView()
    private let imageView = UIImageView()
    private lazy var imageButton: AmuxButton = {
        let btn = AmuxButton(identifier: "file.image", label: file.name, style: .push, design: design)
        btn.onTap(owner: self) { controller in
            guard case .image(_, let bytes)? = controller.file.page?.body,
                  let url = Self.copied(bytes, name: controller.file.name)
            else { return }
            controller.previewCoordinator.reconcile(
                url: url, from: controller, design: controller.design
            ) {}
        }
        return btn
    }()

    private let otherScrollView = UIScrollView()
    private let otherRefresh = UIRefreshControl()
    private lazy var otherLabel: AmuxLabel = {
        let label = AmuxLabel("", role: .body, ink: design.inkMuted, design: design)
        label.accessibilityIdentifier = "file.other"
        return label
    }()

    private let problemScrollView = UIScrollView()
    private let problemRefresh = UIRefreshControl()
    private let problemHolder = UIView()

    private lazy var loadingView = FilesLoadingView(design: design)

    // Bottom picked bar
    private lazy var pickedBar = PickedBarView(
        identifiers: (lines: "file.picked", clear: "file.unpick", act: "file.add"),
        design: design,
        onClear: { [weak self] in
            self?.file.unpick()
        },
        onAct: { [weak self] in
            guard let self, let lines = self.file.picked, let page = self.file.page else { return }
            if let add = self.actions.addToMessage {
                add(page, lines)
            } else {
                UIPasteboard.general.string = self.file.pickedText
                self.file.unpick()
            }
        }
    )

    // Navigation chrome
    private lazy var navTitleView = NavTitleView(title: file.name, subtitle: "", identifier: "file.title", design: design)
    private lazy var reviewBarButton: UIBarButtonItem = makeNavIconButton(
        icon: .review,
        identifier: "file.review",
        label: FilesWords.showInReview,
        design: design
    ) { [weak self] in
        guard let self, let page = self.file.page else { return }
        self.actions.review?(page)
    }
    private lazy var shareBarButton: UIBarButtonItem = makeNavIconButton(
        icon: .share,
        identifier: "file.share",
        label: String(localized: "Share"),
        design: design
    ) { [weak self] in
        guard let self, let shared = self.shared else { return }
        self.presentShare(shared, barButtonItem: self.shareBarButton)
    }
    private lazy var moreBarButton: UIBarButtonItem = {
        let item = UIBarButtonItem(image: AmuxIcon.ellipsis.uiImage(size: 22), menu: nil)
        item.tintColor = design.ink.uiColor
        item.accessibilityIdentifier = "file.more"
        item.accessibilityLabel = String(localized: "More")
        return item
    }()

    public init(
        file: OpenFile,
        marks: FileMarks? = nil,
        subject: FilesSubject,
        actions: FileActions = FileActions(),
        highlighting: CodeHighlighting = .shared,
        design: Design = .app
    ) {
        self.file = file
        self.marks = marks
        self.subject = subject
        self.actions = actions
        self.highlighting = highlighting
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.backButtonDisplayMode = .minimal
    }

    public func update(marks: FileMarks?, actions: FileActions) {
        self.marks = marks
        self.actions = actions
        if isViewLoaded {
            setNeedsUpdateProperties()
        }
    }

    private var changed: LinesChanged? { marks?.changed.flatMap { $0.isCounted ? $0 : nil } }
    private var reading: String? { file.lines == nil ? nil : scope }
    private var reviews: Bool { changed != nil && actions.review != nil }
    private var shared: SharedFile? { SharedFile(file) }
    private var codeSize: CGFloat {
        CodeSize.drawn(AmuxEnvironment.current.codeSize, traits: traitCollection)
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        view.addPinnedSubview(groundView)

        navTitleView.accessibilityTraits = [.header]
        navigationItem.titleView = navTitleView

        setupHierarchy()

        setNeedsUpdateProperties()
    }

    public override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if !didStartRead, file.page == nil, file.problem == nil {
            didStartRead = true
            Task { [weak self] in
                await self?.file.read()
            }
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        lastProseSignature = nil
        setNeedsUpdateProperties()
    }

    private func setupHierarchy() {
        aboutStack.addArrangedSubview(notReadAgainLabel)
        aboutStack.addArrangedSubview(sourceSegmented)
        aboutStack.addArrangedSubview(cutLabel)
        aboutStack.isHidden = true
        trailView.isHidden = true

        let topStack = VStackView(spacing: 0, alignment: .fill, arrangedSubviews: [trailView, aboutStack])
        bodyContainer.translatesAutoresizingMaskIntoConstraints = false

        // Lines
        fileTextView.isHidden = true
        bodyContainer.addPinnedSubview(fileTextView)

        // Prose
        proseScrollView.translatesAutoresizingMaskIntoConstraints = false
        proseScrollView.alwaysBounceVertical = true
        proseRefresh.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            Task {
                await self.file.read()
                self.proseRefresh.endRefreshing()
            }
        }, for: .valueChanged)
        proseScrollView.refreshControl = proseRefresh
        let proseWrap = UIView()
        proseWrap.translatesAutoresizingMaskIntoConstraints = false
        proseWrap.addPinnedSubview(
            proseHostView,
            insets: UIEdgeInsets(
                top: Space.m, left: design.metrics.gutter,
                bottom: Space.m, right: design.metrics.gutter)
        )
        proseScrollView.addSubview(proseWrap)
        NSLayoutConstraint.activate([
            proseWrap.topAnchor.constraint(equalTo: proseScrollView.contentLayoutGuide.topAnchor),
            proseWrap.bottomAnchor.constraint(equalTo: proseScrollView.contentLayoutGuide.bottomAnchor),
            proseWrap.leadingAnchor.constraint(equalTo: proseScrollView.contentLayoutGuide.leadingAnchor),
            proseWrap.trailingAnchor.constraint(equalTo: proseScrollView.contentLayoutGuide.trailingAnchor),
            proseWrap.widthAnchor.constraint(equalTo: proseScrollView.frameLayoutGuide.widthAnchor),
        ])
        proseScrollView.isHidden = true
        bodyContainer.addPinnedSubview(proseScrollView)

        // Image
        imageContainer.translatesAutoresizingMaskIntoConstraints = false
        imageView.translatesAutoresizingMaskIntoConstraints = false
        imageView.contentMode = .scaleAspectFit
        let gutter = design.metrics.gutter
        imageButton.setContent(
            imageView,
            insets: UIEdgeInsets(top: gutter, left: gutter, bottom: gutter, right: gutter)
        )
        imageContainer.addPinnedSubview(imageButton)
        imageContainer.isHidden = true
        bodyContainer.addPinnedSubview(imageContainer)

        // Other (unshown binary / unsupported)
        otherScrollView.translatesAutoresizingMaskIntoConstraints = false
        otherScrollView.alwaysBounceVertical = true
        otherRefresh.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            Task {
                await self.file.read()
                self.otherRefresh.endRefreshing()
            }
        }, for: .valueChanged)
        otherScrollView.refreshControl = otherRefresh
        let otherWrap = UIView()
        otherWrap.translatesAutoresizingMaskIntoConstraints = false
        otherWrap.addPinnedSubview(
            otherLabel,
            insets: UIEdgeInsets(
                top: Space.m, left: design.metrics.gutter,
                bottom: Space.m, right: design.metrics.gutter)
        )
        otherScrollView.addSubview(otherWrap)
        NSLayoutConstraint.activate([
            otherWrap.topAnchor.constraint(equalTo: otherScrollView.contentLayoutGuide.topAnchor),
            otherWrap.bottomAnchor.constraint(equalTo: otherScrollView.contentLayoutGuide.bottomAnchor),
            otherWrap.leadingAnchor.constraint(equalTo: otherScrollView.contentLayoutGuide.leadingAnchor),
            otherWrap.trailingAnchor.constraint(equalTo: otherScrollView.contentLayoutGuide.trailingAnchor),
            otherWrap.widthAnchor.constraint(equalTo: otherScrollView.frameLayoutGuide.widthAnchor),
        ])
        otherScrollView.isHidden = true
        bodyContainer.addPinnedSubview(otherScrollView)

        // Problem
        problemScrollView.translatesAutoresizingMaskIntoConstraints = false
        problemScrollView.alwaysBounceVertical = true
        problemRefresh.addAction(UIAction { [weak self] _ in
            guard let self else { return }
            Task {
                await self.file.read()
                self.problemRefresh.endRefreshing()
            }
        }, for: .valueChanged)
        problemScrollView.refreshControl = problemRefresh
        problemHolder.translatesAutoresizingMaskIntoConstraints = false
        problemScrollView.addSubview(problemHolder)
        NSLayoutConstraint.activate([
            problemHolder.topAnchor.constraint(equalTo: problemScrollView.contentLayoutGuide.topAnchor),
            problemHolder.bottomAnchor.constraint(equalTo: problemScrollView.contentLayoutGuide.bottomAnchor),
            problemHolder.leadingAnchor.constraint(equalTo: problemScrollView.contentLayoutGuide.leadingAnchor),
            problemHolder.trailingAnchor.constraint(equalTo: problemScrollView.contentLayoutGuide.trailingAnchor),
            problemHolder.widthAnchor.constraint(equalTo: problemScrollView.frameLayoutGuide.widthAnchor),
        ])
        problemScrollView.isHidden = true
        bodyContainer.addPinnedSubview(problemScrollView)

        // Loading
        loadingView.isHidden = true
        bodyContainer.addSubview(loadingView)
        NSLayoutConstraint.activate([
            loadingView.topAnchor.constraint(equalTo: bodyContainer.topAnchor),
            loadingView.leadingAnchor.constraint(equalTo: bodyContainer.leadingAnchor),
            loadingView.trailingAnchor.constraint(equalTo: bodyContainer.trailingAnchor),
        ])

        view.addSubview(topStack)
        view.addSubview(bodyContainer)
        pickedBar.isHidden = true
        view.addSubview(pickedBar)

        NSLayoutConstraint.activate([
            topStack.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            topStack.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            topStack.trailingAnchor.constraint(equalTo: view.trailingAnchor),

            bodyContainer.topAnchor.constraint(equalTo: topStack.bottomAnchor),
            bodyContainer.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            bodyContainer.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            bodyContainer.bottomAnchor.constraint(equalTo: view.bottomAnchor),

            pickedBar.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            pickedBar.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            pickedBar.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
        ])
    }

    public override func updateProperties() {
        super.updateProperties()
        let page = file.page
        let problem = file.problem
        let lines = file.lines
        let prose = file.prose
        let text = file.text
        let hasSource = file.hasSource
        let isSource = file.source
        let picked = file.picked
        let name = file.name

        view.setAmuxReport("file", value: page?.path ?? (problem == nil ? "reading" : "problem"))

        // Navigation bar title & buttons
        updateTitle(name: name)
        updateBarButtons(page: page)

        // Breadcrumb trail
        if let crumbs = page?.crumbs, crumbs.count > 1 {
            trailView.isHidden = false
            trailView.update(crumbs: crumbs)
        } else {
            trailView.isHidden = true
        }

        // About header
        if page != nil {
            let cut = page.flatMap { $0.cut && text != nil ? $0 : nil }
            let showAbout = cut != nil || hasSource || problem != nil
            aboutStack.isHidden = !showAbout
            if let problem {
                notReadAgainLabel.isHidden = false
                notReadAgainLabel.text = FilesWords.notReadAgain(problem, on: subject.device)
            } else {
                notReadAgainLabel.isHidden = true
            }
            sourceSegmented.isHidden = !hasSource
            if hasSource {
                let desired = isSource ? 1 : 0
                if sourceSegmented.selectedSegmentIndex != desired {
                    sourceSegmented.selectedSegmentIndex = desired
                }
                sourceSegmented.accessibilityValue = isSource ? "source" : "preview"
            }
            if let cut {
                cutLabel.isHidden = false
                cutLabel.text = FilesWords.cut(cut)
            } else {
                cutLabel.isHidden = true
            }
        } else {
            aboutStack.isHidden = true
        }

        // Content body
        let size = codeSize
        if page != nil {
            problemScrollView.isHidden = true
            loadingView.isHidden = true
            if let lines {
                fileTextView.isHidden = false
                proseScrollView.isHidden = true
                imageContainer.isHidden = true
                otherScrollView.isHidden = true
                fileTextView.show(
                    text: lines,
                    file: file,
                    marks: marks,
                    picked: picked,
                    size: size,
                    design: design,
                    highlighting: highlighting
                ) { [weak self] nextScope in
                    guard let self, self.scope != nextScope else { return }
                    self.scope = nextScope
                    self.updateTitle(name: self.file.name)
                }
            } else if let prose {
                fileTextView.isHidden = true
                proseScrollView.isHidden = false
                imageContainer.isHidden = true
                otherScrollView.isHidden = true
                var hasher = Hasher()
                hasher.combine(prose.source)
                hasher.combine(size)
                hasher.combine(traitCollection.preferredContentSizeCategory)
                let signature = hasher.finalize()
                if signature != lastProseSignature {
                    lastProseSignature = signature
                    let baseSize = CodeSize.drawn(0, traits: traitCollection)
                    let scale = baseSize > 0 ? size / baseSize : 1
                    proseHostView.configure(
                        markdown: prose,
                        theme: .of(design: design, traits: traitCollection, scale: scale),
                        highlighting: highlighting,
                        size: size,
                        open: actions.open
                    )
                }
            } else if case .image(_, let bytes)? = page?.body {
                let image: UIImage?
                if lastImageDataCount != bytes.count || imageView.image == nil {
                    image = UIImage(data: bytes)
                    if let image {
                        lastImageDataCount = bytes.count
                        imageView.image = image
                    }
                } else {
                    image = imageView.image
                }
                if image != nil {
                    fileTextView.isHidden = true
                    proseScrollView.isHidden = true
                    imageContainer.isHidden = false
                    otherScrollView.isHidden = true
                    imageButton.accessibilityLabel = name
                } else if let page {
                    fileTextView.isHidden = true
                    proseScrollView.isHidden = true
                    imageContainer.isHidden = true
                    otherScrollView.isHidden = false
                    otherLabel.text = FilesWords.notShown(page)
                }
            } else if let page {
                fileTextView.isHidden = true
                proseScrollView.isHidden = true
                imageContainer.isHidden = true
                otherScrollView.isHidden = false
                otherLabel.text = FilesWords.notShown(page)
            }
        } else if let problem {
            fileTextView.isHidden = true
            proseScrollView.isHidden = true
            imageContainer.isHidden = true
            otherScrollView.isHidden = true
            loadingView.isHidden = true
            problemScrollView.isHidden = false
            if lastProblemShown != problem {
                lastProblemShown = problem
                for subview in problemHolder.subviews { subview.removeFromSuperview() }
                let note = FilesProblemNoteView(problem: problem, device: subject.device, folder: false, design: design)
                problemHolder.addPinnedSubview(note)
            }
        } else {
            fileTextView.isHidden = true
            proseScrollView.isHidden = true
            imageContainer.isHidden = true
            otherScrollView.isHidden = true
            problemScrollView.isHidden = true
            loadingView.isHidden = false
        }

        // Bottom picked bar
        if let picked, lines != nil, page != nil {
            pickedBar.isHidden = false
            let actionTitle = actions.addToMessage != nil ? FilesWords.addToMessage : FilesWords.copy
            pickedBar.update(words: FilesWords.lines(picked), action: actionTitle, enabled: true)
        } else {
            pickedBar.isHidden = true
        }
    }

    private func updateTitle(name: String) {
        let subtitleAttributed = NSMutableAttributedString()
        let captionFont = design.uiFont(.caption, traits: traitCollection)
        if let changed {
            subtitleAttributed.append(
                DeltaView.attributed(
                    added: changed.added, removed: changed.removed,
                    role: .caption, design: design, traits: traitCollection)
            )
        }
        let trailingText = reading ?? (changed == nil ? subject.device : nil)
        if let trailingText {
            if subtitleAttributed.length > 0 {
                subtitleAttributed.append(NSAttributedString(string: "  ", attributes: [.font: captionFont]))
            }
            subtitleAttributed.append(NSAttributedString(
                string: trailingText,
                attributes: [.font: captionFont, .foregroundColor: design.inkMuted.uiColor]
            ))
        }
        let valueText = [
            changed.map { ReviewWords.delta($0.added, $0.removed) },
            trailingText,
        ].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " ")

        navTitleView.update(title: name, subtitle: valueText, attributedSubtitle: subtitleAttributed)
        navTitleView.accessibilityLabel = name
        navTitleView.accessibilityValue = valueText
    }

    private func updateBarButtons(page: FilePage?) {
        var menuItems: [UIMenuElement] = [
            UIAction(
                title: FilesWords.refresh,
                image: AmuxIcon.refreshCw.uiImage(size: 20)
            ) { [weak self] _ in
                guard let self else { return }
                Task { await self.file.read() }
            },
            UIAction(
                title: String(localized: "Copy Path"),
                image: AmuxIcon.copy.uiImage(size: 20)
            ) { [weak self] _ in
                guard let self else { return }
                UIPasteboard.general.string = self.file.path
            },
        ]
        if reviews, let shared {
            menuItems.append(
                UIAction(
                    title: String(localized: "Share"),
                    image: AmuxIcon.share.uiImage(size: 20)
                ) { [weak self] _ in
                    guard let self else { return }
                    self.presentShare(shared, barButtonItem: self.moreBarButton)
                }
            )
        }
        moreBarButton.menu = UIMenu(children: menuItems)

        if reviews, page != nil {
            navigationItem.rightBarButtonItems = [moreBarButton, reviewBarButton]
        } else if shared != nil {
            navigationItem.rightBarButtonItems = [moreBarButton, shareBarButton]
        } else {
            navigationItem.rightBarButtonItems = [moreBarButton]
        }
        barChanged()
    }

    private func presentShare(_ shared: SharedFile, barButtonItem: UIBarButtonItem) {
        let item: Any = shared.temporaryFileURL() ?? shared.bytes
        let sheet = UIActivityViewController(activityItems: [item], applicationActivities: nil)
        sheet.popoverPresentationController?.barButtonItem = barButtonItem
        present(sheet, animated: !AmuxEnvironment.current.motionDisabled)
    }

    /// A copy the system's viewer can open, in a folder of its own so two
    /// files of one name do not meet.
    private static func copied(_ bytes: Data, name: String) -> URL? {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        let copy = folder.appending(path: name)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try bytes.write(to: copy)
            return copy
        } catch {
            return nil
        }
    }
}

/// The file as another app takes it, under its own name.
struct SharedFile {
    let name: String
    let bytes: Data

    /// None for a file the page holds only the start of, or nothing of:
    /// what went out under its name would not be it.
    @MainActor
    init?(_ file: OpenFile) {
        guard let page = file.page, !page.cut else { return nil }
        name = page.name
        switch page.body {
        case .text(let text): bytes = Data(text.utf8)
        case .prose(let markdown): bytes = Data(markdown.source.utf8)
        case .image(_, let picture): bytes = picture
        case .other: return nil
        }
    }

    func temporaryFileURL() -> URL? {
        let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        let copy = folder.appending(path: name)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try bytes.write(to: copy)
            return copy
        } catch {
            return nil
        }
    }
}
