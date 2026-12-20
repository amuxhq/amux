import AmuxAppCore
import AmuxMirror
import AmuxWords
import Foundation

/// The tool window's tabs as the strip draws them: what each shows, by the
/// words and glyph for it, and its close.
@MainActor
enum ToolTabNames {
    static func items(_ tools: ToolsView, chat: ChatMirror?, desk: DeskDoing) -> [ToolTabItem] {
        tools.tabs.map { tab in
            let (symbol, title) = name(tab.shows, chat: chat)
            return ToolTabItem(id: tab.id, symbol: symbol, title: title) { [close = tab.close] in
                desk.press(close)
            }
        }
    }

    private static func name(_ shows: Shows, chat: ChatMirror?) -> (AmuxIcon?, String) {
        switch shows {
        case .choosing: (nil, "New Tab")
        case .review: (.review, "Review")
        case .files: (.folder, "Files")
        case .file: (.fileText, "File")
        case .terminal: (.terminal, "Terminal")
        case .page: (.globe, "Page")
        }
    }
}
