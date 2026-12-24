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
        self?.leaveField()
    }
    private var shown: DrawnBar?
    /// How tall the page was when its sheet was last fitted to it.
    private var height: CGFloat = 0
    /// The frozen screen the page was given.
    private var frozen: UInt64?
    private lazy var picker = AttachmentPicker(phone.picked)
    private lazy var questions = DrawnPageQuestions(phone: phone)
    /// A chat's overview, which comes in over its page.
    private var slide: OverviewSlide?
    private var overviewCard: DrawnOverviewCard?
    private lazy var overviewStands = LaidOutView { [weak self] in self?.slide?.sync() }

    private init(_ place: PhonePlace, mirror: PhoneMirror, phone: PhoneDoing, design: Design) {
        self.place = place
        self.mirror = mirror
        self.phone = phone
        super.init(design: design)
    }

    /// None where the page is this package's to draw.
    public static func drawing(
        _ place: PhonePlace, mirror: PhoneMirror, phone: PhoneDoing, design: Design
    ) -> DrawnPageScreen? {
        let screen = DrawnPageScreen(place, mirror: mirror, phone: phone, design: design)
        // Told its bar and its fields as it is made.
        guard let drawn = phone.drawnPage(place, screen) else { return nil }
        screen.drawn = drawn
        screen.fields.page = drawn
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
        view.addPinnedSubview(drawn.view)
        drawn.view.topEdgeEffect.style = .soft
        setContentScrollView(drawn.view, for: .top)
        if talks {
            drawn.overviewPlace()?.addSubview(overviewStands)
            slide = OverviewSlide(over: self, phone: phone, design: design)
        }
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        drawn.onScreen(true)
        fields.takeWords()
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
        guard case .sheet = place, let sheet = navigationController?.sheetPresentationController else { return }
        let wants = drawn.view.intrinsicContentSize.height
        guard wants != height else { return }
        height = wants
        sheet.animateChanges { sheet.invalidateDetents() }
    }

    public override func updateProperties() {
        super.updateProperties()
        showFrozen()
        slide?.update()
        ask()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        if let shown { bar.show(shown, traits: traitCollection) }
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

    func overviewCard(room: CGFloat?) -> any OverviewCard {
        if let made = overviewCard { return made }
        guard let made = DrawnOverviewCard.of(overviewOf, phone: phone, over: self, design: design) else {
            preconditionFailure("the core draws a chat's page and not its overview")
        }
        made.resized = { [weak self] in self?.slide?.cardResized() }
        overviewCard = made
        return made
    }

    func overviewTurned() {}

    // MARK: - What the page asks

    public func show(_ bar: DrawnBar) {
        let grows = bar.large && shown?.under != bar.under
        shown = bar
        self.bar.show(bar, traits: traitCollection)
        // A bar that a second line makes taller keeps the title where it was,
        // as if the page had been scrolled by as much, until it is measured.
        if grows { navigationController?.navigationBar.sizeToFit() }
    }

    public func writes(in fields: [DrawnPageField]) { self.fields.show(fields) }
    public func clear(_ field: FieldId) { fields.clear(field) }
    public func finishWriting() { fields.finish() }
    public func beginReport() { phone.beginReport() }
    public func leaveField() { view.endEditing(true) }

    public func pick(photos: Bool, for field: FieldId) {
        let at = fields.caret(in: field)
        leaveField()
        picker.ask(photos: photos, over: self) { [phone] picked in
            switch field {
            case .message(let chat): phone.act(.composer(chat, .write(.attach(files: picked, at: at))))
            case .newAgent(let profile): phone.act(.newAgent(profile, .write(.attach(files: picked, at: at))))
            default: break
            }
        }
    }

    private func field(_ field: DrawnPageField) -> any PageField {
        switch field.field {
        case .message(let id):
            if let chat = mirror.chat(id) { return ComposerFieldView(chat: chat, phone: phone, design: design) }
        case .newAgent:
            return NewAgentPageField(mirror: mirror, phone: phone, design: design)
        default: break
        }
        return PlainPageField(field, phone: phone, design: design)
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
        // A chat asks only of the comments in its own message.
        if let asked = parts.review?.question, !talks || parts.review?.page == nil {
            return .init(asked)
        }
        guard talks, let asked = parts.card?.stopping, asked.job == nil else { return nil }
        return .init(
            title: String(localized: "Stop \(parts.agent.name)?"), message: ChatWords.stopSubagentLeaves,
            over: .actionSheet, yes: (String(localized: "Stop"), asked.stop),
            no: (String(localized: "Cancel"), asked.keep))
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

        init(
            title: String, message: String, over: UIAlertController.Style,
            yes: (String, AmuxAppCore.Offer)?, no: (String, AmuxAppCore.Offer)
        ) {
            self.title = title
            self.message = message
            self.over = over
            self.yes = yes
            self.no = no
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

    init(phone: PhoneDoing) { self.phone = phone }

    func ask(_ question: Question?, over screen: UIViewController) {
        if let alert, alert.title == question?.title, alert.message == question?.message { return }
        let animated = !AmuxEnvironment.current.motionDisabled
        if let old = alert {
            alert = nil
            // Asked again once it is gone, for what there is to ask then.
            return old.dismiss(animated: animated) { [weak screen] in screen?.setNeedsUpdateProperties() }
        }
        guard let question, screen.viewIfLoaded?.window != nil, screen.presentedViewController == nil else { return }
        let asks = UIAlertController(
            title: question.title, message: question.message, preferredStyle: question.over)
        let answer = { [weak self, phone] (does: AmuxAppCore.Offer) in
            self?.alert = nil
            phone.press(does)
        }
        if let (name, does) = question.yes {
            asks.addAction(UIAlertAction(title: name, style: .destructive) { _ in answer(does) })
        }
        let (name, does) = question.no
        asks.addAction(UIAlertAction(title: name, style: .cancel) { _ in answer(does) })
        alert = asks
        screen.present(asks, animated: animated)
    }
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
