import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import AppKit

/// The menu bar: every item one the core offers, with the shortcut the
/// tools beside this app use for it.
///
/// The items stand from launch so their shortcuts always answer; each asks
/// the core's menu, as it is when the menu opens or a key is pressed, for
/// its words, whether it shows and whether it can be done. The Agent menu
/// is the open agent's, rebuilt whenever the core's changes.
@MainActor
final class MenuBar: NSObject, NSMenuItemValidation {
    private let app: MacApp
    private let agentMenu = NSMenu(title: "Agent")
    private var following: ObservationCycle?

    init(app: MacApp) {
        self.app = app
        super.init()
    }

    private var menu: MenuView { app.mirror?.frame.menu ?? MenuView.none }

    func install() {
        let bar = NSMenu()
        bar.addItem(submenu(appMenu()))
        bar.addItem(submenu(fileMenu()))
        bar.addItem(submenu(editMenu()))
        bar.addItem(submenu(viewMenu()))
        bar.addItem(submenu(goMenu()))
        bar.addItem(submenu(agentMenu))
        let window = windowMenu()
        bar.addItem(submenu(window))
        let help = helpMenu()
        bar.addItem(submenu(help))
        NSApplication.shared.mainMenu = bar
        NSApplication.shared.windowsMenu = window
        NSApplication.shared.helpMenu = help
        following = ObservationCycle { [weak self] in self?.rebuildAgentMenu() }
        following?.mount()
    }

    private func submenu(_ menu: NSMenu) -> NSMenuItem {
        let item = NSMenuItem(title: menu.title, action: nil, keyEquivalent: "")
        item.submenu = menu
        return item
    }

    // MARK: - The menus

