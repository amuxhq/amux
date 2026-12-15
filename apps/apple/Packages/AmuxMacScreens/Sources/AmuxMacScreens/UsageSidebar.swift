import AmuxValues
import AmuxWords
import SwiftUI

struct UsageRow<Mark: View, Words: View>: View {
    let selected: Bool
    let mark: Mark
    let words: Words
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 10) {
            mark.frame(width: 28, height: 28)
            words.frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background {
            let shape = RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
            shape.fill(selected ? Palette.selection : (hovering ? Palette.hover : .clear))
                .overlay(shape.strokeBorder(selected ? Palette.selectionRing : .clear))
        }
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .accessibilityElement(children: .combine)
    }
}

/// A provider's mark on a plain tile, as a device's kind has one; its
/// initial where the apps carry no mark for it.
struct ProviderTile: View {
    let provider: String
    let name: String
    var size: CGFloat = 28

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
        Group {
            if let mark = ProviderMark.glyph(provider) {
                Icon(mark, size: size * 0.57, brand: true, optical: false)
            } else {
                Text(name.prefix(1).uppercased())
                    .font(.system(size: size * 0.42, weight: .semibold, design: .rounded))
                    .foregroundStyle(Palette.textSecondary)
            }
        }
        .frame(width: size, height: size)
        .background(shape.fill(Palette.well))
        .overlay(shape.strokeBorder(Palette.line))
    }
}
