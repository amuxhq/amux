import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation
import PhotosUI
import UIKit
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
public final class NewAgentController: AmuxViewController,
    UITextFieldDelegate,
    PHPickerViewControllerDelegate,
    UIDocumentPickerDelegate
{
    private let mirror: PhoneMirror
    private let phone: PhoneDoing
    private let close: @MainActor () -> Void

    private let scrollView = UIScrollView()
    private let contentStack = VStackView(spacing: 22)
    private let placeSection = VStackView(spacing: 9)
    private let agentSection = VStackView(spacing: 9)
    private let messageSection = VStackView(spacing: 9)
    private let nameSection = VStackView(spacing: 6)

    // Persistent editable views so focus, caret, and CoreField survive updates.
    private let messageSurface: SurfaceView
    private let messageTextView: CoreMessageTextView
    private let attachButton: AmuxMenuButton
    private let messageRefusalLabel: ExplainLabel
    private let nameSurface: SurfaceView
    private let nameTitleLabel: AmuxLabel
    private let nameField = UITextField()
    private let nameProblemLabel: AmuxLabel
    private let bottomAction: BottomActionView
    private let placeholder: PagePlaceholderView

    private struct PlaceKey: Equatable {
        let profile: ByteKey
        let devices: [DeviceChoice]
        let folder: ChosenFolder?
        let chooseFolder: AmuxAppCore.Offer
        let newWorkspace: Bool?
        let deviceGone: Bool
        let folderNotChanged: WhyNot?
    }

    private struct AgentKey: Equatable {
        let profile: ByteKey
        let deviceName: String
        let hasChosenDevice: Bool
        let agents: [AgentChoice]
        let gaveWay: String?
    }

    private struct FooterKey: Equatable {
        let deviceName: String
        let start: AmuxAppCore.Offer
        let why: WhyNot?
        let waiting: UInt32
    }

    private var currentPage: NewAgentView?
    private var lastPage: NewAgentView?
    private var lastPlaceKey: PlaceKey?
    private var lastAgentKey: AgentKey?
    private var lastFooterKey: FooterKey?
    private var nameHeld: Given?
    private weak var pushedFolderPicker: CoreFolderPickerController?

    public init(
        mirror: PhoneMirror,
        phone: PhoneDoing,
        close: @escaping @MainActor () -> Void = {},
        design: Design = .app
    ) {
        self.mirror = mirror
        self.phone = phone
        self.close = close
        self.messageSurface = SurfaceView(design: design)
        self.messageTextView = CoreMessageTextView(design: design)
        let paperclip = AmuxIconView(.paperclip, size: 21, tint: design.inkMuted.uiColor)
        self.attachButton = AmuxMenuButton(
            identifier: "new-agent.attach",
            label: String(localized: "Attach"),
            design: design,
            content: paperclip
        )
        self.messageRefusalLabel = ExplainLabel("", design: design)
        self.nameSurface = SurfaceView(design: design)
        self.nameTitleLabel = AmuxLabel(String(localized: "Name"), role: .body, ink: design.ink, design: design)
        self.nameProblemLabel = AmuxLabel("", role: .detail, ink: design.removed, design: design)
        self.bottomAction = BottomActionView(design: design)
        self.placeholder = PagePlaceholderView(
            .waiting(String(localized: "Starting agent")),
            identifier: "new-agent",
            design: design
        )
        super.init(design: design)
        navigationItem.title = String(localized: "New Agent")
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.leftBarButtonItem = makeNavIconButton(
            icon: .x,
            identifier: "new-agent.cancel",
            label: String(localized: "Cancel"),
            design: design
        ) { [weak self] in
            self?.messageTextView.finish()
            self?.close()
        }
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.keyboardDismissMode = .interactive
        scrollView.alwaysBounceVertical = true
        view.addSubview(scrollView)
        setContentScrollView(scrollView, for: [.top, .bottom])
        NSLayoutConstraint.activate([
            scrollView.topAnchor.constraint(equalTo: view.topAnchor),
            scrollView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            scrollView.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])

        setupMessageSection()
        setupNameSection()

        contentStack.addArrangedSubview(placeSection)
        contentStack.addArrangedSubview(agentSection)
        contentStack.addArrangedSubview(messageSection)
        contentStack.addArrangedSubview(nameSection)

        scrollView.addSubview(contentStack)
        NSLayoutConstraint.activate([
            contentStack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor, constant: 8),
            contentStack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor, constant: -20),
            contentStack.leadingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.leadingAnchor, constant: design.metrics.gutter),
            contentStack.trailingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.trailingAnchor, constant: -design.metrics.gutter),
            contentStack.widthAnchor.constraint(
                equalTo: scrollView.frameLayoutGuide.widthAnchor, constant: -(design.metrics.gutter * 2)),
        ])

        view.addSubview(bottomAction)
        NSLayoutConstraint.activate([
            bottomAction.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            bottomAction.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            bottomAction.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
        ])

        view.addPinnedSubview(placeholder)
        view.isAccessibilityElement = false

        setNeedsUpdateProperties()
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        updateScrollInsets()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        nameField.font = design.uiFont(.mono, traits: traitCollection)
        nameField.textColor = design.inkMuted.uiColor
        nameField.tintColor = design.accent.uiColor
        lastPlaceKey = nil
        lastAgentKey = nil
        lastFooterKey = nil
        if let lastPage, isViewLoaded {
            renderStaticSections(lastPage)
        }
    }

    public override func updateProperties() {
        super.updateProperties()
        let page = mirror.shared.pages.newAgent
        currentPage = page
        guard let page else {
            lastPage = nil
            placeholder.isHidden = false
            scrollView.isHidden = true
            bottomAction.isHidden = true
            view.accessibilityIdentifier = "new-agent"
            view.accessibilityValue = ""
            view.setAmuxReport("new-agent", value: "")
            reconcileFolderPicker(folders: nil, device: String(localized: "the device"))
            return
        }
        placeholder.isHidden = true
        scrollView.isHidden = false
        bottomAction.isHidden = false

        let deviceName = page.devices.first(where: \.chosen)?.name ?? String(localized: "the device")
        reconcileFolderPicker(folders: page.folders, device: deviceName)

        guard page != lastPage else { return }
        lastPage = page
        render(page)
    }

    // MARK: - Persistent sections setup

    private func setupMessageSection() {
        let head = SectionHeadView(title: String(localized: "First message"), design: design)
        messageTextView.placeholder = String(localized: "Optional")
        messageTextView.accessibilityIdentifier = "new-agent.message"
        messageTextView.accessibilityLabel = String(localized: "First message")
        messageTextView.focusChanged = { [weak self] focused in
            guard let self, focused else { return }
            self.scrollSectionIntoView(self.messageSection)
        }

        attachButton.constrainSize(width: 44, height: 44)
        attachButton.setItems([
            AmuxMenuItem(
                title: String(localized: "Photo"),
                image: AmuxIcon.image.uiImage(size: 16)
            ) { [weak self] in
                self?.presentPhotoPicker()
            },
            AmuxMenuItem(
                title: String(localized: "File"),
                image: AmuxIcon.file.uiImage(size: 16)
            ) { [weak self] in
                self?.presentFilePicker()
            },
        ])

        let row = HStackView(
            spacing: 6,
            alignment: .bottom,
            insets: UIEdgeInsets(top: 8, left: 14, bottom: 8, right: 6),
            arrangedSubviews: [messageTextView, attachButton]
        )
        messageSurface.contentView.addPinnedSubview(row)

        messageRefusalLabel.isHidden = true
        messageRefusalLabel.isAccessibilityElement = true
        messageRefusalLabel.accessibilityIdentifier = "new-agent.message.refusal"

        messageSection.addArrangedSubview(head)
        messageSection.addArrangedSubview(messageSurface)
        messageSection.addArrangedSubview(messageRefusalLabel)
    }

    private func setupNameSection() {
        nameTitleLabel.setContentHuggingPriority(.required, for: .horizontal)
        nameTitleLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        nameField.translatesAutoresizingMaskIntoConstraints = false
        nameField.placeholder = String(localized: "Optional")
        nameField.textAlignment = .right
        nameField.font = design.uiFont(.mono, traits: traitCollection)
        nameField.textColor = design.inkMuted.uiColor
        nameField.tintColor = design.accent.uiColor
        nameField.autocapitalizationType = .none
        nameField.autocorrectionType = .no
        nameField.returnKeyType = .done
        nameField.delegate = self
        nameField.accessibilityIdentifier = "new-agent.name"
        nameField.accessibilityLabel = String(localized: "Name")
        nameField.addAction(UIAction { [weak self] _ in
            self?.handleNameChanged()
        }, for: .editingChanged)

        let row = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .fill,
            accessibilitySpacing: 4,
            arrangedSubviews: [nameTitleLabel, nameField]
        )
        row.constrainMinSize(height: 48)
        nameSurface.contentView.addPinnedSubview(row)

        nameProblemLabel.isHidden = true
        let problemWrap = VStackView(
            spacing: 0,
            insets: UIEdgeInsets(top: 0, left: Space.xs, bottom: 0, right: Space.xs),
            arrangedSubviews: [nameProblemLabel]
        )
        nameSection.addArrangedSubview(nameSurface)
        nameSection.addArrangedSubview(problemWrap)
    }

    // MARK: - Rendering

    private func render(_ page: NewAgentView) {
        let folderPath = page.folder?.path ?? ""
        view.accessibilityIdentifier = "new-agent"
        view.accessibilityValue = folderPath
        view.setAmuxReport("new-agent", value: folderPath)

        renderStaticSections(page)

        // Sync message CoreField
        let profile = page.profile
        messageTextView.sync(given: page.field, chips: page.chips) { [weak self] edit in
            self?.phone.act(.newAgent(profile, .write(.typed(edit))))
        }
        messageTextView.accessibilityValue = page.field.words.text
        messageSurface.setAmuxReport("new-agent.field", value: page.field.words.text)

        if let unattached = page.unattached {
            let refusal = Self.notAttached(unattached)
            messageRefusalLabel.isHidden = false
            messageRefusalLabel.text = refusal
            messageRefusalLabel.accessibilityValue = refusal
        } else {
            messageRefusalLabel.isHidden = true
        }

        // Sync name field
        if page.name.rev != nameHeld?.rev {
            nameHeld = page.name
            nameField.text = page.name.words.text
        }
        nameField.accessibilityValue = nameField.text ?? ""
        if let problem = page.nameProblem {
            nameProblemLabel.isHidden = false
            nameProblemLabel.text = ChatWords.nameProblem(problem)
        } else {
            nameProblemLabel.isHidden = true
        }

        view.setNeedsLayout()
    }

    private func renderStaticSections(_ page: NewAgentView) {
        let deviceName = machineName(for: page)
        let placeKey = PlaceKey(
            profile: page.profile,
            devices: page.devices,
            folder: page.folder,
            chooseFolder: page.chooseFolder,
            newWorkspace: page.newWorkspace,
            deviceGone: page.deviceGone,
            folderNotChanged: page.folderNotChanged
        )
        if placeKey != lastPlaceKey {
            lastPlaceKey = placeKey
            renderPlaceSection(page)
        }
        let agentKey = AgentKey(
            profile: page.profile,
            deviceName: deviceName,
            hasChosenDevice: page.devices.contains(where: \.chosen),
            agents: page.agents,
            gaveWay: page.gaveWay
        )
        if agentKey != lastAgentKey {
            lastAgentKey = agentKey
            renderAgentSection(page)
        }
        let footerKey = FooterKey(
            deviceName: deviceName,
            start: page.start,
            why: page.why,
            waiting: page.waiting
        )
        if footerKey != lastFooterKey {
            lastFooterKey = footerKey
            renderFooter(page)
        }
    }

    private func machineName(for page: NewAgentView) -> String {
        page.devices.first(where: \.chosen)?.name ?? String(localized: "the device")
    }

    // MARK: - Where

    private func renderPlaceSection(_ page: NewAgentView) {
        clearStack(placeSection)
        placeSection.addArrangedSubview(SectionHeadView(title: String(localized: "Where"), design: design))

        let deviceName = machineName(for: page)
        if page.devices.isEmpty {
            let noHosts = ExplainLabel(String(localized: "Pair a device before starting an agent."), design: design)
            noHosts.isAccessibilityElement = true
            noHosts.accessibilityIdentifier = "new-agent.no-hosts"
            placeSection.addArrangedSubview(noHosts)
        } else {
            let surface = SurfaceView(design: design)
            let rows = VStackView(spacing: 0)
            rows.addArrangedSubview(makeDeviceRow(page))
            rows.addArrangedSubview(HairlineView(axis: .horizontal, design: design))
            rows.addArrangedSubview(makeFolderRow(page))
            if let on = page.newWorkspace {
                rows.addArrangedSubview(HairlineView(axis: .horizontal, design: design))
                rows.addArrangedSubview(makeWorktreeRow(on: on, profile: page.profile))
            }
            surface.contentView.addPinnedSubview(rows)
            placeSection.addArrangedSubview(surface)
        }

        if page.deviceGone {
            placeSection.addArrangedSubview(
                ExplainLabel(
                    String(localized: "The device it was to run on is no longer paired. Choose another."),
                    design: design
                )
            )
        }
        if let notChanged = page.folderNotChanged {
            placeSection.addArrangedSubview(
                ExplainLabel(
                    String(
                        localized:
                            "The folder wasn’t changed: \(PhoneNoticeWords.whyNot(notChanged, device: deviceName))"
                    ),
                    design: design
                )
            )
        }
    }

    private func makeDeviceRow(_ page: NewAgentView) -> UIView {
        let chosenDevice = page.devices.first(where: \.chosen)
        let value = chosenDevice?.name ?? String(localized: "Choose")
        let row = SettingsFieldRow(label: String(localized: "Device"), value: value, design: design)
        let menuButton = AmuxMenuButton(
            identifier: "new-agent.host",
            label: String(localized: "Device, \(value)"),
            design: design,
            content: row
        )
        menuButton.accessibilityValue = chosenDevice?.name
        let actions: [UIAction] = page.devices.map { device in
            let subtitle: String? = device.here
                ? DeviceWords.here
                : (device.reach.online ? nil : String(localized: "Offline"))
            var attributes: UIMenuElement.Attributes = []
            if device.pick.ready == nil { attributes.insert(.disabled) }
            return UIAction(
                title: device.name,
                subtitle: subtitle,
                attributes: attributes,
                state: device.chosen ? .on : .off
            ) { [weak self] _ in
                self?.phone.press(device.pick)
            }
        }
        menuButton.menu = UIMenu(children: actions)
        return menuButton
    }

    private func makeFolderRow(_ page: NewAgentView) -> UIView {
        let folderPath = page.folder?.path ?? ""
        let shown = PlaceNames.path(folderPath)
        let enabled = page.chooseFolder.ready != nil
        let displayValue = shown.isEmpty
            ? String(localized: "Choose")
            : shown == "~" ? FolderWords.home : shown
        let row = SettingsFieldRow(label: String(localized: "Folder"), value: displayValue, design: design)
        let button = AmuxButton(
            identifier: "new-agent.directory",
            label: String(localized: "Folder"),
            style: .row(),
            design: design,
            content: row
        )
        button.isEnabled = enabled
        button.accessibilityValue = folderPath
        button.onTap(owner: self) { vc in
            vc.phone.press(page.chooseFolder)
        }
        return button
    }

    private func makeWorktreeRow(on: Bool, profile: ByteKey) -> UIView {
        let titleLabel = AmuxLabel(String(localized: "New workspace"), role: .body, ink: design.ink, design: design)
        let detailLabel = AmuxLabel(
            String(localized: "A worktree of its own, made from the folder’s repository"),
            role: .detail,
            ink: design.inkMuted,
            design: design
        )
        let words = VStackView(spacing: 2, arrangedSubviews: [titleLabel, detailLabel])

        let toggle = UISwitch()
        toggle.translatesAutoresizingMaskIntoConstraints = false
        toggle.onTintColor = design.accent.uiColor
        toggle.isOn = on
        toggle.setContentHuggingPriority(.required, for: .horizontal)
        toggle.setContentCompressionResistancePriority(.required, for: .horizontal)
        toggle.addAction(UIAction { [weak self, weak toggle] _ in
            guard let self, let toggle else { return }
            self.phone.act(.newAgent(profile, .newWorkspace(toggle.isOn)))
        }, for: .valueChanged)

        let row = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 10, left: 14, bottom: 10, right: 14),
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .leading,
            accessibilitySpacing: 8,
            arrangedSubviews: [words, toggle]
        )
        row.constrainMinSize(height: 44)
        return SwitchRowView(
            content: row, toggle: toggle, identifier: "new-agent.worktree",
            label: String(localized: "New workspace, A worktree of its own, made from the folder’s repository"))
    }

    // MARK: - Agent

    private func renderAgentSection(_ page: NewAgentView) {
        clearStack(agentSection)
        agentSection.addArrangedSubview(SectionHeadView(title: String(localized: "Agent"), design: design))

        let chosenDevice = page.devices.first(where: \.chosen)
        let chosenAgent = page.agents.first(where: \.chosen)
        let deviceName = machineName(for: page)

        let surface = SurfaceView(design: design)
        let rows = VStackView(spacing: 0)
        rows.addArrangedSubview(makeProviderPicker(page, chosenAgent: chosenAgent, deviceName: deviceName))
        for pickerView in makeSettingPickers(page, chosenAgent: chosenAgent) {
            rows.addArrangedSubview(HairlineView(axis: .horizontal, design: design))
            rows.addArrangedSubview(pickerView)
        }
        surface.contentView.addPinnedSubview(rows)
        agentSection.addArrangedSubview(surface)

        if let chosen = chosenAgent, let hint = chosen.signedOut {
            let label = ExplainLabel(
                String(
                    localized:
                        "\(chosen.name) is not signed in on \(deviceName). Its agents can’t work there until it is. \(ChatWords.signInStepsThere(hint))"
                ),
                design: design
            )
            label.isAccessibilityElement = true
            label.accessibilityIdentifier = "new-agent.signed-out"
            label.accessibilityValue = chosen.agent
            agentSection.addArrangedSubview(label)
        }

        if let chosen = chosenAgent {
            switch chosen.offered {
            case .said where chosen.settings?.models.isEmpty == true:
                let note = ExplainLabel(
                    String(localized: "\(chosen.name) starts on its own model and settings."),
                    design: design
                )
                note.isAccessibilityElement = true
                note.accessibilityIdentifier = "new-agent.offer.own"
                agentSection.addArrangedSubview(note)
            case .said:
                break
            case .unavailable:
                let note = ExplainLabel(
                    String(
                        localized:
                            "\(deviceName) could not say what \(chosen.name) offers. The agent starts with the device’s defaults."
                    ),
                    design: design
                )
                note.isAccessibilityElement = true
                note.accessibilityIdentifier = "new-agent.offer.unavailable"
                agentSection.addArrangedSubview(note)
            case .asking:
                let note = ExplainLabel(
                    String(localized: "Asking \(deviceName) what \(chosen.name) offers…"),
                    design: design
                )
                note.isAccessibilityElement = true
                note.accessibilityIdentifier = "new-agent.offer.asking"
                agentSection.addArrangedSubview(note)
            }
        } else if chosenDevice != nil {
            let note = ExplainLabel(
                String(localized: "Asking \(deviceName) which agents it runs…"),
                design: design
            )
            note.isAccessibilityElement = true
            note.accessibilityIdentifier = "new-agent.agents.asking"
            agentSection.addArrangedSubview(note)
        }

        if let gaveWay = page.gaveWay {
            agentSection.addArrangedSubview(
                ExplainLabel(
                    String(localized: "\(gaveWay) isn’t offered there any more, so another agent is chosen."),
                    design: design
                )
            )
        }
    }

    private func makeProviderPicker(
        _ page: NewAgentView,
        chosenAgent: AgentChoice?,
        deviceName: String
    ) -> UIView {
        let name = chosenAgent?.name ?? String(localized: "Choose")
        let row = SettingsFieldRow(
            label: String(localized: "Agent"),
            value: name,
            mark: chosenAgent?.agent,
            design: design
        )
        let menuButton = AmuxMenuButton(
            identifier: "new-agent.provider",
            label: String(localized: "Agent, \(name)"),
            design: design,
            content: row
        )
        menuButton.accessibilityValue = chosenAgent?.agent
        let actions: [UIAction] = page.agents.map { choice in
            var attributes: UIMenuElement.Attributes = []
            if choice.pick.ready == nil { attributes.insert(.disabled) }
            let subtitle: String? = choice.signedOut != nil
                ? String(localized: "Not signed in on \(deviceName)")
                : nil
            return UIAction(
                title: choice.name,
                subtitle: subtitle,
                attributes: attributes,
                state: choice.chosen ? .on : .off
            ) { [weak self] _ in
                self?.phone.press(choice.pick)
            }
        }
        menuButton.menu = UIMenu(children: actions)
        return menuButton
    }

    private func makeSettingPickers(_ page: NewAgentView, chosenAgent: AgentChoice?) -> [UIView] {
        guard let agent = chosenAgent, agent.offered == .said, let view = agent.settings else { return [] }
        let profile = page.profile
        let agentId = agent.agent
        let unnamed = "…"
        var rows: [UIView] = []

        if view.changeable.model, !view.models.isEmpty {
            let current = view.models.first(where: \.current)?.displayName ?? unnamed
            let makeAction: (ModelChoice) -> UIAction = { [weak self] offered in
                UIAction(title: offered.displayName, state: offered.current ? .on : .off) { _ in
                    self?.phone.act(.newAgent(profile, .pick(agent: agentId, pick: .model(offered.value))))
                }
            }
            var elements: [UIMenuElement] = view.models.filter { !$0.older }.map(makeAction)
            let older = view.models.filter(\.older)
            if !older.isEmpty {
                elements.append(
                    UIMenu(title: String(localized: "Older models"), children: older.map(makeAction))
                )
            }
            rows.append(
                makeSettingMenuRow(
                    label: String(localized: "Model"),
                    id: "new-agent.model",
                    current: current,
                    elements: elements
                )
            )
        }

        if view.changeable.effort, !view.efforts.isEmpty {
            let current = view.efforts.first(where: \.current).map { ChatWords.effort($0.value) } ?? unnamed
            let actions: [UIMenuElement] = view.efforts.map { effort in
                UIAction(title: ChatWords.effort(effort.value), state: effort.current ? .on : .off) { [weak self] _ in
                    self?.phone.act(.newAgent(profile, .pick(agent: agentId, pick: .effort(effort.value))))
                }
            }
            rows.append(
                makeSettingMenuRow(
                    label: String(localized: "Effort"),
                    id: "new-agent.effort",
                    current: current,
                    elements: actions
                )
            )
        }

        if view.changeable.permission, !view.permissions.isEmpty {
            let current = view.permissions.first(where: \.current).map(ChatWords.permission) ?? unnamed
            let actions: [UIMenuElement] = view.permissions.filter { $0.settable || $0.current }.map { permission in
                var attributes: UIMenuElement.Attributes = []
                if permission.neverAsks { attributes.insert(.destructive) }
                if !permission.settable { attributes.insert(.disabled) }
                return UIAction(
                    title: ChatWords.permission(permission),
                    attributes: attributes,
                    state: permission.current ? .on : .off
                ) { [weak self] _ in
                    self?.phone.act(.newAgent(profile, .pick(agent: agentId, pick: .permission(permission.value))))
                }
            }
            rows.append(
                makeSettingMenuRow(
                    label: String(localized: "Permission"),
                    id: "new-agent.permission",
                    current: current,
                    elements: actions
                )
            )
        }

        if view.changeable.mode, !view.modes.isEmpty {
            let current = view.modes.first(where: \.current).map(ChatWords.mode)
                ?? view.modes.first.map(ChatWords.mode) ?? unnamed
            let actions: [UIMenuElement] = view.modes.filter { !$0.unlisted || $0.current }.map { mode in
                var attributes: UIMenuElement.Attributes = []
                if mode.unlisted { attributes.insert(.disabled) }
                return UIAction(
                    title: ChatWords.mode(mode),
                    attributes: attributes,
                    state: mode.current ? .on : .off
                ) { [weak self] _ in
                    self?.phone.act(.newAgent(profile, .pick(agent: agentId, pick: .mode(mode.value))))
                }
            }
            rows.append(
                makeSettingMenuRow(
                    label: String(localized: "Mode"),
                    id: "new-agent.mode",
                    current: current,
                    elements: actions
                )
            )
        }

        return rows
    }

    private func makeSettingMenuRow(
        label: String,
        id: String,
        current: String,
        elements: [UIMenuElement]
    ) -> UIView {
        let field = SettingsFieldRow(label: label, value: current, design: design)
        let menuButton = AmuxMenuButton(
            identifier: id,
            label: "\(label), \(current)",
            design: design,
            content: field
        )
        menuButton.accessibilityValue = current
        menuButton.menu = UIMenu(children: elements)
        return menuButton
    }

    // MARK: - Footer

    private func renderFooter(_ page: NewAgentView) {
        clearStack(bottomAction.stack)
        let deviceName = machineName(for: page)
        let ready = page.start.ready != nil
        let starting = page.start.working

        if let why = page.why {
            let failure = PhoneNoticeWords.whyNot(why, device: deviceName)
            let label = AmuxLabel(failure, role: .detail, ink: design.removed, design: design)
            label.accessibilityIdentifier = "new-agent.refusal"
            label.accessibilityValue = failure
            bottomAction.stack.addArrangedSubview(
                VStackView(
                    spacing: 0,
                    insets: UIEdgeInsets(top: 0, left: Space.xs, bottom: 2, right: Space.xs),
                    arrangedSubviews: [label]
                )
            )
        }

        if page.waiting > 0 {
            let text = page.waiting == 1
                ? String(localized: "1 more agent that wasn’t started waits to come back here.")
                : String(localized: "\(page.waiting) more agents that weren’t started wait to come back here.")
            let waitingLabel = ExplainLabel(text, design: design)
            bottomAction.stack.addArrangedSubview(
                VStackView(
                    spacing: 0,
                    insets: UIEdgeInsets(top: 0, left: Space.xs, bottom: 0, right: Space.xs),
                    arrangedSubviews: [waitingLabel]
                )
            )
        }

        let startTitle = starting ? String(localized: "Starting…") : String(localized: "Start on \(deviceName)")
        let startButton = ActionButton(
            startTitle,
            kind: .primary,
            fill: true,
            identifier: "new-agent.start",
            accessibilityLabel: String(localized: "Start on \(deviceName)"),
            design: design
        ) { [weak self] in
            guard let self else { return }
            self.messageTextView.finish()
            self.phone.press(page.start)
        }
        startButton.setEnabled(ready)
        startButton.button.accessibilityValue = starting ? "starting" : "ready"
        bottomAction.stack.addArrangedSubview(startButton)
    }

    // MARK: - Folder picker navigation

    /// Pushes the picker while the core has it open. The picker pops itself:
    /// this page is not updated while the picker covers it.
    private func reconcileFolderPicker(folders: FoldersView?, device: String) {
        guard folders != nil else {
            pushedFolderPicker = nil
            return
        }
        if let pushedFolderPicker {
            pushedFolderPicker.updateDevice(device)
            return
        }
        let picker = CoreFolderPickerController(
            mirror: mirror,
            phone: phone,
            device: device,
            design: design
        )
        pushedFolderPicker = picker
        navigationController?.pushViewController(picker, animated: !AmuxEnvironment.current.motionDisabled)
    }

    // MARK: - Attachments (native PHPicker & UIDocumentPicker)

    private func presentPhotoPicker() {
        var config = PHPickerConfiguration()
        config.selectionLimit = 5
        config.filter = .images
        let picker = PHPickerViewController(configuration: config)
        picker.delegate = self
        present(picker, animated: !AmuxEnvironment.current.motionDisabled)
    }

    private func presentFilePicker() {
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.item], asCopy: true)
        picker.allowsMultipleSelection = true
        picker.delegate = self
        present(picker, animated: !AmuxEnvironment.current.motionDisabled)
    }

    public func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        picker.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
        guard !results.isEmpty, let profile = currentPage?.profile else { return }
        let caret = messageTextView.caret
        let phone = phone
        Task { @MainActor in
            var picked: [Picked] = []
            for (index, result) in results.enumerated() {
                let provider = result.itemProvider
                let types = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
                let preferredType = types.first(where: { $0.conforms(to: .image) }) ?? types.first ?? .image
                guard let data = await Self.loadData(from: provider, typeIdentifier: preferredType.identifier) else {
                    continue
                }
                let attachment = PickedAttachment.photo(data, types: types, index: index + 1)
                picked.append(phone.picked.bytes(attachment.data, name: attachment.name, mime: attachment.mime))
            }
            if !picked.isEmpty {
                phone.act(.newAgent(profile, .write(.attach(files: picked, at: caret))))
            }
        }
    }

    public func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard !urls.isEmpty, let profile = currentPage?.profile else { return }
        let caret = messageTextView.caret
        let phone = phone
        Task { @MainActor in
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

    private static func loadData(from provider: NSItemProvider, typeIdentifier: String) async -> Data? {
        await withCheckedContinuation { continuation in
            provider.loadDataRepresentation(forTypeIdentifier: typeIdentifier) { data, _ in
                continuation.resume(returning: data)
            }
        }
    }

    private static func notAttached(_ file: NotAttached) -> String {
        switch file.why {
        case .tooLarge(let limitMb):
            String(
                localized:
                    "\(file.name) is not attached because it is over the \(limitMb) MB limit for attachments."
            )
        case .noImages:
            String(localized: "This agent takes no images.")
        case .failed(let why):
            String(localized: "\(file.name) is not attached: \(why)")
        }
    }

    // MARK: - Name field & keyboard handling

    private func handleNameChanged() {
        guard let page = currentPage else { return }
        let now = nameField.text ?? ""
        nameField.accessibilityValue = now
        if let act = nameHeld?.typed(now, in: .newAgentName(page.profile)) { phone.act(act) }
    }

    public func textFieldDidBeginEditing(_ textField: UITextField) {
        scrollSectionIntoView(nameSection)
    }

    public func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        textField.resignFirstResponder()
        return true
    }

    private func updateScrollInsets() {
        let footHeight = bottomAction.isHidden ? 0 : bottomAction.bounds.height
        let keyboardCovered = max(0, view.bounds.maxY - view.safeAreaInsets.bottom - scrollView.frame.maxY)
        let bottom = max(0, footHeight - keyboardCovered)
        if scrollView.contentInset.bottom != bottom {
            scrollView.contentInset.bottom = bottom
            scrollView.verticalScrollIndicatorInsets.bottom = bottom
        }
    }

    private func scrollSectionIntoView(_ section: UIView) {
        view.layoutIfNeeded()
        let rect = scrollView.convert(section.bounds, from: section)
        scrollView.scrollRectToVisible(rect.insetBy(dx: 0, dy: -8), animated: !AmuxEnvironment.current.motionDisabled)
    }

    private func clearStack(_ stack: UIStackView) {
        for subview in stack.arrangedSubviews {
            stack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
    }
}

