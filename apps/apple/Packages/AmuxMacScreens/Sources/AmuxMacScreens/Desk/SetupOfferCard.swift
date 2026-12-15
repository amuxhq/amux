import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// What setting up offers once its run is over, for the foot of the agent
/// list: finishing what was put off, where the first agent a phone started
/// came from, and the latest card of what to try next.
public struct SetupOfferCard: View {
    let mirror: DeskMirror
    /// The list is tall enough for a card's picture and a few agents.
    let pictured: Bool

    public init(mirror: DeskMirror, pictured: Bool = true) {
        self.mirror = mirror
        self.pictured = pictured
    }

    public var body: some View {
        let pages = mirror.shared.pages
        if let home = pages.setup?.home {
            VStack(alignment: .leading, spacing: 8) {
                if let finish = home.finish {
                    FinishSettingUp(finish: finish)
                }
                if let started = home.started {
                    Text("Started from \(started.device)")
                        .font(.ui(.meta))
                        .foregroundStyle(Palette.textSecondary)
                        .padding(.horizontal, 10)
                }
                // The trial comes last and is what shows once it is
                // offered, so leaving the phone's card alone never keeps it
                // away.
                if let card = home.cards.last {
                    OfferCard(
                        card: card.card, pictured: pictured, dismiss: card.dismiss,
                        openTrial: pages.account?.account.getPro ?? .hidden
                    )
                    .id(card.card)
                    .transition(.opacity)
                }
            }
            .animation(.easeOut(duration: 0.25), value: home.cards.last?.card)
        }
    }
}

/// "Finish setting up", with the steps left, until they are done or it is
/// dismissed: an ordinary row, its dismiss shown under the pointer.
private struct FinishSettingUp: View {
    let finish: SetupFinish
    @Environment(\.desk) private var desk
    @State private var hovering = false

    var body: some View {
        Button { desk.press(finish.finish) } label: {
            HStack(spacing: 8) {
                Icon(.listChecks, size: 15).foregroundStyle(Palette.textSecondary).frame(width: 18)
                Text("Finish setting up").lineLimit(1)
                Spacer(minLength: 4)
                if !hovering {
                    Text("\(finish.left)").font(.ui(.meta)).foregroundStyle(Palette.textTertiary).monospacedDigit()
                }
            }
            .font(.ui(.row))
            .padding(.horizontal, 10)
            .frame(height: 30)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .disabled(finish.finish.ready == nil)
        .whyNot(finish.finish.why)
        .overlay(alignment: .trailing) {
            if hovering, let dismiss = finish.dismiss.ready {
                BarButton(symbol: .x, help: "Don’t show again", size: 12) { desk.act(dismiss) }
                    .padding(.trailing, 2)
            }
        }
        .onHover { hovering = $0 }
    }
}
