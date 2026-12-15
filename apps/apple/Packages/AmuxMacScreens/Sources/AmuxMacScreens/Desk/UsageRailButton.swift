import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// Usage at the foot of the rail: the way to the Usage part, and while the
/// pointer rests on it, every account signed in to and what is left of it,
/// beside it over the window.
public struct UsageRailButton: View {
    let mirror: DeskMirror
    @Environment(\.desk) private var desk
    @State private var hovering = false
    @State private var glancing = false
    @State private var glance: Task<Void, Never>?

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        let frame = mirror.frame
        let selected = frame.rail == .usage
        let accounts = frame.usage?.accounts.filter(\.signedIn) ?? []
        Button { desk.press(frame.menu.usage) } label: {
            Icon(.usage, size: 18, solid: selected)
                .foregroundStyle(selected ? Palette.text : Palette.textSecondary)
                .frame(width: Metrics.railButton, height: Metrics.railButton)
                .background(
                    RoundedRectangle(cornerRadius: Radius.rail, style: .continuous)
                        .fill(selected || hovering ? Palette.hover : .clear))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover {
            hovering = $0
            rest($0)
        }
        // The glance names it where there is one.
        .help(accounts.isEmpty ? "Usage (⌘3)" : "")
        .accessibilityLabel(UsageWords.glyph(frame.usage))
        .accessibilityAddTraits(selected ? .isSelected : [])
        // Beside the button, over the window: not the system's popover,
        // which takes the keyboard from what the person is typing in and
        // puts its first click to closing itself.
        .overlay(alignment: .bottomLeading) {
            if glancing, !selected, !accounts.isEmpty {
                TimelineView(.everyMinute) { time in
                    UsagePopover(accounts: accounts, now: time.date) {
                        glancing = false
                        desk.press(frame.menu.usage)
                    } openAt: { account in
                        glancing = false
                        if let at = frame.usageAt.first(where: { $0.account == account.key }) { desk.press(at.open) }
                    }
                }
                .fixedSize()
                .onHover(perform: rest)
                .offset(x: Metrics.railButton + 6)
                .transition(.opacity)
            }
        }
    }

    /// Shows the glance once the pointer rests on the button, and keeps it
    /// while the pointer crosses to it.
    private func rest(_ on: Bool) {
        glance?.cancel()
        guard on != glancing else { return }
        glance = Task {
            try? await Task.sleep(for: .milliseconds(on ? 250 : 180))
            guard !Task.isCancelled else { return }
            withAnimation(.easeOut(duration: 0.12)) { glancing = on }
        }
    }
}