// MARK: - First message field (CoreField directly over UITextView)

@MainActor
private final class CoreMessageTextView: UITextView, UITextViewDelegate {
    var focusChanged: (Bool) -> Void = { _ in }
    /// It may want another height.
    var measured: () -> Void = {}
    var placeholder = "" {
        didSet {
            guard placeholder != oldValue else { return }
            placeholderLabel.text = placeholder
        }
    }

    private let design: Design
    private let lines: ClosedRange<Int> = 3...10
    private let placeholderLabel = UILabel()
    private var heightConstraint: NSLayoutConstraint?
    private var coreField: CoreField?
    private var currentGiven: Given?
    private var currentChips: [Chip] = []
    private var currentTyped: (@MainActor (Edit) -> Void)?
    private var plain: [NSAttributedString.Key: Any] = [:]
    private var fontMetric: UIFont = .preferredFont(forTextStyle: .body)
    private var inkColor: UIColor = .label
    private var fillColor: UIColor = .secondarySystemFill

    init(design: Design = .app) {
        self.design = design
        super.init(frame: .zero, textContainer: nil)
        translatesAutoresizingMaskIntoConstraints = false
        delegate = self
        backgroundColor = .clear
        isScrollEnabled = false
        textContainerInset = UIEdgeInsets(top: 6, left: 0, bottom: 6, right: 0)
        textContainer.lineFragmentPadding = 0
        placeholderLabel.numberOfLines = 1
        placeholderLabel.isUserInteractionEnabled = false
        addSubview(placeholderLabel)

        let height = heightAnchor.constraint(equalToConstant: 72)
        height.priority = .defaultHigh
        height.isActive = true
        heightConstraint = height

        registerForTraitChanges([
            UITraitPreferredContentSizeCategory.self,
            UITraitUserInterfaceStyle.self,
        ]) { (self: Self, _) in
            self.applyStyle()
            self.updateMeasuredHeight()
        }
        applyStyle()
        updateMeasuredHeight()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not decoded from a nib")
    }

