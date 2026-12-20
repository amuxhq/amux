import AmuxAppCore
import AmuxDesign
import AmuxReview
import AmuxValues
import AmuxWords
import UIKit

/// The round a review sent into the chat closed: its whole diff, from the
/// base to the round's snapshot, with each comment it sent on its lines, read
/// from the agent's computer; each comment with the code stored with it once
/// the computer no longer keeps the round's snapshot. When the computer no
/// longer holds the round, as after starting over, or cannot be reached with
/// none of it loaded, it shows the text the agent read. The review itself, as
/// it stands now, is one tap away.
public final class ReviewRoundController: AmuxViewController {
    private var round: ReviewRoundView
    private var rows: [ReviewRow]
    private let openReview: @MainActor () -> Void
    private let close: @MainActor () -> Void

    private lazy var contentView = ReviewRoundContentView(design: design)

    public init(
        round: ReviewRoundView,
        rows: [ReviewRow],
        openReview: @escaping @MainActor () -> Void,
        close: @escaping @MainActor () -> Void,
        design: Design = .app
    ) {
        self.round = round
        self.rows = rows
        self.openReview = openReview
        self.close = close
        super.init(design: design)
        navigationItem.title = ChatWords.reviewRound(round.number)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.backButtonDisplayMode = .minimal
        let done = UIBarButtonItem(
            title: String(localized: "Done"),
            primaryAction: UIAction { _ in close() }
        )
        done.style = .prominent
        done.accessibilityIdentifier = "review.round.done"
        done.accessibilityLabel = String(localized: "Done")
        navigationItem.rightBarButtonItem = done
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        view.addPinnedSubview(contentView)
        applyContent()
    }

    public func update(round: ReviewRoundView, rows: [ReviewRow]) {
        self.round = round
        self.rows = rows
        navigationItem.title = ChatWords.reviewRound(round.number)
        if isViewLoaded {
            applyContent()
        }
    }

    private func applyContent() {
        contentView.update(round: round, rows: rows) { [weak self] in
            guard let self else { return }
            self.close()
            self.openReview()
        }
    }
}

/// The body of a sent review round, shared between ``ReviewRoundController`` and
/// ``ReviewScreenController`` when a round is open in place of the live review page.
final class ReviewRoundContentView: AmuxView, UICollectionViewDataSource {
    private var round: ReviewRoundView?
    private var rows: [ReviewRow] = []
    private var files: [RoundFile] = []
    private var onOpenReview: (@MainActor () -> Void)?
    private var defaultsObserver: NSObjectProtocol?

    private lazy var groundView = GroundView(design: design)
    private lazy var waitingPlaceholder = PagePlaceholderView(
        .waiting(ChatWords.reviewOpening), identifier: "review.round", design: design)

    // Fallback plain-text scroll view
    private let textScrollView = UIScrollView()
    private lazy var goneLabel = ExplainLabel("", design: design)
    private let fallbackTextView = UITextView()

    // Diff & comments collection view with pinned file headers
    private lazy var collectionView: UICollectionView = {
        let cv = UICollectionView(frame: .zero, collectionViewLayout: makeLayout())
        cv.translatesAutoresizingMaskIntoConstraints = false
        cv.backgroundColor = .clear
        cv.alwaysBounceVertical = true
        cv.contentInset.bottom = 96
        cv.dataSource = self
        cv.register(RoundBannerCell.self, forCellWithReuseIdentifier: RoundBannerCell.reuseID)
        cv.register(RoundCommentCell.self, forCellWithReuseIdentifier: RoundCommentCell.reuseID)
        cv.register(RoundCodeCell.self, forCellWithReuseIdentifier: RoundCodeCell.reuseID)
        cv.register(
            RoundFileHeaderView.self,
            forSupplementaryViewOfKind: UICollectionView.elementKindSectionHeader,
            withReuseIdentifier: RoundFileHeaderView.reuseID
        )
        return cv
    }()

    // Bottom glass pill button
    private lazy var footButton: AmuxButton = {
        let label = AmuxLabel(
            ChatWords.reviewOpenReview, role: .bodyEmphasis, ink: design.ink,
            lines: 1, alignment: .center, design: design)
        let glass = FrostedView(finish: .glass, capsule: true, design: design)
        glass.constrainSize(height: 50)
        glass.contentView.addPinnedSubview(label, insets: UIEdgeInsets(top: 0, left: 16, bottom: 0, right: 16))
        let btn = AmuxButton(
            identifier: "review.round.open",
            label: ChatWords.reviewOpenReview,
            style: .control,
            design: design,
            content: glass
        )
        btn.accessibilityHint = String(localized: "Shows the agent’s changes as they are now")
        btn.onTap(owner: self) { view in view.onOpenReview?() }
        return btn
    }()

