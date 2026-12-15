import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// Starting an agent: one machine, one directory, one agent.
///
/// Raised as a sheet over the list, the way a new message is, and
/// everything is on it at once: nothing is a step. Which machine, where, and
/// what runs there are three answers to one question, and a person who has
/// changed their mind about the machine has usually changed their mind about
/// the directory as well — putting them on separate pages would mean walking
/// back through a wizard to say so. Where comes first, then the agent and
/// what it runs with, and the name last, since it fills itself in from the
/// directory.
///
/// The button at the foot names the machine. It is the last thing read before
/// something is started somewhere else, and "Start" alone would leave that
/// unstated on the one control where it matters.
public struct NewAgent: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.phone) private var phone
    @FocusState private var naming: Bool
    /// The keyboard is up on the first message.
    @State private var writing = false
    @State private var nameText = ""
    @State private var nameRev: UInt64?
    @State private var pickingPhoto = false
    @State private var pickedPhotos: [PhotosPickerItem] = []
    @State private var pickingFile = false
    @State private var fieldHandle = NewAgentFieldHandle()
    private let page: NewAgentView
    private let close: @MainActor () -> Void

    public init(page: NewAgentView, close: @escaping @MainActor () -> Void = {}) {
        self.page = page
        self.close = close
    }

    private func act(_ act: NewAgentAct) {
        phone.act(.newAgent(page.profile, act))
    }

    public var body: some View {
        ZStack(alignment: .bottom) {
            Ground()
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: 22) {
                        place
                        agent
                        message.id(Self.messageRow)
                        name.id(Self.nameRow)
                    }
                    .padding(.horizontal, design.metrics.gutter)
                    .padding(.top, 8)
                    .padding(.bottom, 20)
                }
                .scrollIndicators(.hidden)
                .scrollDismissesKeyboard(.interactively)
                // The bar at the foot floats over the list as an inset of
                // the scroll view rather than over it, so what scrolls into
                // view comes to rest above the bar, not under it.
                .safeAreaInset(edge: .bottom, spacing: 0) { foot }
                // The system brings only the text field's own line above
                // the keyboard; the whole row, the last on the page, comes
                // up with it, so its card is not cut by the bar.
                .onChange(of: naming) { _, focused in
                    guard focused else { return }
                    withAnimation { scroll.scrollTo(Self.nameRow, anchor: .bottom) }
                }
                .onChange(of: writing) { _, focused in
                    guard focused else { return }
                    withAnimation { scroll.scrollTo(Self.messageRow, anchor: .bottom) }
                }
            }
        }
        .navigationTitle("New Agent")
        .toolbarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) {
                BarButton(.x, label: String(localized: "Cancel"), identifier: "new-agent.cancel") {
                    fieldHandle.finish()
                    close()
                }
            }
        }
        // The folders are a sheet of their own over this one: what is being
        // chosen is one field of the thing being built, and the rest of it
        // stays underneath to come back to.
        .sheet(isPresented: phone.shown(page.folders != nil, putAway: page.folders?.close)) {
            if let folders = page.folders {
                CoreFolderPicker(folders: folders, profile: page.profile, device: machineName)
                    .surface()
            }
        }
        .photosPicker(isPresented: $pickingPhoto, selection: $pickedPhotos, maxSelectionCount: 5, matching: .images)
        .onChange(of: pickedPhotos) { _, items in
            guard !items.isEmpty else { return }
            pickedPhotos = []
            attachPhotos(items)
        }
        .fileImporter(isPresented: $pickingFile, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result {
                attachFiles(urls)
            }
        }
        // A screen is a container of the things on it, not a name for all of
        // them. Without this the system spreads this identifier over every
        // element underneath — the title, the buttons, the rows — so
        // everything on the screen answers to the screen's own name, for
        // VoiceOver and for anything driving the app alike.
        .accessibilityElement(children: .contain)
        .identified("new-agent", value: page.folder?.path ?? "")
    }

    private var rule: some View {
        Rectangle()
            .fill(design.hairline.color)
            .frame(height: design.metrics.hairline)
    }

    // MARK: - Where

    private var chosenDevice: DeviceChoice? { page.devices.first(where: \.chosen) }

    private var chosenAgent: AgentChoice? { page.agents.first(where: \.chosen) }

    private var machineName: String { chosenDevice?.name ?? String(localized: "the device") }

    /// The machine and the directory on it, and whether the agent gets a new
    /// workspace of its own.
    private var place: some View {
        VStack(alignment: .leading, spacing: 9) {
            SectionHead(title: "Where")
            if page.devices.isEmpty {
                Explain("Pair a device before starting an agent.")
                    .identified("new-agent.no-hosts")
            } else {
                Surface {
                    VStack(spacing: 0) {
                        machine
                        rule
                        directory
                        if let on = page.newWorkspace {
                            rule
                            worktree(on: on)
                        }
                    }
                }
            }
            if page.deviceGone {
                Explain("The device it was to run on is no longer paired. Choose another.")
            }
            if let notChanged = page.folderNotChanged {
                Explain("The folder wasn’t changed: \(PhoneNoticeWords.whyNot(notChanged, device: machineName))")
            }
        }
    }

    /// The machines this phone is paired with, in a menu, whether or not they
    /// are answering.
    private var machine: some View {
        let items = page.devices.map { device in
            MenuItem(
                title: device.name,
                subtitle: device.here
                    ? DeviceWords.here
                    : (device.reach.online ? nil : String(localized: "Offline")),
                chosen: device.chosen,
                disabled: device.pick.ready == nil
            ) { phone.press(device.pick) }
        }
        let value = chosenDevice?.name ?? String(localized: "Choose")
        return MenuButton(
            name: String(localized: "Device, \(value)"), identifier: "new-agent.host", items: items,
            value: chosenDevice?.name
        ) {
            FieldRow(label: String(localized: "Device"), value: value)
        }
    }

    private var directory: some View {
        let folderPath = page.folder?.path ?? ""
        let shown = PlaceNames.path(folderPath)
        let enabled = page.chooseFolder.ready != nil
        return Button {
            phone.press(page.chooseFolder)
        } label: {
            FieldRow(
                label: String(localized: "Folder"),
                value: shown.isEmpty ? String(localized: "Choose") : shown == "~" ? FolderWords.home : shown)
        }
        .buttonStyle(.amuxRow)
        .disabled(!enabled)
        .accessibilityLabel("Folder")
        .identified(
            "new-agent.directory", label: "Folder",
            value: folderPath, enabled: enabled)
    }

    // MARK: - What runs there

    /// Which agent, and the model, effort, permission and mode it starts
    /// with, from what the host says that agent offers. The agent heads the
    /// group because it decides what the rows under it offer.
    private var agent: some View {
        VStack(alignment: .leading, spacing: 9) {
            SectionHead(title: "Agent")
            Surface {
                VStack(spacing: 0) {
                    providerPicker
                    ForEach(Array(pickers.enumerated()), id: \.offset) { _, picker in
                        rule
                        picker
                    }
                }
            }
            if let chosen = chosenAgent, let hint = chosen.signedOut {
                // In the agent's own words for what to do, on the computer
                // where it keeps its credential.
                Explain("\(chosen.name) is not signed in on \(machineName). Its agents can’t work there until it is. \(ChatWords.signInStepsThere(hint))")
                    .identified("new-agent.signed-out", value: chosen.agent)
            }
            if let chosen = chosenAgent {
                switch chosen.offered {
                case .said where chosen.settings?.models.isEmpty == true:
                    // Nothing listed yet, as for an agent that names its
                    // models only once a conversation has started there.
                    Explain("\(chosen.name) starts on its own model and settings.")
                        .identified("new-agent.offer.own")
                case .said:
                    EmptyView()
                case .unavailable:
                    Explain("\(machineName) could not say what \(chosen.name) offers. The agent starts with the device’s defaults.")
                        .identified("new-agent.offer.unavailable")
                case .asking:
                    Explain("Asking \(machineName) what \(chosen.name) offers…")
                        .identified("new-agent.offer.asking")
                }
            } else if chosenDevice != nil {
                Explain("Asking \(machineName) which agents it runs…")
                    .identified("new-agent.agents.asking")
            }
            if let gaveWay = page.gaveWay {
                Explain("\(gaveWay) isn’t offered there any more, so another agent is chosen.")
            }
        }
    }

    /// A menu rather than a control with a place for each: a host offers as
    /// many agents as its person set up, and a menu row says which one is
    /// not signed in here.
    private var providerPicker: some View {
        let items = page.agents.map { choice in
            MenuItem(
                title: choice.name,
                subtitle: choice.signedOut != nil
                    ? String(localized: "Not signed in on \(machineName)") : nil,
                chosen: choice.chosen,
                disabled: choice.pick.ready == nil
            ) { phone.press(choice.pick) }
        }
        let name = chosenAgent?.name ?? String(localized: "Choose")
        return MenuButton(
            name: String(localized: "Agent, \(name)"), identifier: "new-agent.provider",
            items: items, value: chosenAgent?.agent
        ) {
            FieldRow(label: String(localized: "Agent"), value: name, mark: chosenAgent?.agent)
        }
    }

    /// A row for each setting the agent takes a pick of at start; none when
    /// it lists nothing to pick from, and it starts on its own defaults.
    private var pickers: [AnyView] {
        guard let agent = chosenAgent, agent.offered == .said, let view = agent.settings else { return [] }
        var rows: [AnyView] = []
        if view.changeable.model, !view.models.isEmpty { rows.append(AnyView(modelPicker(agent.agent, view))) }
        if view.changeable.effort, !view.efforts.isEmpty { rows.append(AnyView(effortPicker(agent.agent, view))) }
        if view.changeable.permission, !view.permissions.isEmpty { rows.append(AnyView(permissionPicker(agent.agent, view))) }
        if view.changeable.mode, !view.modes.isEmpty { rows.append(AnyView(modePicker(agent.agent, view))) }
        return rows
    }

    /// What a setting reads when the host cannot name it.
    private var unnamed: String { "…" }

    private func modelPicker(_ agentId: String, _ view: SettingsView) -> some View {
        let current = view.models.first(where: \.current)?.displayName ?? unnamed
        // The newest of each line, the provider's default said under it;
        // the older versions it still serves in a submenu of their own.
        let item = { (offered: ModelChoice) in
            MenuItem(
                title: offered.displayName, subtitle: offered.default ? String(localized: "Default") : nil,
                chosen: offered.current
            ) {
                act(.pick(agent: agentId, pick: .model(offered.value)))
            }
        }
        var items = view.models.filter { !$0.older }.map(item)
        let older = view.models.filter(\.older)
        if !older.isEmpty {
            items.append(MenuItem(title: String(localized: "Older models"), children: older.map(item)) {})
        }
        return picker(String(localized: "Model"), id: "new-agent.model", current: current, items: items)
    }

    private func effortPicker(_ agentId: String, _ view: SettingsView) -> some View {
        let items = view.efforts.map { effort in
            MenuItem(title: ChatWords.effort(effort.value), chosen: effort.current) {
                act(.pick(agent: agentId, pick: .effort(effort.value)))
            }
        }
        return picker(
            String(localized: "Effort"), id: "new-agent.effort",
            current: view.efforts.first(where: \.current).map { ChatWords.effort($0.value) } ?? unnamed, items: items)
    }

    private func permissionPicker(_ agentId: String, _ view: SettingsView) -> some View {
        let current = view.permissions.first(where: \.current).map(ChatWords.permission) ?? unnamed
        // One that acts without asking reads red, as on a chat's settings.
        let items = view.permissions.filter { $0.settable || $0.current }.map { permission in
            MenuItem(
                title: ChatWords.permission(permission),
                destructive: permission.neverAsks, chosen: permission.current,
                disabled: !permission.settable
            ) { act(.pick(agent: agentId, pick: .permission(permission.value))) }
        }
        return picker(
            String(localized: "Permission"), id: "new-agent.permission", current: current, items: items)
    }

    /// With none marked in force, as for an agent whose modes name no
    /// normal one, nothing is picked and the agent starts in the mode its
    /// own settings name.
    private func modePicker(_ agentId: String, _ view: SettingsView) -> some View {
        var items = view.modes.filter { !$0.unlisted || $0.current }.map { mode in
            MenuItem(title: ChatWords.mode(mode), chosen: mode.current, disabled: mode.unlisted) {
                act(.pick(agent: agentId, pick: .mode(mode.value)))
            }
        }
        if !view.modes.contains(where: \.normal) {
            items.insert(
                MenuItem(title: ChatWords.agentsOwnMode, chosen: !view.modes.contains(where: \.current)) {
                    act(.pick(agent: agentId, pick: .mode(nil)))
                }, at: 0)
        }
        return picker(
            String(localized: "Mode"), id: "new-agent.mode",
            current: view.modes.first(where: \.current).map(ChatWords.mode) ?? ChatWords.agentsOwnMode,
            items: items)
    }

    private func picker(_ label: String, id: String, current: String, items: [MenuItem]) -> some View {
        MenuButton(name: "\(label), \(current)", identifier: id, items: items, value: current) {
            FieldRow(label: label, value: current)
        }
    }

    private func worktree(on: Bool) -> some View {
        let binding = Binding(get: { on }, set: { act(.newWorkspace($0)) })
        return Toggle(isOn: binding) {
            VStack(alignment: .leading, spacing: 2) {
                Text("New workspace")
                    .designFont(.body, design)
                    .foregroundStyle(design.ink.color)
                Text("A worktree of its own, made from the folder’s repository")
                    .designFont(.detail, design)
                    .foregroundStyle(design.inkMuted.color)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .tint(design.accent.color)
        .oneSwitch(
            String(localized: "New workspace, A worktree of its own, made from the folder’s repository"),
            isOn: binding)
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(minHeight: 44)
        .identified("new-agent.worktree", label: "New workspace", value: on ? "on" : "off")
    }

    // MARK: - What it is asked first

    private static let messageRow = "new-agent.message-row"

    /// The first message, kept by the core via `CoreField`, with photos and
    /// files standing among its words. Optional: an agent started without one
    /// waits for its chat.
    private var message: some View {
        VStack(alignment: .leading, spacing: 9) {
            SectionHead(title: "First message")
            Surface {
                HStack(alignment: .bottom, spacing: 6) {
                    NewAgentMessageField(
                        given: page.field,
                        chips: page.chips,
                        placeholder: String(localized: "Optional"),
                        lines: 3...10,
                        design: design,
                        typeSize: typeSize,
                        handle: fieldHandle,
                        focused: $writing,
                        typed: { words, rev in act(.write(.typed(words: words, rev: rev))) }
                    )
                    .identified(
                        "new-agent.message", label: String(localized: "First message"),
                        value: page.field.words.text)
                    Menu {
                        Button { pickingPhoto = true } label: { Label("Photo", icon: .image) }
                        Button { pickingFile = true } label: { Label("File", icon: .file) }
                    } label: {
                        Icon(.paperclip, size: 21)
                            .foregroundStyle(design.inkMuted.color)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .accessibilityLabel(String(localized: "Attach"))
                    .identified("new-agent.attach", label: String(localized: "Attach"))
                    .padding(.trailing, -8)
                }
                .padding(.leading, 14)
                .padding(.trailing, 6)
                .padding(.vertical, 8)
            }
            if let unattached = page.unattached {
                let refusal = Self.notAttached(unattached)
                Explain(refusal)
                    .identified("new-agent.message.refusal", value: refusal)
            }
        }
    }

    private func attachPhotos(_ items: [PhotosPickerItem]) {
        let profile = page.profile
        let caret = fieldHandle.caret
        let phone = phone
        Task {
            var picked: [Picked] = []
            for (index, item) in items.enumerated() {
                guard let data = try? await item.loadTransferable(type: Data.self) else { continue }
                let attachment = PickedAttachment.photo(data, types: item.supportedContentTypes, index: index + 1)
                picked.append(phone.picked.bytes(attachment.data, name: attachment.name, mime: attachment.mime))
            }
            if !picked.isEmpty {
                phone.act(.newAgent(profile, .write(.attach(files: picked, at: caret))))
            }
        }
    }

    private func attachFiles(_ urls: [URL]) {
        let profile = page.profile
        let caret = fieldHandle.caret
        let phone = phone
        Task {
            var picked: [Picked] = []
            for url in urls {
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                if let data = try? Data(contentsOf: url) {
                    let attachment = PickedAttachment.file(data, name: url.lastPathComponent)
                    picked.append(phone.picked.bytes(attachment.data, name: attachment.name, mime: attachment.mime))
                } else {
                    picked.append(phone.picked.file(url))
                }
            }
            if !picked.isEmpty {
                phone.act(.newAgent(profile, .write(.attach(files: picked, at: caret))))
            }
        }
    }

    private static func notAttached(_ file: NotAttached) -> String {
        switch file.why {
        case .tooLarge(let limitMb):
            String(localized: "\(file.name) is not attached because it is over the \(limitMb) MB limit for attachments.")
        case .noImages:
            String(localized: "This agent takes no images.")
        case .failed(let why):
            String(localized: "\(file.name) is not attached: \(why)")
        }
    }

    // MARK: - What it is called

    private static let nameRow = "new-agent.name-row"

    private var name: some View {
        VStack(alignment: .leading, spacing: 6) {
            Surface {
                HStack(spacing: 10) {
                    Text("Name")
                        .designFont(.body, design)
                        .foregroundStyle(design.ink.color)
                    TextField("Optional", text: $nameText)
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.trailing)
                        .designFont(.mono, design)
                        .foregroundStyle(design.inkMuted.color)
                        .tint(design.accentColor)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .submitLabel(.done)
                        .focused($naming)
                        .onChange(of: page.name.rev, initial: true) { _, now in
                            guard now != nameRev else { return }
                            nameRev = now
                            nameText = page.name.words.text
                        }
                        .onChange(of: nameText) { _, now in
                            guard let nameRev, now != page.name.words.text else { return }
                            phone.act(fieldTyped(
                                field: .newAgentName(page.profile),
                                words: AmuxAppCore.Words(text: now, files: []),
                                rev: nameRev))
                        }
                        .identified("new-agent.name", label: "Name", value: nameText)
                }
                .padding(.horizontal, 14)
                .frame(minHeight: 48)
            }
            if let problem = page.nameProblem {
                Text(ChatWords.nameProblem(problem))
                    .designFont(.detail, design)
                    .foregroundStyle(design.removed.color)
                    .padding(.horizontal, Space.xs)
            }
        }
    }

    // MARK: - Starting it

    private var foot: some View {
        let ready = page.start.ready != nil
        let starting = page.start.working
        return BottomAction {
            // Over the button that was pressed, in the machine's own words, as
            // pairing's refusal is said beside the code it refused.
            if let why = page.why {
                let failure = PhoneNoticeWords.whyNot(why, device: machineName)
                Text(failure)
                    .designFont(.detail, design)
                    .foregroundStyle(design.removed.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Space.xs)
                    .padding(.bottom, 10)
                    .identified("new-agent.refusal", value: failure)
            }
            if page.waiting > 0 {
                Explain(
                    page.waiting == 1
                        ? String(localized: "1 more agent that wasn’t started waits to come back here.")
                        : String(localized: "\(page.waiting) more agents that weren’t started wait to come back here."))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, Space.xs)
                    .padding(.bottom, 8)
            }
            Button {
                fieldHandle.finish()
                phone.press(page.start)
            } label: {
                ActionLabel(
                    starting ? String(localized: "Starting…") : String(localized: "Start on \(machineName)"),
                    fill: true)
            }
            .buttonStyle(.amuxControl)
            .disabled(!ready)
            .identified(
                "new-agent.start", label: "Start on \(machineName)",
                value: starting ? "starting" : "ready", enabled: ready)
        }
    }
}

