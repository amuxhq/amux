import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// What goes on around the chat, beside it where there is room: drawn to
/// fit the room it is given.
public struct CardPart: View {
    let chat: ChatMirror

    public init(chat: ChatMirror) {
        self.chat = chat
    }

    public var body: some View {
        if let card = chat.parts.card {
            ChatCardView(chat: chat.id, card: card, openFolder: chat.parts.agent.menu?.openFolder ?? .hidden)
        }
    }
}

/// The ask the agent waits on, in place of the composer.
public struct AsksPart: View {
    let chat: ChatMirror
    let asks: AsksView

    public init(chat: ChatMirror, asks: AsksView) {
        self.chat = chat
        self.asks = asks
    }

    public var body: some View {
        AskCardView(chat: chat.id, asks: asks, stop: chat.parts.composer.stop)
    }
}