    private var codeSize: CGFloat {
        CodeSize.drawn(UserDefaults.standard.double(forKey: CodeSize.key), traits: traitCollection)
    }

    override init(design: Design = .app, frame: CGRect = .zero) {
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(groundView)

        waitingPlaceholder.isHidden = true
        addPinnedSubview(waitingPlaceholder)

        setupTextFallback()
        textScrollView.isHidden = true
        addPinnedSubview(textScrollView)

        collectionView.isHidden = true
        addPinnedSubview(collectionView)

        footButton.isHidden = true
        addSubview(footButton)
        NSLayoutConstraint.activate([
            footButton.leadingAnchor.constraint(equalTo: leadingAnchor, constant: design.metrics.gutter),
            footButton.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -design.metrics.gutter),
            footButton.bottomAnchor.constraint(equalTo: safeAreaLayoutGuide.bottomAnchor, constant: -8),
        ])

        defaultsObserver = NotificationCenter.default.addObserver(
            forName: UserDefaults.didChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.collectionView.reloadData()
            }
        }
    }

    isolated deinit {
        if let defaultsObserver {
            NotificationCenter.default.removeObserver(defaultsObserver)
        }
    }

    private func setupTextFallback() {
        textScrollView.translatesAutoresizingMaskIntoConstraints = false
        textScrollView.alwaysBounceVertical = true
        goneLabel.isAccessibilityElement = true
        goneLabel.accessibilityIdentifier = "review.round.gone"

        fallbackTextView.translatesAutoresizingMaskIntoConstraints = false
        fallbackTextView.backgroundColor = .clear
        fallbackTextView.isEditable = false
        fallbackTextView.isScrollEnabled = false
        fallbackTextView.isSelectable = true
        fallbackTextView.textContainerInset = .zero
        fallbackTextView.textContainer.lineFragmentPadding = 0
        fallbackTextView.textColor = design.ink.uiColor
        fallbackTextView.font = design.uiFont(.monoSmall, traits: traitCollection)
        fallbackTextView.accessibilityIdentifier = "review.round.text"

        let stack = VStackView(
            spacing: Space.m,
            alignment: .fill,
            insets: UIEdgeInsets(
                top: Space.m, left: design.metrics.gutter,
                bottom: 96, right: design.metrics.gutter),
            arrangedSubviews: [goneLabel, fallbackTextView]
        )
        textScrollView.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: textScrollView.contentLayoutGuide.topAnchor),
            stack.bottomAnchor.constraint(equalTo: textScrollView.contentLayoutGuide.bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: textScrollView.contentLayoutGuide.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: textScrollView.contentLayoutGuide.trailingAnchor),
            stack.widthAnchor.constraint(equalTo: textScrollView.frameLayoutGuide.widthAnchor),
        ])
    }

    override func applyAppearance() {
        super.applyAppearance()
        fallbackTextView.font = design.uiFont(.monoSmall, traits: traitCollection)
        collectionView.reloadData()
    }

    func update(round: ReviewRoundView, rows: [ReviewRow], openReview: @escaping @MainActor () -> Void) {
        self.round = round
        self.rows = rows
        self.onOpenReview = openReview

        setAmuxReport(
            "review.round",
            value: round.opening ? "reading" : (round.text == nil ? "round" : "text")
        )
        footButton.isHidden = round.opening

        if round.opening {
            waitingPlaceholder.isHidden = false
            textScrollView.isHidden = true
            collectionView.isHidden = true
        } else if let text = round.text {
            waitingPlaceholder.isHidden = true
            textScrollView.isHidden = false
            collectionView.isHidden = true
            let instead = Self.instead(round.why)
            goneLabel.text = instead
            goneLabel.accessibilityLabel = instead
            fallbackTextView.text = text
            fallbackTextView.accessibilityLabel = text
        } else {
            waitingPlaceholder.isHidden = true
            textScrollView.isHidden = true
            collectionView.isHidden = false
            files = RoundFile.of(rows)
            collectionView.reloadData()
        }
    }

    private static func instead(_ why: TextInstead?) -> String {
        switch why {
        case .unreachable: ChatWords.reviewRoundUnreachable
        case .notHeld, nil: ChatWords.reviewRoundGone
        }
    }

    // MARK: - Collection view layout & data source

    private var hasBannerSection: Bool { !(round?.banners.isEmpty ?? true) }

    private func makeLayout() -> UICollectionViewCompositionalLayout {
        UICollectionViewCompositionalLayout { [weak self] sectionIndex, _ in
            guard let self else { return nil }
            let itemSize = NSCollectionLayoutSize(
                widthDimension: .fractionalWidth(1.0),
                heightDimension: .estimated(80)
            )
            let item = NSCollectionLayoutItem(layoutSize: itemSize)
            let group = NSCollectionLayoutGroup.vertical(layoutSize: itemSize, subitems: [item])
            let section = NSCollectionLayoutSection(group: group)
            if self.hasBannerSection && sectionIndex == 0 {
                section.interGroupSpacing = Space.s
                section.contentInsets = NSDirectionalEdgeInsets(
                    top: Space.s, leading: self.design.metrics.gutter,
                    bottom: Space.s, trailing: self.design.metrics.gutter)
                return section
            }
            let fileIndex = self.hasBannerSection ? sectionIndex - 1 : sectionIndex
            if self.files.indices.contains(fileIndex), self.files[fileIndex].head != nil {
                let headerSize = NSCollectionLayoutSize(
                    widthDimension: .fractionalWidth(1.0),
                    heightDimension: .estimated(52)
                )
                let header = NSCollectionLayoutBoundarySupplementaryItem(
                    layoutSize: headerSize,
                    elementKind: UICollectionView.elementKindSectionHeader,
                    alignment: .top
                )
                header.pinToVisibleBounds = true
                section.boundarySupplementaryItems = [header]
            }
            return section
        }
    }

    func numberOfSections(in collectionView: UICollectionView) -> Int {
        (hasBannerSection ? 1 : 0) + files.count
    }

    func collectionView(_ collectionView: UICollectionView, numberOfItemsInSection section: Int) -> Int {
        if hasBannerSection && section == 0 {
            return round?.banners.count ?? 0
        }
        let fileIndex = hasBannerSection ? section - 1 : section
        return files.indices.contains(fileIndex) ? files[fileIndex].parts.count : 0
    }

    func collectionView(
        _ collectionView: UICollectionView, cellForItemAt indexPath: IndexPath
    ) -> UICollectionViewCell {
        if hasBannerSection && indexPath.section == 0 {
            let cell = collectionView.dequeueReusableCell(
                withReuseIdentifier: RoundBannerCell.reuseID, for: indexPath
            ) as! RoundBannerCell
            if let banner = round?.banners[indexPath.item] {
                cell.configure(banner: banner, design: design)
            }
            return cell
        }
        let fileIndex = hasBannerSection ? indexPath.section - 1 : indexPath.section
        let part = files[fileIndex].parts[indexPath.item]
        switch part {
        case .comment(let comment):
            let cell = collectionView.dequeueReusableCell(
                withReuseIdentifier: RoundCommentCell.reuseID, for: indexPath
            ) as! RoundCommentCell
            cell.configure(comment: comment, size: codeSize, design: design)
            return cell
        case .code(let rows, let dropping):
            let cell = collectionView.dequeueReusableCell(
                withReuseIdentifier: RoundCodeCell.reuseID, for: indexPath
            ) as! RoundCodeCell
            cell.configure(rows: rows, size: codeSize, dropping: dropping, design: design)
            return cell
        }
    }

    func collectionView(
        _ collectionView: UICollectionView, viewForSupplementaryElementOfKind kind: String,
        at indexPath: IndexPath
    ) -> UICollectionReusableView {
        let header = collectionView.dequeueReusableSupplementaryView(
            ofKind: kind, withReuseIdentifier: RoundFileHeaderView.reuseID, for: indexPath
        ) as! RoundFileHeaderView
        let fileIndex = hasBannerSection ? indexPath.section - 1 : indexPath.section
        if files.indices.contains(fileIndex), let head = files[fileIndex].head {
            header.configure(file: head, design: design)
        }
        return header
    }
}