// MARK: - First message field (CoreField over UITextView)

@MainActor
private final class NewAgentFieldHandle {
    weak var view: CoreMessageTextView?

    func finish() {
        view?.finish()
    }

    var caret: UInt32? {
        view?.caret
    }
}

private struct NewAgentMessageField: UIViewRepresentable {
    let given: Given
    let chips: [Chip]
    let placeholder: String
    let lines: ClosedRange<Int>
    let design: Design
    let typeSize: DynamicTypeSize
    let handle: NewAgentFieldHandle
    @Binding var focused: Bool
    let typed: @MainActor (AmuxAppCore.Words, UInt64) -> Void

    func makeUIView(context: Context) -> CoreMessageTextView {
        CoreMessageTextView()
    }

    func updateUIView(_ view: CoreMessageTextView, context: Context) {
        view.style(design: design, typeSize: typeSize)
        view.placeholder = placeholder
        view.accessibilityIdentifier = "new-agent.field"
        let binding = $focused
        view.focusChanged = { has in
            DispatchQueue.main.async { if binding.wrappedValue != has { binding.wrappedValue = has } }
        }
        handle.view = view
        view.sync(given: given, chips: chips, typed: typed)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: CoreMessageTextView, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0 else { return nil }
        return CGSize(width: width, height: uiView.height(forWidth: width, lines: lines))
    }
}