    private func applyStyle() {
        let uiFont = design.uiFont(.body, traits: traitCollection)
        let ink = design.ink.uiColor
        let faint = design.inkFaint.uiColor
        fontMetric = uiFont
        inkColor = ink
        fillColor = design.sunken.uiColor
        plain = [.font: uiFont, .foregroundColor: ink]
        font = uiFont
        textColor = ink
        tintColor = design.accent.uiColor
        typingAttributes = plain
        placeholderLabel.font = uiFont
        placeholderLabel.textColor = faint
    }

    func sync(
        given: Given,
        chips: [Chip],
        typed: @escaping @MainActor (Edit) -> Void
    ) {
        currentGiven = given
        currentChips = chips
        currentTyped = typed
        if coreField == nil {
            coreField = CoreField(
                self,
                plain: plain,
                piece: { [unowned self] file in
                    let label = currentChips.first(where: { $0.file == file })
                        .map { ChatWords.chip($0.view) } ?? "Attachment"
                    return CoreFileAttachment(
                        file: file,
                        title: label,
                        font: fontMetric,
                        ink: inkColor.resolvedColor(with: traitCollection),
                        fill: fillColor.resolvedColor(with: traitCollection)
                    )
                },
                given: { [unowned self] in currentGiven },
                typed: { [unowned self] edit in currentTyped?(edit) }
            )
        } else {
            coreField?.level()
        }
        placeholderLabel.isHidden = textStorage.length > 0
        updateMeasuredHeight()
    }