private final class RoundBannerCell: UICollectionViewCell {
    static let reuseID = "RoundBannerCell"
    private var card: ReviewBannerCardView?

    func configure(banner: ReviewBanner, design: Design) {
        card?.removeFromSuperview()
        let next = ReviewBannerCardView(banner: banner, design: design)
        contentView.addPinnedSubview(next)
        card = next
    }
}

private final class RoundCommentCell: UICollectionViewCell {
    static let reuseID = "RoundCommentCell"
    private var card: ReviewCommentCardView?

    func configure(comment: ReviewCommentRow, size: CGFloat, design: Design) {
        let view: ReviewCommentCardView
        if let existing = card {
            view = existing
        } else {
            view = ReviewCommentCardView(design: design)
            contentView.addPinnedSubview(view)
            card = view
        }
        view.configure(comment: comment, size: size)
        view.accessibilityIdentifier = "review.round.comment"
        view.accessibilityLabel = comment.text
        view.accessibilityValue = ReviewWords.commentValue(comment)
    }

    override func preferredLayoutAttributesFitting(
        _ layoutAttributes: UICollectionViewLayoutAttributes
    ) -> UICollectionViewLayoutAttributes {
        let attrs = super.preferredLayoutAttributesFitting(layoutAttributes)
        if let card {
            attrs.frame.size.height = card.preferredHeight(forWidth: layoutAttributes.size.width)
        }
        return attrs
    }
}