@MainActor
private final class CoreMessageTextView: UITextView, UITextViewDelegate {
    var focusChanged: (Bool) -> Void = { _ in }
    var placeholder = "" {
        didSet {
            guard placeholder != oldValue else { return }
            placeholderLabel.text = placeholder
            accessibilityLabel = placeholder
        }
    }

    private let placeholderLabel = UILabel()
    private var coreField: CoreField?
    private var currentGiven: Given?
    private var currentChips: [Chip] = []
    private var currentTyped: (@MainActor (AmuxAppCore.Words, UInt64) -> Void)?
    private var plain: [NSAttributedString.Key: Any] = [:]
    private var fontMetric: UIFont = .preferredFont(forTextStyle: .body)
    private var inkColor: UIColor = .label
    private var mutedColor: UIColor = .secondaryLabel
    private var fillColor: UIColor = .secondarySystemFill

    init() {
        super.init(frame: .zero, textContainer: nil)
        delegate = self
        backgroundColor = .clear
        isScrollEnabled = false
        textContainerInset = UIEdgeInsets(top: 6, left: 0, bottom: 6, right: 0)
        textContainer.lineFragmentPadding = 0
        placeholderLabel.numberOfLines = 1
        placeholderLabel.isUserInteractionEnabled = false
        addSubview(placeholderLabel)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not decoded from a nib") }

    func style(design: Design, typeSize: DynamicTypeSize) {
        let uiFont = design.uiFont(.body, at: typeSize)
        let ink = UIColor(design.ink.color)
        let faint = UIColor(design.inkFaint.color)
        fontMetric = uiFont
        inkColor = ink
        mutedColor = UIColor(design.inkMuted.color)
        fillColor = UIColor(design.sunken.color)
        plain = [.font: uiFont, .foregroundColor: ink]
        font = uiFont
        textColor = ink
        tintColor = UIColor(design.accentColor)
        typingAttributes = plain
        placeholderLabel.font = uiFont
        placeholderLabel.textColor = faint
    }

    func sync(
        given: Given, chips: [Chip],
        typed: @escaping @MainActor (AmuxAppCore.Words, UInt64) -> Void
    ) {
        currentGiven = given
        currentChips = chips
        currentTyped = typed
        if coreField == nil {
            coreField = CoreField(
                self, plain: plain,
                piece: { [unowned self] file in
                    let label = currentChips.first(where: { $0.file == file })
                        .map { ChatWords.chip($0.view) } ?? "Attachment"
                    return CoreFileAttachment(file: file, title: label, font: fontMetric, ink: inkColor, fill: fillColor)
                },
                given: { [unowned self] in currentGiven },
                typed: { [unowned self] words, rev in currentTyped?(words, rev) })
        } else {
            coreField?.level()
        }
        placeholderLabel.isHidden = textStorage.length > 0
    }

    func finish() { coreField?.finish() }

    var caret: UInt32? { coreField?.caret }

    override func layoutSubviews() {
        super.layoutSubviews()
        let inset = textContainerInset
        let width = max(0, bounds.width - inset.left - inset.right)
        placeholderLabel.frame = CGRect(
            x: inset.left, y: inset.top,
            width: width, height: ceil(fontMetric.lineHeight))
    }

    func height(forWidth width: CGFloat, lines: ClosedRange<Int>) -> CGFloat {
        let lineHeight = ceil(fontMetric.lineHeight)
        let insets = textContainerInset.top + textContainerInset.bottom
        let minHeight = lineHeight * CGFloat(lines.lowerBound) + insets
        let maxHeight = lineHeight * CGFloat(lines.upperBound) + insets
        let fit = sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        isScrollEnabled = fit > maxHeight + 1
        return min(max(fit, minHeight), maxHeight)
    }

    func textViewDidChange(_ textView: UITextView) {
        placeholderLabel.isHidden = textStorage.length > 0
        coreField?.edited()
        invalidateIntrinsicContentSize()
    }

    func textViewDidBeginEditing(_ textView: UITextView) { focusChanged(true) }
    func textViewDidEndEditing(_ textView: UITextView) { focusChanged(false) }
}

/// Inline chip standing for an attached file inside `CoreMessageTextView`.
@MainActor
private final class CoreFileAttachment: NSTextAttachment, FilePiece {
    let file: FileId

