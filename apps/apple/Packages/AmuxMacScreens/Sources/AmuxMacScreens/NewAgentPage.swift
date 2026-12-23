import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import QuartzCore

/// An agent not started yet, as the chat it is about to be: an empty page
/// with the composer where every chat has it, and on a shelf tucked behind
/// the composer where the agent runs. Sending starts the agent and the page
/// becomes its chat.
///
/// There is one a profile, always there: what is written stays until it is
/// sent, whatever else is opened meanwhile. The core keeps all of it.
@MainActor
final class NewAgentPageView: MacView, NSPopoverDelegate {
    private static let shelfInset: CGFloat = 14
    private static let shelfHeight: CGFloat = 36
    private static let shelfTuck: CGFloat = 16

    private var page: NewAgentView
    private let pages: Parts<Pages>
    private let desk: DeskDoing

    private let fieldHandle = DraftFieldHandle()
    private let columnContainer = MacView()
    private var columnLeadingConstraint: NSLayoutConstraint!
    private var columnWidthConstraint: NSLayoutConstraint!

    private let headingLabel: MacLabel
    private let openingBox: OpeningView

    private let notesStack = MacVStackView(spacing: 6, alignment: .leading)
    private let notesHolder = NSView()

    private let shelfSurface = ShelfTopSurfaceView()
    private let placeChipButton: MacButton
    private let placeRepoTile = RepositoryTileView(repository: nil, size: 16)
    private let placeFolderBox = NSView()
    private let placeFolderIcon = MacIconView(.folder, size: 13, tint: Palette.nsTextTertiary)
    private let placeNameLabel = MacLabel("", size: .body, color: Palette.nsText, lines: 1)
    private let placeDeviceLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 1)
    private let workspaceButton: MacButton
    private let workspaceSwitch = MiniSwitchView(on: false)

    private let fieldView: NewAgentFieldView
    private let attachButton: AttachButtonView
    private let agentChipLabel = ChipLabelView()
    private let agentChipButton: MacButton
    private let permissionChipLabel = ChipLabelView()
    private let permissionMenuButton: MacMenuButton
    private let sendButton = RoundButtonView()
    private let composerFrame: ComposerFrameView

    private var placePopover: NSPopover?
    private var placePickerView: PlacePickerView?
    private var closingPlaceProgrammatically = false

    private var modelPopover: NSPopover?
    private var modelPickerView: ModelPickerView?
    private var closingModelProgrammatically = false
    private var lastHeadingFolder: String??
    private var lastNotesKey: String?

    init(page: NewAgentView, pages: Parts<Pages>, desk: DeskDoing) {
        self.page = page
        self.pages = pages
        self.desk = desk
        let heading = MacLabel("", size: .heading, color: Palette.nsText, lines: 0, alignment: .center)
        self.headingLabel = heading
        self.openingBox = OpeningView(heading: heading)

        // Place chip
        placeFolderBox.translatesAutoresizingMaskIntoConstraints = false
        placeFolderBox.constrainSize(width: 16, height: 16)
        placeFolderBox.addSubview(placeFolderIcon)
        placeFolderIcon.center(in: placeFolderBox)

        placeNameLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        placeDeviceLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let placeChevron = MacIconView(.chevronDown, size: 11, tint: Palette.nsTextTertiary)
        let placeRow = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [placeRepoTile, placeFolderBox, placeNameLabel, placeDeviceLabel, placeChevron]
        )
        self.placeChipButton = MacButton(label: "Choose a folder", cornerRadius: Radius.row, content: placeRow)

        // Workspace toggle
        let wsLabel = MacLabel("New workspace", size: .body, color: Palette.nsTextSecondary, lines: 1)
        let wsRow = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [workspaceSwitch, wsLabel]
        )
        self.workspaceButton = MacButton(label: "New workspace", cornerRadius: Radius.row, content: wsRow)

        // Composer field + controls
        self.fieldView = NewAgentFieldView(
            pages: pages,
            profile: page.profile,
            desk: desk,
            placeholder: "Ask anything",
            lines: 2...12,
            handle: fieldHandle
        )
        self.attachButton = AttachButtonView(field: fieldHandle, message: "Attach files to the first message")
        self.agentChipButton = MacButton(
            label: "Agent, model and effort",
            help: "Agent, model and effort",
            cornerRadius: Radius.row,
            content: agentChipLabel
        )
        self.permissionMenuButton = MacMenuButton(
            label: "Permission",
            cornerRadius: Radius.row,
            content: permissionChipLabel
        )

        let controlsSpacer = NSView()
        controlsSpacer.translatesAutoresizingMaskIntoConstraints = false
        controlsSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        controlsSpacer.constrainMinSize(width: 8)

        self.composerFrame = ComposerFrameView(
            field: fieldHandle,
            wordsView: fieldView,
            controls: [attachButton, controlsSpacer, agentChipButton, permissionMenuButton],
            actionView: sendButton
        )

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        buildLayout()
        wireCallbacks()
        registerForDraggedTypes([.fileURL])
        update(page: page)
    }

    isolated deinit {
        closePlacePopover(notifyCore: false)
        closeModelPopover(notifyCore: false)
    }

    private func buildLayout() {
        columnContainer.translatesAutoresizingMaskIntoConstraints = false
        addSubview(columnContainer)
        columnLeadingConstraint = columnContainer.leadingAnchor.constraint(equalTo: leadingAnchor)
        columnWidthConstraint = columnContainer.widthAnchor.constraint(equalToConstant: Metrics.reading)
        NSLayoutConstraint.activate([
            columnContainer.topAnchor.constraint(equalTo: topAnchor),
            columnContainer.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -18),
            columnLeadingConstraint,
            columnWidthConstraint,
        ])

        // Notes above shelf
        notesHolder.translatesAutoresizingMaskIntoConstraints = false
        notesHolder.addPinnedSubview(
            notesStack,
            insets: NSEdgeInsets(top: 0, left: Self.shelfInset + 8, bottom: 10, right: Self.shelfInset + 8)
        )

        // Shelf tucked behind composer
        placeChipButton.constrainSize(height: Metrics.control)
        workspaceButton.constrainSize(height: Metrics.control)
        workspaceButton.setContentHuggingPriority(.required, for: .horizontal)
        workspaceButton.setContentCompressionResistancePriority(.required, for: .horizontal)

        let shelfSpacer = NSView()
        shelfSpacer.translatesAutoresizingMaskIntoConstraints = false
        shelfSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let shelfRow = MacHStackView(
            spacing: 2,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 5, bottom: 0, right: 5),
            arrangedSubviews: [placeChipButton, workspaceButton, shelfSpacer]
        )
        shelfRow.constrainSize(height: Self.shelfHeight)

        shelfSurface.addSubview(shelfRow)
        NSLayoutConstraint.activate([
            shelfRow.topAnchor.constraint(equalTo: shelfSurface.topAnchor),
            shelfRow.leadingAnchor.constraint(equalTo: shelfSurface.leadingAnchor),
            shelfRow.trailingAnchor.constraint(equalTo: shelfSurface.trailingAnchor),
            shelfSurface.heightAnchor.constraint(equalToConstant: Self.shelfHeight + Self.shelfTuck),
        ])

        // Composer assembly: shelf behind composer, overlapping by shelfTuck
        let composerAssembly = MacView()
        composerAssembly.translatesAutoresizingMaskIntoConstraints = false
        composerAssembly.addSubview(shelfSurface)
        composerAssembly.addSubview(composerFrame)
        NSLayoutConstraint.activate([
            shelfSurface.topAnchor.constraint(equalTo: composerAssembly.topAnchor),
            shelfSurface.leadingAnchor.constraint(equalTo: composerAssembly.leadingAnchor, constant: Self.shelfInset),
            shelfSurface.trailingAnchor.constraint(equalTo: composerAssembly.trailingAnchor, constant: -Self.shelfInset),
            composerFrame.topAnchor.constraint(equalTo: shelfSurface.topAnchor, constant: Self.shelfHeight),
            composerFrame.leadingAnchor.constraint(equalTo: composerAssembly.leadingAnchor),
            composerFrame.trailingAnchor.constraint(equalTo: composerAssembly.trailingAnchor),
            composerFrame.bottomAnchor.constraint(equalTo: composerAssembly.bottomAnchor),
        ])

        columnContainer.addSubview(openingBox)
        columnContainer.addSubview(notesHolder)
        columnContainer.addSubview(composerAssembly)
        NSLayoutConstraint.activate([
            openingBox.topAnchor.constraint(equalTo: columnContainer.topAnchor),
            openingBox.leadingAnchor.constraint(equalTo: columnContainer.leadingAnchor),
            openingBox.trailingAnchor.constraint(equalTo: columnContainer.trailingAnchor),
            openingBox.bottomAnchor.constraint(equalTo: notesHolder.topAnchor),
            notesHolder.leadingAnchor.constraint(equalTo: columnContainer.leadingAnchor),
            notesHolder.trailingAnchor.constraint(equalTo: columnContainer.trailingAnchor),
            notesHolder.bottomAnchor.constraint(equalTo: composerAssembly.topAnchor),
            composerAssembly.leadingAnchor.constraint(equalTo: columnContainer.leadingAnchor),
            composerAssembly.trailingAnchor.constraint(equalTo: columnContainer.trailingAnchor),
            composerAssembly.bottomAnchor.constraint(equalTo: columnContainer.bottomAnchor),
        ])
    }

    private func wireCallbacks() {
        let dropFolder: @MainActor (URL) -> Bool = { [weak self] url in
            self?.start(in: url) ?? false
        }
        composerFrame.dropFolder = dropFolder
        fieldView.dropFolder = dropFolder
        fieldView.onFocusChanged = { [weak self] focused in
            self?.composerFrame.isFocused = focused
        }
        fieldView.onDroppingChanged = { [weak self] dropping in
            self?.composerFrame.isDroppingIn = dropping
        }

        placeChipButton.onClick = { [weak self] in
            guard let self else { return }
            let offer = self.page.chooseFolderAnywhere.shown
                ? self.page.chooseFolderAnywhere
                : self.page.chooseFolder
            self.desk.press(offer)
        }

        workspaceButton.onClick = { [weak self] in
            guard let self, let on = self.page.newWorkspace else { return }
            self.act(.newWorkspace(!on))
        }

        agentChipButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.page.turnPicker)
        }

        permissionMenuButton.buildMenu = { [weak self] in
            self?.buildPermissionMenu()
        }
    }

    override func layout() {
        let column = ChatColumn(room: bounds.width, card: false)
        if abs(columnLeadingConstraint.constant - column.x) > 0.5 {
            columnLeadingConstraint.constant = column.x
        }
        if abs(columnWidthConstraint.constant - column.width) > 0.5 {
            columnWidthConstraint.constant = column.width
        }
        super.layout()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil || !isSurfaceActive {
            closePlacePopover(notifyCore: false)
            closeModelPopover(notifyCore: false)
        } else {
            syncPlacePopover()
            syncModelPopover()
        }
    }

    override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        if !active || window == nil {
            closePlacePopover(notifyCore: false)
            closeModelPopover(notifyCore: false)
        } else {
            syncPlacePopover()
            syncModelPopover()
        }
    }

    // MARK: - Folder drop on page

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        Self.droppedFolder(from: sender) != nil ? .copy : []
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        guard let folder = Self.droppedFolder(from: sender) else { return false }
        return start(in: folder)
    }

    private static func droppedFolder(from sender: any NSDraggingInfo) -> URL? {
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        guard let urls = sender.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: options) as? [URL] else {
            return nil
        }
        return urls.first(where: \.hasDirectoryPath)
    }

    // MARK: - Update

    func update(page: NewAgentView) {
        self.page = page

        fieldView.update(profile: page.profile)
        updateHeading()
        updateShelf()
        updateControls()
        updateNotes()
        syncPlacePopover()
        syncModelPopover()
        needsLayout = true
    }

    private func act(_ act: NewAgentAct) {
        desk.act(.newAgent(page.profile, act))
    }

    private func start(in folder: URL) -> Bool {
        guard let mac = page.devices.first(where: \.here) else { return false }
        act(.inFolder(device: mac.device, path: folder.standardizedFileURL.path, inRepository: nil))
        return true
    }

    private var chosenDevice: DeviceChoice? { page.devices.first(where: \.chosen) }
    private var deviceName: String? { chosenDevice.map { $0.here ? "this Mac" : $0.name } }
    private var agent: AgentChoice? { page.agents.first(where: \.chosen) }
    private var settings: SettingsView? {
        guard let agent, agent.offered == .said else { return nil }
        return agent.settings
    }

    private func updateHeading() {
        let folderName = page.folder?.name
        guard lastHeadingFolder != .some(folderName) else { return }
        lastHeadingFolder = .some(folderName)
        let regular: [NSAttributedString.Key: Any] = [
            .font: Faces.ui(.heading, weight: .regular),
            .foregroundColor: Palette.nsText,
        ]
        if let folderName {
            let out = NSMutableAttributedString(string: "What should we build in ", attributes: regular)
            out.append(NSAttributedString(
                string: folderName,
                attributes: [
                    .font: Faces.ui(.heading, weight: .semibold),
                    .foregroundColor: Palette.nsText,
                ]
            ))
            out.append(NSAttributedString(string: "?", attributes: regular))
            headingLabel.attributedStringValue = out
        } else {
            headingLabel.attributedStringValue = NSAttributedString(string: "What should we build?", attributes: regular)
        }
    }

    private func updateShelf() {
        let offer = page.chooseFolderAnywhere.shown ? page.chooseFolderAnywhere : page.chooseFolder
        if let folder = page.folder {
            if let mark = folder.mark {
                placeRepoTile.isHidden = false
                placeRepoTile.update(repository: mark)
                placeFolderBox.isHidden = true
            } else {
                placeRepoTile.isHidden = true
                placeFolderBox.isHidden = false
                placeFolderIcon.iconSize = 13
                placeFolderIcon.tint = Palette.nsTextTertiary
            }
            placeNameLabel.stringValue = folder.name
            placeNameLabel.textColor = Palette.nsText
        } else {
            placeRepoTile.isHidden = true
            placeFolderBox.isHidden = false
            placeFolderIcon.iconSize = 14
            placeFolderIcon.tint = Palette.nsTextSecondary
            // With no device listed yet there is nothing to choose among.
            placeNameLabel.stringValue = page.devices.isEmpty ? "Loading…" : "Choose a folder"
            placeNameLabel.textColor = Palette.nsTextSecondary
        }

        if page.devices.count > 1, let device = chosenDevice {
            placeDeviceLabel.stringValue = "on \(device.name)"
            placeDeviceLabel.isHidden = false
        } else {
            placeDeviceLabel.isHidden = true
        }

        placeChipButton.isActive = page.folders != nil
        placeChipButton.isEnabled = offer.ready != nil
        placeChipButton.toolTip = offer.why.map(ChatWords.why)
            ?? page.folder.map { PlaceNames.path($0.path) }
            ?? "Choose a folder"

        if let on = page.newWorkspace {
            workspaceButton.isHidden = false
            workspaceSwitch.isOn = on
            workspaceButton.toolTip = on
                ? "The agent gets a new workspace: a git worktree on a new branch, so your checkout stays as it is"
                : "The agent works in the folder itself"
            workspaceButton.setAccessibilityValue(on ? "On" : "Off")
        } else {
            workspaceButton.isHidden = true
        }
    }

    private func updateControls() {
        let model = settings?.models.first(where: \.current)?.displayName
        let effort = settings?.changeable.effort == true
            ? settings?.efforts.first(where: \.current).map { ChatWords.effort($0.value) }
            : nil
        let name = agent?.name ?? "Agent"
        let glyph = agent.flatMap { ProviderMark.glyph($0.agent) }
        let text = glyph == nil ? [name, model].compactMap { $0 }.joined(separator: " · ") : model ?? name

        agentChipLabel.update(
            icon: glyph,
            text: text,
            detail: agent?.offered == .asking ? "Loading…" : (model == nil ? nil : effort),
            tint: Palette.nsText,
            menu: true
        )
        agentChipButton.isHidden = !page.turnPicker.shown
        agentChipButton.isEnabled = page.turnPicker.ready != nil
        agentChipButton.toolTip = page.turnPicker.why.map(ChatWords.why) ?? "Agent, model and effort"

        if let settings, agent != nil, settings.changeable.permission,
           let current = settings.permissions.first(where: \.current) ?? settings.permissions.first
        {
            permissionMenuButton.isHidden = false
            permissionChipLabel.update(
                icon: .icon(current.neverAsks ? .shieldAlert : .lock),
                text: ChatWords.permission(current),
                tint: current.neverAsks ? Palette.nsCaution : Palette.nsTextSecondary,
                menu: true
            )
            permissionMenuButton.toolTip = "Permission: \(ChatWords.permission(current))"
        } else {
            permissionMenuButton.isHidden = true
        }

        sendButton.update(
            face: .send,
            enabled: page.start.ready != nil,
            help: "Start on \(deviceName ?? "a device") (↩)"
        ) { [weak self] in
            guard let self else { return }
            self.fieldHandle.finish()
            self.desk.press(self.page.start)
        }
    }

    private func buildPermissionMenu() -> NSMenu? {
        guard let settings, let agent, settings.changeable.permission else { return nil }
        let menu = NSMenu()
        for choice in settings.permissions.filter(\.settable) {
            let detail = ChatWords.permissionDetail(choice)
            let title = detail.isEmpty
                ? ChatWords.permission(choice)
                : "\(ChatWords.permission(choice)) — \(detail)"
            let item = NSMenuItem(
                title: title,
                state: choice.current ? .on : .off
            ) { [weak self] in
                self?.act(.pick(agent: agent.agent, pick: .permission(choice.value)))
            }
            menu.addItem(item)
        }
        return menu.items.isEmpty ? nil : menu
    }

    private func updateNotes() {
        let key = [
            "\(page.putAway)", "\(String(describing: page.why))", "\(String(describing: page.unattached))",
            "\(page.gaveWay ?? "")", "\(String(describing: page.folderNotChanged))", "\(page.waiting)",
            "\(page.start)", "\(page.deviceGone)", "\(deviceName ?? "")",
            "\(agent?.name ?? "")", "\(String(describing: agent?.signedOut))", "\(String(describing: agent?.offered))",
            "\(String(describing: page.nameProblem))",
        ].joined(separator: "|")
        guard key != lastNotesKey else { return }
        lastNotesKey = key

        for subview in notesStack.arrangedSubviews {
            notesStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }

        if page.putAway.shown {
            let dismissableStack = MacVStackView(spacing: 6, alignment: .leading)
            if let why = page.why {
                let icon = MacIconView(.triangleAlert, size: 14, tint: Palette.nsFailure)
                let label = MacLabel(
                    NoticeWords.notStarted(why),
                    size: .meta,
                    color: Palette.nsFailure,
                    lines: 0,
                    selectable: true
                )
                let row = MacHStackView(spacing: 6, alignment: .top, arrangedSubviews: [icon, label])
                dismissableStack.addArrangedSubview(row)
                row.pinHorizontal(to: dismissableStack)
            }
            if let unattached = page.unattached {
                let lbl = MacLabel(Self.notAttached(unattached), size: .meta, color: Palette.nsTextSecondary, lines: 0)
                dismissableStack.addArrangedSubview(lbl)
                lbl.pinHorizontal(to: dismissableStack)
            }
            if let gaveWay = page.gaveWay {
                let lbl = MacLabel(
                    "\(gaveWay) isn’t offered there any more, so another agent is chosen.",
                    size: .meta,
                    color: Palette.nsTextSecondary,
                    lines: 0
                )
                dismissableStack.addArrangedSubview(lbl)
                lbl.pinHorizontal(to: dismissableStack)
            }
            if let notChanged = page.folderNotChanged {
                let lbl = MacLabel(
                    "The folder wasn’t changed: \(NoticeWords.whyNot(notChanged, device: deviceName))",
                    size: .meta,
                    color: Palette.nsTextSecondary,
                    lines: 0
                )
                dismissableStack.addArrangedSubview(lbl)
                lbl.pinHorizontal(to: dismissableStack)
            }

            if !dismissableStack.arrangedSubviews.isEmpty {
                let xIcon = MacIconView(.x, size: 11, tint: Palette.nsTextSecondary, optical: false)
                let xHolder = NSView()
                xHolder.translatesAutoresizingMaskIntoConstraints = false
                xHolder.addSubview(xIcon)
                xIcon.center(in: xHolder)
                let dismissBtn = MacButton(label: "Dismiss", help: "Dismiss", cornerRadius: Radius.tag, content: xHolder)
                dismissBtn.constrainSize(width: 20, height: 20)
                dismissBtn.isEnabled = page.putAway.ready != nil
                dismissBtn.onClick = { [weak self] in
                    guard let self else { return }
                    self.desk.press(self.page.putAway)
                }

                let spacer = NSView()
                spacer.translatesAutoresizingMaskIntoConstraints = false
                spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

                let row = MacHStackView(
                    spacing: 8,
                    alignment: .top,
                    arrangedSubviews: [dismissableStack, spacer, dismissBtn]
                )
                notesStack.addArrangedSubview(row)
                row.pinHorizontal(to: notesStack)
            }
        }

        if page.waiting > 0 {
            let text = page.waiting == 1
                ? "1 more agent that wasn’t started waits to come back here."
                : "\(page.waiting) more agents that weren’t started wait to come back here."
            addMetaNote(text)
        }

        if case .disabled(let why) = page.start,
           let words = Self.unstartable(why, on: deviceName ?? "the device")
        {
            addMetaNote(words)
        }

        if page.deviceGone {
            addMetaNote("The device it was to run on is no longer paired. Choose another.")
        }

        if let agent, let device = deviceName {
            if let hint = agent.signedOut {
                let raw = "\(agent.name) isn’t signed in on \(device). \(ChatWords.signInStepsThere(hint))"
                let lbl = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0)
                lbl.attributedStringValue = Self.attributedWithCode(raw)
                notesStack.addArrangedSubview(lbl)
                lbl.pinHorizontal(to: notesStack)
            } else if agent.offered == .unavailable {
                addMetaNote("Couldn’t get \(agent.name)’s options from \(device). It’ll start with the defaults there.")
            }
        }

        if let problem = page.nameProblem {
            addMetaNote(NoticeWords.nameProblem(problem))
        }

        notesHolder.isHidden = notesStack.arrangedSubviews.isEmpty
    }

    private func addMetaNote(_ text: String) {
        let lbl = MacLabel(text, size: .meta, color: Palette.nsTextSecondary, lines: 0)
        notesStack.addArrangedSubview(lbl)
        lbl.pinHorizontal(to: notesStack)
    }

    private static func attributedWithCode(_ text: String) -> NSAttributedString {
        let parts = text.components(separatedBy: "`")
        let plainAttrs: [NSAttributedString.Key: Any] = [
            .font: Faces.ui(.meta),
            .foregroundColor: Palette.nsTextSecondary,
        ]
        guard parts.count >= 3 else { return NSAttributedString(string: text, attributes: plainAttrs) }
        let codeAttrs: [NSAttributedString.Key: Any] = [
            .font: Faces.mono(.meta),
            .foregroundColor: Palette.nsTextSecondary,
        ]
        let out = NSMutableAttributedString()
        for (index, part) in parts.enumerated() {
            let unclosed = index == parts.count - 1 && index % 2 == 1
            if unclosed {
                out.append(NSAttributedString(string: "`" + part, attributes: plainAttrs))
            } else if index % 2 == 1 {
                out.append(NSAttributedString(string: part, attributes: codeAttrs))
            } else {
                out.append(NSAttributedString(string: part, attributes: plainAttrs))
            }
        }
        return out
    }

    // MARK: - Popovers

    private func syncPlacePopover() {
        guard let folders = page.folders else {
            closePlacePopover(notifyCore: false)
            return
        }
        if let popover = placePopover, popover.isShown {
            placePickerView?.update(folders: folders, profile: page.profile)
            if let picker = placePickerView {
                let size = picker.intrinsicContentSize
                if popover.contentSize != size {
                    popover.contentSize = size
                    popover.contentViewController?.preferredContentSize = size
                }
            }
            return
        }
        guard window != nil else { return }

        let picker = PlacePickerView(folders: folders, profile: page.profile, desk: desk)
        let controller = NSViewController()
        controller.view = picker
        let size = picker.intrinsicContentSize
        controller.preferredContentSize = size

        let popover = NSPopover()
        popover.behavior = .transient
        popover.animates = true
        popover.contentSize = size
        popover.contentViewController = controller
        popover.delegate = self
        self.placePickerView = picker
        self.placePopover = popover
        popover.show(relativeTo: placeChipButton.bounds, of: placeChipButton, preferredEdge: .minY)
    }

    private func closePlacePopover(notifyCore: Bool) {
        guard let popover = placePopover else { return }
        placePopover = nil
        placePickerView = nil
        if popover.isShown {
            closingPlaceProgrammatically = !notifyCore
            popover.close()
            closingPlaceProgrammatically = false
        }
    }

    private func syncModelPopover() {
        guard page.picking else {
            closeModelPopover(notifyCore: false)
            return
        }
        let device = deviceName ?? "this device"
        let providerItems = page.agents.map { choice in
            ModelPickerView.ProviderItem(
                provider: choice.agent,
                name: choice.name,
                glyph: ProviderMark.glyph(choice.agent),
                note: choice.signedOut == nil ? nil : "Not signed in on \(device)"
            )
        }
        if let popover = modelPopover, popover.isShown {
            modelPickerView?.update(providers: providerItems, provider: agent?.agent, settings: settings)
            if let picker = modelPickerView {
                let size = picker.intrinsicContentSize
                if popover.contentSize != size {
                    popover.contentSize = size
                    popover.contentViewController?.preferredContentSize = size
                }
            }
            return
        }
        guard window != nil else { return }

        let picker = ModelPickerView(
            providers: providerItems,
            provider: agent?.agent,
            settings: settings,
            preview: { [weak self] id in
                self?.page.agents.first(where: { $0.agent == id })?.settings
            },
            chooseProvider: { [weak self] id in
                guard let self, let choice = self.page.agents.first(where: { $0.agent == id }) else { return }
                self.desk.press(choice.pick)
            },
            chooseModel: { [weak self] target, value in
                guard let self else { return }
                let chosen = self.agent?.agent ?? ""
                self.act(.pick(agent: target ?? chosen, pick: .model(value)))
            },
            chooseEffort: { [weak self] target, value in
                guard let self else { return }
                let chosen = self.agent?.agent ?? ""
                self.act(.pick(agent: target ?? chosen, pick: .effort(value)))
            },
            choosePermission: { [weak self] target, value in
                guard let self else { return }
                let chosen = self.agent?.agent ?? ""
                self.act(.pick(agent: target ?? chosen, pick: .permission(value)))
            },
            chooseMode: { [weak self] target, value in
                guard let self else { return }
                let chosen = self.agent?.agent ?? ""
                self.act(.pick(agent: target ?? chosen, pick: .mode(value)))
            },
            onDismiss: { [weak self] in
                self?.modelPopover?.performClose(nil)
            }
        )
        let controller = NSViewController()
        controller.view = picker
        let size = picker.intrinsicContentSize
        controller.preferredContentSize = size

        let popover = NSPopover()
        popover.behavior = .transient
        popover.animates = true
        popover.contentSize = size
        popover.contentViewController = controller
        popover.delegate = self
        self.modelPickerView = picker
        self.modelPopover = popover
        popover.show(relativeTo: agentChipButton.bounds, of: agentChipButton, preferredEdge: .minY)
    }

    private func closeModelPopover(notifyCore: Bool) {
        guard let popover = modelPopover else { return }
        modelPopover = nil
        modelPickerView = nil
        if popover.isShown {
            closingModelProgrammatically = !notifyCore
            popover.close()
            closingModelProgrammatically = false
        }
    }

    func popoverWillClose(_ notification: Notification) {
        guard let closed = notification.object as? NSPopover else { return }
        if closed === placePopover {
            placeChipButton.ignorePressUnderWay()
            placePopover = nil
            placePickerView = nil
            if !closingPlaceProgrammatically, let close = page.folders?.close {
                desk.press(close)
            }
        } else if closed === modelPopover {
            agentChipButton.ignorePressUnderWay()
            modelPopover = nil
            modelPickerView = nil
            if !closingModelProgrammatically {
                desk.press(page.turnPicker)
            }
        }
    }

    /// Why nothing can start there, where the page does not say so already.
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

