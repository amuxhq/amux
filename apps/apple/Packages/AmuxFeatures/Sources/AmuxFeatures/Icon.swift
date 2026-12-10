import AmuxWords
import CoreGraphics
import SwiftUI

/// One of the app's icons (`AmuxIcon`, drawn from `apps/icons`; see
/// docs/ICONS.md) at `size` points square at the default text size, tinted
/// like text. The icons keep two units of air on their 24-unit grid, so one
/// beside text is about 1.3 times the text's size: 22 points beside body
/// text. It grows and shrinks with the person's text size, as the words
/// beside it do, except where `fixed`: in a bar, which keeps its size at
/// every text size, as the system's bars do.
struct Icon: View {
    let icon: AmuxIcon
    var size: CGFloat = 22
    /// Its filled form, where it has one: the place you are on.
    var solid = false
    var fixed = false
    /// How much larger than at the default size the person's text is.
    @ScaledMetric(relativeTo: .body) private var scale: CGFloat = 1

    init(_ icon: AmuxIcon, size: CGFloat = 22, solid: Bool = false, fixed: Bool = false) {
        self.icon = icon
        self.size = size
        self.solid = solid
        self.fixed = fixed
    }

    var body: some View {
        // To the half point, so each size of text draws an icon once.
        let drawn = fixed ? size : (size * scale * 2).rounded() / 2
        icon.image(size: drawn, solid: solid)
            .accessibilityHidden(true)
    }
}

extension Label where Title == Text, Icon == Image {
    /// A label with one of the app's icons, for menus and buttons.
    @MainActor
    init(_ title: LocalizedStringKey, icon: AmuxIcon) {
        self.init { Text(title) } icon: { icon.image(size: 22) }
    }

    @MainActor
    init<S: StringProtocol>(_ title: S, icon: AmuxIcon) {
        self.init { Text(title) } icon: { icon.image(size: 22) }
    }
}

extension AmuxIcon {
    /// The pixels an icon is drawn at for each point: the sharpest screen
    /// an iPhone has, so it is only ever scaled down.
    public static let pixelsPerPoint: CGFloat = 3

    /// The icon as a template image `size` points square.
    @MainActor
    public func image(size: CGFloat, solid: Bool = false) -> Image {
        Image(decorative: cgImage(size: size, solid: solid), scale: Self.pixelsPerPoint)
            .renderingMode(.template)
    }

    /// The icon in black on clear, `size` points square at
    /// ``pixelsPerPoint``, made once per size and kept.
    @MainActor
    public func cgImage(size: CGFloat, solid: Bool = false) -> CGImage {
        let key = "\(rawValue)|\(solid)|\(size)"
        if let kept = IconImages.kept[key] { return kept }
        let side = Int((size * Self.pixelsPerPoint).rounded())
        let context = CGContext(
            data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        // Core Graphics counts up from the bottom; the paths count down.
        context.translateBy(x: 0, y: CGFloat(side))
        context.scaleBy(x: 1, y: -1)
        draw(in: context, side: CGFloat(side), ink: CGColor(gray: 0, alpha: 1), solid: solid)
        let image = context.makeImage()!
        IconImages.kept[key] = image
        return image
    }
}

@MainActor
private enum IconImages {
    static var kept: [String: CGImage] = [:]
}