    init(file: FileId, title: String, font: UIFont, ink: UIColor, fill: UIColor) {
        self.file = file
        super.init(data: nil, ofType: nil)
        let chipFont = font.withSize((font.pointSize * 0.82).rounded())
        let attrs: [NSAttributedString.Key: Any] = [.font: chipFont, .foregroundColor: ink]
        let text = NSString(string: title)
        let measured = text.size(withAttributes: attrs)
        let padX: CGFloat = 8
        let height = ceil(font.ascender - font.descender)
        let width = min(ceil(measured.width) + padX * 2, 220)
        let size = CGSize(width: width, height: height)
        let renderer = UIGraphicsImageRenderer(size: size)
        image = renderer.image { _ in
            let rect = CGRect(origin: .zero, size: size)
            fill.setFill()
            UIBezierPath(roundedRect: rect, cornerRadius: height / 2).fill()
            let textRect = CGRect(
                x: padX, y: (height - measured.height) / 2,
                width: width - padX * 2, height: measured.height)
            text.draw(in: textRect, withAttributes: attrs)
        }
        bounds = CGRect(x: 0, y: font.descender, width: width, height: height)
        accessibilityLabel = title
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not decoded from a nib") }
}

// MARK: - Core folder picker sheet

/// Choosing a new agent's folder from the core's `FoldersView`.
private struct CoreFolderPicker: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    @Environment(\.phone) private var phone
    let folders: FoldersView
    let profile: ByteKey
    let device: String
    @State private var screen: CGFloat?
    @State private var searchText = ""
    @State private var searchRev: UInt64?
    @FocusState private var focused: Bool