    func finish() { coreField?.finish() }

    var caret: UInt32? { coreField?.caret }

    override func layoutSubviews() {
        super.layoutSubviews()
        let inset = textContainerInset
        let width = max(0, bounds.width - inset.left - inset.right)
        placeholderLabel.frame = CGRect(
            x: inset.left,
            y: inset.top,
            width: width,
            height: ceil(fontMetric.lineHeight)
        )
        updateMeasuredHeight()
    }

    private func updateMeasuredHeight() {
        let lineHeight = ceil(fontMetric.lineHeight)
        let insets = textContainerInset.top + textContainerInset.bottom
        let minHeight = lineHeight * CGFloat(lines.lowerBound) + insets
        let maxHeight = lineHeight * CGFloat(lines.upperBound) + insets
        let targetWidth = bounds.width > 0 ? bounds.width : 260
        let fit = sizeThatFits(CGSize(width: targetWidth, height: .greatestFiniteMagnitude)).height
        let clamped = min(max(fit, minHeight), maxHeight)
        isScrollEnabled = fit > maxHeight + 1
        if let heightConstraint, abs(heightConstraint.constant - clamped) > 0.5 {
            heightConstraint.constant = clamped
        }
        measured()
    }

    func textViewDidChange(_ textView: UITextView) {
        placeholderLabel.isHidden = textStorage.length > 0
        coreField?.edited()
        accessibilityValue = text
        updateMeasuredHeight()
    }

