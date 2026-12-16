import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// An agent not started yet, as the chat it is about to be: an empty page
/// with the composer where every chat has it, and on a shelf tucked behind
/// the composer where the agent runs. Sending starts the agent and the page
/// becomes its chat.
///
/// There is one a profile, always there: what is written stays until it is
/// sent, whatever else is opened meanwhile. The core keeps all of it.
struct NewAgentPage: View {
    let page: NewAgentView
    let pages: Parts<Pages>
    var active: Bool = true
    @Environment(\.desk) private var desk
    @Environment(\.keys) private var keys
    @State private var field = DraftFieldHandle()

    var body: some View {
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
        .dropDestination(for: URL.self) { urls, _ in
            guard let folder = urls.first(where: \.hasDirectoryPath) else { return false }
            return start(in: folder)
        }
    }

    private func act(_ act: NewAgentAct) { desk.act(.newAgent(page.profile, act)) }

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
        let words = page.folder.map { folder in
            Text("What should we build in \(Text(folder.name).font(.ui(.heading, weight: .semibold)))?")
        }
        return (words ?? Text("What should we build?"))
            .font(.ui(.heading, weight: .regular))
            .multilineTextAlignment(.center)
    }

    private func mountField(_ target: KeysTarget) {
        keys?.mount(target) {
            field.focus()
            return field.view.map { $0.window?.firstResponder === $0 } ?? false
        }
    }

    private func start(in folder: URL) -> Bool {
        guard let mac = page.devices.first(where: \.here) else { return false }
        act(.inFolder(device: mac.device, path: folder.standardizedFileURL.path, inRepository: nil))
        return true
    }

    // MARK: - The composer

    private var composer: some View {
        VStack(spacing: -Self.shelfTuck) {
            shelf
            ComposerFrame(field: field, dropFolder: start(in:)) {
                EmptyView()
            } words: { focused, dropping in
                let target = KeysTarget.field(.newAgent(page.profile))
                NewAgentField(
                    pages: pages, desk: desk, placeholder: "Ask anything", lines: 2...12, handle: field,
                    active: active,
                    focused: { now in
                        focused(now)
                        guard active else { return }
                        if now { keys?.took(target) } else { keys?.lost(target) }
                    },
                    dropping: dropping
                )
                .id(page.profile)
                // The field takes the keys when the core asks, as any field
                // that names itself to it does.
                .onAppear {
                    if active { mountField(target) }
                }
                .onChange(of: active) { _, now in
                    if now { mountField(target) } else { keys?.unmount(target) }
                }
                .onDisappear { keys?.unmount(target) }
            } controls: {
                AttachButton(field: field, message: "Attach files to the first message")
                Spacer(minLength: 8)
                agentMenu
                permissionMenu
            } action: {
                RoundButton(face: .send, enabled: page.start.ready != nil, help: "Start on \(deviceName ?? "a device") (↩)") {
                    field.finish()
                    desk.press(page.start)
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
            if let on = page.newWorkspace { workspaceToggle(on) }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 5)
        .frame(height: Self.shelfHeight)
        .padding(.bottom, Self.shelfTuck)
        .background(top.fill(Palette.inset))
        .overlay(top.strokeBorder(Palette.line))
        .padding(.horizontal, Self.shelfInset)
    }

    private var chosenDevice: DeviceChoice? { page.devices.first(where: \.chosen) }

    private var deviceName: String? { chosenDevice.map { $0.here ? "this Mac" : $0.name } }

    /// The folder and its device, one choice: a folder only exists on a
    /// device. With a single device there is none to say.
    private var placeChip: some View {
        let offer = page.chooseFolderAnywhere.shown ? page.chooseFolderAnywhere : page.chooseFolder
        return Button { desk.press(offer) } label: {
            HStack(spacing: 6) {
                if let folder = page.folder {
                    if let mark = folder.mark {
                        RepositoryTile(repository: mark, size: 16)
                    } else {
                        Icon(.folder, size: 13).foregroundStyle(Palette.textTertiary).frame(width: 16, height: 16)
                    }
                    Text(folder.name).foregroundStyle(Palette.text).lineLimit(1)
                } else {
                    Icon(.folder, size: 14)
                    Text("Choose a folder").lineLimit(1)
                }
                if page.devices.count > 1, let device = chosenDevice {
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
        .buttonStyle(HoverButtonStyle(active: page.folders != nil))
        .disabled(offer.ready == nil)
        .help(offer.why.map(ChatWords.why) ?? page.folder.map { PlaceNames.path($0.path) } ?? "Choose a folder")
        .popover(isPresented: desk.shown(page.folders != nil, putAway: page.folders?.close), arrowEdge: .top) {
            if let folders = page.folders {
                PlacePicker(folders: folders, profile: page.profile)
            }
        }
    }

    /// Whether the agent gets a new workspace of its own, drawn as the
    /// switch it is. A new workspace is a git worktree on a new branch
    /// today, or what the project's workspace backend makes once there is a
    /// choice; off, the agent works in the folder itself.
    private func workspaceToggle(_ on: Bool) -> some View {
        Button { act(.newWorkspace(!on)) } label: {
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

    /// The chosen agent as its device lists it.
    private var agent: AgentChoice? { page.agents.first(where: \.chosen) }

    /// What the chosen agent starts with, once its device has said.
    private var settings: SettingsView? {
        guard let agent, agent.offered == .said else { return nil }
        return agent.settings
    }

    /// The agent, and the model and effort it starts with: the core has
    /// the list open or shut.
    private var agentMenu: some View {
        ActButton(page.turnPicker) { agentLabel }
            .buttonStyle(HoverButtonStyle())
            .fixedSize()
            .help("Agent, model and effort")
            .popover(isPresented: desk.shown(page.picking, putAway: page.turnPicker), arrowEdge: .top) { picker }
    }

    private var picker: some View {
        let device = deviceName ?? "this device"
        let chosen = agent?.agent ?? ""
        return ModelPicker(
            providers: page.agents.map { choice in
                ModelPicker.ProviderItem(
                    provider: choice.agent, name: choice.name, glyph: ProviderMark.glyph(choice.agent),
                    note: choice.signedOut == nil ? nil : "Not signed in on \(device)")
            },
            provider: agent?.agent,
            settings: settings,
            preview: { id in page.agents.first(where: { $0.agent == id })?.settings },
            chooseProvider: { id in if let choice = page.agents.first(where: { $0.agent == id }) { desk.press(choice.pick) } },
            chooseModel: { act(.pick(agent: chosen, pick: .model($0))) },
            chooseEffort: { act(.pick(agent: chosen, pick: .effort($0))) },
            chooseMode: { act(.pick(agent: chosen, pick: .mode($0))) },
            chooseOwnMode: { act(.pick(agent: chosen, pick: .mode(nil))) })
    }

    /// The provider's glyph, then the model and the effort as the chat's
    /// composer shows them: "✳ Opus 5.5 High". The glyph always stays: the
    /// provider is what the agent is; the model, else the provider's name.
    /// An agent the app carries no mark for is named in the glyph's place.
    private var agentLabel: some View {
        let model = settings?.models.first(where: \.current)?.displayName
        let effort =
            settings?.changeable.effort == true
            ? settings?.efforts.first(where: \.current).map { ChatWords.effort($0.value) } : nil
        let name = agent?.name ?? "Agent"
        let glyph = agent.flatMap { ProviderMark.glyph($0.agent) }
        let text = glyph == nil ? [name, model].compactMap { $0 }.joined(separator: " · ") : model ?? name
        return ChipLabel(icon: glyph, text: text, detail: model == nil ? nil : effort, tint: .primary)
            .help(name)
    }

    /// The permission the agent starts with, when its device lets it be
    /// picked.
    @ViewBuilder private var permissionMenu: some View {
        if let settings, let agent, settings.changeable.permission,
            let current = settings.permissions.first(where: \.current)
        {
            Menu {
                ForEach(settings.permissions.filter(\.settable), id: \.value) { choice in
                    Toggle(
                        isOn: Binding(
                            get: { choice.current },
                            set: { _ in act(.pick(agent: agent.agent, pick: .permission(choice.value))) })
                    ) {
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
            if page.putAway.shown {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    VStack(alignment: .leading, spacing: 6) { dismissable }
                    Spacer(minLength: 0)
                    ActButton(page.putAway) { Icon(.x, size: 11).foregroundStyle(Palette.textSecondary) }
                        .buttonStyle(.plain)
                        .help("Dismiss")
                        .accessibilityLabel("Dismiss")
                }
            }
            if page.waiting > 0 {
                Text(
                    page.waiting == 1
                        ? "1 more agent that wasn’t started waits to come back here."
                        : "\(page.waiting) more agents that weren’t started wait to come back here.")
            }
            if case .disabled(let why) = page.start, let words = Self.unstartable(why, on: deviceName ?? "the device") {
                Text(words)
            }
            if page.deviceGone {
                Text("The device it was to run on is no longer paired. Choose another.")
            }
            if let agent, let device = deviceName {
                if let hint = agent.signedOut {
                    // In the agent's own words for what to do, on the device
                    // where it keeps its credential.
                    Text(ChatWords.withCode("\(agent.name) isn’t signed in on \(device). \(ChatWords.signInStepsThere(hint))"))
                } else if agent.offered == .unavailable {
                    Text("Couldn’t get \(agent.name)’s options from \(device). It’ll start with the defaults there.")
                }
            }
            if let problem = page.nameProblem {
                Text(NoticeWords.nameProblem(problem))
            }
        }
        .font(.ui(.meta))
        .foregroundStyle(Palette.textSecondary)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// What the page says until the person puts it away.
    @ViewBuilder private var dismissable: some View {
        if let why = page.why {
            Label { Text(NoticeWords.notStarted(why)).textSelection(.enabled) } icon: { Icon(.triangleAlert, size: 14) }
                .foregroundStyle(Palette.failure)
        }
        if let unattached = page.unattached {
            Text(Self.notAttached(unattached))
        }
        if let gaveWay = page.gaveWay {
            Text("\(gaveWay) isn’t offered there any more, so another agent is chosen.")
        }
        if let notChanged = page.folderNotChanged {
            Text("The folder wasn’t changed: \(NoticeWords.whyNot(notChanged, device: deviceName))")
        }
    }

    /// Why nothing can start there, where the page does not say so
    /// already.
    static func unstartable(_ why: Why, on device: String) -> String? {
        switch why {
        case .outOfReach: "\(device.capitalizedFirst) can’t be reached just now."
        case .needsUpdate: "amux on \(device) needs updating before it can start agents."
        case .noAgent: "\(device.capitalizedFirst) offers no agent to start."
        default: nil
        }
    }

    static func notAttached(_ file: NotAttached) -> String {
        switch file.why {
        case .tooLarge(let limit): "\(file.name) is not attached because it is over the \(limit) MB limit for attachments."
        case .noImages: "This agent takes no images."
        case .failed(let why): "\(file.name) is not attached: \(why)"
        }
    }
}

extension String {
    /// Only the first letter capitalised; `capitalized` does every word.
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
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
