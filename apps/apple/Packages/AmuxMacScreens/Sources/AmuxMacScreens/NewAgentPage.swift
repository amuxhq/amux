import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// Whether a host has said what a provider offers there.
public enum OfferState: Equatable, Sendable {
    case asking
    case offered
    case unavailable
}

/// Starting an agent, as the New Agent page reads and changes it. The app adapts its
/// new-agent store to this; a story holds one still. Its message is the
/// agent's first, sent once the agent has started.
@MainActor
public protocol NewAgentSurface: DraftSurface {
    /// Every device an agent can be started on with the folders it offers,
    /// this Mac first.
    var places: [DevicePlaces] { get }
    /// The device and the folder on it the agent starts in.
    var machine: [UInt8]? { get }
    var directory: String { get }
    /// `inRepository` is nil where nobody has said.
    func choose(directory: String, inRepository: Bool?, on host: [UInt8])
    /// Choosing a folder on a device, for as long as the picker is open;
    /// nil while amux isn't running.
    func walk(on host: [UInt8]) -> FolderWalk?
    /// The chosen device's reach as the host list says it now.
    func reached(_ online: Bool)
    /// Pins a folder among a device's repositories, or unpins it.
    func pin(_ directory: Directory, _ on: Bool, on host: [UInt8])
    /// Takes a folder off a device's recent ones, until an agent starts
    /// there again.
    func remove(_ directory: Directory, on host: [UInt8])

    /// The agents the chosen host offers, in its order, named as it names
    /// them.
    var agents: [HostProvider] { get }
    /// The chosen agent's id; nil while the host lists none.
    var provider: String? { get }
    func choose(provider: String)
    /// What the chosen host has said of the chosen provider; nil before it
    /// was asked.
    var offer: OfferState? { get }
    var settings: SettingsView? { get }
    /// What `provider` would offer a new agent here if chosen now, for a
    /// picker showing it before it is chosen; nil until the host has said.
    func preview(provider: String) -> SettingsView?
    func choose(_ pick: NewAgentPick)
    var newWorktree: Bool { get set }
    /// The folder can have a workspace of its own made from it.
    var offersWorkspace: Bool { get }
    /// Why the last file offered was not attached.
    var refusal: String? { get }

    /// Counts the times New Agent was asked for, so asking for it while it
    /// is open gives its field the keys.
    var summoned: Int { get }
    var failure: String? { get }
    var ready: Bool { get }
    func start()
}

extension NewAgentSurface {
    /// The device the agent starts on.
    var device: DevicePlaces? { places.first { $0.host.hostId == machine } }

    /// The folder it starts in, as its device lists it; as typed when the
    /// device does not. Nil with none chosen.
    var folder: Directory? {
        guard !directory.isEmpty else { return nil }
        return device?.folders.first { $0.path == directory }
            ?? Directory(path: directory, name: PlaceNames.leaf(directory), repository: nil)
    }
}

/// An agent not started yet, as the chat it is about to be: an empty page
/// with the composer where every chat has it, and on a shelf tucked behind
/// the composer where the agent runs. Sending starts the agent and the page
/// becomes its chat.
///
/// There is one, always there: what is written stays until it is sent,
/// whatever else is opened meanwhile.
public struct NewAgentPage: View {
    let surface: any NewAgentSurface
    @State private var field = DraftFieldHandle()
    @State private var placing = false
    /// The agent picker is open over the composer.
    @State private var pickingAgent = false
    /// The person is moving through the agents list with the arrow keys.
    @Environment(\.browsingList) private var browsing

    public init(surface: any NewAgentSurface) { self.surface = surface }