    func textViewDidBeginEditing(_ textView: UITextView) { focusChanged(true) }
    func textViewDidEndEditing(_ textView: UITextView) { focusChanged(false) }
}

extension NewAgentController: DrawnPageOwner {
    func pageField(_ field: FieldId) -> (any PageField)? {
        if case .newAgent = field { NewAgentPageField(messageTextView) } else { nil }
    }

    func pick(photos: Bool) { if photos { presentPhotoPicker() } else { presentFilePicker() } }
}

/// The first message's field on a page that is drawn. The controller goes on
/// keeping its words.
private final class NewAgentPageField: UIView, PageField {
    var measureChanged: (() -> Void)?
    var focusChanged: ((Bool) -> Void)?
    private let words: CoreMessageTextView

    init(_ words: CoreMessageTextView) {
        self.words = words
        super.init(frame: .zero)
        words.textContainerInset = .zero
        addPinnedSubview(words)
        words.focusChanged = { [weak self] in self?.focusChanged?($0) }
        words.measured = { [weak self] in self?.measureChanged?() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func show(_ field: DrawnPageField) { words.placeholder = field.hint }
    func height(forWidth width: CGFloat) -> CGFloat {
        ceil(words.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height)
    }
    func clear() {
        words.text = ""
        words.textViewDidChange(words)
    }
    func finish() { words.finish() }
    func leave() { words.resignFirstResponder() }

    override var canBecomeFirstResponder: Bool { words.canBecomeFirstResponder }
    override var isFirstResponder: Bool { words.isFirstResponder }
    override func becomeFirstResponder() -> Bool { words.becomeFirstResponder() }
    override func resignFirstResponder() -> Bool { words.resignFirstResponder() }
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
                x: padX,
                y: (height - measured.height) / 2,
                width: width - padX * 2,
                height: measured.height
            )
            text.draw(in: textRect, withAttributes: attrs)
        }
        bounds = CGRect(x: 0, y: font.descender, width: width, height: height)
        accessibilityLabel = title
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("not decoded from a nib")
    }
}

