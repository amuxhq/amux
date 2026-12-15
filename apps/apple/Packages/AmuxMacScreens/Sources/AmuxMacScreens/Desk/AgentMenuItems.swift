import AmuxAppCore
import SwiftUI

/// What can be done to an agent: one menu, for its row, its title and the
/// menu bar's Agent menu, so each offers the same things in the same order.
public struct AgentMenuItems: View {
    let menu: AmuxAppCore.AgentMenu
    /// In the menu bar, where the items show their shortcuts.
    let menuBar: Bool

    public init(_ menu: AmuxAppCore.AgentMenu, menuBar: Bool = false) {
        self.menu = menu
        self.menuBar = menuBar
    }

    public var body: some View {
        if menu.openFolder.shown || menu.revealFolder.shown {
            ActButton("Open in \(FolderAppChoice.shared.apps.chosen.name)", menu.openFolder)
                .keyboardShortcut(menuBar ? KeyboardShortcut("o") : nil)
            ActButton("Show in Finder", menu.revealFolder)
                .keyboardShortcut(menuBar ? KeyboardShortcut("r", modifiers: [.option, .command]) : nil)
            Divider()
        }
        ActButton("Unpin", menu.unpin)
        ActButton("Pin", menu.pin)
        ActButton("Unsettle", menu.putBack)
        ActButton("Don’t Settle", menu.cancelSettle)
        ActButton("Settle", menu.settle)
        ActButton("Rename…", menu.rename)
        if menu.delete.shown {
            Divider()
            ActButton("Delete…", menu.delete)
        }
    }
}