    private func appMenu() -> NSMenu {
        let menu = NSMenu(title: "amux")
        menu.addItem(
            withTitle: "About amux", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
            keyEquivalent: "")
        menu.addItem(.separator())
        menu.addItem(offer("Settings…", key: ",") { $0.settings })
        menu.addItem(.separator())
        let services = NSMenuItem(title: "Services", action: nil, keyEquivalent: "")
        services.submenu = NSMenu(title: "Services")
        NSApplication.shared.servicesMenu = services.submenu
        menu.addItem(services)
        menu.addItem(.separator())
        menu.addItem(withTitle: "Hide amux", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        let others = menu.addItem(
            withTitle: "Hide Others", action: #selector(NSApplication.hideOtherApplications(_:)), keyEquivalent: "h")
        others.keyEquivalentModifierMask = [.option, .command]
        menu.addItem(
            withTitle: "Show All", action: #selector(NSApplication.unhideAllApplications(_:)), keyEquivalent: "")
        menu.addItem(.separator())
        menu.addItem(withTitle: "Quit amux", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        return menu
    }

    private func fileMenu() -> NSMenu {
        let menu = NSMenu(title: "File")
        menu.addItem(offer("New Agent", key: "n") { $0.newAgent })
        menu.addItem(.separator())
        menu.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        return menu
    }

    private func editMenu() -> NSMenu {
        let menu = NSMenu(title: "Edit")
        menu.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        let redo = menu.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "z")
        redo.keyEquivalentModifierMask = [.shift, .command]
        menu.addItem(.separator())
        menu.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        menu.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        menu.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        let plain = menu.addItem(
            withTitle: "Paste and Match Style", action: #selector(NSTextView.pasteAsPlainText(_:)), keyEquivalent: "v")
        plain.keyEquivalentModifierMask = [.option, .shift, .command]
        menu.addItem(withTitle: "Delete", action: #selector(NSText.delete(_:)), keyEquivalent: "")
        menu.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        menu.addItem(.separator())
        menu.addItem(offer("Find…", key: "f") { $0.find })
        return menu
    }

    private func viewMenu() -> NSMenu {
        let menu = NSMenu(title: "View")
        menu.addItem(offer(key: "s", [.control, .command], { $0.sidebarShown ? "Hide Sidebar" : "Show Sidebar" }) { $0.sidebar })
        menu.addItem(offer(key: "i", [.option, .command], { $0.toolsShown ? "Hide Tools" : "Show Tools" }) { $0.tools })
        menu.addItem(offer(key: "i", [.shift, .option, .command], { $0.toolsWide ? "Show Chat" : "Expand Tools" }) { $0.wide })
        menu.addItem(offer(key: "`", [.control], { $0.terminalShown ? "Hide Terminal" : "Terminal" }) { $0.terminal })
        menu.addItem(.separator())
        menu.addItem(offer("Larger Text", key: "+") { $0.larger })
        menu.addItem(offer("Smaller Text", key: "-") { $0.smaller })
        menu.addItem(offer("Actual Size", key: "0") { $0.usualSize })
        menu.addItem(.separator())
        menu.addItem(offer("Agents", key: "1") { $0.agents })
        menu.addItem(offer("Devices", key: "2") { $0.devices })
        menu.addItem(offer("Usage", key: "3") { $0.usage })
        menu.addItem(.separator())
        let full = menu.addItem(
            withTitle: "Enter Full Screen", action: #selector(NSWindow.toggleFullScreen(_:)), keyEquivalent: "f")
        full.keyEquivalentModifierMask = [.control, .command]
        return menu
    }

    private func goMenu() -> NSMenu {
        let menu = NSMenu(title: "Go")
        menu.addItem(offer("Back", key: "[") { $0.back })
        menu.addItem(offer("Forward", key: "]") { $0.forward })
        menu.addItem(.separator())
        menu.addItem(offer("Go to File…", key: "p") { $0.goToFile })
        menu.addItem(.separator())
        // The keys for these, ⌥ with the arrows and ⇧ for files, are the
        // review's own: in a message they move through its words.
        menu.addItem(offer("Next Change") { $0.nextChange })
        menu.addItem(offer("Previous Change") { $0.previousChange })
        menu.addItem(offer("Next File") { $0.nextFile })
        menu.addItem(offer("Previous File") { $0.previousFile })
        menu.addItem(.separator())
        // Down and up the sidebar's list from wherever the keys are, the
        // composer included, whether or not the sidebar shows.
        menu.addItem(offer("Next Agent", key: Self.down, [.option, .command]) { $0.nextAgent })
        menu.addItem(offer("Previous Agent", key: Self.up, [.option, .command]) { $0.previousAgent })
        menu.addItem(.separator())
        // Up and down the person's own messages in the open chat.
        menu.addItem(chat("Previous Message", key: Self.up) { $0.previous })
        menu.addItem(chat("Next Message", key: Self.down) { $0.next })
        return menu
    }

    private func windowMenu() -> NSMenu {
        let menu = NSMenu(title: "Window")
        menu.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        menu.addItem(withTitle: "Zoom", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        menu.addItem(.separator())
        menu.addItem(
            withTitle: "Bring All to Front", action: #selector(NSApplication.arrangeInFront(_:)), keyEquivalent: "")
        return menu
    }

    private func helpMenu() -> NSMenu {
        let menu = NSMenu(title: "Help")
        // The stock item says help isn't available; the guide is online.
        let guide = menu.addItem(withTitle: "amux Help", action: #selector(openGuide(_:)), keyEquivalent: "?")
        guide.target = self
        return menu
    }

    @objc private func openGuide(_ sender: Any?) {
        if let url = URL(string: "https://amux.sh/docs") { NSWorkspace.shared.open(url) }
    }

    private func rebuildAgentMenu() {
        if let agent = menu.agent {
            AgentMenuBuilder.populate(agentMenu, from: agent, desk: app.doing, menuBar: true)
        } else {
            agentMenu.removeAllItems()
            let settle = NSMenuItem(title: "Settle", action: nil, keyEquivalent: "")
            settle.isEnabled = false
            agentMenu.addItem(settle)
        }
    }

    // MARK: - Items the core offers

    private static let up = String(Character(UnicodeScalar(NSUpArrowFunctionKey)!))
    private static let down = String(Character(UnicodeScalar(NSDownArrowFunctionKey)!))

    /// What an item asks the core's menu for.
    private final class Asks: NSObject {
        let title: (MenuView) -> String
        let offer: @MainActor (MacApp) -> (shown: Bool, ready: Bool, press: @MainActor () -> Void)

        init(
            title: @escaping (MenuView) -> String,
            offer: @escaping @MainActor (MacApp) -> (shown: Bool, ready: Bool, press: @MainActor () -> Void)
        ) {
            self.title = title
            self.offer = offer
        }
    }

    private func offer(
        _ title: String, key: String = "", _ modifiers: NSEvent.ModifierFlags = [.command],
        _ pick: @escaping (MenuView) -> DeskOffer
    ) -> NSMenuItem {
        offer(key: key, modifiers, { _ in title }, pick)
    }

    private func offer(
        key: String = "", _ modifiers: NSEvent.ModifierFlags = [.command], _ title: @escaping (MenuView) -> String,
        _ pick: @escaping (MenuView) -> DeskOffer
    ) -> NSMenuItem {
        let menu = { [weak self] in self?.menu ?? MenuView.none }
        return item(
            key: key, modifiers,
            Asks(title: title) { app in
                let offer = pick(menu())
                return (offer.shown, offer.ready != nil, { app.doing.press(offer) })
            }, initial: title(MenuView.none))
    }

    /// An item for the open chat's own offers: always shown, greyed while
    /// there is no chat or nothing to go to.
    private func chat(_ title: String, key: String, _ pick: @escaping (RulerView) -> Offer) -> NSMenuItem {
        item(
            key: key, [.control, .command],
            Asks(title: { _ in title }) { app in
                guard let ruler = app.mirror?.chat?.parts.ruler else { return (true, false, {}) }
                let offer = pick(ruler)
                return (true, offer.ready != nil, { app.doing.press(offer) })
            }, initial: title)
    }

    private func item(
        key: String, _ modifiers: NSEvent.ModifierFlags, _ asks: Asks, initial: String
    ) -> NSMenuItem {
        let item = NSMenuItem(title: initial, action: #selector(pressed(_:)), keyEquivalent: key)
        item.keyEquivalentModifierMask = key.isEmpty ? [] : modifiers
        item.target = self
        item.representedObject = asks
        // A shortcut answers whenever the core offers it, whether or not
        // the item showed when the menu last opened.
        item.allowsKeyEquivalentWhenHidden = true
        return item
    }

    @objc private func pressed(_ sender: NSMenuItem) {
        guard let asks = sender.representedObject as? Asks else { return }
        let now = asks.offer(app)
        if now.shown, now.ready { now.press() }
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        guard let asks = item.representedObject as? Asks else { return true }
        let now = asks.offer(app)
        item.title = asks.title(menu)
        // Hidden items are left out, and disabled ones greyed.
        item.isHidden = !now.shown
        return now.ready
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
