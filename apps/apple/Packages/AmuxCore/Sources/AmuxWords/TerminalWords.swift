import AmuxValues
import Foundation

/// What the app says of a terminal around its drawn page.
public enum TerminalWords {
    /// Asked before ending a terminal whose command would stop with it.
    public static func endQuestion(running command: String) -> String {
        command.isEmpty
            ? String(localized: "The command running in it stops.")
            : String(localized: "\(command) is running, and stops with it.")
    }

    /// How a command sent into the chat went: "exit 101 · 42s".
    public static func outcome(_ card: TerminalCard) -> String {
        var said: [String] = []
        if let code = card.exitCode, code != 0 { said.append(String(localized: "exit \(code)")) }
        if let ms = card.durationMs { said.append(ChatWords.duration(Int64(ms))) }
        return said.joined(separator: " · ")
    }
}
