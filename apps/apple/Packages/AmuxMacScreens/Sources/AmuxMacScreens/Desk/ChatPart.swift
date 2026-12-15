import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The chat in the middle of the window: its rows down the reading width,
/// and under them the ask its agent waits on or the composer, with its card
/// beside them where there is room.
public struct ChatPart: View {
    let chat: ChatMirror
    let mirror: DeskMirror
    @Environment(\.desk) private var desk

    public init(chat: ChatMirror, mirror: DeskMirror) {
        self.chat = chat
        self.mirror = mirror
    }

    public var body: some View {
        VStack(spacing: 0) {
            Spacer()
            if let asks = chat.parts.asks {
                AsksPart(chat: chat, asks: asks)
            } else {
                ChatComposer(chat, files: desk.picked, bytes: { desk.blob($0.hash) }, act: desk.act)
                    .padding(.horizontal, 24)
                    .padding(.bottom, 18)
            }
        }
        .overlay(alignment: .topTrailing) { CardPart(chat: chat) }
    }
}
