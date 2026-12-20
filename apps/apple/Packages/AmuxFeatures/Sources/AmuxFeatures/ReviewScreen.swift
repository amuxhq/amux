import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// The agent's review, read and commented on with a thumb.
///
/// The change is one long page, each file under a head that stays while it
/// is read and names the definition at the top. A tap on the head folds the
/// file, its circle marks it read and goes on to the next, and its page
/// opens all of it. Breaks between changes open more of the code around
/// them, or the whole function they are in. The list button opens the map:
/// every file and definition changed, and a search.
///
/// A tap on a line picks it, a tap on another line of the same file
/// stretches to it, and holding a line then dragging draws a selection; a
/// file's head is held for a comment on the whole file. The page's foot then
/// offers the comment. Tapping a comment edits or deletes it. Drafts wait on
/// the agent's device and show as a chip in the chat's composer, which sends
/// them with the next message: Write Message goes there.
public final class ReviewScreenController: AmuxViewController {
    /// How long a line is held before the finger draws a selection from
    /// it, as text is selected.
    static let hold: Double = 0.3

    private let chat: ChatMirror
    private let id: ChatId
    private let phone: PhoneDoing
    private let back: @MainActor () -> Void

    private let hands = ReviewHands()
    private var defaultsObserver: NSObjectProtocol?
    private var writingRev: UInt64?
    private var wasWriting = false
    private var currentWriting: ReviewWritingView?
    private var currentPicked: ReviewPicked?
    private var currentToMessage: AmuxAppCore.Offer?
    private var presentedQuestion: ReviewQuestion?
    private weak var questionAlert: UIAlertController?

    // Subviews
    private lazy var groundView = GroundView(design: design)
    private lazy var openingPlaceholder = PagePlaceholderView(
        .waiting(ChatWords.reviewOpening), identifier: "review", design: design)
    private lazy var roundContentView = ReviewRoundContentView(design: design)
    private lazy var feedView: ReviewFeedView = {
        let view = ReviewFeedView(env: hostEnvironment)
        view.onPinch = { [weak self] _ in self?.setNeedsUpdateProperties() }
        return view
    }()

    // Foot container
    private let footStack = VStackView(spacing: 6, alignment: .fill)
    private lazy var noticeContainer: UIView = {
        let frosted = FrostedView(
            finish: .panel, cornerRadius: design.metrics.controlRadius, design: design)
        frosted.contentView.addPinnedSubview(
            noticeLabel,
            insets: UIEdgeInsets(top: 10, left: 16, bottom: 10, right: 16)
        )
        let wrap = UIView()
        wrap.translatesAutoresizingMaskIntoConstraints = false
        wrap.addPinnedSubview(
            frosted,
            insets: UIEdgeInsets(top: 0, left: design.metrics.gutter, bottom: 0, right: design.metrics.gutter)
        )
        wrap.isAccessibilityElement = true
        wrap.accessibilityIdentifier = "review.notice"
        return wrap
    }()
    private lazy var noticeLabel = AmuxLabel("", role: .detail, ink: design.removed, design: design)
    private lazy var commentFieldWrap: UIView = {
        let wrap = UIView()
        wrap.translatesAutoresizingMaskIntoConstraints = false
        wrap.addPinnedSubview(commentFieldView, insets: UIEdgeInsets(top: 0, left: 0, bottom: Space.s, right: 0))
        return wrap
    }()
    private lazy var commentFieldView = ReviewCommentFieldView(design: design)
    private lazy var pickedBarView = PickedBarView(
        identifiers: (lines: "review.selected", clear: "review.deselect", act: "review.commentOn"),
        design: design,
        onClear: { [weak self] in
            guard let self else { return }
            self.phone.act(.review(self.id, .unselect))
        },
        onAct: { [weak self] in
            guard let self, let picked = self.currentPicked else { return }
            self.phone.press(picked.comment)
            Task { [weak self] in self?.hands.reveal(picked.last) }
        }
    )
    private lazy var waitingBarView = ReviewWaitingBarView(design: design) { [weak self] in
        guard let self, let offer = self.currentToMessage else { return }
        self.phone.press(offer)
    }

