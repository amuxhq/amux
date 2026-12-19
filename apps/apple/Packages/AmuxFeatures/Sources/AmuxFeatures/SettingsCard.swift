import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// What the agent offers to change, as the settings view lists it: the
/// models, the current model's efforts, the permissions and the modes, each
/// from the agent's catalogue with the current value marked. A pick is sent
/// at once and the mark moves when the agent reports the new value. Where the
/// view says a setting changes otherwise, the card shows the current value
/// and says how.
public final class SettingsCardView: AmuxView {
    private var settings: SettingsView
    private var provider: ProviderLabel?
    private let change: @MainActor (SettingChange) -> Void
    private let close: @MainActor () -> Void
    private var showOlder = false

    private let titleLabel: AmuxLabel
    private let closeButton: AmuxButton
    private let scrollView = UIScrollView()
    private let sectionsStack = VStackView(spacing: 16)

    public init(
        view: SettingsView,
        provider: ProviderLabel?,
        change: @escaping @MainActor (SettingChange) -> Void,
        close: @escaping @MainActor () -> Void,
        design: Design = .app
    ) {
        self.settings = view
        self.provider = provider
        self.change = change
        self.close = close
        self.titleLabel = AmuxLabel(
            String(localized: "Agent settings"), role: .bodyEmphasis, ink: design.ink, design: design)
        let xIcon = AmuxIconView(.x, size: 17, tint: design.inkMuted.uiColor)
        self.closeButton = AmuxButton(
            identifier: "chat.settings.close",
            label: String(localized: "Close"),
            style: .control,
            design: design,
            content: xIcon
        )
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        backgroundColor = .clear

        closeButton.onTap = close
        closeButton.constrainSize(width: 28, height: 28)

        let header = HStackView(
            spacing: 6,
            alignment: .center,
            arrangedSubviews: [titleLabel, UIView(), closeButton]
        )

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.showsVerticalScrollIndicator = false
        scrollView.showsHorizontalScrollIndicator = false
        scrollView.alwaysBounceVertical = false
        scrollView.addSubview(sectionsStack)
        NSLayoutConstraint.activate([
            sectionsStack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor),
            sectionsStack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor),
            sectionsStack.leadingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.leadingAnchor),
            sectionsStack.trailingAnchor.constraint(equalTo: scrollView.contentLayoutGuide.trailingAnchor),
            sectionsStack.widthAnchor.constraint(equalTo: scrollView.frameLayoutGuide.widthAnchor),
        ])

        let rootStack = VStackView(
            spacing: 12,
            insets: UIEdgeInsets(top: 16, left: 16, bottom: 16, right: 16),
            arrangedSubviews: [header, scrollView]
        )
        addPinnedSubview(rootStack)

        rebuild()
    }

    public func update(view: SettingsView, provider: ProviderLabel?) {
        guard self.settings != view || self.provider != provider else { return }
        self.settings = view
        self.provider = provider
        rebuild()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        rebuild()
    }

    private func rebuild() {
        for subview in sectionsStack.arrangedSubviews {
            sectionsStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        accessibilityIdentifier = "chat.settings"
        setAmuxReport("chat.settings", value: provider?.provider)

        if !settings.models.isEmpty { sectionsStack.addArrangedSubview(makeModelsSection()) }
        if !settings.efforts.isEmpty { sectionsStack.addArrangedSubview(makeEffortsSection()) }
        if !settings.permissions.isEmpty { sectionsStack.addArrangedSubview(makePermissionsSection()) }
        if !shownModes.isEmpty { sectionsStack.addArrangedSubview(makeModesSection()) }
    }

    // MARK: - Model

    private var picksModel: Bool { settings.changeable.model }
    private var newest: [ModelChoice] { settings.models.filter { !$0.older } }
    private var older: [ModelChoice] { settings.models.filter(\.older) }

    private func makeModelsSection() -> UIView {
        let stack = VStackView(spacing: 4)
        stack.addArrangedSubview(makeHeading(String(localized: "MODEL")))
        if picksModel {
            for (index, choice) in newest.enumerated() {
                if index > 0 { stack.addArrangedSubview(makeRule()) }
                stack.addArrangedSubview(makeModelRow(choice))
            }
            if !older.isEmpty {
                stack.addArrangedSubview(makeRule())
                stack.addArrangedSubview(makeOlderToggle())
                if showOlder {
                    for choice in older {
                        stack.addArrangedSubview(makeRule())
                        stack.addArrangedSubview(makeModelRow(choice))
                    }
                }
            }
        } else if let current = settings.models.first(where: { $0.current }) {
            stack.addArrangedSubview(makeFact(current.displayName, id: "chat.settings.model"))
        }
        return stack
    }

    private func makeModelRow(_ choice: ModelChoice) -> UIView {
        makeRadioRow(
            id: "chat.settings.model.\(choice.value)",
            title: choice.displayName,
            detail: choice.unlisted ? String(localized: "Reported by the agent") : choice.description,
            current: choice.current,
            warn: false
        ) { [weak self] in
            self?.change(.model(choice.value))
        }
    }

    private func makeOlderToggle() -> UIView {
        let chev = AmuxIconView(
            showOlder ? .chevronDown : .chevronRight, size: 15, tint: design.inkMuted.uiColor)
        let slot = UIView()
        slot.translatesAutoresizingMaskIntoConstraints = false
        slot.constrainSize(width: 20)
        slot.addSubview(chev)
        chev.center(in: slot)

        let label = AmuxLabel(String(localized: "Older models"), role: .body, ink: design.inkMuted, design: design)
        let row = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 9, left: 0, bottom: 9, right: 0),
            arrangedSubviews: [slot, label, UIView()]
        )
        row.constrainMinSize(height: 44)

        let button = AmuxButton(
            identifier: "chat.settings.older-models",
            label: String(localized: "Older models"),
            style: .control,
            design: design,
            content: row
        )
        button.accessibilityValue = showOlder ? "shown" : nil
        button.onTap = { [weak self] in
            guard let self else { return }
            self.showOlder.toggle()
            self.rebuild()
        }
        return button
    }

    // MARK: - Effort

    private var picksEffort: Bool { settings.changeable.effort && settings.efforts.count > 1 }

    private func makeEffortsSection() -> UIView {
        let stack = VStackView(spacing: 6)
        stack.addArrangedSubview(makeHeading(String(localized: "EFFORT")))
        if picksEffort {
            let axis = EffortAxisView(efforts: settings.efforts, design: design) { [weak self] value in
                self?.change(.effort(value))
            }
            stack.addArrangedSubview(axis)
        } else if let current = settings.efforts.first(where: { $0.current }) {
            stack.addArrangedSubview(makeFact(ChatWords.effort(current.value), id: "chat.settings.effort"))
        }
        return stack
    }

    // MARK: - Permissions

    private var pickablePermissions: [PermissionChoice] {
        settings.permissions.filter { $0.settable || $0.current }
    }

    private func makePermissionsSection() -> UIView {
        let stack = VStackView(spacing: 4)
        stack.addArrangedSubview(makeHeading(ChatWords.permissionsHeading(provider?.name)))
        if !settings.changeable.permission {
            if let current = settings.permissions.first(where: { $0.current }) {
                stack.addArrangedSubview(makeFact(ChatWords.permission(current), id: "chat.settings.mode"))
            }
        } else {
            for (index, choice) in pickablePermissions.enumerated() {
                if index > 0 { stack.addArrangedSubview(makeRule()) }
                stack.addArrangedSubview(makeRadioRow(
                    id: "chat.settings.mode.\(choice.value)",
                    title: ChatWords.permission(choice),
                    detail: ChatWords.permissionDetail(choice),
                    current: choice.current,
                    warn: choice.neverAsks
                ) { [weak self] in
                    self?.change(.permission(choice.value))
                })
            }
        }
        return stack
    }

    // MARK: - Modes

    private var shownModes: [ModeChoice] {
        settings.changeable.mode
            ? settings.modes.filter { !$0.unlisted || $0.current }
            : settings.modes.filter(\.current)
    }

    private func makeModesSection() -> UIView {
        let stack = VStackView(spacing: 4)
        stack.addArrangedSubview(makeHeading(String(localized: "MODE")))
        for (index, choice) in shownModes.enumerated() {
            if index > 0 { stack.addArrangedSubview(makeRule()) }
            stack.addArrangedSubview(makeRadioRow(
                id: "chat.settings.workmode.\(choice.value)",
                title: ChatWords.mode(choice),
                detail: choice.unlisted ? String(localized: "Reported by the agent") : "",
                current: choice.current,
                warn: false
            ) { [weak self] in
                if !choice.unlisted {
                    self?.change(.mode(choice.value))
                }
            })
        }
        return stack
    }

    // MARK: - Pieces

    private func makeRule() -> UIView {
        let wrapper = UIView()
        wrapper.translatesAutoresizingMaskIntoConstraints = false
        let line = HairlineView(axis: .horizontal, design: design)
        wrapper.addSubview(line)
        NSLayoutConstraint.activate([
            line.leadingAnchor.constraint(equalTo: wrapper.leadingAnchor, constant: 30),
            line.trailingAnchor.constraint(equalTo: wrapper.trailingAnchor),
            line.topAnchor.constraint(equalTo: wrapper.topAnchor),
            line.bottomAnchor.constraint(equalTo: wrapper.bottomAnchor),
        ])
        return wrapper
    }

    private func makeHeading(_ text: String) -> UIView {
        let label = AmuxLabel(text, role: .caption, ink: design.inkFaint, design: design)
        label.accessibilityTraits = [.header]
        return label
    }

    private func makeFact(_ text: String, id: String) -> UIView {
        let label = AmuxLabel(text, role: .mono, ink: design.ink, design: design)
        label.isAccessibilityElement = true
        label.accessibilityIdentifier = id
        label.accessibilityLabel = text
        return label
    }

    private func makeRadioRow(
        id: String,
        title: String,
        detail: String,
        current: Bool,
        warn: Bool,
        pick: @escaping @MainActor () -> Void
    ) -> UIView {
        let radio = RadioView(chosen: current, design: design)
        let radioSlot = UIView()
        radioSlot.translatesAutoresizingMaskIntoConstraints = false
        radioSlot.constrainSize(width: 20)
        radioSlot.addSubview(radio)
        radio.center(in: radioSlot)

        let titleLabel = AmuxLabel(
            title, role: .body, ink: warn ? design.removed : design.ink, lines: 0, design: design)
        var textViews: [UIView] = [titleLabel]
        if !detail.isEmpty, detail != title {
            let detailLabel = AmuxLabel(detail, role: .detail, ink: design.inkMuted, lines: 2, design: design)
            textViews.append(detailLabel)
        }
        let textStack = VStackView(spacing: 2, alignment: .leading, arrangedSubviews: textViews)

        let row = HStackView(
            spacing: 10,
            alignment: .center,
            insets: UIEdgeInsets(top: 9, left: 0, bottom: 9, right: 0),
            arrangedSubviews: [radioSlot, textStack]
        )
        row.constrainMinSize(height: 44)

        let button = AmuxButton(
            identifier: id,
            label: title,
            style: .control,
            design: design,
            content: row
        )
        if current {
            button.accessibilityTraits.insert(.selected)
        }
        button.accessibilityValue = current ? "current" : nil
        button.onTap = {
            if !current { pick() }
        }
        return button
    }
}