// MARK: - Core folder picker controller

/// Choosing a new agent's folder from the core's `FoldersView`, pushed on the
/// navigation stack.
public final class CoreFolderPickerController: AmuxViewController {
    private static let tileSize: CGFloat = 30

    private enum PickerItem: Hashable {
        case problem(FilesProblem)
        case retry(AmuxAppCore.Offer)
        case heading(id: String, title: String)
        case folderRow(group: Int, index: Int, row: PlaceRow, browsed: Bool, showRule: Bool)
        case loading
        case missing(String)
        case emptyNote(String)
        case browse(AmuxAppCore.Offer, topInset: CGFloat)
    }

    private let mirror: PhoneMirror
    private let phone: PhoneDoing
    private var device: String

    private lazy var collectionView: UICollectionView = {
        let layout = UICollectionViewCompositionalLayout { _, _ in
            let itemSize = NSCollectionLayoutSize(
                widthDimension: .fractionalWidth(1.0),
                heightDimension: .estimated(52)
            )
            let item = NSCollectionLayoutItem(layoutSize: itemSize)
            let group = NSCollectionLayoutGroup.vertical(layoutSize: itemSize, subitems: [item])
            return NSCollectionLayoutSection(group: group)
        }
        let cv = UICollectionView(frame: .zero, collectionViewLayout: layout)
        cv.translatesAutoresizingMaskIntoConstraints = false
        cv.backgroundColor = .clear
        cv.showsVerticalScrollIndicator = false
        cv.keyboardDismissMode = .interactive
        cv.alwaysBounceVertical = true
        return cv
    }()
    private var dataSource: UICollectionViewDiffableDataSource<Int, PickerItem>!
    private let bottomStack = VStackView(spacing: Space.s)
    private let useButtonHost = VStackView(spacing: 0)
    private let searchBar: SearchBarView
    private let navTitleView: NavTitleView

    private var lastFolders: FoldersView?
    private var currentProfile: ByteKey?
    private var searchHeld: Given?
    private var searchText = ""
    private var searchFocused = false

    public init(
        mirror: PhoneMirror,
        phone: PhoneDoing,
        device: String,
        design: Design = .app
    ) {
        self.mirror = mirror
        self.phone = phone
        self.device = device
        self.searchBar = SearchBarView(
            prompt: String(localized: "Search, or type a path"),
            identifier: "new-agent.folder.search",
            design: design
        )
        self.navTitleView = NavTitleView(title: String(localized: "Folder"), subtitle: device, design: design)
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.hidesBackButton = true
        navigationItem.titleView = navTitleView
        navTitleView.accessibilityTraits = [.header]
    }

    func updateDevice(_ device: String) {
        guard self.device != device else { return }
        self.device = device
        setNeedsUpdateProperties()
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)

        view.addPinnedSubview(collectionView)
        setContentScrollView(collectionView, for: [.top, .bottom])
        let hostReg = UICollectionView.CellRegistration<FolderPickerHostCell, PickerItem> { [weak self] cell, _, item in
            guard let self else { return }
            cell.setContent(self.makeView(for: item))
        }
        dataSource = UICollectionViewDiffableDataSource<Int, PickerItem>(collectionView: collectionView) {
            collectionView, indexPath, item in
            collectionView.dequeueConfiguredReusableCell(using: hostReg, for: indexPath, item: item)
        }

        searchBar.onTextChanged = { [weak self] text in
            guard let self else { return }
            self.searchText = text
            self.sendSearchTyped(text)
            self.updateSearchingState()
        }
        searchBar.onFocusChanged = { [weak self] focused in
            guard let self else { return }
            self.searchFocused = focused
            self.updateSearchingState()
        }
        searchBar.onSubmit = { [weak self] in
            guard let self, let folders = self.lastFolders else { return }
            self.phone.press(folders.enter)
        }
        searchBar.onClose = { [weak self] in
            guard let self else { return }
            self.searchText = ""
            self.searchFocused = false
            self.sendSearchTyped("")
            self.updateSearchingState()
        }