    public var body: some View {
        GeometryReader { pane in
            // The chat's own column, so the composer stands where the chat's
            // will.
            let column = ChatColumn(room: pane.size.width, card: false)
            VStack(spacing: 0) {
                opening.frame(maxWidth: .infinity, maxHeight: .infinity)
                notes
                    .padding(.horizontal, Self.shelfInset + 8)
                    .padding(.bottom, 10)
                composer
            }
            .frame(width: column.width)
            .padding(.leading, column.x)
            .padding(.bottom, 18)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        }
        // A folder dropped from Finder is the one to start in, on this Mac,
        // where Finder's folders are.
        .dropDestination(for: URL.self) { urls, _ in urls.first(where: \.hasDirectoryPath).map(start(in:)) ?? false }
        // Reached by the arrows going up the agents list, it leaves the keys
        // there.
        .onAppear { if !browsing { field.focus() } }
        .onChange(of: surface.summoned) { field.focus() }
        .onChange(of: surface.device?.online, initial: true) { _, online in
            if let online { surface.reached(online) }
        }
    }

    // MARK: - The empty chat

    /// The heading, where a long message leaves it room.
    private var opening: some View {
        ViewThatFits(in: .vertical) {
            heading.padding(.vertical, 16)
            Color.clear
        }
    }

    /// Names the folder, so the page says where the work happens, in a
    /// heavier weight than the words around it: a folder called "amux"
    /// reads as the folder rather than the product.
    private var heading: some View {
        let words = surface.folder.map { folder in
            Text("What should we build in \(Text(folder.name).font(.ui(.heading, weight: .semibold)))?")
        }
        return (words ?? Text("What should we build?"))
            .font(.ui(.heading, weight: .regular))
            .multilineTextAlignment(.center)
    }

    private func start(in folder: URL) -> Bool {
        guard let mac = surface.places.first(where: \.host.local) else { return false }
        surface.choose(directory: folder.path, inRepository: nil, on: mac.host.hostId)
        return true
    }

    // MARK: - The composer

    private var described: Bool { !surface.message.isBlank }

    private var startable: Bool { surface.ready && described && surface.device?.online == true }

    private var composer: some View {
        VStack(spacing: -Self.shelfTuck) {
            shelf
            ComposerShell(
                surface: surface, field: field, placeholder: "Ask anything", lines: 2...12,
                submit: {
                    if startable {
                        surface.start()
                    } else if described, surface.directory.isEmpty {
                        // Return with no folder yet asks for one, rather than
                        // doing nothing.
                        placing = true
                    }
                },
                dropFolder: start(in:)
            ) {
                EmptyView()
            } controls: {
                AttachButton(field: field, message: "Attach files to the first message")
                Spacer(minLength: 8)
                agentMenu
                permissionMenu
            } action: {
                RoundButton(
                    face: .send, enabled: startable, help: "Start on \(surface.device?.spoken ?? "a device") (↩)"
                ) {
                    surface.start()
                }
            }
        }
    }

    // MARK: - Where it runs

    /// How far in from the composer's sides the shelf stands, how much of
    /// it shows, and how far it reaches behind the composer.
    private static let shelfInset: CGFloat = 14
    private static let shelfHeight: CGFloat = 36
    private static let shelfTuck: CGFloat = 16

    private var shelf: some View {
        let top = UnevenRoundedRectangle(
            topLeadingRadius: Radius.composer - 2, topTrailingRadius: Radius.composer - 2, style: .continuous)
        return HStack(spacing: 2) {
            placeChip
            if surface.offersWorkspace { worktreeToggle }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 5)
        .frame(height: Self.shelfHeight)
        .padding(.bottom, Self.shelfTuck)
        .background(top.fill(Palette.inset))
        .overlay(top.strokeBorder(Palette.line))
        .padding(.horizontal, Self.shelfInset)
    }