/// The page's opening words in the middle of what the composer leaves over
/// it, gone when a tall draft leaves them no room.
private final class OpeningView: MacView {
    private let heading: MacLabel

    init(heading: MacLabel) {
        self.heading = heading
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addSubview(heading)
        NSLayoutConstraint.activate([
            heading.centerYAnchor.constraint(equalTo: centerYAnchor),
            heading.leadingAnchor.constraint(equalTo: leadingAnchor),
            heading.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])
    }

    override func layout() {
        super.layout()
        heading.isHidden = bounds.height < heading.frame.height + 32
    }
}

/// Top-rounded shelf surface tucked behind the composer.
private final class ShelfTopSurfaceView: MacView {
    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.composer - 2
        layer?.cornerCurve = .continuous
        layer?.maskedCorners = [.layerMinXMinYCorner, .layerMaxXMinYCorner]
        layer?.borderWidth = 1
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsInset)
        layer?.borderColor = resolvedCGColor(Palette.nsLine)
    }
}

extension String {
    /// Only the first letter capitalised; `capitalized` does every word.
    var capitalizedFirst: String { prefix(1).uppercased() + dropFirst() }
}

/// A switch drawn small enough to sit among the chips: a track, filled in
/// ink when on, and its knob. The button around it does the switching.
final class MiniSwitchView: MacView {
    var isOn: Bool {
        didSet {
            if isOn != oldValue {
                updateAppearance(animated: window != nil)
            }
        }
    }

