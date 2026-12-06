import AmuxDesign
import AmuxWords
import SwiftUI

/// A provider's mark at `size`, from the paths every client shares
/// (`ProviderMarks`), or its name where the apps carry no mark. Claude's
/// keeps its own colour, as people know it, and Antigravity's its own
/// colours; any other is drawn in `ink`.
struct ProviderMarkView: View {
    @Environment(\.design) private var design
    let provider: String
    /// The name, said where there is no mark.
    let name: String
    var size: CGFloat = 13
    var ink: Color?

    var body: some View {
        if ProviderMarks.has(provider) {
            // The shared drawing, in the mark's own colours where it has
            // them; one fill of `ink` where it has none.
            let fill = ink ?? design.inkFaint.color
            Canvas { context, size in
                let resolved = fill.resolve(in: context.environment).cgColor
                context.withCGContext { cg in
                    ProviderMarks.draw(provider, in: cg, side: size.width, ink: resolved)
                }
            }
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
