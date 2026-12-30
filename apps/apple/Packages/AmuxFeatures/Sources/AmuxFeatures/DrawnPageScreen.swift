import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxWords
import UIKit

/// The screen of a page the core's toolkit draws. The bar is the system's,
/// filled as the core describes it; the fields one writes in, the pickers and
/// the questions asked over a page are this package's own.
public final class DrawnPageScreen: AmuxViewController, DrawnPageHost, OverviewUnder {
    private let place: PhonePlace
    private let mirror: PhoneMirror
    private let phone: PhoneDoing
    private var drawn: DrawnPage!
    private lazy var fields = PageFields { [unowned self] in field($0) }
    private lazy var bar = DrawnBarItem(navigationItem, design: design) { [weak self] in
        self?.finishWriting()
        if self?.hosted?.isTyped != true { self?.leaveField() }
    } toTop: { [weak self] in
        // As a tap on the status bar does, which the page answers itself.
        guard let view = self?.drawn.view else { return }
        _ = view.delegate?.scrollViewShouldScrollToTop?(view)
    }
    private var shown: DrawnBar?
    private lazy var parentPill = makeParentPill()
    private lazy var search = AgentSearch(navigationItem, phone: phone) { [weak self] in self?.measureAgain() }
    private lazy var refresh = PagePull { [weak self] in self?.shown?.pulls }
    /// What the bar was last measured for.
    private var measured: BarMeasure?
    /// What came of it, which the bar is again after a search.
    private var folding: FoldingBar?
    /// How tall the page was when its sheet was last fitted to it.
    private var height: CGFloat = 0
    /// The frozen screen the page was given.
    private var frozen: UInt64?
    private weak var attachCards: AttachCards?
    private lazy var picker = AttachmentPicker(phone.picked)
    private lazy var questions = DrawnPageQuestions(phone: phone)
    private var hosted: PageHosted?
    /// A chat's overview, which comes in over its page.
    private var slide: OverviewSlide?
    private var madeCard: DrawnOverviewCard?
    private lazy var overviewStands = LaidOutView { [weak self] in self?.slide?.sync() }

    private init(_ place: PhonePlace, mirror: PhoneMirror, phone: PhoneDoing, design: Design) {
        self.place = place
        self.mirror = mirror
        self.phone = phone
        super.init(design: design)
    }

    /// None while there is no core to draw it.
    public static func drawing(
        _ place: PhonePlace, mirror: PhoneMirror, phone: PhoneDoing, design: Design
    ) -> DrawnPageScreen? {
        let screen = DrawnPageScreen(place, mirror: mirror, phone: phone, design: design)
        // Told its bar and its fields as it is made.
        guard let drawn = phone.drawnPage(place, screen) else { return nil }
        screen.drawn = drawn
        screen.fields.page = drawn
        screen.hosted = PageHosted(drawn, phone: phone)
        return screen
    }

    private var chat: ChatId? {
        guard case .page(let page) = place else { return nil }
        return switch page {
        case .chat(let id), .message(let id), .tool(let id, _): id
        default: nil
        }
    }

    /// Whether it is the chat itself, and not a page of its files or review.
    private var talks: Bool {
        guard case .page(let page) = place else { return false }
        return switch page {
        case .chat, .message: true
        default: false
        }
    }

    // MARK: - Lifecycle