    private let knobLayer = CALayer()
    private static let trackWidth: CGFloat = 22
    private static let trackHeight: CGFloat = 13
    private static let knobSize: CGFloat = 9
    private static let inset: CGFloat = 2

    init(on: Bool = false) {
        self.isOn = on
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: Self.trackWidth, height: Self.trackHeight)
        setAccessibilityElement(false)

        layer?.cornerRadius = Self.trackHeight / 2
        knobLayer.cornerRadius = Self.knobSize / 2
        layer?.addSublayer(knobLayer)

        updateAppearance(animated: false)
    }

    override func layout() {
        super.layout()
        updateAppearance(animated: false)
    }

    override func applyAppearance() {
        super.applyAppearance()
        updateAppearance(animated: false)
    }

    private func updateAppearance(animated: Bool) {
        let shouldAnimate = animated && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        CATransaction.begin()
        CATransaction.setDisableActions(!shouldAnimate)
        if shouldAnimate {
            CATransaction.setAnimationDuration(0.15)
            CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(name: .easeInEaseOut))
        }
        layer?.backgroundColor = resolvedCGColor(isOn ? Palette.nsText : Palette.nsWell)
        layer?.borderColor = isOn ? nil : resolvedCGColor(Palette.nsEdge)
        layer?.borderWidth = isOn ? 0 : 1

        knobLayer.backgroundColor = resolvedCGColor(isOn ? Palette.nsContent : Palette.nsTextSecondary)
        let x = isOn ? (Self.trackWidth - Self.knobSize - Self.inset) : Self.inset
        knobLayer.frame = CGRect(x: x, y: Self.inset, width: Self.knobSize, height: Self.knobSize)
        CATransaction.commit()
    }
}