/// The current model's efforts as one segmented track, lowest first.
private final class EffortAxisView: AmuxView {
    private let pill = UIView()
    private let stack = HStackView(spacing: 0, alignment: .fill, distribution: .fillEqually)

    init(
        efforts: [EffortChoice],
        design: Design = .app,
        pick: @escaping @MainActor (String) -> Void
    ) {
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        pill.translatesAutoresizingMaskIntoConstraints = false
        pill.backgroundColor = design.sunken.uiColor
        pill.clipsToBounds = true
        addPinnedSubview(pill)
        pill.addPinnedSubview(stack, inset: 2)

        for effort in efforts {
            let title = ChatWords.effort(effort.value)
            let label = AmuxLabel(
                title, role: .caption,
                ink: effort.current ? design.ground : design.inkMuted,
                lines: 1, alignment: .center, design: design)
            label.adjustsFontSizeToFitWidth = true
            label.minimumScaleFactor = 0.7

            let stopPill = CapsuleView()
            stopPill.backgroundColor = effort.current ? design.ink.uiColor : .clear
            stopPill.addPinnedSubview(label, insets: UIEdgeInsets(top: 7, left: 5, bottom: 7, right: 5))

            let btn = AmuxButton(
                identifier: "chat.settings.effort.\(effort.value)",
                label: title,
                style: .control,
                design: design,
                content: stopPill
            )
            if effort.current {
                btn.accessibilityTraits.insert(.selected)
            }
            btn.accessibilityValue = effort.current ? "current" : nil
            let value = effort.value
            let isCurrent = effort.current
            btn.onTap = {
                if !isCurrent { pick(value) }
            }
            stack.addArrangedSubview(btn)
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        pill.layer.cornerRadius = pill.bounds.height / 2
    }

    private final class CapsuleView: UIView {
        override init(frame: CGRect) {
            super.init(frame: frame)
            translatesAutoresizingMaskIntoConstraints = false
            clipsToBounds = true
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

        override func layoutSubviews() {
            super.layoutSubviews()
            layer.cornerRadius = bounds.height / 2
        }
    }
}

/// Native UIKit sheet controller for agent settings (model, effort, permissions, mode).
public final class SettingsCardController: AmuxViewController, UISheetPresentationControllerDelegate {
    private let chat: ChatMirror
    private let id: ChatId
    private let phone: PhoneDoing
    private var cardView: SettingsCardView?

    public init(
        chat: ChatMirror,
        id: ChatId,
        phone: PhoneDoing,
        design: Design = .app
    ) {
        self.chat = chat
        self.id = id
        self.phone = phone
        super.init(design: design)
        modalPresentationStyle = .pageSheet
        if let sheet = sheetPresentationController {
            sheet.detents = [.medium(), .large()]
            sheet.prefersGrabberVisible = true
            sheet.preferredCornerRadius = design.metrics.floatRadius
            sheet.delegate = self
        }
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.raised.uiColor
        let initial = Self.makeSettings(from: chat)
        let cardView = SettingsCardView(
            view: initial.settings,
            provider: initial.provider,
            change: { [weak self] change in
                guard let self else { return }
                self.phone.act(.card(self.id, .set(change)))
            },
            close: { [weak self] in
                guard let self else { return }
                if let stopPicking = self.chat.parts.card?.stopPicking {
                    self.phone.press(stopPicking)
                } else {
                    self.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
                }
            },
            design: design
        )
        self.cardView = cardView
        view.addSubview(cardView)
        NSLayoutConstraint.activate([
            cardView.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            cardView.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            cardView.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            cardView.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
        ])
    }

    public override func updateProperties() {
        super.updateProperties()
        let next = Self.makeSettings(from: chat)
        cardView?.update(view: next.settings, provider: next.provider)
    }

    public override func applyAppearance() {
        super.applyAppearance()
        view.backgroundColor = design.raised.uiColor
    }

    public func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        if let stopPicking = chat.parts.card?.stopPicking {
            phone.press(stopPicking)
        }
    }

    private static func makeSettings(from chat: ChatMirror) -> (settings: SettingsView, provider: ProviderLabel?) {
        let runsOn = chat.parts.card?.runsOn
        let settings = SettingsView(
            models: runsOn?.models.map(\.choice) ?? [],
            efforts: runsOn?.efforts.map(\.choice) ?? [],
            permissions: runsOn?.permissions.map(\.choice) ?? [],
            modes: runsOn?.modes.map(\.choice) ?? [],
            changeable: Changeability(
                model: runsOn?.models.contains { $0.pick.ready != nil } ?? false,
                effort: runsOn?.efforts.contains { $0.pick.ready != nil } ?? false,
                permission: runsOn?.permissions.contains { $0.pick.ready != nil } ?? false,
                mode: runsOn?.modes.contains { $0.pick.ready != nil } ?? false),
            commands: [])
        let provider = chat.parts.agent.card.map { ProviderLabel(provider: $0.provider, name: $0.providerName) }
        return (settings, provider)
    }
}
