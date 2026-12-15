import AmuxAppCore
import AmuxValues
import SwiftUI

/// What home offers next, one at a time at the foot of the agent list:
/// starting an agent from the phone just paired, then the trial. Each shows
/// what it gives on a phone, above its words. It goes for good with its
/// cross.
struct OfferCard: View {
    let card: HomeCard
    /// The sidebar is tall enough for the picture and a few agents.
    let pictured: Bool
    let dismiss: Offer
    /// The account's page that starts the trial.
    let openTrial: Offer

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if pictured { picture }
            VStack(alignment: .leading, spacing: 0) {
                Text(title)
                    .font(.ui(.body, weight: .semibold))
                    .padding(.trailing, pictured ? 0 : 18)
                Text(detail)
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .padding(.top, 4)
                if case .trial(let days) = card, openTrial.shown {
                    ActButton(openTrial) {
                        Text("Try Pro Free for \(days) Days").frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PillButtonStyle(prominent: true))
                    .padding(.top, 11)
                    Text("Nothing is charged today.")
                        .font(.ui(.caption))
                        .foregroundStyle(Palette.textTertiary)
                        .frame(maxWidth: .infinity)
                        .padding(.top, 7)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 12)
            .padding(.top, pictured ? 8 : 11)
            .padding(.bottom, 12)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
        .clipShape(RoundedRectangle(cornerRadius: Radius.card, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
        .overlay(alignment: .topTrailing) {
            ActButton(dismiss) { Icon(.x, size: 12).frame(width: 22, height: 22) }
                .buttonStyle(HoverButtonStyle(radius: 6))
                .foregroundStyle(Palette.textTertiary)
                .help("Dismiss")
                .accessibilityLabel("Dismiss")
                .padding(5)
        }
    }

    private var title: String {
        switch card {
        case .tryFromPhone(let phone): "Start one from \(phone)"
        case .trial: "Take your agents with you"
        }
    }

    private var detail: String {
        switch card {
        case .tryFromPhone: "Open amux there and tap\u{a0}+. The agent shows up in this list."
        case .trial: "Check in from your phone on any network, and get a notification when one needs you."
        }
    }

    private var picture: some View {
        Group {
            switch card {
            case .tryFromPhone: PhoneStartingAgent()
            case .trial: PhoneNotified()
            }
        }
        .frame(maxWidth: .infinity)
        .accessibilityHidden(true)
    }
}

/// How the phones in the pictures are drawn: an outline, cut off where the
/// rest of the phone would be.
private enum PhonePicture {
    static let width: CGFloat = 178
    static let height: CGFloat = 88
    /// The clear card between the phone's end and the card's edge.
    static let margin: CGFloat = 12

    static func outline(_ screen: some View, cut: Edge) -> some View {
        screen
            .frame(width: width, height: 150, alignment: cut == .bottom ? .top : .bottom)
            .background(RoundedRectangle(cornerRadius: 24, style: .continuous).fill(Palette.content))
            .overlay(
                RoundedRectangle(cornerRadius: 24, style: .continuous)
                    .strokeBorder(Palette.textQuaternary, lineWidth: 1.5))
            .padding(cut == .bottom ? .top : .bottom, margin)
            .frame(height: height, alignment: cut == .bottom ? .top : .bottom)
            .clipped()
            .mask {
                LinearGradient(
                    stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.32)],
                    startPoint: cut == .bottom ? .bottom : .top, endPoint: cut == .bottom ? .top : .bottom)
            }
    }
}

/// The top of a phone, the notification Pro sends arriving on it.
private struct PhoneNotified: View {
    @Environment(\.accessibilityReduceMotion) private var reducesMotion
    @State private var arrived = false

    var body: some View {
        PhonePicture.outline(
            VStack(spacing: 8) {
                Capsule().fill(Palette.well).frame(width: 38, height: 9)
                notification
                    .scaleEffect(arrived ? 1 : 0.92)
                    .offset(y: arrived ? 0 : -18)
                    .opacity(arrived ? 1 : 0)
            }
            .padding(.top, 8)
            .padding(.horizontal, 8),
            cut: .bottom)
        .onAppear {
            withAnimation(reducesMotion ? nil : .spring(duration: 0.5, bounce: 0.2).delay(0.5)) { arrived = true }
        }
    }

    private var notification: some View {
        HStack(spacing: 7) {
            Image(nsImage: Bundle.main.image(forResource: "AppIcon") ?? NSApplication.shared.applicationIconImage)
                .resizable()
                .frame(width: 22, height: 22)
            VStack(alignment: .leading, spacing: 1) {
                Text("An agent needs you").fontWeight(.semibold)
                Text("Tap to open its chat").foregroundStyle(Palette.textSecondary)
            }
            Spacer(minLength: 0)
        }
        .font(.system(size: 10))
        .lineLimit(1)
        .fixedSize(horizontal: false, vertical: true)
        .padding(.horizontal, 7)
        .padding(.vertical, 6)
        .background(RoundedRectangle(cornerRadius: 11, style: .continuous).fill(Palette.well))
    }
}

/// The foot of a phone's agent list, its + pinging a few times: where to
/// tap.
private struct PhoneStartingAgent: View {
    @Environment(\.accessibilityReduceMotion) private var reducesMotion
    @State private var pinged = false

    var body: some View {
        PhonePicture.outline(
            VStack(alignment: .leading, spacing: 6) {
                row
                row
                row.padding(.trailing, 48)
            }
            .padding(.horizontal, 10)
            .padding(.bottom, 20)
            .frame(maxHeight: .infinity, alignment: .bottom)
            .overlay(alignment: .bottomTrailing) {
                Icon(.plus, size: 15)
                    .foregroundStyle(Palette.onPrimary)
                    .frame(width: 28, height: 28)
                    .background(Circle().fill(Palette.primary))
                    .background(
                        Circle()
                            .strokeBorder(Palette.primary, lineWidth: 1.5)
                            .scaleEffect(pinged ? 1.8 : 1)
                            .opacity(pinged ? 0 : 0.7))
                    .padding(12)
            },
            cut: .top)
        .onAppear {
            guard !reducesMotion else { return }
            withAnimation(.easeOut(duration: 1.6).delay(0.5).repeatCount(5, autoreverses: false)) { pinged = true }
        }
    }

    private var row: some View {
        RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Palette.well).frame(height: 24)
    }
}
