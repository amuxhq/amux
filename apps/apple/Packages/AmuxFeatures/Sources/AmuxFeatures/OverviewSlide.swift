import AmuxAppCore
import AmuxDesign
import AmuxValues
import AmuxWords
import UIKit

/// The screen of a chat that its overview comes in over.
@MainActor
protocol OverviewUnder: UIViewController {
    var overviewOf: ChatId { get }
    /// What there is to say of the chat there; none while it has no overview.
    var overview: AmuxAppCore.CardView? { get }
    /// How far what stands at the chat's foot reaches up from the end of the
    /// screen's safe room, for the tab to stand over.
    var overviewStandsOver: CGFloat { get }
    /// The card with what is on it now, made where there is none.
    func overviewCard(room: CGFloat?) -> any OverviewCard
    /// The person turned to the overview.
    func leaveField()
    func overviewTurned()
}

/// What comes in: it is asked its height by `systemLayoutSizeFitting`.
@MainActor
protocol OverviewCard: UIView {
    /// Whether any of it shows.
    func setActive(_ active: Bool)
}

/// Brings a chat's overview in from the right and back, at a tap, under a
/// finger, or as the core has it open, and teaches that it is there.
@MainActor
final class OverviewSlide: NSObject, UIGestureRecognizerDelegate {
    private unowned let under: any OverviewUnder
    private let phone: PhoneDoing
    private let drawer: OverviewDrawerView
    private weak var edgePan: UIScreenEdgePanGestureRecognizer?

    private var reveal = OverviewReveal()
    private var card: (any OverviewCard)?
    private var tabSpeaks = false
    private var speakingTask: Task<Void, Never>?
    /// How much of the card showed as the finger took it.
    private var taken: CGFloat = 0
    /// What the tab says while a finger has it, though it is over meanwhile.
    private var heldWork: AmuxWords.LiveWork?
    private var lastLiveWork: AmuxWords.LiveWork?
    private var lastOpen: Bool?

    var isOpen: Bool { reveal.open }

    /// Puts it over all that is on the screen by now.
    init(over under: any OverviewUnder, phone: PhoneDoing, design: Design) {
        self.under = under
        self.phone = phone
        drawer = OverviewDrawerView(design: design)
        super.init()
        under.view.addPinnedSubview(drawer)
        drawer.onClose = { [weak self] in self?.close() }
        drawer.tabView.onTap = { [weak self] in self?.open() }
        drawer.tabView.onPanChanged = { [weak self] in self?.drag(by: $0) }
        drawer.tabView.onPanEnded = { [weak self] in self?.settle(after: $0, velocity: $1) }
        drawer.onDismissPanChanged = { [weak self] in self?.drag(by: $0) }
        drawer.onDismissPanEnded = { [weak self] in self?.settle(after: $0, velocity: $1) }

        let pull = UIScreenEdgePanGestureRecognizer(target: self, action: #selector(pulledIn(_:)))
        pull.edges = .right
        pull.delegate = self
        under.view.addGestureRecognizer(pull)
        edgePan = pull
    }

    deinit { speakingTask?.cancel() }

    // MARK: - What the screen tells it

    /// Takes in what the core has now.
    func update() {
        guard let now = under.overview else {
            drawer.isHidden = true
            drawer.setCard(nil)
            card = nil
            return
        }
        if now.open != lastOpen {
            lastOpen = now.open
            if reveal.dragged == nil, reveal.open != now.open {
                slide(open: now.open, tellCore: false)
            }
        }
        drawer.isHidden = false
        if isVisible { showCard() } else { card?.setActive(false) }

        let live = Self.liveWork(now.live)
        if live != lastLiveWork {
            let before = lastLiveWork
            lastLiveWork = live
            announce(live, after: before)
        }
        sync()
    }

    /// Stands it where it is to be on the screen as that is laid out now.
    func sync() { sync(animated: false) }

    /// The card is taller or shorter than it was.
    func cardResized() {
        Motion.animateStandard { [drawer] in
            drawer.setNeedsLayout()
            drawer.layoutIfNeeded()
        }
    }

    /// The screen goes, and with it what it held off.
    func leaves() { letBack(true) }

    // MARK: - Moving it

    func open() {
        under.leaveField()
        hushTab()
        slide(open: true, tellCore: true)
    }

    func close() { slide(open: false, tellCore: true) }

    private func slide(open: Bool, tellCore: Bool) {
        if open { OverviewLesson(defaults: .standard).learned() }
        reveal = OverviewReveal(open: open)
        if open { showCard() } else { card?.setActive(false) }
        under.overviewTurned()
        sync(animated: true)
        if tellCore, let now = under.overview, now.open != open {
            phone.act(.card(under.overviewOf, open ? .open : .close))
        }
    }

    private func drag(by moved: CGFloat) {
        if reveal.dragged == nil {
            under.leaveField()
            hushTab()
            taken = drawer.liveShown
            heldWork = Self.liveWork(under.overview?.live)
            showCard()
        }
        reveal.dragged = taken + moved
        reveal.leaning = 0
        sync()
    }

    private func settle(after moved: CGFloat, velocity: CGFloat) {
        heldWork = nil
        slide(
            open: OverviewReveal.settles(
                open: taken + moved, of: travel, wasOpen: reveal.open, velocity: velocity),
            tellCore: true)
    }

    @objc private func pulledIn(_ pull: UIScreenEdgePanGestureRecognizer) {
        let moved = -pull.translation(in: under.view).x
        switch pull.state {
        case .began, .changed: drag(by: moved)
        case .ended, .cancelled: settle(after: moved, velocity: -pull.velocity(in: under.view).x)
        default: break
        }
    }

    func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
        gesture !== edgePan || !reveal.open && under.overview != nil
    }

