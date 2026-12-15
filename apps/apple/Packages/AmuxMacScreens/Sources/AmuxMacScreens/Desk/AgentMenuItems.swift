import AmuxAppCore
import SwiftUI

/// What can be done to an agent: one menu, for its row, its title and the
/// menu bar's Agent menu, so each offers the same things in the same order.
public struct AgentMenuItems: View {
    let menu: AmuxAppCore.AgentMenu

    public init(_ menu: AmuxAppCore.AgentMenu) {
        self.menu = menu
    }

    public var body: some View {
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
