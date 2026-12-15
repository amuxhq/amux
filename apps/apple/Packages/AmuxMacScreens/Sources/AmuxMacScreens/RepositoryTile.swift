import AmuxValues
import AmuxWords
import SwiftUI

/// A repository's tile: the first and last letter of its name in white on
/// its tint, the same for every checkout of it, on every client, and the
/// same wherever it is drawn: a row at rest dims its words, not its tile,
/// so a repository keeps one colour across the window. An agent outside any
/// folder a tile can name gets a plain folder, and a provider subagent,
/// which has no folder, its provider's bot.
struct RepositoryTile: View {
    let repository: Repository?
    var size: CGFloat = 28
    var native = false
    /// A settled agent's tile, a step back with its row, its colour kept.
    var quiet = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.25, style: .continuous)
        Group {
            if let repository {
                Text(repository.mark.uppercased())
                    .font(.system(size: max(7, size * 0.5), weight: .bold, design: .rounded))
                    .tracking(-0.2)
                    .foregroundStyle(.white)
                    // Rounded capitals centred by their line sit high in a
                    // small tile.
                    .offset(y: size <= 14 ? 0.5 : 0)
                    .frame(width: size, height: size)
                    .background(shape.fill(Palette.tint(repository)))
            } else {
                Icon(native ? .agent : .folder, size: size * 0.5, optical: false)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: size, height: size)
                    .background(shape.fill(Palette.well))
            }
        }
        .opacity(quiet ? 0.7 : 1)
        // Beside a name, set a little low as icons are, so it sits with
        // lowercase words rather than on their capitals' middle.
        .offset(y: size <= 16 ? 1 : 0)
        // A graphic, not words: in a row aligned on text it sits centred
        // on the words' capitals rather than offering its letters'
        // baseline as the row's.
        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 5 }
        .alignmentGuide(.lastTextBaseline) { $0[VerticalAlignment.center] + 5 }
        .accessibilityHidden(true)
    }
}