    // MARK: - Where it stands

    private var isVisible: Bool { reveal.open || reveal.dragged != nil || reveal.leaning > 0 }

    private var cardWidth: CGFloat {
        let wideText = under.traitCollection.preferredContentSizeCategory >= .extraExtraLarge
        let screen = under.view.bounds.width > 0 ? under.view.bounds.width : 390
        return min(wideText ? 380 : 346, screen - 2 * OverviewDrawerView.inset)
    }

    private var travel: CGFloat { cardWidth + OverviewDrawerView.inset }

    private func showCard() {
        guard under.overview != nil else { return }
        let view = under.view!
        let room = view.bounds.height > 0
            ? view.bounds.height - view.safeAreaInsets.top - view.safeAreaInsets.bottom - 18 : nil
        let card = under.overviewCard(room: room)
        self.card = card
        drawer.setCard(card)
        card.setActive(true)
    }

    private func sync(animated: Bool, duration: TimeInterval = 0.3, damping: CGFloat = 0.92) {
        guard let now = under.overview else { return }
        drawer.update(
            shown: reveal.shown(of: travel),
            whole: travel,
            open: reveal.open,
            cardWidth: cardWidth,
            tabHeight: under.overviewStandsOver + 8,
            live: Self.liveWork(now.live) ?? heldWork,
            tabVisible: now.picking == nil && (!reveal.open || reveal.dragged != nil),
            tabSlim: !tabSpeaks || reveal.dragged != nil,
            animated: animated,
            duration: duration,
            damping: damping)
        letBack(!reveal.open && reveal.dragged == nil)
    }

    /// A swipe on the card moves the card, and would take the chat away too.
    private func letBack(_ lets: Bool) {
        let around = under.navigationController
        around?.interactivePopGestureRecognizer?.isEnabled = lets
        around?.interactiveContentPopGestureRecognizer?.isEnabled = lets
    }

    // MARK: - The tab

    private static func liveWork(_ live: AmuxAppCore.LiveWork?) -> AmuxWords.LiveWork? {
        guard let live else { return nil }
        return switch live {
        case .waiting(let name, let count): .waiting(name: name, count: Int(count))
        case .tasks(let done, let total): .tasks(done: Int(done), total: Int(total))
        case .subagents(let count): .subagents(Int(count))
        case .background(let count): .background(Int(count))
        }
    }

    private func hushTab() {
        speakingTask?.cancel()
        tabSpeaks = false
    }

    private func announce(_ live: AmuxWords.LiveWork?, after before: AmuxWords.LiveWork?) {
        guard let live else { return }
        guard before == nil || (live.needsYou && before?.needsYou == false) else { return }
        speakingTask?.cancel()
        speakingTask = Task { @MainActor [weak self] in
            guard let self else { return }
            // It may be left meanwhile, and would be gone before this is.
            let screen = under
            defer { withExtendedLifetime(screen) {} }
            tabSpeaks = true
            sync(animated: true)
            let env = AmuxEnvironment.current
            if !env.photographed, !env.reducesMotion, !UIAccessibility.isVoiceOverRunning,
               !reveal.open, reveal.dragged == nil, under.overview?.picking == nil,
               OverviewLesson(defaults: .standard).begins(in: under.overviewOf.agent)
            {
                try? await Task.sleep(for: .milliseconds(600))
                await leanIn()
            }
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled, !AmuxEnvironment.current.photographed else { return }
            tabSpeaks = false
            sync(animated: true)
        }
    }

    private func leanIn() async {
        for (far, hold) in [(CGFloat(92), 620), (CGFloat(40), 320)] {
            guard !Task.isCancelled, !reveal.open, reveal.dragged == nil else { return }
            reveal.leaning = far
            showCard()
            sync(animated: true, duration: 0.42, damping: 1.0)
            try? await Task.sleep(for: .milliseconds(hold))
            guard !Task.isCancelled, !reveal.open, reveal.dragged == nil else { return }
            reveal.leaning = 0
            card?.setActive(false)
            sync(animated: true, duration: 0.5, damping: 0.78)
            try? await Task.sleep(for: .milliseconds(700))
        }
    }
}