    public override func viewDidLoad() {
        super.viewDidLoad()
        definesPresentationContext = true
        view.addPinnedSubview(drawn.view)
        // The page paints its own ground, and the system cannot know which: it
        // would fade what goes under the bar into a sheet's own grey.
        // A sheet is raised: in the dark nothing else tells it from the page
        // under it.
        let ground = if case .sheet = place { design.raised } else { design.ground }
        drawn.view.backgroundColor = ground.uiColor
        if talks { drawn.view.topEdgeEffect.style = .soft }
        refresh.sync(on: drawn.view)
        setContentScrollView(drawn.view, for: .top)
        if case .tab(.agents) = place { drawn.view.keyboardDismissMode = .onDrag }
        if drawn.pinched != nil {
            drawn.view.addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinched)))
        }
        if talks {
            drawn.overviewPlace()?.addSubview(overviewStands)
            slide = OverviewSlide(over: self, phone: phone, design: design)
            showParent()
        }
    }

    @objc private func pinched(_ fingers: UIPinchGestureRecognizer) {
        switch fingers.state {
        case .began, .changed: drawn.pinched?(fingers.scale, false)
        case .ended, .cancelled: drawn.pinched?(fingers.scale, true)
        default: break
        }
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        hideEmptyBar()
        drawn.onScreen(true)
        fields.takeWords()
    }

    public override func viewIsAppearing(_ animated: Bool) {
        super.viewIsAppearing(animated)
        measureBar()
    }

    public override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        slide?.sync()
        ask()
    }

    /// The report has the screen on it as it froze.
    private func showFrozen() {
        guard case .sheet = place, case .open(let report)? = mirror.shared.pages.report,
              let source = report.pictures.first?.source, source != frozen, let picture = phone.picture(source)
        else { return }
        frozen = source
        drawn.froze(picture)
    }

    public override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        slide?.leaves()
        attachCards?.close()
        guard talks, let composer = chat.flatMap(mirror.chat)?.composerStatic else { return }
        if composer.dictation == .starting || composer.dictation == .listening {
            phone.press(composer.dictate)
        }
    }

    public override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        drawn.onScreen(false)
    }

    /// How tall a sheet is that holds all of the page, as far as there is room.
    public func tall(within room: CGFloat) -> CGFloat {
        let page = drawn.view.intrinsicContentSize.height
        return page > 0 ? min(page, room) : room
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        slide?.sync()
        attachCards?.setNeedsLayout()
        measureBar()
        guard case .sheet = place, let sheet = navigationController?.sheetPresentationController else { return }
        let wants = drawn.view.intrinsicContentSize.height
        guard wants != height else { return }
        height = wants
        sheet.animateChanges { sheet.invalidateDetents() }
    }

    public override func updateProperties() {
        super.updateProperties()
        showFrozen()
        hosted?.follow(chat.flatMap(mirror.chat)?.parts.previews)
        showSearch()
        slide?.update()
        ask()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        if let shown { bar.show(shown, traits: traitCollection) }
    }

    /// The bar's own way there is a spring of UIKit's that it tells nobody of:
    /// this is as long.
    private func ease(to bar: FoldingBar?) {
        UIView.animate(springDuration: 0.3, bounce: 0) {
            drawn.underBar(bar)
            drawn.view.layoutIfNeeded()
        }
    }

    private func ask() {
        questions.ask(question, over: self)
    }

    // MARK: - The overview

    // Only a chat has one, and only its page asks for it.
    var overviewOf: ChatId { chat! }
    var overview: AmuxAppCore.CardView? { mirror.chat(overviewOf)?.parts.card }

    var overviewStandsOver: CGFloat {
        guard let place = overviewStands.superview, place.bounds.height > 0 else { return 70 }
        let ends = place.convert(place.bounds, to: view).maxY
        return view.bounds.height - view.safeAreaInsets.bottom - ends - 8
    }

    func overviewCard() -> any OverviewCard {
        if let made = madeCard { return made }
        guard let made = DrawnOverviewCard.of(overviewOf, phone: phone, over: self, design: design) else {
            preconditionFailure("the core draws a chat's page and not its overview")
        }
        made.resized = { [weak self] in self?.slide?.cardResized() }
        madeCard = made
        return made
    }

    // MARK: - What the page asks

    public func show(_ bar: DrawnBar) {
        shown = bar
        self.bar.show(bar, traits: traitCollection)
        refresh.sync(on: drawn?.view)
        showSearch()
        hideEmptyBar()
        measureSoon()
        showParent()
    }

    private func showParent() {
        guard isViewLoaded, talks else { return }
        guard let parent = shown?.parent else {
            if parentPill.superview != nil { parentPill.isHidden = true }
            return
        }
        parentPill.show(parent)
        parentPill.isHidden = false
        guard parentPill.superview == nil else { return }
        view.insertSubview(parentPill, aboveSubview: drawn.view)
        let room = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            parentPill.topAnchor.constraint(equalTo: room.topAnchor),
            parentPill.leadingAnchor.constraint(equalTo: room.leadingAnchor, constant: 12),
            parentPill.trailingAnchor.constraint(lessThanOrEqualTo: room.trailingAnchor, constant: -12),
        ])
        // The fade goes on under it.
        let under = UIScrollEdgeElementContainerInteraction()
        (under.scrollView, under.edge) = (drawn.view, .top)
        parentPill.addInteraction(under)
    }

    private func makeParentPill() -> ParentPill {
        ParentPill(design: design) { [weak self] in
            self?.finishWriting()
            self?.leaveField()
        }
    }

    /// A question on a sheet of its own has nothing in its bar, which would
    /// keep its room all the same.
    private func hideEmptyBar() {
        guard case .sheet = place, let shown else { return }
        navigationController?.setNavigationBarHidden(shown.isEmpty, animated: false)
    }

    private func showSearch() {
        guard case .tab(.agents) = place else { return }
        search.show(shown?.searches == true ? mirror.shared.pages.fleet : nil)
    }

    private func measureAgain() {
        measured = nil
        switch search.state {
        case .aside: measureSoon()
        // It goes along with what the search does, in the same animation.
        case .opening, .open, .closing: measureBar()
        }
    }

    /// With the next layout: as the first page comes up its bar changes a few
    /// times over, and each measure lays all of the bar out twice.
    private func measureSoon() { viewIfLoaded?.setNeedsLayout() }

    /// A bar with a large title has another height for each place the page can
    /// be at. UIKit tells only the one it has now, so it is asked for those at
    /// either end.
    private func measureBar() {
        guard let shown, shown.large else {
            if folding != nil { drawn.underBar(nil) }
            (measured, folding) = (nil, nil)
            return
        }
        switch search.state {
        case .aside: break
        // With the title's place the field has a bar that only it changes.
        case .opening:
            return ease(to: folding.map { FoldingBar(foot: $0.foot - $0.title, title: 0, above: 0) })
        case .open: return drawn.underBar(nil)
        // UIKit ends a search with its field still in sight.
        case .closing:
            return ease(to: folding.map { FoldingBar(foot: $0.foot + $0.above, title: $0.title, above: 0) })
        }
        guard let around = navigationController, around.topViewController === self, view.window != nil else { return }
        let measure = BarMeasure(
            width: view.bounds.width, text: traitCollection.preferredContentSizeCategory, under: shown.under != nil)
        guard measure != measured else { return }
        measured = measure
        let foot = { [drawn, view] (offset: CGFloat) -> CGFloat in
            drawn!.barTried(offset)
            around.view.setNeedsLayout()
            around.view.layoutIfNeeded()
            return view!.safeAreaInsets.top
        }
        let (tallest, least) = (foot(-1000), foot(1000))
        let above = search.pullsIn
        folding = FoldingBar(foot: tallest - above, title: tallest - above - least, above: above)
        // Told first, or a page that comes up would be seen under the folded
        // bar for a moment.
        drawn.underBar(folding)
        drawn.barTried(nil)
        UIView.performWithoutAnimation { drawn.view.layoutIfNeeded() }
    }

    public func writes(in fields: [DrawnPageField]) {
        self.fields.show(fields)
        // One who scrolls what was found has done writing.
        let finds = fields.contains {
            switch $0.field {
            case .findFiles, .reviewSearch: true
            default: false
            }
        }
        if finds { drawn?.view.keyboardDismissMode = .onDrag }
    }
    public func clear(_ field: FieldId) { fields.clear(field) }
    public func finishWriting() { fields.finish() }
    public func beginReport() { phone.beginReport() }
    public func leaveField() { view.endEditing(true) }

    public func turnWeb(forward: Bool) { hosted?.turn(forward: forward) }
    public func paste() { hosted?.paste() }

    public func pick(photos: Bool, for field: FieldId) {
        let at = fields.caret(in: field)
        leaveField()
        picker.ask(photos: photos, over: self) { [phone] picked in
            switch field {
            case .message(let chat): phone.act(.composer(chat, .write(.attach(files: picked, at: at))))
            default: break
            }
        }
    }

    public func attach(to field: FieldId) {
        attachCards?.close()
        // The page is where this view is.
        let cards = AttachCards.show(over: view, above: { [weak self] in
            self?.drawn.messageBox() ?? .zero
        }, design: design) { [weak self] in self?.pick(photos: $0 == .photo, for: field) }
        cards.onClose = { [weak self] in self?.drawn.attachClosed() }
        attachCards = cards
    }

    private func field(_ field: DrawnPageField) -> any PageField {
        switch field.field {
        case .message(let id):
            if let chat = mirror.chat(id) { return ComposerFieldView(chat: chat, phone: phone, design: design) }
        default: break
        }
        return PlainPageField(field, phone: phone, design: design) { [phone, mirror] in
            guard case .address(let chat, let id) = field.field else { return false }
            let page = { mirror.chat(chat)?.parts.previews?.pages.first { $0.id == id } }
            guard let there = page() else { return false }
            phone.press(there.visit)
            return page()?.mistyped == nil
        }
    }

    /// What is asked before something is done here, or said of what was not.
    private var question: DrawnPageQuestions.Question? {
        switch place {
        case .tab(.devices), .device:
            return mirror.shared.pages.devices?.problem.map { problem in
                .init(
                    title: problem.name, message: PhoneNoticeWords.notTaken(problem.why), over: .alert,
                    yes: nil, no: (String(localized: "OK"), problem.putAway))
            }
        default: break
        }
        guard let parts = chat.flatMap(mirror.chat)?.parts else { return nil }
        if case .page(.tool(let id, .terminal)) = place { return terminalQuestion(id, parts.terminals) }
        // The chat's message box asks of its comments too, over a review it was
        // written from: of the two screens only the one in sight can ask.
        if let asked = parts.review?.question { return .init(asked) }
        guard talks, let asked = parts.card?.stopping, asked.job == nil else { return nil }
        return .init(
            title: String(localized: "Stop \(parts.agent.name)?"), message: ChatWords.stopSubagentLeaves,
            over: .actionSheet, yes: (String(localized: "Stop"), asked.stop),
            no: (String(localized: "Cancel"), asked.keep))
    }
}

