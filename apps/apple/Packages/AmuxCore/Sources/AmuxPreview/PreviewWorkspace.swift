import AmuxValues
import CryptoKit
import Foundation
import Network
import WebKit

/// What the shared rules decide about a preview's addresses, handed in by
/// whoever links the bridge: the app hands the bridge's functions, a
/// storybook stand-ins. Every app reads addresses the same way.
public struct PreviewRules: Sendable {
    /// A link re-pointed into the preview named `name`, when it means the
    /// agent's machine.
    public var link: @Sendable (_ url: String, _ name: String) -> String?
    /// What a person typed into the address field; nil for nothing.
    public var typed: @Sendable (_ typed: String, _ name: String) -> TypedAddress?
    /// The address as the address field shows it.
    public var shown: @Sendable (_ url: String, _ name: String) -> String
    /// An `.html` file's address under the app's page scheme.
    public var pageURL: @Sendable (_ base: String, _ path: String) -> String
    /// The absolute path a page's request names.
    public var pagePath: @Sendable (_ urlPath: String) -> String?

    public init(
        link: @escaping @Sendable (String, String) -> String?,
        typed: @escaping @Sendable (String, String) -> TypedAddress?,
        shown: @escaping @Sendable (String, String) -> String,
        pageURL: @escaping @Sendable (String, String) -> String,
        pagePath: @escaping @Sendable (String) -> String?
    ) {
        self.link = link
        self.typed = typed
        self.shown = shown
        self.pageURL = pageURL
        self.pagePath = pagePath
    }
}

/// Opens and closes a preview's proxy on the profile's runtime, and says
/// why its last connection failed.
@MainActor public protocol PreviewDevice: AnyObject {
    func openProxy(hostId: [UInt8]) async -> Result<PreviewProxy, PreviewFailure>
    func closeProxy(_ preview: UInt64)
    func problem(_ preview: UInt64) -> PreviewProblem?
    /// Whether a suspension cut the preview's open connections since this
    /// was last asked.
    func cut(_ preview: UInt64) -> Bool
}

/// Why a preview shows no page, in the words its pane says.
public struct PreviewFailure: Error, Equatable, Sendable {
    public var kind: PreviewProblemKind
    public var title: String
    public var detail: String

    public init(kind: PreviewProblemKind, title: String, detail: String) {
        self.kind = kind
        self.title = title
        self.detail = detail
    }

    public init(_ problem: PreviewProblem) {
        self.init(kind: problem.kind, title: problem.title, detail: problem.detail)
    }
}

/// One workspace's previews: its web data, kept under the workspace's id
/// so a person signs in to their app once per workspace, and the proxy
/// every one of its tabs sends `.localhost` names through. The proxy
/// setting belongs to the data store, so the workspace's tabs share one
/// proxy, opened with the first tab and closed with the last.
@MainActor public final class PreviewWorkspace {
    public let target: PreviewTarget
    let store: WKWebsiteDataStore
    private let device: PreviewDevice
    private var proxy: PreviewProxy?
    private var opening: Task<Result<PreviewProxy, PreviewFailure>, Never>?
    /// Names of the developer's own that a tab opened as written, which
    /// go through the proxy beside `localhost`.
    private var ownNames: Set<String> = []
    private var tabs = 0

    /// `account` is whose previews these are: each account keeps its own
    /// web data for a workspace.
    public init(target: PreviewTarget, account: String, device: PreviewDevice) {
        self.target = target
        self.device = device
        store = WKWebsiteDataStore(forIdentifier: PreviewStores.made(account: account, workspace: target.workspaceId))
    }

    /// The proxy, opened once for every tab.
    func ready() async -> Result<PreviewProxy, PreviewFailure> {
        if let proxy { return .success(proxy) }
        let task = opening ?? Task {
            let opened = await device.openProxy(hostId: target.hostId)
            opening = nil
            if case .success(let proxy) = opened {
                if tabs > 0 {
                    self.proxy = proxy
                    configure()
                } else {
                    // Its last tab closed while it opened.
                    device.closeProxy(proxy.preview)
                }
            }
            return opened
        }
        opening = task
        return await task.value
    }

