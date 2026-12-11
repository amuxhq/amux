import AmuxCore
import AmuxFeatures
import AmuxTerminal
import SwiftUI

extension ComponentCatalog {
    // MARK: - Terminal

    /// The terminal page on stills, as its chat pushes it.
    static let terminal: [ComponentExample] = [
        terminal("idle", TerminalStills.idle),
        terminal("control-armed", TerminalStills.idle) { $0.control = .armed },
        terminal("control-locked", TerminalStills.idle) { $0.control = .locked },
        terminal("running", TerminalStills.running),
        terminal("failed", TerminalStills.failed),
        terminal("exited", TerminalStills.exited),
        terminal("sized-elsewhere", TerminalStills.sizedForPhone) { $0.sizedFor = "MacBook Pro" },
        terminal("reconnecting", TerminalStills.reconnecting),
        terminal("full-screen", TerminalStills.tui) { $0.keys = [.quit, .space, .up, .down, .escape, .control, .keyboard] },
        terminal("palette", TerminalStills.everything),
        terminal("opening", nil),
        terminal("unavailable", nil, problem: "studio could not start a shell: no such file /bin/fish"),
    ]

    private static func terminal(
        _ id: String, _ delta: TerminalDelta?, problem: String? = nil,
        _ change: @escaping @MainActor (inout TerminalHeader) -> Void = { _ in }
    ) -> ComponentExample {
        ComponentExample(id: "terminal.\(id)", family: .terminal, canvas: CGSize(width: 390, height: 844)) {
            let delta = delta.map { still in
                var still = still
                change(&still.header)
                return still
            }
            Pushed {
                TerminalPage(
                    surface: StillTerminal(delta, problem: problem), keyRow: true, openLink: { _ in },
                    toChat: {})
            }
        }
    }
}