    /// The folder and its device, one choice: a folder only exists on a
    /// device. With a single device there is none to say.
    private var placeChip: some View {
        Button { placing.toggle() } label: {
            HStack(spacing: 6) {
                if let folder = surface.folder {
                    DirectoryMark(directory: folder, size: 16)
                    Text(folder.name).foregroundStyle(Palette.text).lineLimit(1)
                } else {
                    Icon(.folder, size: 14)
                    Text("Choose a folder").lineLimit(1)
                }
                if surface.places.count > 1, let device = surface.device {
                    Text("on \(device.name)").lineLimit(1).layoutPriority(-1)
                }
                Icon(.chevronDown, size: 11).foregroundStyle(Palette.textTertiary)
            }
            .font(.ui(.body))
            .foregroundStyle(Palette.textSecondary)
            .padding(.horizontal, 8)
            .frame(height: Metrics.control)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle(active: placing))
        .disabled(surface.places.isEmpty)
        .help(surface.folder.map { PlaceNames.path($0.path) } ?? "Choose a folder")
        .popover(isPresented: $placing, arrowEdge: .top) {
            PlacePicker(surface: surface) {
                placing = false
                field.focus()
            }
        }
    }

    /// Whether the agent gets a new workspace of its own, drawn as the
    /// switch it is. A new workspace is a git worktree on a new branch
    /// today, or what the project's workspace backend makes once there is a
    /// choice; off, the agent works in the folder itself.
    private var worktreeToggle: some View {
        let on = surface.newWorktree
        return Button {
            surface.newWorktree.toggle()
        } label: {
            HStack(spacing: 6) {
                MiniSwitch(on: on)
                Text("New workspace").lineLimit(1)
            }
            .font(.ui(.body))
            .foregroundStyle(Palette.textSecondary)
            .padding(.horizontal, 8)
            .frame(height: Metrics.control)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .fixedSize()
        .help(
            on
                ? "The agent gets a new workspace: a git worktree on a new branch, so your checkout stays as it is"
                : "The agent works in the folder itself")
        .accessibilityLabel("New workspace")
        .accessibilityValue(on ? "On" : "Off")
        .accessibilityAddTraits(.isToggle)
    }

    // MARK: - What runs there

    /// The chosen agent as the host lists it.
    private var agent: HostProvider? {
        surface.agents.first { $0.provider == surface.provider }
    }

    /// The agent, and the model and effort it starts with.
    private var agentMenu: some View {
        Button { pickingAgent.toggle() } label: { agentLabel }
            .buttonStyle(HoverButtonStyle())
            .fixedSize()
            .help("Agent, model and effort")
            .popover(isPresented: $pickingAgent, arrowEdge: .top) { AgentPicker(surface: surface) }
    }

    /// The provider's glyph, then the model and the effort as the chat's
    /// composer shows them: "✳ Opus 5.5 High". The glyph always stays: the
    /// provider is what the agent is; the model, else the provider's name.
    /// An agent the app carries no mark for is named in the glyph's place.
    private var agentLabel: some View {
        var model: String?
        var effort: String?
        if let settings = surface.settings, surface.offer == .offered {
            model = settings.models.first(where: \.current)?.displayName
            effort = settings.changeable.effort
                ? settings.efforts.first(where: \.current).map { ChatWords.effort($0.value) } : nil
        }
        let name = agent?.name ?? "Agent"
        let glyph = surface.provider.flatMap(ProviderMark.glyph)
        let text = glyph == nil ? [name, model].compactMap { $0 }.joined(separator: " · ") : model ?? name
        return ChipLabel(
            icon: glyph, text: text, detail: model == nil ? nil : effort, tint: .primary)
            .help(name)
    }

    /// The permission the agent starts with, when the host lets it be
    /// picked.
    @ViewBuilder private var permissionMenu: some View {
        if let settings = surface.settings, surface.offer == .offered, settings.changeable.permission,
            let current = settings.permissions.first(where: \.current)
        {
            Menu {
                ForEach(settings.permissions.filter(\.settable), id: \.value) { choice in
                    Toggle(isOn: Binding(get: { choice.current }, set: { _ in surface.choose(.permission(choice.value)) })) {
                        Text(ChatWords.permission(choice))
                        if !ChatWords.permissionDetail(choice).isEmpty { Text(ChatWords.permissionDetail(choice)) }
                    }
                }
            } label: {
                ChipLabel(
                    icon: .icon(current.neverAsks ? .shieldAlert : .lock), text: ChatWords.permission(current),
                    tint: current.neverAsks ? Palette.caution : Palette.textSecondary)
            }
            .menuStyle(.button)
            .buttonStyle(HoverButtonStyle())
            .menuIndicator(.hidden)
            .fixedSize()
            .help("Permission: \(ChatWords.permission(current))")
        }
    }

    // MARK: - Said above it

    /// What stands in the way of starting, or is worth knowing first.
    private var notes: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let failure = surface.failure {
                Label { Text(failure).textSelection(.enabled) } icon: { Icon(.triangleAlert, size: 14) }
                    .foregroundStyle(Palette.failure)
            }
            if let refusal = surface.refusal {
                Text(refusal)
            }
            if let device = surface.device {
                if let why = HostWords.unstartable(device.host) {
                    Text(why)
                } else if let agent, agent.signedIn == false {
                    // In the agent's own words for what to do, on the host
                    // where it keeps its credential.
                    Text(ChatWords.withCode("\(agent.name) isn’t signed in on \(device.spoken). \(ChatWords.signInStepsThere(agent.signInHint))"))
                } else if let agent, surface.offer == .unavailable {
                    Text("Couldn’t get \(agent.name)’s options from \(device.spoken). It’ll start with the defaults there.")
                }
            }
        }
        .font(.ui(.meta))
        .foregroundStyle(Palette.textSecondary)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension String {
    /// Only the first letter capitalised; `capitalized` does every word.
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}

/// The agent a new agent will be, and the model, effort and mode it
/// starts with, in one panel: the providers, each saying when the chosen
/// host has it signed out, then what the chosen one offers there.
public struct AgentPicker: View {
    let surface: any NewAgentSurface