    // Navigation chrome
    private lazy var navTitleView = NavTitleView(title: String(localized: "Review"), subtitle: "", design: design)
    private lazy var titleButton: AmuxButton = {
        let btn = AmuxButton(
            identifier: "review.summary",
            label: String(localized: "Review"),
            style: .control,
            design: design,
            content: navTitleView
        )
        btn.accessibilityHint = String(localized: "Goes to the top")
        btn.onTap(owner: self) { controller in
            controller.hands.scrollToTop()
        }
        return btn
    }()
    private lazy var filesBarButton: UIBarButtonItem = makeNavIconButton(
        icon: .list,
        identifier: "review.files",
        label: String(localized: "Changes"),
        design: design
    ) { [weak self] in
        self?.presentMapSheet()
    }
    private lazy var moreBarButton: UIBarButtonItem = {
        let item = UIBarButtonItem(image: AmuxIcon.ellipsis.uiImage(size: 22), menu: nil)
        item.tintColor = design.ink.uiColor
        item.accessibilityIdentifier = "review.more"
        item.accessibilityLabel = String(localized: "More")
        return item
    }()

    public init(
        chat: ChatMirror,
        id: ChatId,
        phone: PhoneDoing,
        back: @escaping @MainActor () -> Void,
        design: Design = .app
    ) {
        self.chat = chat
        self.id = id
        self.phone = phone
        self.back = back
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.backButtonDisplayMode = .minimal
    }

    isolated deinit {
        if let defaultsObserver {
            NotificationCenter.default.removeObserver(defaultsObserver)
        }
    }

    private var hostEnvironment: ReviewHostEnvironment {
        let kept = UserDefaults.standard.double(forKey: CodeSize.key)
        return ReviewHostEnvironment(
            design: design,
            size: CodeSize.drawn(kept, traits: traitCollection),
            contentSizeCategory: traitCollection.preferredContentSizeCategory
        )
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        view.addPinnedSubview(groundView)

        openingPlaceholder.isHidden = true
        view.addPinnedSubview(openingPlaceholder)

        roundContentView.isHidden = true
        view.addPinnedSubview(roundContentView)

        feedView.isHidden = true
        view.addPinnedSubview(feedView)

        noticeContainer.isHidden = true
        commentFieldWrap.isHidden = true
        pickedBarView.isHidden = true
        waitingBarView.isHidden = true
        footStack.addArrangedSubview(noticeContainer)
        footStack.addArrangedSubview(commentFieldWrap)
        footStack.addArrangedSubview(pickedBarView)
        footStack.addArrangedSubview(waitingBarView)
        footStack.isHidden = true
        view.addSubview(footStack)
        NSLayoutConstraint.activate([
            footStack.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            footStack.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            footStack.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])

        commentFieldView.onTextChanged = { [weak self] now in
            guard let self, let rev = self.writingRev, let writing = self.currentWriting,
                  now != writing.field.words.text
            else { return }
            self.phone.act(fieldTyped(field: .reviewComment(self.id), words: AmuxAppCore.Words(text: now, files: []), rev: rev))
        }
        commentFieldView.onDelete = { [weak self] in
            guard let self, let writing = self.currentWriting else { return }
            self.phone.press(writing.delete)
        }
        commentFieldView.onCancel = { [weak self] in
            guard let self, let writing = self.currentWriting else { return }
            self.phone.press(writing.cancel)
        }
        commentFieldView.onSave = { [weak self] in
            guard let self, let writing = self.currentWriting else { return }
            self.phone.press(writing.save)
        }

        defaultsObserver = NotificationCenter.default.addObserver(
            forName: UserDefaults.didChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.setNeedsUpdateProperties()
            }
        }

