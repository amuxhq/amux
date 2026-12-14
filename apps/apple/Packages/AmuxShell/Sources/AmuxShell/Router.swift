import AmuxCore
import Foundation
import Observation

/// What the shell asks for once a page has been pushed.
///
/// It is called after the push and its work is never awaited before one. A
/// navigation that waited for a fetch would leave the tap looking dropped for
/// as long as the host took to answer, and would make the app's
/// responsiveness a property of the network. The page goes up first; what
/// belongs on it loads into place.
@MainActor
public protocol RouteLoader: AnyObject {
    func load(_ route: Route)
    /// A page that is no longer anywhere in its tab's stack. Whatever it held
    /// open while somebody was reading it is let go here.
    func left(_ route: Route)
}

/// Where the app is, and the only thing that changes it.
///
/// Screens do not navigate. They say what happened and this decides where that
/// leads, so the same screen can be pushed, presented or captured without
/// carrying a route with it.
@MainActor
@Observable
public final class Router {
    /// The place on show. Each keeps its own stack, so coming back to one
    /// finds it where it was left.
    public var tab: Tab = .agents {
        didSet {
            if tab != .you { beneath = tab }
        }
    }

    /// The tab the tab bar shows: the one on show, or, while the settings
    /// sheet is up, the one it was raised over and that putting it away
    /// returns to.
    public private(set) var beneath: Tab = .agents

    /// One stack per tab, written to by the shell's navigation as well as
    /// read: the back gesture and the tab bar are the system's to drive, and
    /// what they did has to land somewhere the app can see.
    ///
    /// Leaving is noticed on the stacks themselves rather than at any one call
    /// that changes them: the system pops these directly — a back gesture, and
    /// reaching for the tab already on show — so a page that holds something
    /// open while somebody is reading it would otherwise go on holding it
    /// whenever the app was not the one doing the navigating.
    public var agentsPath: [Route] = [] { didSet { departed(oldValue, agentsPath) } }
    public var hostsPath: [Route] = [] { didSet { departed(oldValue, hostsPath) } }
    public var youPath: [Route] = [] { didSet { departed(oldValue, youPath) } }

    /// Whether New Agent is up: a sheet over whichever tab asked for it, as
    /// a new message is in a chat app, rather than a page in a stack. Putting
    /// it away leaves everything beneath it where it was.
    public var composing = false {
        didSet { if !composing { composingIn = nil } }
    }

    /// The folder New Agent was asked for from, which it opens on.
    public private(set) var composingIn: FolderOnDevice?

    /// The pairing up, if one is: a sheet with an end, like New Agent.
    public var pairing: Pairing?

    /// Whether the pairing sheet is on screen. Subscribing is a page of the
    /// tab beneath, so the sheet steps aside while it is open and comes back,
    /// with its pairing where it was, when it is put away.
    public var showsPairing: Bool {
        guard pairing != nil else { return false }
        switch top {
        case .paywall: return false
        default: return true
        }
    }

    private weak var loader: (any RouteLoader)?

    public init(loader: (any RouteLoader)? = nil) {
        self.loader = loader
    }

    /// Points the router at what loads a page. Set here rather than at
    /// construction when the thing that loads pages needs the router itself.
    public func loads(with loader: any RouteLoader) {
        self.loader = loader
    }

    public func path(_ tab: Tab) -> [Route] { self[keyPath: Self.stack(of: tab)] }

    /// The stack on show.
    public var path: [Route] { path(tab) }

    /// The page on show, or nothing when a tab is showing its own root.
    public var top: Route? { path.last }

    /// The chat somebody is reading: the page on show, when nothing is over
    /// it. A sheet hides the chat beneath it, so a notification about that
    /// chat still has something to tell them.
    public var chatOnScreen: AgentKey? {
        guard !composing, !showsPairing else { return nil }
        switch top {
        case .conversation(let agent)?, .message(let agent)?: return agent
        default: return nil
        }
    }

    /// Goes to a tab, or — when it is the tab already on show — back to the
    /// top of it.
    ///
    /// That second half is the platform's own convention and it is load-bearing
    /// here: a conversation has no navigation bar, so reaching for Agents while
    /// already inside one is how a person gets back to the list.
    public func select(_ tab: Tab) {
        if tab == self.tab {
            popToRoot()
        } else {
            self.tab = tab
        }
    }

    /// Goes to the fleet, whatever was on show.
    public func openFleet() {
        setPath([], for: .agents)
        tab = .agents
    }