extension DrawnPageScreen {
    /// What a terminal asks before it is done.
    private func terminalQuestion(_ chat: ChatId, _ terminals: TerminalsView?) -> DrawnPageQuestions.Question? {
        let cancel = String(localized: "Cancel")
        if let asked = terminals?.screen?.paste {
            return .init(
                title: String(localized: "Paste Several Lines?"),
                message: String(localized: "Each line runs as a command as soon as it is pasted."), over: .alert,
                yes: (String(localized: "Paste"), asked.paste), no: (cancel, asked.keep), warns: false)
        }
        if let asked = terminals?.screen?.ending {
            return .init(
                title: String(localized: "End Terminal?"), message: TerminalWords.endQuestion(running: asked.command),
                over: .alert, yes: (String(localized: "End"), asked.end), no: (cancel, asked.keep))
        }
        guard let asked = terminals?.naming else { return nil }
        var held = asked.name
        return .init(
            title: String(localized: "Rename Terminal"), message: "", over: .alert,
            yes: (String(localized: "Rename"), asked.rename), no: (cancel, asked.cancel), warns: false,
            writes: (asked.name.words.text, { [phone] now in
                guard let edit = held.typed(Words(text: now, files: [])) else { return }
                phone.act(.terminals(chat, .name(edit)))
            }))
    }
}

