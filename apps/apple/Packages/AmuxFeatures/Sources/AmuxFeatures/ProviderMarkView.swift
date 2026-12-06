import AmuxDesign
import AmuxWords
import SwiftUI
import UIKit

/// A provider's mark at `size`, from the paths every client shares
/// (`ProviderMarks`), or its name where the apps carry no mark. Claude's
/// keeps its own colour, as people know it; any other is drawn in `ink`.
struct ProviderMarkView: View {
    @Environment(\.design) private var design
    @Environment(\.displayScale) private var scale
    let provider: String
    /// The name, said where there is no mark.
    let name: String
    var size: CGFloat = 13
    var ink: Color?

    var body: some View {
        if let image = ProviderMarkImages.image(provider, side: size, scale: scale) {
            Image(uiImage: image)
                .renderingMode(.template)
                .foregroundStyle(ProviderMarks.brand(provider).map(Self.color) ?? ink ?? design.inkFaint.color)
                .frame(width: size, height: size)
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

/// The marks drawn once per provider, size and scale, and kept: a list of
/// fleet cards asks for the same few on every row it draws.
@MainActor
enum ProviderMarkImages {
    private struct Key: Hashable {
        let provider: String
        let side: CGFloat
        let scale: CGFloat
    }

    private static var kept: [Key: UIImage] = [:]
    private static var missing: Set<String> = []

    static func image(_ provider: String, side: CGFloat, scale: CGFloat) -> UIImage? {
        if missing.contains(provider) { return nil }
        let key = Key(provider: provider, side: side, scale: scale)
        if let image = kept[key] { return image }
        guard let mark = ProviderMarks.path(provider) else {
            missing.insert(provider)
            return nil
        }
        let format = UIGraphicsImageRendererFormat()
        format.scale = scale
        let image = UIGraphicsImageRenderer(size: CGSize(width: side, height: side), format: format).image { context in
            let cg = context.cgContext
            cg.scaleBy(x: side / ProviderMarks.side, y: side / ProviderMarks.side)
            cg.addPath(mark.path)
            cg.setFillColor(UIColor.black.cgColor)
            cg.fillPath(using: mark.evenOdd ? .evenOdd : .winding)
        }.withRenderingMode(.alwaysTemplate)
        kept[key] = image
        return image
    }
}