        bottomStack.addArrangedSubview(useButtonHost)
        bottomStack.addArrangedSubview(searchBar)
        view.addSubview(bottomStack)
        NSLayoutConstraint.activate([
            bottomStack.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            bottomStack.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            bottomStack.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),
        ])

        view.isAccessibilityElement = false
        setNeedsUpdateProperties()
    }

    public override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let inset = bottomStack.bounds.height + Space.s
        if collectionView.contentInset.bottom != inset {
            collectionView.contentInset.bottom = inset
            collectionView.verticalScrollIndicatorInsets.bottom = inset
        }
    }

    public override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if (isMovingFromParent || navigationController?.isBeingDismissed == true),
           let folders = mirror.shared.pages.newAgent?.folders
        {
            phone.press(folders.close)
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        if isViewLoaded, let lastFolders {
            render(lastFolders, reloadCells: true)
        }
    }

    public override func updateProperties() {
        super.updateProperties()
        guard let page = mirror.shared.pages.newAgent else { return }
        guard let folders = page.folders else {
            popIfOnTop()
            return
        }
        currentProfile = page.profile
        if folders.words.rev != searchHeld?.rev {
            searchHeld = folders.words
            searchText = folders.words.words.text
            searchBar.setSearching(searchFocused || isTyped, text: searchText)
        }
        guard folders != lastFolders else { return }
        lastFolders = folders
        render(folders)
    }

    private var isTyped: Bool {
        !searchText.trimmingCharacters(in: .whitespaces).isEmpty
    }

    private func updateSearchingState() {
        searchBar.setSearching(searchFocused || isTyped)
    }

    private func sendSearchTyped(_ text: String) {
        guard let profile = currentProfile else { return }
        if let act = searchHeld?.typed(text, in: .newAgentFolder(profile)) { phone.act(act) }
    }

    private func render(_ folders: FoldersView, reloadCells: Bool = false) {
        let walking = folders.inside != nil && !isTyped
        let title: String
        if walking, let inside = folders.inside {
            title = inside.name == "~" ? FolderWords.home : inside.name
        } else {
            title = String(localized: "Folder")
        }
        navTitleView.update(title: title, subtitle: device)

        if folders.up.shown {
            navigationItem.leftBarButtonItem = makeNavIconButton(
                icon: .chevronLeft,
                identifier: "new-agent.folder.up",
                label: String(localized: "Back"),
                design: design
            ) { [weak self] in
                self?.phone.press(folders.up)
            }
        } else {
            navigationItem.leftBarButtonItem = nil
        }
        navigationItem.rightBarButtonItem = makeNavIconButton(
            icon: .x,
            identifier: "new-agent.folder.cancel",
            label: String(localized: "Cancel"),
            design: design
        ) { [weak self] in
            self?.phone.press(folders.close)
        }

        let reportValue = folders.inside?.path ?? searchText
        view.accessibilityIdentifier = "new-agent.folder"
        view.accessibilityValue = reportValue
        view.setAmuxReport("new-agent.folder", value: reportValue)

        // Rebuild listing via diffable collection view
        var items: [PickerItem] = []
        let allEmpty = folders.groups.allSatisfy { $0.rows.isEmpty }
        if let problem = folders.problem {
            items.append(.problem(problem))
            if folders.askAgain.shown {
                items.append(.retry(folders.askAgain))
            }
        } else {
            for (groupIndex, group) in folders.groups.enumerated() where !group.rows.isEmpty {
                if let heading = groupHeading(group.of, inside: folders.inside) {
                    items.append(.heading(id: "\(groupIndex):\(heading)", title: heading))
                }
                let browsed = group.of == .inside || FolderWords.isPath(searchText)
                for (index, row) in group.rows.enumerated() {
                    items.append(.folderRow(
                        group: groupIndex, index: index, row: row, browsed: browsed, showRule: index > 0))
                }
            }
            if folders.loading {
                items.append(.loading)
            } else if let missing = folders.missing {
                items.append(.missing(missing))
            } else if allEmpty, isTyped || walking {
                let text = walking || FolderWords.isPath(searchText) ? FolderWords.noFolders : FolderWords.unmatched
                items.append(.emptyNote(text))
            }
        }

        if folders.browse.shown {
            items.append(.browse(folders.browse, topInset: allEmpty ? 0 : 14))
        }

        var snapshot = NSDiffableDataSourceSnapshot<Int, PickerItem>()
        snapshot.appendSections([0])
        snapshot.appendItems(items, toSection: 0)
        if reloadCells {
            dataSource.applySnapshotUsingReloadData(snapshot)
        } else {
            dataSource.apply(snapshot, animatingDifferences: false)
        }

        // Rebuild bottom Use button
        for subview in useButtonHost.arrangedSubviews {
            useButtonHost.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        if let taken = folders.take {
            let folderLabel = taken.folder.plainName == "~" ? FolderWords.home : taken.folder.plainName
            let words = FilesWords.use(folderLabel)
            let useBtn = ActionButton(
                words,
                kind: .primary,
                fill: true,
                identifier: "new-agent.folder.use",
                accessibilityLabel: words,
                design: design
            ) { [weak self] in
                self?.phone.press(taken.take)
            }
            useBtn.setEnabled(taken.take.ready != nil)
            useButtonHost.addArrangedSubview(
                VStackView(
                    spacing: 0,
                    insets: UIEdgeInsets(top: 0, left: design.metrics.gutter, bottom: 0, right: design.metrics.gutter),
                    arrangedSubviews: [useBtn]
                )
            )
        }
        view.setNeedsLayout()
    }

    private func makeView(for item: PickerItem) -> UIView {
        switch item {
        case .problem(let problem):
            return makeProblemNote(problem)
        case .retry(let offer):
            let retry = ActionButton(
                String(localized: "Try Again"),
                kind: .outline,
                fill: false,
                identifier: "new-agent.folder.retry",
                accessibilityLabel: String(localized: "Try Again"),
                design: design
            ) { [weak self] in
                self?.phone.press(offer)
            }
            return HStackView(
                spacing: 0,
                alignment: .leading,
                insets: UIEdgeInsets(top: Space.s, left: design.metrics.gutter, bottom: 0, right: design.metrics.gutter),
                arrangedSubviews: [retry, UIView()]
            )
        case .heading(_, let title):
            return ListHeadingView(title: title, design: design)
        case .folderRow(_, _, let row, let browsed, let showRule):
            let rowView = FolderPickerRowView(row: row, browsed: browsed, phone: phone, design: design)
            guard showRule else { return rowView }
            let rule = makeRowRule(leading: design.metrics.gutter + Self.tileSize + 14)
            return VStackView(spacing: 0, arrangedSubviews: [rule, rowView])
        case .loading:
            return makeLoadingRow()
        case .missing(let missing):
            let note = makeNote(FolderWords.missing(missing, on: device))
            note.accessibilityIdentifier = "new-agent.folder.none"
            return note
        case .emptyNote(let text):
            let note = makeNote(text)
            note.accessibilityIdentifier = "new-agent.folder.none"
            return note
        case .browse(let offer, let topInset):
            return makeBrowseRow(offer, topInset: topInset)
        }
    }

    private func groupHeading(_ of: FolderGroupOf, inside: FileCrumb?) -> String? {
        switch of {
        case .kept: FolderWords.repositories
        case .lately, .latelyEverywhere: FolderWords.recent
        case .found: FolderWords.used(on: device)
        case .inside:
            FolderWords.isPath(searchText) ? inside.map { FolderWords.inside($0.name) } : nil
        }
    }

    private func makeProblemNote(_ problem: FilesProblem) -> UIView {
        let words = FilesWords.problem(problem, on: device, folder: true)
        let titleLabel = AmuxLabel(words, role: .bodyEmphasis, ink: design.ink, design: design)
        var views: [UIView] = [titleLabel]
        if let detail = FilesWords.detail(problem) {
            views.append(AmuxLabel(detail, role: .body, ink: design.inkMuted, design: design))
        }
        let stack = VStackView(
            spacing: 6,
            insets: UIEdgeInsets(top: Space.m, left: design.metrics.gutter, bottom: 0, right: design.metrics.gutter),
            arrangedSubviews: views
        )
        stack.isAccessibilityElement = true
        stack.accessibilityIdentifier = "files.problem"
        stack.accessibilityLabel = words
        return stack
    }

    private func makeLoadingRow() -> UIView {
        let mark = StateMarkView(state: .working, design: design)
        let label = AmuxLabel(FilesWords.loading, role: .body, ink: design.inkMuted, design: design)
        let row = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 13, left: design.metrics.gutter, bottom: 13, right: design.metrics.gutter),
            arrangedSubviews: [mark, label, UIView()]
        )
        row.isAccessibilityElement = true
        row.accessibilityIdentifier = "files.loading"
        row.accessibilityLabel = FilesWords.loading
        return row
    }

    private func makeNote(_ words: String) -> UIView {
        let label = AmuxLabel(words, role: .body, ink: design.inkMuted, design: design)
        let wrap = VStackView(
            spacing: 0,
            insets: UIEdgeInsets(top: 13, left: design.metrics.gutter, bottom: 13, right: design.metrics.gutter),
            arrangedSubviews: [label]
        )
        wrap.isAccessibilityElement = true
        wrap.accessibilityLabel = words
        return wrap
    }

    private func makeBrowseRow(_ offer: AmuxAppCore.Offer, topInset: CGFloat) -> UIView {
        let labelText = FilesWords.browse(device)
        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: Self.tileSize)
        let icon = AmuxIconView(.folder, size: 20, fixed: true, tint: design.inkMuted.uiColor)
        iconSlot.addSubview(icon)
        icon.center(in: iconSlot)

        let titleLabel = AmuxLabel(labelText, role: .body, ink: design.ink, design: design)
        let chevron = AmuxIconView(.chevronRight, size: 14, tint: design.inkFaint.uiColor)
        let inner = HStackView(
            spacing: 14,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: design.metrics.gutter, bottom: 0, right: design.metrics.gutter),
            arrangedSubviews: [iconSlot, titleLabel, chevron]
        )
        inner.constrainMinSize(height: 56)

        let button = AmuxButton(
            identifier: "new-agent.folder.browse",
            label: labelText,
            style: .push,
            design: design,
            content: inner
        )
        button.isEnabled = offer.ready != nil
        button.onTap(owner: self) { vc in
            vc.phone.press(offer)
        }
        return VStackView(
            spacing: 0,
            insets: UIEdgeInsets(top: topInset, left: 0, bottom: 0, right: 0),
            arrangedSubviews: [button]
        )
    }

    private func makeRowRule(leading: CGFloat) -> UIView {
        let wrap = UIView()
        wrap.translatesAutoresizingMaskIntoConstraints = false
        let hairline = HairlineView(axis: .horizontal, design: design)
        wrap.addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: wrap.leadingAnchor, constant: leading),
            hairline.trailingAnchor.constraint(equalTo: wrap.trailingAnchor),
            hairline.topAnchor.constraint(equalTo: wrap.topAnchor),
            hairline.bottomAnchor.constraint(equalTo: wrap.bottomAnchor),
        ])
        return wrap
    }
}

