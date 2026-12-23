import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// What the agent runs on, beside its composer: its model and effort in a
/// few words, and the permission or mode where they are not the agent's
/// usual ones. Pressed, it opens the unified multi-column flyover with
/// models, efforts, permissions and modes all together.
@MainActor
final class RunsOnChipView: MacView, NSPopoverDelegate {
    private var chatId: ChatId
    private var card: CardView
    private var provider: String
    private let desk: DeskDoing

    private let chipLabel = ChipLabelView()
    private let button: MacButton
    private var popover: NSPopover?
    private var pickerView: ModelPickerView?
    private var closingProgrammatically = false

    init(chatId: ChatId, card: CardView, provider: String, desk: DeskDoing) {
        self.chatId = chatId
        self.card = card
        self.provider = provider
        self.desk = desk
        self.button = MacButton(
            label: "Model, effort, permission and mode",
            help: "Model, effort, permission and mode",
            cornerRadius: Radius.row,
            content: chipLabel
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(button)
        setContentHuggingPriority(.required, for: .horizontal)
        setContentCompressionResistancePriority(.required, for: .horizontal)
        update(chatId: chatId, card: card, provider: provider)
    }

    isolated deinit {
        closePopover(notifyCore: false)
    }

    func update(chatId: ChatId, card: CardView, provider: String) {
        let switchedChat = self.chatId != chatId
        self.chatId = chatId
        self.card = card
        self.provider = provider
        if switchedChat {
            closePopover(notifyCore: false)
        }
        applyCard()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil || !isSurfaceActive {
            closePopover(notifyCore: false)
        } else {
            syncPopover()
        }
    }

    override func didChangeSurfaceActive(_ active: Bool) {
        super.didChangeSurfaceActive(active)
        if !active || window == nil {
            closePopover(notifyCore: false)
        } else {
            syncPopover()
        }
    }

    private func applyCard() {
        let runsOn = card.runsOn
        let settings = runsOn.settings
        guard let chip = ChatWords.chip(runsOn.controls)
            ?? (settings.shown ? (model: "", detail: "", unusual: []) : nil)
        else {
            isHidden = true
            closePopover(notifyCore: false)
            return
        }
        isHidden = false
        let glyph = ProviderMark.glyph(provider)
        let detail = ([chip.detail] + chip.unusual).filter { !$0.isEmpty }.joined(separator: " · ")
        let warning = runsOn.controls.permission.flatMap { $0.neverAsks ? ChatWords.permission($0) : nil }
        chipLabel.update(
            icon: glyph,
            text: chip.model.isEmpty ? nil : chip.model,
            detail: detail.isEmpty ? nil : detail,
            warning: warning,
            tint: Palette.nsText,
            menu: settings.shown
        )
        if settings.shown {
            button.isEnabled = settings.ready != nil
            button.hoverFill = Palette.nsHover
            button.pressedFill = Palette.nsPressed
            button.toolTip = settings.why.map(ChatWords.why) ?? "Model, effort, permission and mode"
            button.onClick = { [weak self] in
                guard let self else { return }
                self.desk.press(self.card.runsOn.settings)
            }
        } else {
            button.isEnabled = true
            button.hoverFill = nil
            button.pressedFill = nil
            button.toolTip = nil
            button.onClick = nil
        }
        syncPopover()
    }

    private func syncPopover() {
        let runsOn = card.runsOn
        guard runsOn.settings.shown, let picking = card.picking else {
            closePopover(notifyCore: false)
            return
        }
        let settingsView = Self.settingsView(from: runsOn)
        if let popover, popover.isShown {
            pickerView?.update(settings: settingsView)
            return
        }
        guard window != nil else { return }
        let currentChatId = chatId
        let desk = self.desk
        let picker = ModelPickerView(
            settings: settingsView,
            initialSetting: picking,
            chooseModel: { _, value in
                desk.act(.card(currentChatId, .set(.model(value))))
            },
            chooseEffort: { _, value in
                desk.act(.card(currentChatId, .set(.effort(value))))
            },
            choosePermission: { _, value in
                desk.act(.card(currentChatId, .set(.permission(value))))
            },
            chooseMode: { _, value in
                desk.act(.card(currentChatId, .set(.mode(value))))
            },
            onDismiss: { [weak self] in
                self?.popover?.performClose(nil)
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
        self.pickerView = picker
        self.popover = popover
        popover.show(relativeTo: bounds, of: self, preferredEdge: .minY)
    }

    private func closePopover(notifyCore: Bool) {
        guard let popover else { return }
        self.popover = nil
        self.pickerView = nil
        if popover.isShown {
            closingProgrammatically = !notifyCore
            popover.close()
            closingProgrammatically = false
        }
    }

    func popoverWillClose(_ notification: Notification) {
        button.ignorePressUnderWay()
        popover = nil
        pickerView = nil
        if !closingProgrammatically {
            desk.press(card.stopPicking)
        }
    }

    /// Adapts `RunsOn` into the `SettingsView` shape shared with `ModelPickerView`.
    private static func settingsView(from runsOn: RunsOn) -> SettingsView {
        SettingsView(
            models: runsOn.models.map(\.choice),
            efforts: runsOn.efforts.map(\.choice),
            permissions: runsOn.permissions.map(\.choice),
            modes: runsOn.modes.map(\.choice),
            changeable: Changeability(
                model: runsOn.models.contains { $0.pick.ready != nil },
                effort: runsOn.efforts.contains { $0.pick.ready != nil }
                    || runsOn.models.contains { !$0.choice.efforts.isEmpty && $0.pick.ready != nil },
                permission: runsOn.permissions.contains { $0.pick.ready != nil },
                mode: runsOn.modes.contains { $0.pick.ready != nil }
            ),
            commands: []
        )
    }
}
