import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// What goes on around the chat, beside it where there is room: drawn to fit
/// the room it is given.
@MainActor
public final class CardPartView: MacView {
    private var chat: ChatMirror
    private let desk: DeskDoing
    private var cardView: ChatCardView?
    public var onHeightChanged: (@MainActor () -> Void)?

    public init(chat: ChatMirror, desk: DeskDoing = DeskDoing()) {
        self.chat = chat
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        updateProperties()
        setNeedsUpdateProperties()
    }

    public func update(chat next: ChatMirror) {
        chat = next
        updateProperties()
        setNeedsUpdateProperties()
    }

    public func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        guard let cardView, !cardView.isHidden else { return 0 }
        return cardView.preferredHeight(forWidth: width)
    }

    public override func updateProperties() {
        super.updateProperties()
        let openFolder = chat.parts.agent.menu?.openFolder ?? .hidden
        if let card = chat.parts.card {
            if let cardView {
                cardView.isHidden = false
                cardView.update(card: card, openFolder: openFolder)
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
                cardView = view
            }
            isHidden = false
        } else {
            cardView?.isHidden = true
            isHidden = true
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
            stop: chat.parts.composer.stop,
            desk: desk
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(askCardView)
        updateProperties()
        setNeedsUpdateProperties()
    }

    public func update(chat next: ChatMirror, asks nextAsks: AsksView) {
        chat = next
        asks = nextAsks
        updateProperties()
        setNeedsUpdateProperties()
    }

    public override func updateProperties() {
        super.updateProperties()
        askCardView.update(chat: chat.id, asks: asks, stop: chat.parts.composer.stop)
    }
}