    /// Pushes a page. Synchronous, and deliberately not `async`: the frame the
    /// tap happened on is the frame the page appears on.
    public func open(_ route: Route) {
        if route.tab != tab { tab = route.tab }
        self[keyPath: Self.stack(of: route.tab)].append(route)
        loader?.load(route)
    }

    /// Shows a page in place of the one on show, for a move that is sideways
    /// rather than deeper.
    ///
    /// Switching between two conversations is the case: they are peers, so
    /// going back from the second has to lead where going back from the first
    /// would have. Pushing instead would build a trail of every agent that had
    /// been looked at, and going back would walk it.
    public func show(_ route: Route) {
        guard route.tab == tab, let last = path.indices.last else { return open(route) }
        var replacing = path
        replacing[last] = route
        setPath(replacing, for: tab)
        loader?.load(route)
    }

    /// Replaces a tab's stack. The back gesture and the tab bar write through
    /// here, which is why the stack is settable at all.
    public func setPath(_ routes: [Route], for tab: Tab) {
        self[keyPath: Self.stack(of: tab)] = routes
    }

    /// Tells whoever loads pages about every page that is no longer in the
    /// stack it was in.
    private func departed(_ before: [Route], _ now: [Route]) {
        for route in before where !now.contains(route) { loader?.left(route) }
    }

    /// Empties every stack of the pages about the account that just left the
    /// screen: its conversations, machines, pairings and subscription. Every
    /// page is about one account, so none stays.
    public func leaveAccount() {
        // New Agent offers one account's machines, and a device asked is one
        // an account found. A link names its machine itself and
        // pairs it into whichever account is on screen, so it stays: signing
        // in is how an invitation for a machine only the relay can reach is
        // taken up.
        composing = false
        if case .device = pairing { pairing = nil }
        for tab in Tab.allCases {
            setPath([], for: tab)
        }
    }

    /// Raises New Agent on a folder of a device's.
    public func compose(in folder: FolderOnDevice) {
        composingIn = folder
        composing = true
    }

    /// Goes to a folder above the page on show: back to it when it is
    /// beneath, and onto it otherwise, as from a file a chat named.
    public func goUp(to route: Route) {
        guard let beneath = path.lastIndex(of: route) else { return open(route) }
        setPath(Array(path[...beneath]), for: tab)
    }

    /// Puts New Agent away and opens the agent it started, straight over
    /// the list: going back from it leads to the list it joined.
    public func started(_ agent: AgentKey) {
        composing = false
        setPath([], for: .agents)
        open(.conversation(agent))
    }

    public func pop() {
        guard !path.isEmpty else { return }
        setPath(Array(path.dropLast()), for: tab)
    }

    /// Leaves `route` when it is the page on top, and nothing otherwise: a
    /// chat closed twice over, by its agent leaving the list and by the
    /// delete that removed it, goes back one page, not two.
    public func close(_ route: Route) {
        guard path.last == route else { return }
        pop()
    }

    /// Leaves `agent`'s chat, settled or deleted there, and every page of the
    /// agent's that the chat stands over: a message is written over the file
    /// or the review it is about. Nothing when the chat is no longer on top.
    public func leave(_ agent: AgentKey) {
        switch path.last {
        case .conversation(agent)?, .message(agent)?: break
        default: return
        }
        let kept = path.lastIndex { $0.agent != agent }
        setPath(Array(path[..<(kept.map { $0 + 1 } ?? 0)]), for: tab)
    }

    public func popToRoot() {
        setPath([], for: tab)
    }

    private static func stack(of tab: Tab) -> ReferenceWritableKeyPath<Router, [Route]> {
        switch tab {
        case .agents: \.agentsPath
        case .hosts: \.hostsPath
        case .you: \.youPath
        }
    }

    /// Takes a link the app was opened with.
    ///
    /// A pairing link becomes the pairing sheet and pairs with nobody: the
    /// machine on the other end proves it made the link and is named, and
    /// the two pair only when the person says so. Any other link is refused.
    @discardableResult
    public func open(_ url: URL) -> PairingInvitation? {
        guard let invitation = PairingInvitation(link: url) else { return nil }
        pairing = .link(invitation)
        return invitation
    }
}

/// A folder on one device, for an agent to be started in.
public struct FolderOnDevice: Equatable, Sendable {
    public let host: HostId
    public let path: String
    public let inRepository: Bool

    public init(host: HostId, path: String, inRepository: Bool) {
        self.host = host
        self.path = path
        self.inRepository = inRepository
    }
}