private final class FolderPickerRowView: AmuxView, UIContextMenuInteractionDelegate {
    private static let tileSize: CGFloat = 30

    private let row: PlaceRow
    private let phone: PhoneDoing

    init(row: PlaceRow, browsed: Bool, phone: PhoneDoing, design: Design = .app) {
        self.row = row
        self.phone = phone
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        let folder = row.folder
        let accessible = traitCollection.preferredContentSizeCategory.isAccessibilityCategory

        let tileSlot = UIView()
        tileSlot.translatesAutoresizingMaskIntoConstraints = false
        tileSlot.constrainSize(width: Self.tileSize)
        let badge: UIView
        if browsed, folder.mark == nil {
            badge = AmuxIconView(.folder, size: 20, fixed: true, tint: design.inkMuted.uiColor)
        } else {
            badge = RepositoryTileUIView(
                repository: folder.mark,
                size: browsed ? 22 : Self.tileSize,
                design: design
            )
        }
        tileSlot.addSubview(badge)
        badge.center(in: tileSlot)

        let nameLabel = UILabel()
        nameLabel.translatesAutoresizingMaskIntoConstraints = false
        nameLabel.attributedText = LitText.attributed(folder.name, role: .body, design: design, traits: traitCollection)
        nameLabel.numberOfLines = accessible ? 3 : 1
        nameLabel.lineBreakMode = .byTruncatingMiddle

        var textViews: [UIView] = [nameLabel]
        if !browsed {
            let pathLabel = AmuxLabel(
                folder.shown,
                role: .caption,
                ink: design.inkMuted,
                lines: accessible ? 3 : 1,
                design: design
            )
            pathLabel.lineBreakMode = .byTruncatingHead
            textViews.append(pathLabel)
        }
        let textStack = VStackView(spacing: 1, arrangedSubviews: textViews)

        let content = HStackView(
            spacing: 14,
            alignment: .center,
            insets: UIEdgeInsets(
                top: 6,
                left: design.metrics.gutter,
                bottom: 6,
                right: browsed ? 0 : design.metrics.gutter
            ),
            arrangedSubviews: [tileSlot, textStack]
        )
        content.constrainMinSize(height: browsed ? 48 : 56)

        let mainButton = AmuxButton(
            identifier: "new-agent.folder.row",
            label: folder.path,
            style: .push,
            design: design,
            content: content
        )
        mainButton.isEnabled = row.press.ready != nil
        mainButton.accessibilityValue = folder.takes ? "takes" : "opens"
        mainButton.onTap(owner: self) { view in
            view.phone.press(view.row.press)
        }
        if row.letGo.shown || row.keep.shown || row.remove.shown {
            mainButton.addInteraction(UIContextMenuInteraction(delegate: self))
        }

        var rowViews: [UIView] = [mainButton]
        if browsed, row.lookIn.shown {
            let chevron = AmuxIconView(.chevronRight, size: 14, tint: design.inkFaint.uiColor)
            let chevronWrap = HStackView(
                spacing: 0,
                alignment: .center,
                insets: UIEdgeInsets(top: 0, left: 14, bottom: 0, right: design.metrics.gutter),
                arrangedSubviews: [UIView(), chevron]
            )
            let lookInButton = AmuxButton(
                identifier: "new-agent.folder.open",
                label: String(localized: "Look in \(folder.plainName)"),
                style: .control,
                design: design,
                content: chevronWrap
            )
            lookInButton.constrainMinSize(width: 52, height: 48)
            lookInButton.setContentHuggingPriority(.required, for: .horizontal)
            lookInButton.isEnabled = row.lookIn.ready != nil
            lookInButton.accessibilityValue = folder.path
            lookInButton.onTap(owner: self) { view in
                view.phone.press(view.row.lookIn)
            }
            rowViews.append(lookInButton)
        }

        let outer = HStackView(spacing: 0, alignment: .fill, arrangedSubviews: rowViews)
        addPinnedSubview(outer)
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
            guard let self else { return nil }
            var actions: [UIAction] = []
            if self.row.letGo.shown {
                let action = UIAction(
                    title: String(localized: "Remove from Repositories"),
                    image: AmuxIcon.pinOff.uiImage(size: 16)
                ) { [weak self] _ in
                    guard let self else { return }
                    self.phone.press(self.row.letGo)
                }
                action.accessibilityIdentifier = "new-agent.unpin"
                actions.append(action)
            }
            if self.row.keep.shown {
                actions.append(
                    UIAction(
                        title: String(localized: "Keep in Repositories"),
                        image: AmuxIcon.pin.uiImage(size: 16)
                    ) { [weak self] _ in
                        guard let self else { return }
                        self.phone.press(self.row.keep)
                    }
                )
            }
            if self.row.remove.shown {
                let action = UIAction(
                    title: String(localized: "Remove from Recent"),
                    image: AmuxIcon.x.uiImage(size: 16)
                ) { [weak self] _ in
                    guard let self else { return }
                    self.phone.press(self.row.remove)
                }
                action.accessibilityIdentifier = "new-agent.remove"
                actions.append(action)
            }
            return UIMenu(children: actions)
        }
    }
}

private final class FolderPickerHostCell: UICollectionViewCell {
    func setContent(_ view: UIView) {
        for subview in contentView.subviews { subview.removeFromSuperview() }
        contentView.addPinnedSubview(view)
    }
}