    public init(surface: any NewAgentSurface) {
        self.surface = surface
    }

    public var body: some View {
        let hostName = surface.device?.spoken ?? "this device"
        ModelPicker(
            providers: surface.agents.map { agent in
                ModelPicker.ProviderItem(
                    provider: agent.provider, name: agent.name,
                    glyph: ProviderMark.glyph(agent.provider),
                    note: agent.signedIn == false ? "Not signed in on \(hostName)" : nil)
            },
            provider: surface.provider,
            settings: surface.offer == .offered ? surface.settings : nil,
            preview: { surface.preview(provider: $0) },
            chooseProvider: { surface.choose(provider: $0) },
            chooseModel: { surface.choose(.model($0)) },
            chooseEffort: { surface.choose(.effort($0)) },
            chooseMode: { surface.choose(.mode($0)) },
            chooseOwnMode: { surface.choose(.mode(nil)) })
    }
}

/// A folder's mark: its repository's monogram, the one the agents working
/// in any checkout of it carry; a plain folder for one that names none.
struct DirectoryMark: View {
    let directory: Directory
    var size: CGFloat = 16

    var body: some View {
        if let repository = directory.repository {
            RepositoryTile(repository: repository, size: size)
        } else {
            Icon(.folder, size: size * 0.8).foregroundStyle(Palette.textTertiary).frame(width: size, height: size)
        }
    }
}

/// A switch drawn small enough to sit among the chips: a track, filled in
/// ink when on, and its knob. The button around it does the switching.
struct MiniSwitch: View {
    let on: Bool

    var body: some View {
        Capsule()
            .fill(on ? Palette.text : Palette.well)
            .overlay(Capsule().strokeBorder(Palette.edge, lineWidth: on ? 0 : 1))
            .frame(width: 22, height: 13)
            .overlay(alignment: on ? .trailing : .leading) {
                Circle()
                    .fill(on ? Palette.content : Palette.textSecondary)
                    .frame(width: 9, height: 9)
                    .padding(2)
            }
            .animation(.snappy(duration: 0.15), value: on)
            .accessibilityHidden(true)
    }
}
