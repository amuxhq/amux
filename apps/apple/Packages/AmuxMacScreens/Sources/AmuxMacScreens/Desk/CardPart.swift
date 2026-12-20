import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// What goes on around the chat, beside it where there is room: drawn to fit
/// the room it is given.
@MainActor
public final class CardPartView: MacView {
    private static let maxCachedCards = 3

    private var chat: ChatMirror
    private let desk: DeskDoing
    private var cachedCards: [(id: ChatId, view: ChatCardView)] = []
    private var activeCardView: ChatCardView?
    public var onHeightChanged: (@MainActor () -> Void)?

    public init(chat: ChatMirror, desk: DeskDoing = DeskDoing()) {
        self.chat = chat
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
    }

    public func update(chat next: ChatMirror) {
        guard chat !== next else { return }
        chat = next
        setNeedsUpdateProperties()
    }

    public func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        guard let activeCardView, !activeCardView.isHidden else { return 0 }
        return activeCardView.preferredHeight(forWidth: width)
    }

    public override func updateProperties() {
        super.updateProperties()
        let openFolder = chat.parts.agent.menu?.openFolder ?? .hidden
        guard let card = chat.parts.card else {
            activeCardView?.setSurfaceActive(false)
            activeCardView?.isHidden = true
            isHidden = true
            return
        }

        let target: ChatCardView
        if let index = cachedCards.firstIndex(where: { $0.id == chat.id }) {
            let entry = cachedCards.remove(at: index)
            cachedCards.append(entry)
            target = entry.view
            target.update(card: card, openFolder: openFolder)
        } else {
            let view = ChatCardView(card: card, openFolder: openFolder, desk: desk)
            view.onHeightChanged = { [weak self] in self?.onHeightChanged?() }
            addSubview(view)
            NSLayoutConstraint.activate([
                view.topAnchor.constraint(equalTo: topAnchor),
                view.leadingAnchor.constraint(equalTo: leadingAnchor),
                view.trailingAnchor.constraint(equalTo: trailingAnchor),
                view.bottomAnchor.constraint(lessThanOrEqualTo: bottomAnchor),
            ])
            cachedCards.append((chat.id, view))
            while cachedCards.count > Self.maxCachedCards {
                let evicted = cachedCards.removeFirst()
                evicted.view.removeFromSuperview()
            }
            target = view
        }

        let swapped = activeCardView !== target
        for entry in cachedCards where entry.view !== target {
            if !entry.view.isHidden { entry.view.isHidden = true }
            entry.view.setSurfaceActive(false)
        }
        if target.isHidden { target.isHidden = false }
        target.setSurfaceActive(isSurfaceActive)
        activeCardView = target
        if isHidden { isHidden = false }
        if swapped {
            onHeightChanged?()
        }
    }

    public override func propagateSurfaceActive(_ active: Bool) {
        for entry in cachedCards {
            let shouldBeActive = active && !isHidden && entry.view === activeCardView
            entry.view.setSurfaceActive(shouldBeActive)
        }
    }
}

/// The ask the agent waits on, in place of the composer.
@MainActor
public final class AsksPartView: MacView {
    private var chat: ChatMirror
    private var asks: AsksView
    private let desk: DeskDoing
    private let askCardView: AskCardView

    public var onHeightChanged: (@MainActor () -> Void)? {
        get { askCardView.onHeightChanged }
        set { askCardView.onHeightChanged = newValue }
    }

    public init(chat: ChatMirror, asks: AsksView, desk: DeskDoing = DeskDoing()) {
        self.chat = chat
        self.asks = asks
        self.desk = desk
        self.askCardView = AskCardView(
            chat: chat.id,
            asks: asks,
            stop: .hidden,
            desk: desk
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(askCardView)
    }

    public func update(chat next: ChatMirror, asks nextAsks: AsksView) {
        guard chat !== next || asks != nextAsks else { return }
        chat = next
        asks = nextAsks
        setNeedsUpdateProperties()
    }

    public override func updateProperties() {
        super.updateProperties()
        askCardView.update(chat: chat.id, asks: asks, stop: chat.parts.composer.stop)
    }
}