private final class RoundCodeCell: UICollectionViewCell {
    static let reuseID = "RoundCodeCell"
    private let painted = PaintedRowsView()

    override init(frame: CGRect) {
        super.init(frame: frame)
        painted.translatesAutoresizingMaskIntoConstraints = false
        contentView.addPinnedSubview(painted)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    func configure(rows: [ReviewRow], size: CGFloat, dropping: Int, design: Design) {
        painted.show(rows, size: size, dropping: dropping, design: design)
    }

    override func preferredLayoutAttributesFitting(
        _ layoutAttributes: UICollectionViewLayoutAttributes
    ) -> UICollectionViewLayoutAttributes {
        let attrs = super.preferredLayoutAttributesFitting(layoutAttributes)
        attrs.frame.size.height = max(1, ceil(painted.height(forWidth: layoutAttributes.size.width)))
        return attrs
    }
}

private final class RoundFileHeaderView: UICollectionReusableView {
    static let reuseID = "RoundFileHeaderView"
    private var nameLabel: AmuxLabel?
    private var folderLabel: AmuxLabel?
    private var hairline: HairlineView?

    func configure(file: ReviewFileHead, design: Design) {
        if nameLabel == nil {
            backgroundColor = design.ground.uiColor
            let name = AmuxLabel("", role: .bodyEmphasis, ink: design.ink, lines: 1, design: design)
            name.lineBreakMode = .byTruncatingMiddle
            let folder = AmuxLabel("", role: .caption, ink: design.inkFaint, lines: 1, design: design)
            folder.lineBreakMode = .byTruncatingHead
            let stack = VStackView(
                spacing: 0,
                alignment: .fill,
                insets: UIEdgeInsets(
                    top: 6, left: design.metrics.gutter,
                    bottom: 6, right: design.metrics.gutter),
                arrangedSubviews: [name, folder]
            )
            addSubview(stack)
            let rule = HairlineView(axis: .horizontal, design: design)
            addSubview(rule)
            NSLayoutConstraint.activate([
                heightAnchor.constraint(greaterThanOrEqualToConstant: 52),
                stack.leadingAnchor.constraint(equalTo: leadingAnchor),
                stack.trailingAnchor.constraint(equalTo: trailingAnchor),
                stack.centerYAnchor.constraint(equalTo: centerYAnchor),
                stack.topAnchor.constraint(greaterThanOrEqualTo: topAnchor),
                stack.bottomAnchor.constraint(lessThanOrEqualTo: bottomAnchor),
                rule.leadingAnchor.constraint(equalTo: leadingAnchor),
                rule.trailingAnchor.constraint(equalTo: trailingAnchor),
                rule.bottomAnchor.constraint(equalTo: bottomAnchor),
            ])
            nameLabel = name
            folderLabel = folder
            hairline = rule
            isAccessibilityElement = true
            accessibilityTraits = [.header]
            accessibilityIdentifier = "review.round.file"
        }
        let folder = (file.path as NSString).deletingLastPathComponent
        nameLabel?.text = (file.path as NSString).lastPathComponent
        folderLabel?.text = folder
        folderLabel?.isHidden = folder.isEmpty
        accessibilityLabel = file.path
    }
}

/// A file of a round that was sent: its name, then its changes with the
/// comments between them.
struct RoundFile: Identifiable {
    enum Part: Equatable {
        case comment(ReviewCommentRow)
        /// Lines and the breaks among them, and the indentation they share.
        case code([ReviewRow], dropping: Int)
    }

    /// As many rows as one view draws: far more than a screen's worth would
    /// be drawn for the few that show.
    private static let most = 40

    let id: String
    /// None for rows before the first file.
    let head: ReviewFileHead?
    private(set) var parts: [Part] = []

    static func of(_ rows: [ReviewRow]) -> [RoundFile] {
        var files: [RoundFile] = []
        var code: [ReviewRow] = []
        func close() {
            guard !code.isEmpty else { return }
            let dropping = CodeWrap.shared(
                code.lazy.compactMap { if case .line(let line) = $0.of { line.text } else { nil } })
            for start in stride(from: 0, to: code.count, by: most) {
                files[files.count - 1].parts.append(
                    .code(Array(code[start..<min(start + most, code.count)]), dropping: dropping))
            }
            code = []
        }
        for row in rows {
            if files.isEmpty, !row.isFile { files.append(RoundFile(id: "", head: nil)) }
            switch row.of {
            case .file(let head):
                close()
                files.append(RoundFile(id: row.key, head: head))
            case .comment(let comment):
                close()
                files[files.count - 1].parts.append(.comment(comment))
            case .break:
                close()
                code.append(row)
            case .line, .noLines: code.append(row)
            case .loading: break
            }
        }
        close()
        return files
    }
}

extension ReviewRow {
    fileprivate var isFile: Bool { if case .file = of { true } else { false } }
}
