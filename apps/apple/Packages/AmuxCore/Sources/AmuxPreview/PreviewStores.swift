import AmuxValues
import CryptoKit
import Foundation
import WebKit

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
}

/// The notice over a page that called a literal loopback address.
public func previewNotice(address: String, device: String) -> String {
    "This page is calling \(address) directly, which reaches this iPhone, not \(device)."
}

/// Where the notice's "Learn more" goes.
public let previewGuide = URL(string: "https://amux.sh/docs/use/previews")!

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
