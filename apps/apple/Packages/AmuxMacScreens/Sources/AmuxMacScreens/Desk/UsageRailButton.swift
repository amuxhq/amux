import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// Usage at the foot of the rail: how near its limit the account nearest
/// one is, kept in sight, and the way to the Usage part.
public struct UsageRailButton: View {
    let mirror: DeskMirror
    @Environment(\.desk) private var desk

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        Button { desk.press(mirror.frame.menu.usage) } label: {
            Icon(.usage, size: 18, solid: mirror.frame.rail == .usage)
                .foregroundStyle(Palette.textSecondary)
                .frame(width: Metrics.railButton, height: Metrics.railButton)
                .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .help("Usage (⌘3)")
    }
}