        setNeedsUpdateProperties()
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let footHeight = footStack.isHidden ? 0 : footStack.bounds.height
        if abs(feedView.footHeight - footHeight) >= 0.5 {
            feedView.footHeight = footHeight
        }
    }

    public override func updateProperties() {
        super.updateProperties()
        let shown = chat.parts.review
        _ = chat.review
        _ = chat.parts.agent

        reconcileQuestion(shown?.question)

        if let round = shown?.round {
            openingPlaceholder.isHidden = true
            feedView.isHidden = true
            footStack.isHidden = true
            roundContentView.isHidden = false
            roundContentView.update(round: round, rows: chat.review) { [weak self] in
                self?.phone.press(round.toReview)
            }
            navigationItem.titleView = nil
            navigationItem.title = ChatWords.reviewRound(round.number)
            navigationItem.rightBarButtonItems = nil
            view.amuxReport = nil
            barChanged()
            return
        }

        roundContentView.isHidden = true

        guard let shown, let page = shown.page else {
            openingPlaceholder.isHidden = false
            feedView.isHidden = true
            footStack.isHidden = true
            navigationItem.titleView = nil
            navigationItem.title = nil
            navigationItem.rightBarButtonItems = nil
            view.setAmuxReport("review", value: "opening")
            barChanged()
            return
        }

        view.setAmuxReport("review", value: page.header.map { "\($0.drafts) drafts" } ?? "opening")

        // Navigation bar
        let subtitle = page.header.flatMap(Self.subtitle) ?? ""
        navTitleView.update(title: String(localized: "Review"), subtitle: subtitle)
        titleButton.accessibilityLabel = Self.titleWords(page)
        navigationItem.title = nil
        navigationItem.titleView = titleButton

        if page.header != nil {
            updateMoreMenu(shown: shown, page: page)
            navigationItem.rightBarButtonItems = [moreBarButton, filesBarButton]
        } else {
            navigationItem.rightBarButtonItems = nil
        }
        barChanged()

        // Page content
        if page.opening, page.header == nil, page.banners.isEmpty {
            openingPlaceholder.isHidden = false
            feedView.isHidden = true
        } else {
            openingPlaceholder.isHidden = true
            feedView.isHidden = false
            let hasAbove = (page.header?.views.count ?? 0) > 1 || !page.banners.isEmpty || page.empty != nil
            feedView.update(
                chat: chat,
                id: id,
                page: page,
                phone: phone,
                env: hostEnvironment,
                hasAbove: hasAbove,
                aboveSignature: Self.aboveSignature(page),
                footHeight: footStack.isHidden ? 0 : footStack.bounds.height,
                hands: hands
            )
        }

        // Foot
        updateFoot(shown: shown, page: page)
    }

    private func updateFoot(shown: ReviewShown, page: ReviewPageView) {
        let notice = Self.troubleText(shown, page)
        if let notice {
            noticeContainer.isHidden = false
            noticeLabel.text = notice
            noticeContainer.accessibilityLabel = notice
        } else {
            noticeContainer.isHidden = true
        }

        currentWriting = page.writing
        currentPicked = page.picked
        currentToMessage = page.toMessage

        if let writing = page.writing {
            commentFieldWrap.isHidden = false
            pickedBarView.isHidden = true
            waitingBarView.isHidden = true
            let textToSync: String?
            if writing.field.rev != writingRev {
                writingRev = writing.field.rev
                textToSync = writing.field.words.text
            } else {
                textToSync = nil
            }
            commentFieldView.configure(
                on: Self.writingHeading(writing),
                text: textToSync,
                canDelete: writing.delete.shown
            )
            if !wasWriting {
                wasWriting = true
                commentFieldView.focus()
            }
        } else {
            if wasWriting {
                wasWriting = false
                writingRev = nil
                commentFieldView.resign()
            }
            commentFieldWrap.isHidden = true
            if let picked = page.picked {
                pickedBarView.isHidden = false
                waitingBarView.isHidden = true
                pickedBarView.update(
                    words: pickedWords(picked),
                    action: String(localized: "Comment"),
                    enabled: picked.comment.ready != nil
                )
            } else if let drafts = page.header?.drafts, drafts > 0 {
                pickedBarView.isHidden = true
                waitingBarView.isHidden = false
                waitingBarView.update(drafts: drafts, enabled: page.toMessage.ready != nil)
            } else {
                pickedBarView.isHidden = true
                waitingBarView.isHidden = true
            }
        }

        let anyFoot = !noticeContainer.isHidden
            || !commentFieldWrap.isHidden
            || !pickedBarView.isHidden
            || !waitingBarView.isHidden
        footStack.isHidden = !anyFoot
    }

    private func updateMoreMenu(shown: ReviewShown, page: ReviewPageView) {
        var actions: [UIMenuElement] = []
        if page.refresh.shown {
            actions.append(UIAction(
                title: String(localized: "Refresh"),
                image: AmuxIcon.refreshCw.uiImage(size: 20),
                attributes: page.refresh.ready == nil ? .disabled : []
            ) { [weak self] _ in
                self?.phone.press(page.refresh)
            })
        }
        if shown.discard.shown {
            var attrs: UIMenuElement.Attributes = [.destructive]
            if shown.discard.ready == nil { attrs.insert(.disabled) }
            actions.append(UIAction(
                title: String(localized: "Discard Drafts"),
                image: AmuxIcon.trash.uiImage(size: 20),
                attributes: attrs
            ) { [weak self] _ in
                self?.phone.press(shown.discard)
            })
        }
        if page.startOver.shown {
            var attrs: UIMenuElement.Attributes = [.destructive]
            if page.startOver.ready == nil { attrs.insert(.disabled) }
            actions.append(UIAction(
                title: String(localized: "Start Over"),
                image: AmuxIcon.rotateCcw.uiImage(size: 20),
                attributes: attrs
            ) { [weak self] _ in
                self?.phone.press(page.startOver)
            })
        }
        moreBarButton.menu = UIMenu(children: actions)
    }

    private func presentMapSheet() {
        let map = ReviewMapSheetController(
            chat: chat, id: id, phone: phone, reading: hands.reading, design: design)
        let nav = UINavigationController(rootViewController: map)
        nav.sheetPresentationController?.prefersGrabberVisible = false
        present(nav, animated: !AmuxEnvironment.current.motionDisabled)
    }

    private func reconcileQuestion(_ question: ReviewQuestion?) {
        guard question != presentedQuestion else { return }
        presentedQuestion = question

        if let existing = questionAlert, !existing.isBeingDismissed {
            existing.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
            questionAlert = nil
        }

        guard let question else { return }
        let title = Self.questionTitle(question)
        let message: String = switch question {
        case .discard: ChatWords.discardDraftsDetail
        case .startOver: ChatWords.startOverDetail
        }
        let alert = UIAlertController(title: title, message: message, preferredStyle: .actionSheet)
        switch question {
        case .discard(_, let confirm, _):
            let action = UIAlertAction(title: String(localized: "Discard Drafts"), style: .destructive) { [weak self] _ in
                self?.presentedQuestion = nil
                self?.questionAlert = nil
                self?.phone.press(confirm)
            }
            action.accessibilityIdentifier = "review.discard.confirm"
            alert.addAction(action)
        case .startOver(_, let confirm, _):
            let action = UIAlertAction(title: String(localized: "Start Over"), style: .destructive) { [weak self] _ in
                self?.presentedQuestion = nil
                self?.questionAlert = nil
                self?.phone.press(confirm)
            }
            action.accessibilityIdentifier = "review.startOver.confirm"
            alert.addAction(action)
        }
        let cancelOffer = Self.questionCancel(question)
        alert.addAction(UIAlertAction(title: String(localized: "Cancel"), style: .cancel) { [weak self] _ in
            self?.presentedQuestion = nil
            self?.questionAlert = nil
            self?.phone.press(cancelOffer)
        })
        alert.popoverPresentationController?.sourceView = view
        alert.popoverPresentationController?.sourceRect = CGRect(
            x: view.bounds.midX, y: view.bounds.maxY - 44, width: 1, height: 1)
        questionAlert = alert
        present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }

    // MARK: - Helpers

    private static func questionTitle(_ question: ReviewQuestion?) -> String {
        switch question {
        case .discard(let count, _, _)?: ChatWords.discardDrafts(count)
        case .startOver?: ChatWords.startOverQuestion
        case nil: ""
        }
    }

    private static func questionCancel(_ question: ReviewQuestion) -> AmuxAppCore.Offer {
        switch question {
        case .discard(_, _, let cancel), .startOver(_, _, let cancel): cancel
        }
    }

    /// With the two views to switch between, the switch already says what
    /// the change is against.
    private static func subtitle(_ header: ReviewHeader) -> String? {
        let read = ChatWords.reviewRead(header)
        if header.files == 0 { return header.views.count > 1 ? nil : ChatWords.reviewAgainst(header) }
        return header.views.count > 1 ? read : "\(ChatWords.reviewAgainst(header)) · \(read)"
    }

    private static func titleWords(_ page: ReviewPageView) -> String {
        guard let header = page.header else { return String(localized: "Review") }
        return [ChatWords.reviewAgainst(header), ChatWords.reviewCounts(header), ChatWords.reviewRead(header)]
            .joined(separator: ", ")
    }

    private static func aboveSignature(_ page: ReviewPageView) -> Int {
        var hasher = Hasher()
        hasher.combine(page.header?.view)
        hasher.combine(page.header?.views)
        hasher.combine(page.banners)
        hasher.combine(page.empty)
        return hasher.finalize()
    }

    private static func troubleText(_ shown: ReviewShown, _ page: ReviewPageView) -> String? {
        if let trouble = shown.trouble { return notDoneWords(trouble.why) }
        if let failed = page.writing?.failed { return notDoneWords(failed) }
        return nil
    }

    private static func notDoneWords(_ why: NotDone) -> String {
        switch why {
        case .unreachable: String(localized: "Its device can’t be reached.")
        case .notCarried(let words), .unpaired(let words), .refused(let words): words
        case .mayHaveBeen: String(localized: "No answer came, so it may have been done.")
        }
    }

    private static func writingHeading(_ writing: ReviewWritingView) -> String {
        switch writing.of {
        case .new:
            if let first = writing.first, let last = writing.last {
                let count = Int(last >= first ? last - first + 1 : 1)
                return ChatWords.commentOn(lines: count)
            }
            return String(localized: "Comment on the File")
        case .draft, .deleted:
            return ChatWords.reviewCommentState(.draft)
        case .sent(let round), .sentMeanwhile(let round):
            return ChatWords.reviewCommentState(.sent(round: round))
        }
    }

    /// "3 lines", the file's name for a comment on all of it, or why nothing
    /// can be written on what is picked.
    private func pickedWords(_ picked: ReviewPicked) -> String {
        guard picked.comment.ready != nil else { return ChatWords.reviewOneFile }
        if picked.first.hasPrefix("f/") {
            return (String(picked.first.dropFirst(2)) as NSString).lastPathComponent
        }
        let rows = chat.review
        if let a = rows.firstIndex(where: { $0.key == picked.first }),
           let b = rows.firstIndex(where: { $0.key == picked.last })
        {
            let range = min(a, b)...max(a, b)
            let count = max(1, range.count { rows[$0].isLine })
            return ChatWords.lines(UInt32(count))
        }
        return ChatWords.lines(1)
    }
}

