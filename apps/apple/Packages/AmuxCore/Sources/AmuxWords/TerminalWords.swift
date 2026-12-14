import AmuxValues
import Foundation

/// How both Apple apps name a terminal and say how it stands.
public enum TerminalWords {
    /// A terminal's name, as the host gives it one.
    public static func name(_ item: TerminalItem) -> String {
        item.name.isEmpty ? String(localized: "Terminal") : item.name
    }

    /// A terminal as a list's one line: its name, and the command running
    /// in it or how the last one went. One not renamed goes by the command
    /// running in it, said once.
    public static func line(_ item: TerminalItem) -> String {
        let state = standing(item)
        return state.isEmpty || state == item.name ? name(item) : name(item) + " · " + state
    }

    /// What a terminal is doing or last did; empty when it waits at a
    /// prompt after a command that went well.
    public static func standing(_ item: TerminalItem) -> String {
        switch item.state {
        case .running: item.command
        case .exited: ended(item.exitCode)
        case .prompt:
            if let code = item.exitCode, code != 0 {
                String(localized: "exit \(code)")
            } else {
                ""
            }
        }
    }

    /// The last line it said, under its own in a list; a menu is as wide as
    /// its longest line, so a long one is cut.
    public static func said(_ item: TerminalItem) -> String? {
        let line = item.lastLine.trimmingCharacters(in: .whitespaces)
        guard !line.isEmpty else { return nil }
        return line.count > 48 ? line.prefix(47) + "…" : line
    }

    /// Asked before ending a terminal whose command would stop with it.
    public static func endQuestion(_ item: TerminalItem) -> String {
        item.command.isEmpty
            ? String(localized: "The command running in it stops.")
            : String(localized: "\(item.command) is running, and stops with it.")
    }

    /// The shell in it ended.
    public static func ended(_ code: Int32?) -> String {
        guard let code, code != 0 else { return String(localized: "Ended") }
        return String(localized: "Ended with exit \(code)")
    }

    /// How a command sent into the chat went: "exit 101 · 42s".
    public static func outcome(_ card: TerminalCard) -> String {
        var said: [String] = []
        if let code = card.exitCode, code != 0 { said.append(String(localized: "exit \(code)")) }
        if let ms = card.durationMs { said.append(ChatWords.duration(Int64(ms))) }
        return said.joined(separator: " · ")
    }

    /// Beside the terminal's name: that what was typed at it out of reach was
    /// dropped, until something typed is sent again; that it is out of reach;
    /// or the folder the shell is in.
    public static func under(_ header: TerminalHeader?, unsent: Bool) -> String? {
        if unsent, header?.exited != true { return String(localized: "What you typed wasn’t sent") }
        guard let header else { return nil }
        if !header.connected, !header.exited { return String(localized: "Reconnecting…") }
        let folder = header.item.cwd
        return folder.isEmpty ? nil : PlaceNames.path(folder)
    }

    /// It is drawn at another viewer's size: the device that took it last.
    public static func sizedFor(_ device: String) -> String {
        device.isEmpty
            ? String(localized: "Sized for another window") : String(localized: "Sized for \(device)")
    }
}
