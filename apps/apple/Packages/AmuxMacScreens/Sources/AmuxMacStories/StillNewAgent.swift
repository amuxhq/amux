import AmuxMacScreens
import AmuxValues
import Foundation
import Observation

/// Starting an agent that holds still: what a host listed and offered, which
/// the New Agent page can be clicked through, with nothing ever started.
@MainActor
@Observable
final class StillNewAgent: NewAgentSurface {
    let hosts: [HostView]
    private(set) var machine: [UInt8]?
    let listing: ListingState
    let repositories: [Directory]
    let recent: [Directory]
    var history: [Directory] = []
    private(set) var directory: String
    var query = ""
    var typed = ""
    private(set) var chosen: String?
    private var choices: [String: String] = [:]
    var newWorktree = false
    var name = ""
    var message = Draft(parts: [])
    var files: [[UInt8]: Data] = [:]
    var refusal: String? { nil }
    func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment? {
        StillFiles.take(data, name: name, mime: mime, image: image, into: &files)
    }
    func pastesAsAttachment(_ words: String) -> Bool { StillFiles.pastesAsAttachment(words) }
    func bytes(of blob: BlobRef) -> Data? { files[blob.hash] }
    let failure: String? = nil

    init(
        hosts: [HostView], machine: [UInt8]?, repositories: [Directory], recent: [Directory], directory: String
    ) {
        self.hosts = hosts
        self.machine = machine
        self.repositories = repositories
        self.recent = recent
        self.directory = directory
        listing = .ready
    }

    func point(at host: [UInt8]) { machine = host }
    func reached(_ online: Bool) {}

    var likely: [Directory] { recent + repositories }
    func choose(directory: String) { self.directory = directory }
    /// The same, with Claude Code and Codex's own recent folders.
    func with(history: [Directory]) -> Self {
        self.history = history
        return self
    }

    func isPinned(_ path: String) -> Bool { repositories.contains { $0.path == path } }
    func pin(_ directory: Directory, _ on: Bool) {}
    func remove(_ directory: Directory) {}
    var searching: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }
    var found: [Directory] {
        let wanted = query.trimmingCharacters(in: .whitespaces).lowercased()
        return (repositories + recent + history).filter { $0.path.lowercased().contains(wanted) }
    }

    /// The chosen host's agents, as its entry lists them.
    var agents: [HostProvider] { hosts.first { $0.hostId == machine }?.providers ?? [] }
    var provider: String? { chosen ?? agents.first?.provider }

    func choose(provider: String) {
        chosen = provider
        choices = [:]
    }

    var offer: OfferState? { .offered }

    var settings: SettingsView? { provider.map { settings(of: $0, choices: choices) } }

    func preview(provider other: String) -> SettingsView? {
        settings(of: other, choices: other == provider ? choices : [:])
    }

    /// Claude's models as its own list names them: the newest of each
    /// line, then the older versions it still serves, with the one it runs
    /// when none is chosen marked as its default.
    private static let claudeModels: [(value: String, name: String, about: String, older: Bool)] = [
        ("opus", "Opus 5.5", "For complex work and everyday tasks", false),
        ("fable", "Fable 5.2", "For your toughest challenges", false),
        ("sonnet", "Sonnet 5.5", "Most efficient for simpler tasks", false),
        ("haiku", "Haiku 5.5", "Fastest for quick answers", false),
        ("claude-fable-5-1", "Fable 5.1", "For your toughest challenges", true),
        ("claude-haiku-4-5-20251001", "Haiku 4.5", "Fastest for quick answers", true),
        ("claude-sonnet-5", "Sonnet 5", "Efficient for routine tasks", true),
        ("claude-opus-5", "Opus 5", "Best for everyday, complex tasks", true),
        ("claude-opus-4-8", "Opus 4.8", "Best for everyday, complex tasks", true),
    ]

    private func settings(of agent: String, choices: [String: String]) -> SettingsView {
        // Claude's settings, and for any other agent the models it listed in
        // its last conversation there, as an ACP agent offers them: no
        // efforts, no permissions, and modes with none of them normal.
        if agent != agents.first?.provider { return otherAgent(choices) }
        let model = choices["model"] ?? "opus"
        let effort = choices["effort"] ?? "high"
        let permission = choices["permission"] ?? "default"
        return SettingsView(
            models: Self.claudeModels.map { listed in
                ModelChoice(
                    value: listed.value,
                    displayName: listed.name,
                    description: listed.about,
                    efforts: ["low", "medium", "high"],
                    defaultEffort: "high",
                    current: model == listed.value,
                    unlisted: false,
                    older: listed.older && model != listed.value,
                    default: listed.value == "opus")
            },
            efforts: ["low", "medium", "high"].map {
                EffortChoice(value: $0, current: $0 == effort, default: $0 == "high", unlisted: false)
            },
            permissions: [
                PermissionChoice(
                    value: "default", displayName: "Ask First", custom: false, current: permission == "default",
                    unlisted: false, normal: true, neverAsks: false, settable: true),
                PermissionChoice(
                    value: "acceptEdits", displayName: "Accept Edits", custom: false,
                    current: permission == "acceptEdits", unlisted: false, normal: false, neverAsks: false,
                    settable: true),
                PermissionChoice(
                    value: "bypassPermissions", displayName: "Never Ask", custom: false,
                    current: permission == "bypassPermissions", unlisted: false, normal: false, neverAsks: true,
                    settable: true),
            ],
            modes: [],
            changeable: Changeability(model: true, effort: true, permission: true, mode: false),
            commands: [])
    }

    private func otherAgent(_ choices: [String: String]) -> SettingsView {
        let model = choices["model"] ?? "anthropic/claude-sonnet-5"
        let mode = choices["mode"]
        return SettingsView(
            models: [
                ModelChoice(
                    value: "anthropic/claude-sonnet-5",
                    displayName: "Claude Sonnet 5",
                    description: "",
                    efforts: [],
                    defaultEffort: nil,
                    current: model == "anthropic/claude-sonnet-5",
                    unlisted: false),
                ModelChoice(
                    value: "openai/gpt-6",
                    displayName: "GPT-6",
                    description: "",
                    efforts: [],
                    defaultEffort: nil,
                    current: model == "openai/gpt-6",
                    unlisted: false),
            ],
            efforts: [],
            permissions: [],
            modes: [
                ModeChoice(value: "build", displayName: "Build", current: mode == "build", unlisted: false, normal: false),
                ModeChoice(value: "plan", displayName: "Plan", current: mode == "plan", unlisted: false, normal: false),
            ],
            changeable: Changeability(model: true, effort: false, permission: false, mode: true),
            commands: [])
    }

    func choose(_ pick: NewAgentPick) {
        switch pick {
        case .model(let value): choices["model"] = value
        case .effort(let value): choices["effort"] = value
        case .permission(let value): choices["permission"] = value
        case .mode(let value): choices["mode"] = value
        }
    }

    let starting = false
    var ready: Bool { machine != nil && !directory.isEmpty }
    func start() {}
}
