import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// The confirmation before an agent is deleted, as a sheet on the window.
///
/// It says what goes in the words the phone's confirmation uses. A system
/// dialog would not do: what it says changes once the agent's host has said
/// what the delete takes, and a dialog's words are fixed when it opens.
/// Until the answer comes the sheet says it is checking, with a spinner by
/// the buttons. When the answer is that uncommitted work goes, Delete is
/// drawn solid red.
public struct DeleteSheet: View {
    let card: FleetCard
    /// What goes from the disk: nil where nothing does.
    let warning: DeleteWarning?
    let delete: Offer
    let cancel: Offer
    @Environment(\.desk) private var desk

    public init(card: FleetCard, warning: DeleteWarning?, delete: Offer, cancel: Offer) {
        self.card = card
        self.warning = warning
        self.delete = delete
        self.cancel = cancel
    }

    public var body: some View {
        let checking = DeleteWords.awaitsAnswer(warning)
        VStack(alignment: .leading, spacing: 18) {
            HStack(alignment: .top, spacing: 14) {
                Icon(.trash2, size: 18)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 36, height: 36)
                    // A quiet fill that reads on the sheet's raised ground, as the
                    // buttons' does.
                    .background(RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Color.primary.opacity(0.065)))
                VStack(alignment: .leading, spacing: 6) {
                    Text("Delete \u{201C}\(card.name)\u{201D}?")
                        .font(.ui(.title, weight: .semibold))
                        .fixedSize(horizontal: false, vertical: true)
                    Text(message)
                        .font(.ui(.body))
                        .foregroundStyle(Palette.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityIdentifier("fleet.delete.message")
                }
            }
            HStack(spacing: 8) {
                if checking {
                    ProgressView().controlSize(.small)
                        .accessibilityLabel("Checking for uncommitted changes")
                }
                Spacer()
                Button("Cancel", role: .cancel) { desk.press(cancel) }
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button("Delete", role: .destructive) { desk.press(delete) }
                .buttonStyle(DestroyButtonStyle(solid: true))
                .disabled(checking || delete.ready == nil)
                .help(checking ? "Checking what gets deleted…" : "Delete this agent")
            }
        }
        .padding(20)
        .frame(width: 440)
        .textTiers()
        .background(Palette.raised)
    }

    /// The shared words, the branch's name in the monospaced face and
    /// kept on one line: a name like fix-scroll-jump otherwise breaks at
    /// its hyphens and reads as two words.
    private var message: AttributedString {
        var said = AttributedString(DeleteWords.message(descendants: card.descendants, warning: warning))
        guard let branch = Self.branch(warning), !branch.isEmpty,
            let range = said.range(of: "branch \(branch)")
        else { return said }
        var name = AttributedString(branch.replacingOccurrences(of: "-", with: "\u{2011}"))
        name.font = .mono(.callout)
        let start = said.index(range.lowerBound, offsetByCharacters: "branch ".count)
        said.replaceSubrange(start..<range.upperBound, with: name)
        return said
    }

    private static func branch(_ warning: DeleteWarning?) -> String? {
        switch warning {
        case .goes(let goes)?: goes.branch
        case .checking?, .unknown?, nil: nil
        }
    }
}

/// Delete's button: red words on the quiet fill, or solid red with white
/// words when what it destroys cannot be had back.
private struct DestroyButtonStyle: ButtonStyle {
    let solid: Bool
    @Environment(\.isEnabled) private var enabled
    @State private var hovering = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.ui(.body, weight: solid ? .medium : .regular))
            .lineLimit(1)
            .foregroundStyle(solid ? Color.white : Palette.failure)
            .padding(.horizontal, 12)
            .frame(height: 28)
            .background(
                RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                    .fill(solid ? Palette.failure : Color.primary.opacity(hovering ? 0.1 : 0.065)))
            .opacity(configuration.isPressed ? 0.75 : (enabled ? 1 : 0.45))
            .contentShape(RoundedRectangle(cornerRadius: Radius.control, style: .continuous))
            .onHover { hovering = $0 }
    }
}
