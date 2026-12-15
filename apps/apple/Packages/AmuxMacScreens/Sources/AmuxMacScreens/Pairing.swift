import AmuxValues
import AmuxWords
import AppKit
import CoreImage.CIFilterBuiltins
import SwiftUI

/// What a device asking this Mac to pair is said to do, on its card and in
/// the notification.
public enum AskWords {
    public static func wants(_ device: String) -> String { "\(device) wants to pair" }
    public static func check(_ device: String, shows digits: String) -> String {
        "Check that \(device) shows \(digits)."
    }
    /// Which profile it asks, when that is not the one on screen.
    public static func asks(_ profile: String) -> String { "It asks your \(profile) profile." }
    public static func asks(_ profile: ProfileView) -> String { asks(Words.profileName(profile)) }
}

/// "Also pair it with winvm", ticked or not, where there are others to pair
/// it with.
struct OthersTick: View {
    var what = OthersWords.pair
    let names: [String]
    @Binding var on: Bool

    var body: some View {
        if !names.isEmpty {
            Toggle(isOn: $on) { Choice(title: what.offer(names), detail: OthersWords.when(names)) }
                .toggleStyle(AccentCheckbox())
                .font(.ui(.body))
        }
    }
}

/// One thing in the middle of the centre: the device, and what is happening
/// with it.
struct PairingPage<Content: View>: View {
    let icon: AmuxIcon
    @ViewBuilder let content: Content

    var body: some View {
        VStack(spacing: 16) {
            DeviceTile(icon: icon, size: 56)
            content
        }
        .font(.ui(.body))
        .padding(Metrics.gutter)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// A kind of device on a plain tile.
struct DeviceTile: View {
    let icon: AmuxIcon
    var size: CGFloat = 28

    var body: some View {
        Icon(icon, size: size * 0.56, optical: false)
            .foregroundStyle(Palette.textSecondary)
            .frame(width: size, height: size)
            .background(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).fill(Palette.well))
            .overlay(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).strokeBorder(Palette.line))
    }
}

struct PairingTitle: View {
    let words: String

    init(_ words: String) { self.words = words }

    var body: some View {
        Text(words)
            .font(.ui(.heading, weight: .semibold))
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
    }
}

struct PairingQuestion: View {
    let words: LocalizedStringKey

    init(_ words: LocalizedStringKey) { self.words = words }

    var body: some View {
        Text(words)
            .font(.ui(.title))
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// The number both devices show, in two groups of three as people read it.
struct PairingNumber: View {
    let digits: String
    var size: TextSize = .number

    var body: some View {
        Text(digits)
            .font(.mono(size, weight: .semibold))
            .textSelection(.enabled)
            .accessibilityLabel(PairingWords.spoken(digits))
    }
}

/// The code, dimmed under a spinner while a phone is pairing with it: it
/// has done its work, and scanning it again would not help.
struct PairingCode: View {
    /// None until there is a code.
    let link: String?
    let joining: Bool
    let size: CGFloat

    var body: some View {
        if let link {
            QRCode(link: link)
                .frame(width: size, height: size)
                .opacity(joining ? 0.3 : 1)
                .overlay {
                    if joining {
                        ProgressView()
                            .controlSize(.small)
                            .frame(width: 44, height: 44)
                            .background(Circle().fill(Palette.raised))
                            .elevation(.raised)
                    }
                }
                .animation(.easeOut(duration: 0.2), value: joining)
                .accessibilityLabel("QR code to pair your phone, or get amux from the App Store or Google Play")
        } else {
            RoundedRectangle(cornerRadius: Radius.sheet, style: .continuous)
                .fill(Palette.well)
                .frame(width: size, height: size)
                .overlay { ProgressView().controlSize(.regular) }
        }
    }
}

/// The pairing link as a QR code, drawn by Core Image eight pixels to a
/// module and scaled to fit without smoothing, black on white whatever the
/// appearance, so a phone's camera reads it. Drawn a module to a pixel, a
/// renderer that smooths anyway (as offscreen rendering does) blurs every
/// edge; at eight the smoothing is a sliver.
private struct QRCode: View {
    let link: String

    var body: some View {
        if let image = Self.image(link) {
            Image(decorative: image, scale: 1)
                .interpolation(.none)
                .resizable()
                .scaledToFit()
                .padding(10)
                .background(.white, in: RoundedRectangle(cornerRadius: Radius.sheet, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: Radius.sheet, style: .continuous).strokeBorder(Palette.line))
        }
    }

    private static let context = CIContext()

    static func image(_ text: String) -> CGImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage?
            .transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        else { return nil }
        return context.createCGImage(output, from: output.extent)
    }
}

/// Something under way that the screen waits on.
struct WaitingWords: View {
    let words: LocalizedStringKey

    init(_ words: LocalizedStringKey) { self.words = words }

    var body: some View {
        HStack(spacing: 8) {
            Pulse()
            Text(words).foregroundStyle(Palette.textSecondary)
        }
        .font(.ui(.meta))
    }
}

/// The one blue dot on a screen that waits: something live.
private struct Pulse: View {
    @Environment(\.accessibilityReduceMotion) private var reducesMotion
    @State private var out = false

    var body: some View {
        Circle()
            .fill(Palette.accent)
            .frame(width: 7, height: 7)
            .background(
                Circle()
                    .stroke(Palette.accent.opacity(out ? 0 : 0.5), lineWidth: 1)
                    .scaleEffect(out ? 2.6 : 1))
            .onAppear {
                guard !reducesMotion else { return }
                withAnimation(.easeOut(duration: 1.6).repeatForever(autoreverses: false)) { out = true }
            }
    }
}

/// A link in the words: underlined, in the words' own colour.
struct InlineLink: View {
    let title: String
    let action: @MainActor () -> Void

    init(_ title: String, action: @escaping @MainActor () -> Void) {
        self.title = title
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Text(title).underline(color: Palette.textQuaternary)
        }
        .buttonStyle(.plain)
        .foregroundStyle(Palette.text)
        .pointerStyle(.link)
    }
}
