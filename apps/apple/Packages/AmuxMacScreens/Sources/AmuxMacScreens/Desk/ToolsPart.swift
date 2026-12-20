import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// The tool window beside the chat: the tab in front, caching each tab's
/// native AppKit view per `(ChatId, tabId)` so switching tabs preserves
/// scroll positions and editor state without `KeptView`.
public final class ToolsPartView: MacView {
    private struct TabCacheKey: Hashable {
        enum Kind: Hashable {
            case choosing
            case review
            case files
            case file(UInt64)
            case terminal(UInt64)
            case page(UInt64)
        }
        let chat: ChatId
        let tab: UInt64
        let kind: Kind
    }

    private var tools: ToolsView
    private var chat: ChatMirror
    private var mirror: DeskMirror
    private let desk: DeskDoing

    private var tabCache: [TabCacheKey: NSView] = [:]
    private weak var activeView: NSView?
    private let spinner = NSProgressIndicator()

    public init(tools: ToolsView, chat: ChatMirror, mirror: DeskMirror, desk: DeskDoing) {
        self.tools = tools
        self.chat = chat
        self.mirror = mirror
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        addSubview(spinner)
        spinner.center(in: self)

        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    public func update(tools: ToolsView, chat: ChatMirror, mirror: DeskMirror) {
        self.tools = tools
        self.chat = chat
        self.mirror = mirror
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    override public func updateProperties() {
        super.updateProperties()
        let currentTools = mirror.frame.tools ?? tools
        let currentChat = mirror.shared.chats[currentTools.chat] ?? chat
        let menu = mirror.frame.menu
        let keysWanted = mirror.shared.pages.keys

        // Prune closed tabs for the current chat, and every tab of a chat
        // that is gone, so cached NSViews don't leak. Other chats keep theirs
        // so a terminal or review comes back as it was left.
        let openTabIds = Set(currentTools.tabs.map(\.id))
        let chats = mirror.shared.chats
        tabCache = tabCache.filter { key, view in
            guard key.chat == currentChat.id else { return chats[key.chat] != nil }
            let keep = openTabIds.contains(key.tab)
            if !keep, view === activeView {
                view.removeFromSuperview()
                activeView = nil
            }
            return keep
        }

        let frontTab = currentTools.tabs.first(where: \.front)
        let tabId = frontTab?.id ?? 0
        let shows = frontTab?.shows

        let nextView: NSView?
        switch shows {
        case .terminal(let view)?:
            let key = TabCacheKey(chat: currentChat.id, tab: tabId, kind: .terminal(view))
            if let cached = tabCache[key] as? TerminalTabPartView {
                cached.update(view: view, chat: currentChat)
                nextView = cached
            } else {
                let made = TerminalTabPartView(view: view, chat: currentChat, desk: desk)
                tabCache[key] = made
                nextView = made
            }

        case .page(let page)?:
            let key = TabCacheKey(chat: currentChat.id, tab: tabId, kind: .page(page))
            if let cached = tabCache[key] as? PageTabPartView {
                cached.update(page: page, chat: currentChat)
                nextView = cached
            } else {
                let made = PageTabPartView(page: page, chat: currentChat, desk: desk)
                tabCache[key] = made
                nextView = made
            }

        case .review?:
            let key = TabCacheKey(chat: currentChat.id, tab: tabId, kind: .review)
            if let cached = tabCache[key] as? ReviewPagePaneView {
                cached.update(chat: currentChat, wide: currentTools.wide, menu: menu, keysWanted: keysWanted)
                nextView = cached
            } else {
                let made = ReviewPagePaneView(
                    chat: currentChat, wide: currentTools.wide, menu: menu, keysWanted: keysWanted, desk: desk
                )
                tabCache[key] = made
                nextView = made
            }

        case .files?:
            let of = FilesOf.agent(currentChat.id)
            if let files = mirror.shared.files[of] {
                let key = TabCacheKey(chat: currentChat.id, tab: tabId, kind: .files)
                if let cached = tabCache[key] as? FilesPaneView {
                    cached.update(
                        of: of, files: files, alone: nil, device: currentTools.device, find: menu.find,
                        keysWanted: keysWanted
                    )
                    nextView = cached
                } else {
                    let made = FilesPaneView(
                        of: of, files: files, alone: nil, device: currentTools.device, find: menu.find,
                        keysWanted: keysWanted, desk: desk
                    )
                    tabCache[key] = made
                    nextView = made
                }
            } else {
                nextView = nil
            }

        case .file(let id)?:
            let of = FilesOf.agent(currentChat.id)
            if let files = mirror.shared.files[of] {
                let key = TabCacheKey(chat: currentChat.id, tab: tabId, kind: .file(id))
                if let cached = tabCache[key] as? FilesPaneView {
                    cached.update(
                        of: of, files: files, alone: id, device: currentTools.device, find: menu.find,
                        keysWanted: keysWanted
                    )
                    nextView = cached
                } else {
                    let made = FilesPaneView(
                        of: of, files: files, alone: id, device: currentTools.device, find: menu.find,
                        keysWanted: keysWanted, desk: desk
                    )
                    tabCache[key] = made
                    nextView = made
                }
            } else {
                nextView = nil
            }

        case .choosing?, nil:
            let key = TabCacheKey(chat: currentChat.id, tab: tabId, kind: .choosing)
            if let cached = tabCache[key] as? ToolsPageView {
                cached.update(tools: currentTools, terminals: currentChat.parts.terminals)
                nextView = cached
            } else {
                let made = ToolsPageView(tools: currentTools, terminals: currentChat.parts.terminals, desk: desk)
                tabCache[key] = made
                nextView = made
            }
        }

        if let nextView {
            spinner.stopAnimation(nil)
            spinner.isHidden = true
            if activeView !== nextView {
                activeView?.removeFromSuperview()
                addPinnedSubview(nextView)
                activeView = nextView
            }
        } else {
            activeView?.removeFromSuperview()
            activeView = nil
            spinner.isHidden = false
            spinner.startAnimation(nil)
        }
    }
}

/// A device's own files, looked through over the Devices part, until they
/// are closed.
public final class DeviceFilesPartView: MacView {
    private var device: DeviceFilesView
    private var mirror: DeskMirror
    private let desk: DeskDoing

    private var paneView: FilesPaneView?
    private let spinner = NSProgressIndicator()

    public init(device: DeviceFilesView, mirror: DeskMirror, desk: DeskDoing) {
        self.device = device
        self.mirror = mirror
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        addSubview(spinner)
        spinner.center(in: self)

        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    public func update(device: DeviceFilesView, mirror: DeskMirror) {
        self.device = device
        self.mirror = mirror
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    override public func updateProperties() {
        super.updateProperties()
        let keysWanted = mirror.shared.pages.keys
        if let files = mirror.shared.files[device.of] {
            spinner.stopAnimation(nil)
            spinner.isHidden = true
            if let existing = paneView {
                existing.update(
                    of: device.of, files: files, device: device.device, back: device.close, find: device.find,
                    keysWanted: keysWanted
                )
            } else {
                let made = FilesPaneView(
                    of: device.of, files: files, device: device.device, back: device.close, find: device.find,
                    keysWanted: keysWanted, desk: desk
                )
                addPinnedSubview(made)
                paneView = made
            }
        } else {
            paneView?.removeFromSuperview()
            paneView = nil
            spinner.isHidden = false
            spinner.startAnimation(nil)
        }
    }
}

/// Finding one of the open agent's files, over everything, while the core
/// has a search for one open.
public final class GoToFileOverlayView: MacView {
    private var mirror: DeskMirror
    private let desk: DeskDoing
    private var searchView: FilesSearchView?

    public init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    public func update(mirror: DeskMirror) {
        self.mirror = mirror
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    override public func hitTest(_ point: NSPoint) -> NSView? {
        guard let searchView, !searchView.isHidden else { return nil }
        return super.hitTest(point)
    }

    override public func updateProperties() {
        super.updateProperties()
        if let chat = mirror.chat {
            let of = FilesOf.agent(chat.id)
            if let find = mirror.shared.files[of]?.parts.finds.first(where: { $0.at == .over }) {
                let device = mirror.frame.tools?.device ?? ""
                isHidden = false
                if let existing = searchView {
                    existing.update(of: of, find: find, device: device)
                    existing.isHidden = false
                } else {
                    let made = FilesSearchView(of: of, find: find, device: device, desk: desk)
                    addPinnedSubview(made)
                    searchView = made
                }
                return
            }
        }
        searchView?.removeFromSuperview()
        searchView = nil
        isHidden = true
    }
}