/// Asks one question at a time over a screen, as the core has it to ask.
@MainActor
final class DrawnPageQuestions {
    struct Question {
        let title: String
        let message: String
        let over: UIAlertController.Style
        /// What it warns of, if there is anything to say yes to.
        let yes: (name: String, does: AmuxAppCore.Offer)?
        let no: (name: String, does: AmuxAppCore.Offer)
        /// Whether saying yes loses something.
        let warns: Bool
        /// What is written in answer: what stands there at first, and where
        /// what the person makes of it goes.
        let writes: (first: String, typed: (String) -> Void)?

        init(
            title: String, message: String, over: UIAlertController.Style,
            yes: (String, AmuxAppCore.Offer)?, no: (String, AmuxAppCore.Offer), warns: Bool = true,
            writes: (String, (String) -> Void)? = nil
        ) {
            self.title = title
            self.message = message
            self.over = over
            self.yes = yes
            self.no = no
            self.warns = warns
            self.writes = writes
        }

        init(_ asked: ReviewQuestion) {
            let cancel = String(localized: "Cancel")
            switch asked {
            case .discard(let count, let confirm, let no):
                self.init(
                    title: ChatWords.discardDrafts(count), message: ChatWords.discardDraftsDetail,
                    over: .actionSheet, yes: (String(localized: "Discard Drafts"), confirm), no: (cancel, no))
            case .startOver(_, let confirm, let no):
                self.init(
                    title: ChatWords.startOverQuestion, message: ChatWords.startOverDetail,
                    over: .actionSheet, yes: (String(localized: "Start Over"), confirm), no: (cancel, no))
            case .delete(let confirm, let no):
                self.init(
                    title: ChatWords.deleteCommentQuestion, message: ChatWords.deleteCommentDetail,
                    over: .actionSheet, yes: (String(localized: "Delete"), confirm), no: (cancel, no))
            }
        }
    }