/// The comments that go with the next message, and the way to it.
private final class ReviewWaitingBarView: AmuxView {
    private let frosted: FrostedView
    private let wordsLabel: AmuxLabel
    private let actionButton: AmuxButton
    private let actionPill = UIView()
    private let actionLabel: AmuxLabel

    init(design: Design = .app, onTap: @escaping @MainActor () -> Void) {
        self.frosted = FrostedView(finish: .glass, capsule: true, design: design)
        self.wordsLabel = AmuxLabel("", role: .body, ink: design.inkMuted, lines: 1, design: design)
        self.actionLabel = AmuxLabel(
            ChatWords.reviewWriteMessage, role: .bodyEmphasis, ink: design.ground,
            lines: 1, design: design)
        self.actionButton = AmuxButton(
            identifier: "review.done",
            label: ChatWords.reviewWriteMessage,
            style: .control,
            design: design
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        maximumContentSizeCategory = .extraExtraExtraLarge

        let icon = AmuxIconView(.messageSquareText, size: 20, tint: design.accent.uiColor)
        wordsLabel.adjustsFontSizeToFitWidth = true
        wordsLabel.minimumScaleFactor = 0.7

        actionPill.translatesAutoresizingMaskIntoConstraints = false
        actionPill.layer.cornerRadius = 20
        actionPill.backgroundColor = design.ink.uiColor
        actionPill.constrainMinSize(height: 40)
        actionPill.addPinnedSubview(actionLabel, insets: UIEdgeInsets(top: 0, left: 18, bottom: 0, right: 18))
        actionButton.setContent(actionPill, insets: UIEdgeInsets(top: 2, left: 0, bottom: 2, right: 0))
        actionButton.accessibilityHint = String(
            localized: "Goes to the chat, where the next message sends the comments")
        actionButton.onTap = onTap

        let row = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 3, left: 18, bottom: 3, right: 5),
            arrangedSubviews: [icon, wordsLabel, UIView(), actionButton]
        )
        frosted.contentView.addPinnedSubview(row)
        addPinnedSubview(
            frosted,
            insets: UIEdgeInsets(
                top: 0, left: design.metrics.gutter,
                bottom: Space.s, right: design.metrics.gutter)
        )
    }

    func update(drafts: UInt32, enabled: Bool) {
        wordsLabel.text = ChatWords.reviewWaiting(drafts: drafts)
        actionButton.isEnabled = enabled
        actionButton.accessibilityValue = "\(drafts)"
    }
}

