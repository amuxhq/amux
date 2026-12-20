import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// A terminal of the agent's workspace, in its tab.
public final class TerminalTabPartView: MacView {
    private var view: UInt64
    private var chat: ChatMirror
    private let desk: DeskDoing

    private var paneView: TerminalPaneView?
    private var paneViewId: UInt64?
    private var paneChatId: ChatId?
    private let spinner = NSProgressIndicator()

    public init(view: UInt64, chat: ChatMirror, desk: DeskDoing) {
        self.view = view
        self.chat = chat
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        addSubview(spinner)
        spinner.center(in: self)

        applyAppearance()
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    public func update(view: UInt64, chat: ChatMirror) {
        self.view = view
        self.chat = chat
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    override public func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }

    override public func updateProperties() {
        super.updateProperties()
        if let terminals = chat.parts.terminals {
            spinner.stopAnimation(nil)
            spinner.isHidden = true
            if let existing = paneView, paneViewId == view, paneChatId == chat.id {
                existing.update(chat: chat.id, view: view, terminals: terminals, lines: chat.terminal)
            } else {
                paneView?.removeFromSuperview()
                let made = TerminalPaneView(
                    chat: chat.id, view: view, terminals: terminals, lines: chat.terminal, desk: desk
                )
                addPinnedSubview(made)
                paneView = made
                paneViewId = view
                paneChatId = chat.id
            }
        } else {
            paneView?.removeFromSuperview()
            paneView = nil
            paneViewId = nil
            paneChatId = nil
            spinner.isHidden = false
            spinner.startAnimation(nil)
        }
    }
}