    private let phone: PhoneDoing
    private var alert: UIAlertController?
    /// As it stands now: what an answer does follows what is written.
    private var asked: Question?

    init(phone: PhoneDoing) { self.phone = phone }

    func ask(_ question: Question?, over screen: UIViewController) {
        asked = question
        if let alert, alert.title == question?.title, alert.message ?? "" == question?.message { return }
        let animated = !AmuxEnvironment.current.motionDisabled
        if let old = alert {
            alert = nil
            // Asked again once it is gone, for what there is to ask then.
            return old.dismiss(animated: animated) { [weak screen] in screen?.setNeedsUpdateProperties() }
        }
        guard let question, screen.viewIfLoaded?.window != nil, screen.presentedViewController == nil else { return }
        let asks = UIAlertController(
            title: question.title, message: question.message.isEmpty ? nil : question.message, preferredStyle: question.over)
        let typedInto = question.writes == nil ? nil : screen.view.holdsKeyboard
        let answer = { [weak self] (does: (Question) -> AmuxAppCore.Offer?) in
            // The alert's own field takes the keyboard, and it goes with it.
            typedInto?.becomeFirstResponder()
            guard let self else { return }
            alert = nil
            if let does = asked.flatMap(does) { phone.press(does) }
        }
        if let (first, typed) = question.writes {
            asks.addTextField { field in
                field.text = first
                field.clearButtonMode = .whileEditing
                field.addAction(UIAction { [weak field] _ in typed(field?.text ?? "") }, for: .editingChanged)
            }
        }
        if let (name, _) = question.yes {
            asks.addAction(UIAlertAction(title: name, style: question.warns ? .destructive : .default) { _ in
                answer { $0.yes?.does }
            })
        }
        asks.addAction(UIAlertAction(title: question.no.name, style: .cancel) { _ in answer { $0.no.does } })
        alert = asks
        screen.present(asks, animated: animated)
    }
}

extension UIView {
    /// The one of these views that has the keyboard.
    fileprivate var holdsKeyboard: UIView? {
        isFirstResponder ? self : subviews.lazy.compactMap(\.holdsKeyboard).first
    }
}

/// The system's own pull to refresh on a page that can be read again.
@MainActor
final class PagePull: NSObject {
    private let pulls: () -> DrawnBarPull?
    private lazy var control = made()
    /// It has not been seen for long enough to go yet.
    private var new: Task<Void, Never>?

    init(_ pulls: @escaping () -> DrawnBarPull?) {
        self.pulls = pulls
        super.init()
    }

    private func made() -> UIRefreshControl {
        let control = UIRefreshControl()
        control.addTarget(self, action: #selector(pulled), for: .valueChanged)
        // The page itself fills all that the scroll view shows.
        control.layer.zPosition = 1
        return control
    }

    func sync(on view: UIScrollView?) {
        guard let view else { return }
        defer {
            let wants = pulls() == nil ? nil : control
            if view.refreshControl !== wants { view.refreshControl = wants }
        }
        // Only a pull shows it, and not a refresh asked for in another way.
        guard new == nil, control.isRefreshing, pulls()?.going != true else { return }
        control.endRefreshing()
        // Out of sight it would turn for ever: it stops once the page is back
        // at its top, which what was read may have put far above.
        if view.contentOffset.y > -view.safeAreaInsets.top { control = made() }
    }

    @objc private func pulled() {
        pulls()?.act()
        // The page says a moment later that it is being read, or never where
        // that took no time.
        new = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(600))
            guard let self else { return }
            new = nil
            sync(on: control.superview as? UIScrollView)
        }
    }
}

/// What the heights of a bar with a large title depend on.
private struct BarMeasure: Equatable {
    let width: CGFloat
    let text: UIContentSizeCategory
    let under: Bool
}

/// Tells when it is laid out.
final class LaidOutView: UIView {
    private let laidOut: () -> Void

    init(_ laidOut: @escaping () -> Void) {
        self.laidOut = laidOut
        super.init(frame: .zero)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func layoutSubviews() {
        super.layoutSubviews()
        laidOut()
    }
}
