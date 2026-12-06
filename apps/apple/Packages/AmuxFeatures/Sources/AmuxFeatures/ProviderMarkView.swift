import AmuxDesign
import AmuxWords
import SwiftUI

/// A provider's mark at `size`, from the paths every client shares
/// (`ProviderMarks`), or its name where the apps carry no mark. Claude's
/// keeps its own colour, as people know it; any other is drawn in `ink`.
struct ProviderMarkView: View {
    @Environment(\.design) private var design
    let provider: String
    /// The name, said where there is no mark.
    let name: String
    var size: CGFloat = 13
    var ink: Color?

    var body: some View {
        if let mark = ProviderMarks.path(provider) {
            // The shared path itself, scaled from its 24-point square: no
            // image to draw and keep per size and scale.
            Path(mark.path)
                .applying(CGAffineTransform(scaleX: size / ProviderMarks.side, y: size / ProviderMarks.side))
                .fill(
                    ProviderMarks.brand(provider).map(Self.color) ?? ink ?? design.inkFaint.color,
                    style: FillStyle(eoFill: mark.evenOdd))
                .frame(width: size, height: size)
                .accessibilityElement()
                .accessibilityLabel(name)
        } else {
            Text(verbatim: name)
                .designFont(.caption, design)
                .foregroundStyle(ink ?? design.inkFaint.color)
                .lineLimit(1)
        }
    }
}

extension ProviderMarkView {
    /// A colour given as 0xRRGGBB.
    static func color(_ rgb: UInt32) -> Color {
        Color(
            red: Double((rgb >> 16) & 0xFF) / 255, green: Double((rgb >> 8) & 0xFF) / 255,
            blue: Double(rgb & 0xFF) / 255)
    }
}
