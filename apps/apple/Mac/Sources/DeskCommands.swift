import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import SwiftUI

/// The menu bar: every item one the core offers, with the shortcut the
/// tools beside this app use for it.
struct DeskCommands: Commands {
    let app: MacApp

    var body: some Commands {
        let menu = app.mirror?.frame.menu ?? MenuView.none
        let doing = app.doing
        CommandGroup(replacing: .appSettings) {
            item("Settings…", menu.settings, doing).keyboardShortcut(",")
        }
        CommandGroup(replacing: .newItem) {
            item("New Agent", menu.newAgent, doing).keyboardShortcut("n")
        }
        CommandGroup(after: .pasteboard) {
            Divider()
            item("Find…", menu.find, doing).keyboardShortcut("f")
        }
        CommandGroup(before: .toolbar) {
            item(menu.sidebarShown ? "Hide Sidebar" : "Show Sidebar", menu.sidebar, doing)
                .keyboardShortcut("s", modifiers: [.control, .command])
            item(menu.toolsShown ? "Hide Tools" : "Show Tools", menu.tools, doing)
                .keyboardShortcut("i", modifiers: [.option, .command])
            item(menu.toolsWide ? "Show Chat" : "Expand Tools", menu.wide, doing)
                .keyboardShortcut("i", modifiers: [.shift, .option, .command])
            item(menu.terminalShown ? "Hide Terminal" : "Terminal", menu.terminal, doing)
                .keyboardShortcut("`", modifiers: .control)
            Divider()
            item("Larger Text", menu.larger, doing).keyboardShortcut("+")
            item("Smaller Text", menu.smaller, doing).keyboardShortcut("-")
            item("Actual Size", menu.usualSize, doing).keyboardShortcut("0")
            Divider()
            item("Agents", menu.agents, doing).keyboardShortcut("1")
            item("Devices", menu.devices, doing).keyboardShortcut("2")
            item("Usage", menu.usage, doing).keyboardShortcut("3")
            Divider()
        }
        // The stock item says help isn't available; the guide is online.
        CommandGroup(replacing: .help) {
            Link("amux Help", destination: URL(string: "https://amux.sh/docs")!)
        }
        CommandMenu("Go") {
            item("Back", menu.back, doing).keyboardShortcut("[")
            item("Forward", menu.forward, doing).keyboardShortcut("]")
            Divider()
            item("Go to File…", menu.goToFile, doing).keyboardShortcut("p")
            Divider()
            // The keys for these, ⌥ with the arrows and ⇧ for files, are the
            // review's own: in a message they move through its words.
            item("Next Change", menu.nextChange, doing)
            item("Previous Change", menu.previousChange, doing)
            item("Next File", menu.nextFile, doing)
            item("Previous File", menu.previousFile, doing)
            Divider()
            // Down and up the sidebar's list from wherever the keys are,
            // the composer included, whether or not the sidebar shows.
            item("Next Agent", menu.nextAgent, doing).keyboardShortcut(.downArrow, modifiers: [.option, .command])
            item("Previous Agent", menu.previousAgent, doing)
                .keyboardShortcut(.upArrow, modifiers: [.option, .command])
            Divider()
            // Up and down the person's own messages in the open chat.
            let feed = app.mirror?.chat?.parts.ruler
            chat("Previous Message", feed?.previous, doing).keyboardShortcut(.upArrow, modifiers: [.control, .command])
            chat("Next Message", feed?.next, doing).keyboardShortcut(.downArrow, modifiers: [.control, .command])
        }
        CommandMenu("Agent") {
            if let agent = menu.agent {
                AgentMenuItems(agent, menuBar: true).environment(\.desk, doing)
            } else {
                Button("Settle") {}.disabled(true)
            }
        }
    }

    /// Hidden items are left out, and disabled ones greyed.
    @ViewBuilder private func item(_ title: String, _ offer: DeskOffer, _ doing: DeskDoing) -> some View {
        if offer.shown {
            Button(title) { doing.press(offer) }.disabled(offer.ready == nil)
        }
    }

    @ViewBuilder private func chat(_ title: String, _ offer: Offer?, _ doing: DeskDoing) -> some View {
        Button(title) { if let offer { doing.press(offer) } }.disabled(offer?.ready == nil)
    }
}

extension MenuView {
    /// Before amux is reached: nothing to offer.
    static let none = MenuView(
        newAgent: .hidden, find: .hidden, goToFile: .hidden, nextChange: .hidden, previousChange: .hidden,
        nextFile: .hidden, previousFile: .hidden,
        sidebarShown: false, sidebar: .hidden, toolsShown: false, tools: .hidden, toolsWide: false, wide: .hidden,
        terminalShown: false, terminal: .hidden, larger: .hidden, smaller: .hidden, usualSize: .hidden,
        agents: .hidden, devices: .hidden, usage: .hidden, settings: .hidden, back: .hidden, forward: .hidden,
        nextAgent: .hidden, previousAgent: .hidden, agent: nil)
}
