import AmuxAppCore
import AppKit

/// Builds the canonical `NSMenu` for an agent: used identically for sidebar
/// row context menus, title-bar agent menus, and the menu bar's Agent menu.
@MainActor
public enum AgentMenuBuilder {
    public static func makeMenu(
        _ agentMenu: AmuxAppCore.AgentMenu,
        desk: DeskDoing,
        menuBar: Bool = false
    ) -> NSMenu {
        let menu = NSMenu()
        populate(menu, from: agentMenu, desk: desk, menuBar: menuBar)
        return menu
    }

    public static func populate(
        _ menu: NSMenu,
        from agentMenu: AmuxAppCore.AgentMenu,
        desk: DeskDoing,
        menuBar: Bool = false
    ) {
        menu.removeAllItems()
        if agentMenu.openFolder.shown || agentMenu.revealFolder.shown {
            if let item = desk.menuItem(
                "Open in \(FolderAppChoice.shared.apps.chosen.name)",
                offer: agentMenu.openFolder,
                keyEquivalent: menuBar ? "o" : "",
                modifiers: menuBar ? [.command] : []
            ) {
                menu.addItem(item)
            }
            // Opening it in Finder shows it there already.
            if FolderAppChoice.shared.apps.editor != nil, let item = desk.menuItem(
                "Show in Finder",
                offer: agentMenu.revealFolder,
                keyEquivalent: menuBar ? "r" : "",
                modifiers: menuBar ? [.option, .command] : []
            ) {
                menu.addItem(item)
            }
            menu.addItem(.separator())
        }
        for (title, offer) in [
            ("Unpin", agentMenu.unpin),
            ("Pin", agentMenu.pin),
            ("Unsettle", agentMenu.putBack),
            ("Don’t Settle", agentMenu.cancelSettle),
            ("Settle", agentMenu.settle),
            ("Rename…", agentMenu.rename),
        ] {
            if let item = desk.menuItem(title, offer: offer) {
                menu.addItem(item)
            }
        }
        if agentMenu.delete.shown {
            menu.addItem(.separator())
            if let item = desk.menuItem("Delete…", offer: agentMenu.delete) {
                menu.addItem(item)
            }
        }
    }
}