extension ReviewRow {
    var isLine: Bool { if case .line = of { true } else { false } }
}

/// How fast the page runs under a finger drawing a selection at its edge.
enum SelectionDrag {
    /// How deep the band at each edge is where the list runs, in points.
    static let edge: CGFloat = 56
    /// How fast it runs with the finger at or past the edge, in points a
    /// second: a screenful in about half a second.
    static let fastest: CGFloat = 1400
    /// How fast it runs as the finger enters the band.
    static let slowest: CGFloat = 120

    /// Points a second the list runs with the finger at a height between a
    /// visible top and bottom: up as a negative, nothing away from the
    /// edges, and faster the deeper into an edge's band.
    static func speed(at y: CGFloat, top: CGFloat, bottom: CGFloat) -> CGFloat {
        guard bottom - top > edge * 2 else { return 0 }
        func pace(_ depth: CGFloat) -> CGFloat {
            let reach = min(1, depth / edge)
            return slowest + (fastest - slowest) * reach * reach
        }
        if y < top + edge { return -pace(top + edge - y) }
        if y > bottom - edge { return pace(y - (bottom - edge)) }
        return 0
    }
}

/// The review's words that only the phone's page uses.
enum ReviewWords {
    /// "+3 −4 · 1 comment", leaving out what is nothing.
    static func fileSummary(_ head: ReviewFileHead) -> String {
        var parts: [String] = []
        let delta = delta(head.added, head.removed)
        if !delta.isEmpty { parts.append(delta) }
        if head.comments > 0 { parts.append(ChatWords.comments(Int(head.comments))) }
        return parts.joined(separator: " · ")
    }

    static func delta(_ added: UInt32, _ removed: UInt32) -> String {
        [added > 0 ? "+\(added)" : nil, removed > 0 ? "\u{2212}\(removed)" : nil].compactMap { $0 }
            .joined(separator: " ")
    }

    /// What a driver reads of a file's head, and VoiceOver after its name.
    static func headValue(_ head: ReviewFileHead, picked: Bool) -> String {
        [head.folded ? "folded" : "open", head.read ? "read" : nil, picked ? "selected" : nil].compactMap { $0 }
            .joined(separator: " ")
    }

    /// What a driver reads of a comment: its state, where it sits, and
    /// whether it is folded.
    static func commentValue(_ comment: ReviewCommentRow) -> String {
        var parts = [ChatWords.reviewCommentState(comment.state)]
        if let at = ChatWords.reviewCommentAt(comment.at) { parts.append(at) }
        if comment.folded { parts.append(String(localized: "Folded")) }
        return parts.joined(separator: " · ")
    }

    /// A comment's id as the page's row key spells it.
    static func hex(_ bytes: [UInt8]) -> String {
        bytes.map { String(format: "%02x", $0) }.joined()
    }
}
