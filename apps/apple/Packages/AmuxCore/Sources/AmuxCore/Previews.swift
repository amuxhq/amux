import AmuxPreview
import AmuxValues
import Foundation

extension PreviewRules {
    /// The shared rules, as the bridge says them.
    public static let bridge = PreviewRules(
        link: { previewLink(url: $0, name: $1) },
        typed: { typedAddress(typed: $0, name: $1) },
        shown: { shownAddress(url: $0, name: $1) },
        pageURL: { AmuxCore.pageUrl(base: $0, path: $1) },
        pagePath: { AmuxCore.pagePath(urlPath: $0) })
}

/// A profile's previews: the proxies its runtime opens, and each
/// workspace's web data and proxy setting, shared by that workspace's tabs.
@MainActor public final class Previews: PreviewDevice {
    private let profile: Profile
    private let account: String
    /// Where a page of the device with this id reaches when it calls a
    /// literal loopback address.
    private let loopback: (_ host: [UInt8]) -> PreviewPage.Loopback
    private var workspaces: [String: PreviewWorkspace] = [:]

    public init(profile: Profile, account: String, loopback: @escaping (_ host: [UInt8]) -> PreviewPage.Loopback) {
        self.profile = profile
        self.account = account
        self.loopback = loopback
    }

    /// Where the agent's pages are previewed, when they can be.
    public func target(_ agent: AgentKey) -> PreviewTarget? { profile.previewTarget(agent) }

    /// Whether `url` means the agent's machine, which previews can reach.
    public func means(_ agent: AgentKey, _ url: URL) -> Bool {
        target(agent).flatMap { previewLink(url: url.absoluteString, name: $0.name) } != nil
    }

    /// The workspace's previews, made with its first tab.
    public func workspace(_ target: PreviewTarget) -> PreviewWorkspace {
        if let held = workspaces[target.workspaceId] { return held }
        let made = PreviewWorkspace(
            target: target, account: account, device: self)
        workspaces[target.workspaceId] = made
        return made
    }

    /// A tab of the agent's workspace opening `url`, a link from its chat
    /// or what was typed; nil when the agent cannot be previewed or the
    /// address is not its machine's.
    public func page(for agent: AgentKey, link url: String) -> PreviewPage? {
        guard let target = target(agent), let opened = previewLink(url: url, name: target.name) else { return nil }
        let page = page(of: target)
        page.open(opened)
        return page
    }

    /// A tab of the agent's workspace opening `url` as it is written.
    public func page(for agent: AgentKey, asWritten url: URL) -> PreviewPage? {
        guard let target = target(agent) else { return nil }
        let page = page(of: target)
        page.openAsWritten(url)
        return page
    }

    /// A blank tab of the agent's workspace, for the person to type an
    /// address into.
    public func blankPage(for agent: AgentKey) -> PreviewPage? {
        target(agent).map(page(of:))
    }

    private func page(of target: PreviewTarget) -> PreviewPage {
        PreviewPage(
            source: .workspace(workspace(target)), rules: .bridge, device: target.device, label: target.label,
            loopback: loopback(target.hostId))
    }

    /// A tab showing the `.html` file at `path` on the agent's device, read
    /// through the agent's chat: `chat` is asked for with each file, as a
    /// tab can outlive the chat it was opened from.
    public func page(
        file path: String, name: String, agent: AgentKey, device: String,
        chat: @escaping @MainActor @Sendable () -> ChatSource
    ) -> PreviewPage {
        let page = PreviewPage(
            source: .file(path: path, read: { path in
                await chat().pageFile(path).mapError {
                    PreviewFailure(kind: .failed, title: "Not found", detail: $0.description)
                }
            }),
            rules: .bridge, device: device, label: name, loopback: loopback(agent.host))
        page.openFile()
        return page
    }

    /// Removes web data of workspaces no fleet row carries; call once the
    /// fleet has loaded.
    public func prune() async {
        guard let ids = profile.previewWorkspaces() else { return }
        await PreviewStores.prune(keeping: ids, account: account)
    }

    // MARK: - PreviewDevice

    public func openProxy(hostId: [UInt8]) async -> Result<PreviewProxy, PreviewFailure> {
        await profile.openPreview(hostId: hostId).mapError {
            PreviewFailure(kind: .failed, title: "The preview didn’t start", detail: $0.description)
        }
    }

    public func closeProxy(_ preview: UInt64) { profile.closePreview(preview) }

    public func problem(_ preview: UInt64) -> PreviewProblem? { profile.previewProblem(preview) }

    public func cut(_ preview: UInt64) -> Bool { profile.previewCut(preview) }
}