    private var typed: Bool { !searchText.trimmingCharacters(in: .whitespaces).isEmpty }
    private var walking: Bool { folders.inside != nil && !typed }

    var body: some View {
        NavigationStack {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) { listing }
                    .padding(.bottom, Space.m)
            }
            .scrollIndicators(.hidden)
            .scrollDismissesKeyboard(.interactively)
            .background(Ground())
            .safeAreaBar(edge: .bottom) { foot }
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { screen = $0 }
            .toolbarTitleDisplayMode(.inline)
            .toolbarRole(.editor)
            .toolbar {
                if folders.up.shown {
                    ToolbarItem(placement: .topBarLeading) {
                        BarButton(.chevronLeft, label: String(localized: "Back"), identifier: "new-agent.folder.up") {
                            phone.press(folders.up)
                        }
                    }
                    ToolbarSpacer(.fixed, placement: .topBarLeading)
                }
                ToolbarItem(placement: .topBarLeading) {
                    BarTitle(title: title, screen: screen, buttons: folders.up.shown ? 2 : 1) { Text(verbatim: device) }
                        .accessibilityElement(children: .combine)
                        .accessibilityAddTraits(.isHeader)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    BarButton(.x, label: String(localized: "Cancel"), identifier: "new-agent.folder.cancel") {
                        phone.press(folders.close)
                    }
                }
            }
        }
        .tint(design.accentColor)
        .onChange(of: folders.words.rev, initial: true) { _, now in
            guard now != searchRev else { return }
            searchRev = now
            searchText = folders.words.words.text
        }
        .onChange(of: searchText) { _, now in
            guard let searchRev, now != folders.words.words.text else { return }
            phone.act(fieldTyped(
                field: .newAgentFolder(profile),
                words: AmuxAppCore.Words(text: now, files: []),
                rev: searchRev))
        }
        .accessibilityElement(children: .contain)
        .reported("new-agent.folder", value: folders.inside?.path ?? searchText)
    }

    private var title: String {
        guard walking, let inside = folders.inside else { return String(localized: "Folder") }
        return inside.name == "~" ? FolderWords.home : inside.name
    }

    @ViewBuilder
    private var listing: some View {
        let allEmpty = folders.groups.allSatisfy { $0.rows.isEmpty }
        if let problem = folders.problem {
            FilesProblemNote(problem: problem, device: device, folder: true)
            if folders.askAgain.shown {
                Button { phone.press(folders.askAgain) } label: {
                    ActionLabel(String(localized: "Try Again"), kind: .outline)
                }
                .buttonStyle(.amuxControl)
                .padding(.horizontal, design.metrics.gutter)
                .padding(.top, Space.s)
            }
        } else {
            ForEach(Array(folders.groups.enumerated()), id: \.offset) { _, group in
                if !group.rows.isEmpty {
                    if let heading = groupHeading(group.of) { ListHeading(title: heading) }
                    rows(group.rows, browsed: group.of == .inside || FolderWords.isPath(searchText))
                }
            }
            if folders.loading {
                FilesLoading()
            } else if let missing = folders.missing {
                note(FolderWords.missing(missing, on: device)).identified("new-agent.folder.none")
            } else if allEmpty, typed || walking {
                note(walking || FolderWords.isPath(searchText) ? FolderWords.noFolders : FolderWords.unmatched)
                    .identified("new-agent.folder.none")
            }
        }
        if folders.browse.shown {
            Button { phone.press(folders.browse) } label: {
                HStack(spacing: 14) {
                    Icon(.folder, size: 20, fixed: true)
                        .foregroundStyle(design.inkMuted.color)
                        .frame(width: CoreFolderRow.tile)
                    Text(verbatim: FilesWords.browse(device))
                        .designFont(.body, design)
                        .foregroundStyle(design.ink.color)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Icon(.chevronRight, size: 14).foregroundStyle(design.inkFaint.color)
                }
                .padding(.horizontal, design.metrics.gutter)
                .frame(minHeight: 56)
                .contentShape(Rectangle())
            }
            .buttonStyle(.amuxPush)
            .disabled(folders.browse.ready == nil)
            .padding(.top, allEmpty ? 0 : 14)
            .identified("new-agent.folder.browse", label: FilesWords.browse(device))
        }
    }

    private func groupHeading(_ of: FolderGroupOf) -> String? {
        switch of {
        case .kept: FolderWords.repositories
        case .lately, .latelyEverywhere: FolderWords.recent
        case .found: FolderWords.used(on: device)
        case .inside:
            FolderWords.isPath(searchText) ? folders.inside.map { FolderWords.inside($0.name) } : nil
        }
    }

    private func note(_ words: String) -> some View {
        Text(verbatim: words)
            .designFont(.body, design)
            .foregroundStyle(design.inkMuted.color)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, design.metrics.gutter)
            .padding(.vertical, 13)
    }

    private func rows(_ rows: [PlaceRow], browsed: Bool) -> some View {
        ForEach(Array(rows.enumerated()), id: \.element.folder.path) { index, row in
            if index > 0 { RowRule(leading: design.metrics.gutter + CoreFolderRow.tile + 14) }
            HStack(spacing: 0) {
                Button { phone.press(row.press) } label: {
                    CoreFolderRow(folder: row.folder, browsed: browsed)
                }
                .buttonStyle(.amuxPush)
                .disabled(row.press.ready == nil)
                .contextMenu {
                    if row.letGo.shown {
                        Button { phone.press(row.letGo) } label: {
                            Label("Remove from Repositories", icon: .pinOff)
                        }
                        .identified("new-agent.unpin", label: "Remove from Repositories")
                    }
                    if row.keep.shown {
                        Button { phone.press(row.keep) } label: {
                            Label("Keep in Repositories", icon: .pin)
                        }
                    }
                    if row.remove.shown {
                        Button { phone.press(row.remove) } label: {
                            Label("Remove from Recent", icon: .x)
                        }
                        .identified("new-agent.remove", label: "Remove from Recent")
                    }
                }
                .identified("new-agent.folder.row", label: row.folder.path, value: row.folder.takes ? "takes" : "opens")
                if browsed, row.lookIn.shown {
                    Button { phone.press(row.lookIn) } label: {
                        Icon(.chevronRight, size: 14)
                            .foregroundStyle(design.inkFaint.color)
                            .padding(.trailing, design.metrics.gutter)
                            .frame(minWidth: 52, minHeight: 48, alignment: .trailing)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.amuxControl)
                    .disabled(row.lookIn.ready == nil)
                    .accessibilityLabel(String(localized: "Look in \(row.folder.plainName)"))
                    .identified("new-agent.folder.open", label: row.folder.path)
                }
            }
        }
    }

    private var foot: some View {
        VStack(spacing: Space.s) {
            if let taken = folders.take {
                let words = FilesWords.use(taken.folder.plainName == "~" ? FolderWords.home : taken.folder.plainName)
                Button { phone.press(taken.take) } label: { ActionLabel(words, kind: .primary, fill: true) }
                    .buttonStyle(.amuxControl)
                    .disabled(taken.take.ready == nil)
                    .padding(.horizontal, design.metrics.gutter)
                    .identified("new-agent.folder.use", label: words)
            }
            SearchBar(
                prompt: String(localized: "Search, or type a path"), words: $searchText, focused: $focused,
                searching: focused || typed, identifier: "new-agent.folder.search",
                submit: { phone.press(folders.enter) }
            ) {
                searchText = ""
                focused = false
            }
        }
    }
}

private struct CoreFolderRow: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    let folder: FolderChoice
    let browsed: Bool

    static let tile: CGFloat = 30

    var body: some View {
        HStack(spacing: 14) {
            Group {
                if browsed, folder.mark == nil {
                    Icon(.folder, size: 20, fixed: true).foregroundStyle(design.inkMuted.color)
                } else {
                    RepositoryTileView(repository: folder.mark, size: browsed ? 22 : Self.tile)
                }
            }
            .frame(width: Self.tile)
            VStack(alignment: .leading, spacing: 1) {
                LitText(folder.name, .body)
                    .lineLimit(type.isAccessibilitySize ? 3 : 1)
                    .truncationMode(.middle)
                if !browsed {
                    Text(verbatim: folder.shown)
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkMuted.color)
                        .lineLimit(type.isAccessibilitySize ? 3 : 1)
                        .truncationMode(.head)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.leading, design.metrics.gutter)
        .padding(.trailing, browsed ? 0 : design.metrics.gutter)
        .padding(.vertical, 6)
        .frame(maxWidth: .infinity, minHeight: browsed ? 48 : 56, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}
