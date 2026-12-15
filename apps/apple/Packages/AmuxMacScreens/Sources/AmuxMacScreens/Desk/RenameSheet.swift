import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// Renaming an agent: its name as typed, kept by the core, and why the last
/// try was refused.
struct RenameSheet: View {
    let profile: ByteKey
    let card: FleetCard
    let name: Given
    let refused: NotDone?
    let rename: Offer
    let cancel: Offer
    @Environment(\.desk) private var desk

    static func words(_ refused: NotDone) -> String {
        switch refused {
        case .unreachable: "Its device can’t be reached."
        case .notCarried(let why), .unpaired(let why), .refused(let why): why
        case .mayHaveBeen: "No answer came, so it may have been renamed."
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Rename \u{201C}\(card.name)\u{201D}").font(.ui(.title, weight: .semibold))
            GivenField(.agentName(ChatId(profile: profile, agent: card.agent)), given: name, prompt: "Name")
                .onSubmit { desk.press(rename) }
            if let refused {
                Text(Self.words(refused))
                    .font(.ui(.body))
                    .foregroundStyle(Palette.failure)
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack(spacing: 8) {
                Spacer()
                Button("Cancel", role: .cancel) { desk.press(cancel) }
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button("Rename") { desk.press(rename) }
                    .buttonStyle(AccentButtonStyle())
                    .keyboardShortcut(.defaultAction)
                    .disabled(rename.ready == nil)
            }
        }
        .padding(20)
        .frame(width: 400)
        .textTiers()
        .background(Palette.raised)
    }
}
