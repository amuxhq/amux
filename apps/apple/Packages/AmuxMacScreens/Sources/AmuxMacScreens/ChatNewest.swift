import AmuxAppCore
import AmuxValues
import AmuxWords
import QuickLook
import Quartz
import SwiftUI

/// The way back to the newest row the feed offers, as the phone offers it:
/// "New activity" while rows that arrived are held for a reader in history,
/// otherwise a round arrow while they are away from the bottom.
public enum NewestOffer: Equatable, Sendable {
    case newActivity
    case arrow

    @MainActor
    public static func of(_ chat: any ChatSurface) -> NewestOffer? {
        if chat.newActivity { return .newActivity }
        return chat.following ? nil : .arrow
    }
}

struct ToNewest: View {
    let chat: any ChatSurface

    var body: some View {
        Group {
            switch NewestOffer.of(chat) {
            case .newActivity?:
                Button { chat.jumpToNewest() } label: {
                    HStack(spacing: 5) {
                        Icon(.arrowDown, size: 12)
                        Text("New activity")
                    }
                    .font(.ui(.meta, weight: .medium))
                    .padding(.horizontal, 12)
                    .frame(height: 28)
                    .background(Capsule().fill(Palette.raised))
                    .overlay(Capsule().strokeBorder(Palette.line))
                    .elevation(.raised)
                    .contentShape(Capsule())
                }
                .help("Go to newest")
            case .arrow?:
                Button { chat.jumpToNewest() } label: {
                    Icon(.arrowDown, size: 14)
                        .frame(width: 28, height: 28)
                        .background(Circle().fill(Palette.raised))
                        .overlay(Circle().strokeBorder(Palette.line))
                        .elevation(.raised)
                        .contentShape(Circle())
                }
                .help("Go to newest")
                .accessibilityLabel("Go to newest")
            case nil:
                EmptyView()
            }
        }
        .buttonStyle(.plain)
        .padding(.bottom, 10)
    }
}


/// Prompts waiting their turn, each to take back or send now.
/// Messages this Mac sent that may not have reached the agent: each can be
/// sent again or put away, as the core offers.
struct LostList: View {
    let lost: [UnderwayView]
    var host: String = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(lost.enumerated()), id: \.offset) { _, one in
                let isLost = one.prompt.underway == .mayNotHaveArrived
                HStack(spacing: 8) {
                    Icon(isLost ? .circleAlert : .clock, size: 12)
                        .foregroundStyle(isLost ? Palette.failure : Palette.textTertiary)
                    Text(ChatWords.text(of: one.prompt.text)).lineLimit(1)
                    Text(ChatWords.underway(one.prompt.underway, host: host) ?? "queued")
                        .foregroundStyle(Palette.textTertiary)
                    Spacer()
                    ActButton("Send Again", one.resend).buttonStyle(.link)
                    ActButton("Discard", one.discard).buttonStyle(.link)
                }
                .font(.ui(.meta))
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.well))
    }
}

struct QueueList: View {
    /// Each with what sends it now and what takes it back, where it can be.
    let queue: [(row: QueuedRow, sendNow: (() -> Void)?, takeBack: (() -> Void)?)]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(Array(queue.enumerated()), id: \.offset) { _, queued in
                HStack(spacing: 8) {
                    Icon(.clock, size: 12).foregroundStyle(Palette.textTertiary)
                    Text(ChatWords.text(of: queued.row.text)).lineLimit(1)
                    Text(ChatWords.queued(queued.row)).foregroundStyle(Palette.textTertiary)
                    Spacer()
                    if let sendNow = queued.sendNow {
                        Button("Send Now", action: sendNow).buttonStyle(.link)
                    }
                    if let takeBack = queued.takeBack {
                        Button("Take Back", action: takeBack).buttonStyle(.link)
                    }
                }
                .font(.ui(.meta))
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.well))
    }
}