    /// Sends `host`, a name of the developer's own, through the proxy too.
    func allow(_ host: String) {
        let host = host.lowercased()
        guard !host.isEmpty, host != "localhost", !host.hasSuffix(".localhost"), !ownNames.contains(host) else { return }
        ownNames.insert(host)
        configure()
    }

    /// What the proxy's last failed connection ran into.
    func problem() -> PreviewProblem? {
        proxy.flatMap { device.problem($0.preview) }
    }

    /// Whether a suspension cut the connections its pages had open.
    func wasCut() -> Bool {
        proxy.map { device.cut($0.preview) } ?? false
    }

    func opened() { tabs += 1 }

    func closed() {
        tabs -= 1
        guard tabs <= 0 else { return }
        if let proxy { device.closeProxy(proxy.preview) }
        proxy = nil
        store.proxyConfigurations = []
    }

    /// SOCKS for the names under `localhost` and the developer's own
    /// names, with no failover: a page that cannot reach the device fails
    /// rather than loading from somewhere else. WebKit never proxies a
    /// literal loopback address (`localhost`, `127.0.0.1`, `[::1]`), even
    /// one listed here: those reach this device, as on Android.
    private func configure() {
        guard let proxy, let port = NWEndpoint.Port(rawValue: proxy.port) else { return }
        var configuration = ProxyConfiguration(socksv5Proxy: .hostPort(host: "127.0.0.1", port: port))
        configuration.allowFailover = false
        configuration.matchDomains = ["localhost"] + ownNames.sorted()
        store.proxyConfigurations = [configuration]
    }
}

/// Previews' web data, kept per account and workspace. WebKit's stores are
/// the app's, shared by every account signed in, so each account records
/// the stores it made and removes only those.
@MainActor public enum PreviewStores {
    private static func key(_ account: String) -> String { "previews.stores.\(account)" }

    /// The store for `workspace` under `account`, recorded as that
    /// account's: a name-based UUID of the two, so the same workspace in
    /// two accounts keeps two sets of sign-ins.
    public static func made(account: String, workspace: String) -> UUID {
        let id = identifier(account: account, workspace: workspace)
        var recorded = Set(UserDefaults.standard.stringArray(forKey: key(account)) ?? [])
        if recorded.insert(id.uuidString).inserted {
            UserDefaults.standard.set(recorded.sorted(), forKey: key(account))
        }
        return id
    }

    /// A version 5 style UUID of the account and the workspace.
    public static func identifier(account: String, workspace: String) -> UUID {
        var bytes = Array(Insecure.SHA1.hash(data: Data("amux-preview\u{0}\(account)\u{0}\(workspace)".utf8)).prefix(16))
        bytes[6] = (bytes[6] & 0x0F) | 0x50
        bytes[8] = (bytes[8] & 0x3F) | 0x80
        return UUID(uuid: (
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]))
    }

    /// Removes the web data `account` made for workspaces it no longer has:
    /// `keeping` is every workspace id its fleet's rows carry, asked only
    /// once the fleet has loaded, so an empty fleet at launch never wipes
    /// sign-ins. Another account's stores are never touched.
    public static func prune(keeping workspaces: [String], account: String) async {
        let keep = Set(workspaces.map { identifier(account: account, workspace: $0).uuidString })
        let recorded = UserDefaults.standard.stringArray(forKey: key(account)) ?? []
        let gone = recorded.filter { !keep.contains($0) }
        guard !gone.isEmpty else { return }
        // WebKit must be running on the main thread before a store is
        // removed: touching the stores first crashes on some systems.
        _ = WKWebsiteDataStore.default()
        var removed: Set<String> = []
        for name in gone {
            guard let id = UUID(uuidString: name) else { continue }
            // One a web view still holds stays recorded, for a later prune.
            if (try? await WKWebsiteDataStore.remove(forIdentifier: id)) != nil { removed.insert(name) }
        }
        // Read again: a store can have been made meanwhile.
        let now = UserDefaults.standard.stringArray(forKey: key(account)) ?? []
        UserDefaults.standard.set(now.filter { !removed.contains($0) }, forKey: key(account))
    }
}
