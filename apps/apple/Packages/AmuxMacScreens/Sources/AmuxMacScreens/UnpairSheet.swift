import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// The confirmation before a device is unpaired, as a sheet on the window.
///
/// It leads with what the other device loses, since a lost phone is why most
/// people are here. It stays up until the device is gone from the list, and
/// says so when that fails: somebody who unpairs a lost phone has to know
/// whether it worked.
struct UnpairSheet: View {
    let question: UnpairQuestion
    @Environment(\.desk) private var desk

    var body: some View {
        let name = PlaceNames.host(question.name)
        VStack(alignment: .leading, spacing: 18) {
            HStack(alignment: .top, spacing: 14) {
                Icon(HostWords.symbol(question.platform), size: 18)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 36, height: 36)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Color.primary.opacity(0.065)))
                VStack(alignment: .leading, spacing: 6) {
                    Text("Unpair \(name)?")
                        .font(.ui(.title, weight: .semibold))
                        .fixedSize(horizontal: false, vertical: true)
                    Text(losing(name))
                        .font(.ui(.body))
                        .foregroundStyle(Palette.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                    OthersTick(
                        what: .unpair, names: question.others,
                        on: Binding(
                            get: { question.othersToo },
                            set: { desk.press($0 ? question.turnOn : question.turnOff) })
                    )
                    .padding(.top, 8)
                    if let failed = question.failed {
                        Text("It’s still paired: \(NotTakenWords.why(failed))")
                            .font(.ui(.body))
                            .foregroundStyle(Palette.failure)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.top, 4)
                    }
                }
            }
            HStack(spacing: 8) {
                if case .disabled = question.unpair {
                    ProgressView().controlSize(.small).accessibilityLabel("Unpairing")
                }
                Spacer()
                ActButton("Cancel", question.cancel)
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                ActButton(question.failed == nil ? "Unpair" : "Try Again", question.unpair)
                    .buttonStyle(PillButtonStyle(prominent: true, destructive: true))
            }
        }
        .padding(20)
        .frame(width: 440)
        .textTiers()
        .background(Palette.raised)
    }

    /// What it takes away from the other device first.
    private func losing(_ name: String) -> String {
        let reach =
            HostWords.runsAgents(question.platform)
            ? "\(name) can no longer reach this Mac, and its agents leave your list."
            : "\(name) can no longer reach this Mac."
        return "\(reach) To undo this, pair again."
    }
}

/// Why something done to a device was not done, as a person reads it.
enum NotTakenWords {
    static func why(_ why: NotTaken) -> String {
        switch why {
        case .notRunning: "The device couldn’t be reached."
        case .lost: "The answer was lost, so it may have been done."
        case .said(let words): words
        }
    }
}
