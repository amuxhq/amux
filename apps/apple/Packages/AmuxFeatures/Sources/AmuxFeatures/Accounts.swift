import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

extension ProfileLine {
    /// Whether this profile is signed in to an account.
    var isSignedIn: Bool { standing != .noAccount && standing != .signedOut }

    /// Whether this profile belongs to a named account (signed in or remembered).
    var isNamed: Bool { standing != .noAccount }

    /// How the account is named on screen.
    var displayName: String {
        if !name.isEmpty { return name }
        if !email.isEmpty { return email }
        return label
    }

    var pictureURL: URL? {
        pictureUrl.isEmpty ? nil : URL(string: pictureUrl)
    }

    /// The second line under the account's name: what this phone actually knows.
    var subtitleLine: String {
        if !isSignedIn { return String(localized: "Signed out") }
        if standing == .signInAgain { return String(localized: "Sign in again") }
        if let devices = seen?.devices, devices > 0 {
            return devices == 1 ? String(localized: "1 device") : String(localized: "\(devices) devices")
        }
        return email
    }

    /// Whether the relay carries this account's hosts, in two words.
    var proSummary: String {
        let pro = standing == .pro || (standing != .free && seen?.pro == true)
        return pro ? String(localized: "Subscribed") : String(localized: "Not subscribed")
    }
}

/// You: the accounts this phone knows, what the one on screen has, and the
/// things that belong to the phone rather than to any account.
///
/// One page rather than a list of screens. Appearance is a control on its own
/// row instead of a value behind a page, support sits with reporting because
/// "something is wrong" is one intent with two exits, and an account's own
/// actions sit under the list of accounts because they are that list's
/// selected row continued.
public final class YouScreenController: AmuxViewController {
    private static let supportURL = URL(string: "https://amux.sh/support")!
    private static let cloudHost = "amux.sh"

    /// Only what the page draws: any change to it builds every row again,
    /// which loses VoiceOver's place, so nothing the page does not show may
    /// set it off.
    private struct Snapshot: Equatable {
        let accounts: AccountsView?
        let account: AmuxAppCore.AccountView?
        let settings: SettingsPage?
        let appearance: AppearanceView?
        let notifications: NotificationsView?
        let export: ExportView?
    }

    private let mirror: PhoneMirror
    private let phone: PhoneDoing
    private let close: @MainActor () -> Void

    private let scrollView = UIScrollView()
    private let contentStack = VStackView(spacing: 18)
    private let accountListSlot = UIView()
    private let selectedAccountSlot = UIView()
    private let phoneSlot = UIView()
    private let helpSlot = UIView()
    private let placeholder: PagePlaceholderView
    private var lastSnapshot: Snapshot?

    private struct PhoneStructure: Equatable {
        let hasAppearance: Bool
        let hasLines: Bool
        let hasNotifications: Bool
        let deviceName: String
        let deviceFingerprint: String
        let accessible: Bool
    }
    private var lastPhoneStructure: PhoneStructure?
    private var appearanceRowView: UIView?
    private var appearanceButtons: [AmuxAppCore.Appearance: (button: AmuxButton, pill: UIView, label: AmuxLabel)] = [:]
    private var currentAppearance: AppearanceView?
    private var telemetrySwitch: UISwitch?
    private var autoReportsSwitch: UISwitch?
    private var telemetryFlip: AmuxAppCore.Offer = .hidden
    private var autoReportsFlip: AmuxAppCore.Offer = .hidden
    private var notificationsButton: AmuxButton?
    private var notificationsField: SettingsFieldRow?
    private var notificationsOffer: AmuxAppCore.Offer = .hidden

    private var lastAccountsSlice: (accounts: AccountsView, account: AmuxAppCore.AccountView?)?
    private var lastSelectedAccount: ProfileLine?
    private var lastExport: ExportView?
    private var hasRenderedHelp = false

    public init(
        mirror: PhoneMirror,
        phone: PhoneDoing,
        close: @escaping @MainActor () -> Void = {},
        design: Design = .app
    ) {
        self.mirror = mirror
        self.phone = phone
        self.close = close
        self.placeholder = PagePlaceholderView(
            .waiting(String(localized: "Loading settings")),
            identifier: "settings",
            design: design
        )
        super.init(design: design)
        navigationItem.title = String(localized: "Settings")
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.rightBarButtonItem = makeNavIconButton(
            icon: .x,
            identifier: "you.close",
            label: String(localized: "Close"),
            design: design
        ) { [weak self] in
            self?.close()
        }
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        let ground = GroundView(design: design)
        view.addPinnedSubview(ground)

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.alwaysBounceVertical = true
        view.addPinnedSubview(scrollView)
        setContentScrollView(scrollView, for: [.top, .bottom])

        scrollView.addSubview(contentStack)
        accountListSlot.isHidden = true
        selectedAccountSlot.isHidden = true
        phoneSlot.isHidden = true
        helpSlot.isHidden = true
        contentStack.addArrangedSubview(accountListSlot)
        contentStack.addArrangedSubview(selectedAccountSlot)
        contentStack.addArrangedSubview(phoneSlot)
        contentStack.addArrangedSubview(helpSlot)
        NSLayoutConstraint.activate([
            contentStack.topAnchor.constraint(equalTo: scrollView.contentLayoutGuide.topAnchor, constant: 8),
            contentStack.bottomAnchor.constraint(equalTo: scrollView.contentLayoutGuide.bottomAnchor, constant: -34),
            contentStack.leadingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.leadingAnchor, constant: design.metrics.gutter),
            contentStack.trailingAnchor.constraint(
                equalTo: scrollView.contentLayoutGuide.trailingAnchor, constant: -design.metrics.gutter),
            contentStack.widthAnchor.constraint(
                equalTo: scrollView.frameLayoutGuide.widthAnchor, constant: -(design.metrics.gutter * 2)),
        ])

        view.addPinnedSubview(placeholder)
        view.isAccessibilityElement = false
        setNeedsUpdateProperties()
    }

    public override func applyAppearance() {
        super.applyAppearance()
        lastAccountsSlice = nil
        lastSelectedAccount = nil
        lastPhoneStructure = nil
        hasRenderedHelp = false
        if isViewLoaded, let lastSnapshot, let accounts = lastSnapshot.accounts {
            render(lastSnapshot, accounts: accounts)
        }
    }

    public override func updateProperties() {
        super.updateProperties()
        let pages = mirror.shared.pages
        let snapshot = Snapshot(
            accounts: pages.accounts,
            account: pages.account,
            settings: pages.settings,
            appearance: pages.appearance,
            notifications: pages.notifications,
            export: pages.export
        )
        guard let accounts = snapshot.accounts else {
            lastSnapshot = snapshot
            placeholder.isHidden = false
            scrollView.isHidden = true
            view.accessibilityIdentifier = "settings"
            view.accessibilityValue = "loading"
            view.setAmuxReport("settings", value: "loading")
            return
        }
        placeholder.isHidden = true
        scrollView.isHidden = false
        guard snapshot != lastSnapshot else { return }
        lastSnapshot = snapshot
        render(snapshot, accounts: accounts)
    }

    /// Presents a native `UIActivityViewController` for sharing an exported
    /// diagnostics dump from this screen.
    public func presentExportShareSheet(items: [Any], sourceView: UIView? = nil) {
        let controller = UIActivityViewController(activityItems: items, applicationActivities: nil)
        if let popover = controller.popoverPresentationController {
            popover.sourceView = sourceView ?? view
            popover.sourceRect = sourceView?.bounds ?? CGRect(
                x: view.bounds.midX, y: view.bounds.midY, width: 1, height: 1)
        }
        present(controller, animated: !AmuxEnvironment.current.motionDisabled)
    }

    // MARK: - Rendering

    private func replaceSlot(_ slot: UIView, with child: UIView?) {
        for subview in slot.subviews { subview.removeFromSuperview() }
        if let child {
            slot.isHidden = false
            slot.addPinnedSubview(child)
        } else {
            slot.isHidden = true
        }
    }

    private func render(_ snapshot: Snapshot, accounts: AccountsView) {
        let namedAccounts = accounts.accounts.filter(\.isNamed)
        let selectedAccount = namedAccounts.first(where: \.inFront)
        let reportValue = selectedAccount?.email ?? "none"
        view.accessibilityIdentifier = "you"
        view.accessibilityValue = reportValue
        view.setAmuxReport("you", value: reportValue)

        let accountsChanged = lastAccountsSlice.map {
            $0.accounts != accounts || $0.account != snapshot.account
        } ?? true
        if accountsChanged {
            lastAccountsSlice = (accounts, snapshot.account)
            replaceSlot(
                accountListSlot,
                with: makeAccountListSection(
                    accounts: accounts,
                    namedAccounts: namedAccounts,
                    account: snapshot.account
                )
            )
        }

        if selectedAccount != lastSelectedAccount || selectedAccountSlot.isHidden != (selectedAccount == nil) {
            lastSelectedAccount = selectedAccount
            replaceSlot(selectedAccountSlot, with: selectedAccount.map { makeAccountSection($0) })
        }

        if snapshot.appearance != nil || snapshot.settings != nil || snapshot.notifications != nil {
            phoneSlot.isHidden = false
            updatePhoneSection(
                appearance: snapshot.appearance,
                settings: snapshot.settings,
                notifications: snapshot.notifications
            )
        } else {
            lastPhoneStructure = nil
            replaceSlot(phoneSlot, with: nil)
        }

        if !hasRenderedHelp || snapshot.export != lastExport {
            hasRenderedHelp = true
            lastExport = snapshot.export
            replaceSlot(helpSlot, with: makeHelpSection(export: snapshot.export))
        }
    }

    // MARK: - Accounts section

    private func makeAccountListSection(
        accounts: AccountsView,
        namedAccounts: [ProfileLine],
        account: AmuxAppCore.AccountView?
    ) -> UIView {
        let head = SectionHeadView(title: String(localized: "Accounts"), design: design)
        let rows = VStackView(spacing: 0)

        for line in namedAccounts {
            let row = AccountRowView(line: line, phone: phone, design: design)
            rows.addArrangedSubview(row)
            rows.addArrangedSubview(makeRule(inset: 14))
        }

        let adding = accounts.accounts.contains { $0.standing == .noAccount && $0.signingIn }
            || (account?.signingIn != nil && !namedAccounts.contains(where: \.signingIn))

        if adding {
            rows.addArrangedSubview(makeSigningInRow(namedAccounts.isEmpty ? "you.signIn" : "you.add"))
        } else if namedAccounts.isEmpty {
            rows.addArrangedSubview(makeSignInRow(accounts: accounts))
        } else if accounts.add.shown {
            rows.addArrangedSubview(makeAddAccountRow(offer: accounts.add))
        }

        var views: [UIView] = [head, rows]
        if namedAccounts.isEmpty {
            let caption = AmuxLabel(
                String(
                    localized:
                        "With an account, this phone can reach your devices through the relay, and a subscription bought on \(Self.cloudHost) carries over."
                ),
                role: .caption,
                ink: design.inkFaint,
                design: design
            )
            caption.accessibilityIdentifier = "you.signIn.caption"
            views.append(VStackView(
                spacing: 0,
                insets: UIEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
                arrangedSubviews: [caption]
            ))
        }
        return VStackView(spacing: 8, arrangedSubviews: views)
    }

    private func makeSignInRow(accounts: AccountsView) -> UIView {
        let offer = firstSignInOffer(accounts: accounts)
        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: 30)
        let icon = AmuxIconView(.circleUser, size: 23, tint: design.accent.uiColor)
        iconSlot.addSubview(icon)
        icon.center(in: iconSlot)

        let label = AmuxLabel(String(localized: "Sign In"), role: .body, ink: design.accent, design: design)
        let inner = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 13, left: 14, bottom: 13, right: 14),
            arrangedSubviews: [iconSlot, label, UIView()]
        )
        inner.constrainMinSize(height: 44)

        let button = AmuxButton(
            identifier: "you.signIn",
            label: String(localized: "Sign In"),
            style: .row(),
            design: design,
            content: inner
        )
        button.isEnabled = offer.ready != nil
        button.onTap(owner: self) { vc in
            vc.phone.press(offer)
        }
        return button
    }

    private func makeAddAccountRow(offer: AmuxAppCore.Offer) -> UIView {
        let iconSlot = UIView()
        iconSlot.translatesAutoresizingMaskIntoConstraints = false
        iconSlot.constrainSize(width: 30)
        let icon = AmuxIconView(.plus, size: 18, tint: design.accent.uiColor)
        iconSlot.addSubview(icon)
        icon.center(in: iconSlot)

        let label = AmuxLabel(String(localized: "Add Account"), role: .body, ink: design.accent, design: design)
        let inner = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 13, left: 14, bottom: 13, right: 14),
            arrangedSubviews: [iconSlot, label, UIView()]
        )
        inner.constrainMinSize(height: 44)

        let button = AmuxButton(
            identifier: "you.add",
            label: String(localized: "Add Account"),
            style: .row(),
            design: design,
            content: inner
        )
        button.isEnabled = offer.ready != nil
        button.onTap(owner: self) { vc in
            vc.phone.press(offer)
        }
        return button
    }

    private func firstSignInOffer(accounts: AccountsView) -> AmuxAppCore.Offer {
        if let front = accounts.accounts.first(where: { $0.inFront && $0.signIn.shown }) {
            return front.signIn
        }
        if let unbound = accounts.accounts.first(where: { $0.standing == .noAccount && $0.signIn.shown }) {
            return unbound.signIn
        }
        return accounts.add
    }

    private func makeSigningInRow(_ identifier: String) -> UIView {
        let markSlot = UIView()
        markSlot.translatesAutoresizingMaskIntoConstraints = false
        markSlot.constrainSize(width: 30)
        let mark = StateMarkView(state: .working, design: design)
        markSlot.addSubview(mark)
        mark.center(in: markSlot)

        let label = AmuxLabel(SigningIn.title, role: .body, ink: design.ink, design: design)
        let row = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 13, left: 14, bottom: 13, right: 14),
            arrangedSubviews: [markSlot, label, UIView()]
        )
        row.constrainMinSize(height: 44)
        row.isAccessibilityElement = true
        row.accessibilityIdentifier = identifier
        row.accessibilityLabel = SigningIn.title
        row.accessibilityValue = "signing in"
        row.accessibilityTraits = [.notEnabled]
        return row
    }

    // MARK: - Selected account section

    private func makeAccountSection(_ line: ProfileLine) -> UIView {
        let head = SectionHeadView(title: line.displayName, design: design)
        let rows = VStackView(spacing: 0)
        rows.addArrangedSubview(
            makePushRow(String(localized: "Pro"), value: line.proSummary, id: "subscription") { [weak self] in
                self?.phone.send(.open(.pro))
            }
        )
        if line.signOut.shown {
            rows.addArrangedSubview(makeRule(inset: 0))
            rows.addArrangedSubview(
                makeActionRow(
                    String(localized: "Sign Out"),
                    id: "signOut",
                    enabled: line.signOut.ready != nil
                ) { [weak self] in
                    self?.phone.press(line.signOut)
                }
            )
        }
        if line.remove.shown {
            rows.addArrangedSubview(makeRule(inset: 0))
            rows.addArrangedSubview(
                makeActionRow(
                    String(localized: "Remove from This Phone"),
                    id: "remove",
                    enabled: line.remove.ready != nil
                ) { [weak self] in
                    self?.phone.press(line.remove)
                }
            )
        }
        if line.delete.shown {
            rows.addArrangedSubview(makeRule(inset: 0))
            rows.addArrangedSubview(
                makeActionRow(
                    String(localized: "Delete Account"),
                    id: "delete",
                    danger: true,
                    enabled: line.delete.ready != nil
                ) { [weak self] in
                    self?.phone.press(line.delete)
                }
            )
        }
        return VStackView(spacing: 8, arrangedSubviews: [head, rows])
    }

    // MARK: - This phone section

    private func updatePhoneSection(
        appearance: AppearanceView?,
        settings: SettingsPage?,
        notifications: NotificationsView?
    ) {
        let lines = settings?.settings
        let deviceName = lines?.name.words.text ?? ""
        let deviceFingerprint = settings?.deviceFingerprint ?? ""
        let structure = PhoneStructure(
            hasAppearance: appearance != nil,
            hasLines: lines != nil,
            hasNotifications: notifications != nil,
            deviceName: deviceName,
            deviceFingerprint: deviceFingerprint,
            accessible: traitCollection.preferredContentSizeCategory.isAccessibilityCategory
        )

        if structure != lastPhoneStructure {
            lastPhoneStructure = structure
            appearanceRowView = nil
            appearanceButtons.removeAll()
            telemetrySwitch = nil
            autoReportsSwitch = nil
            notificationsButton = nil
            notificationsField = nil

            let head = SectionHeadView(title: String(localized: "This phone"), design: design)
            let rows = VStackView(spacing: 0)

            if let appearance {
                let row = makeAppearanceRow(appearance)
                appearanceRowView = row
                rows.addArrangedSubview(row)
            }
            if let lines {
                if appearance != nil { rows.addArrangedSubview(makeRule(inset: 14)) }
                let (telemetryRow, telemetryToggle) = makeSwitchRow(
                    title: String(localized: "Share Usage"),
                    caption: String(localized: "Counts and choices. Never your chats, code, or file names."),
                    spoken: String(localized: "Share Usage, Counts and choices. Never your chats, code, or file names."),
                    line: lines.telemetry,
                    id: "you.shareUsage"
                ) { [weak self] in
                    guard let self else { return }
                    self.phone.press(self.telemetryFlip)
                }
                telemetrySwitch = telemetryToggle
                rows.addArrangedSubview(telemetryRow)
                rows.addArrangedSubview(makeRule(inset: 14))
                let (reportsRow, reportsToggle) = makeSwitchRow(
                    title: String(localized: "Send Automatic Reports"),
                    caption: String(
                        localized: "When amux catches its own bug or quits. Never your chats, code, or file names."),
                    spoken: String(
                        localized:
                            "Send Automatic Reports, When amux catches its own bug or quits. Never your chats, code, or file names."
                    ),
                    line: lines.autoReports,
                    id: "you.autoReports"
                ) { [weak self] in
                    guard let self else { return }
                    self.phone.press(self.autoReportsFlip)
                }
                autoReportsSwitch = reportsToggle
                rows.addArrangedSubview(reportsRow)
            }
            if let notifications {
                if appearance != nil || lines != nil { rows.addArrangedSubview(makeRule(inset: 14)) }
                let value = notifications.notifying == .allowed ? String(localized: "On") : String(localized: "Off")
                let field = SettingsFieldRow(label: String(localized: "Notifications"), value: value, design: design)
                let button = AmuxButton(
                    identifier: "you.notifications",
                    label: String(localized: "Notifications"),
                    style: .push,
                    design: design,
                    content: field
                )
                button.accessibilityValue = value
                button.onTap = { [weak self] in
                    guard let self, self.notificationsOffer.ready != nil else { return }
                    self.phone.press(self.notificationsOffer)
                }
                notificationsField = field
                notificationsButton = button
                rows.addArrangedSubview(button)
            }
            if !deviceName.isEmpty {
                rows.addArrangedSubview(makeRule(inset: 14))
                let nameRow = SettingsFieldRow(
                    label: String(localized: "Name"),
                    value: deviceName,
                    chevron: false,
                    design: design
                )
                nameRow.isAccessibilityElement = true
                nameRow.accessibilityIdentifier = "you.name"
                nameRow.accessibilityLabel = String(localized: "Name")
                nameRow.accessibilityValue = deviceName
                rows.addArrangedSubview(nameRow)
            }
            if !deviceFingerprint.isEmpty {
                rows.addArrangedSubview(makeRule(inset: 14))
                rows.addArrangedSubview(makeFingerprintRow(deviceFingerprint))
            }

            replaceSlot(phoneSlot, with: VStackView(spacing: 8, arrangedSubviews: [head, rows]))
        }

        // Update dynamic controls in place without detaching switches or buttons.
        if let appearance {
            currentAppearance = appearance
            let key = Self.appearanceKey(appearance.wearing)
            appearanceRowView?.accessibilityValue = key
            appearanceRowView?.setAmuxReport("you.appearance", value: key)
            for (wanted, entry) in appearanceButtons {
                let chosen = appearance.wearing == wanted
                entry.label.ink = chosen ? design.ground : design.inkMuted
                entry.pill.backgroundColor = chosen ? design.ink.uiColor : .clear
                entry.button.accessibilityValue = chosen ? "chosen" : "not chosen"
                if chosen {
                    entry.button.accessibilityTraits.insert(.selected)
                } else {
                    entry.button.accessibilityTraits.remove(.selected)
                }
            }
        }
        if let lines {
            telemetryFlip = lines.telemetry.flip
            if let toggle = telemetrySwitch {
                if toggle.isOn != lines.telemetry.on {
                    toggle.setOn(lines.telemetry.on, animated: !AmuxEnvironment.current.motionDisabled)
                }
                toggle.isEnabled = lines.telemetry.flip.ready != nil
            }
            autoReportsFlip = lines.autoReports.flip
            if let toggle = autoReportsSwitch {
                if toggle.isOn != lines.autoReports.on {
                    toggle.setOn(lines.autoReports.on, animated: !AmuxEnvironment.current.motionDisabled)
                }
                toggle.isEnabled = lines.autoReports.flip.ready != nil
            }
        }
        if let notifications {
            notificationsOffer = notifications.turnOn
            let value = notifications.notifying == .allowed ? String(localized: "On") : String(localized: "Off")
            notificationsField?.updateValue(value)
            notificationsButton?.accessibilityValue = value
        }
    }

    private func makeAppearanceRow(_ appearance: AppearanceView) -> UIView {
        let accessible = traitCollection.preferredContentSizeCategory.isAccessibilityCategory
        let label = AmuxLabel(String(localized: "Appearance"), role: .body, ink: design.ink, design: design)
        label.setContentCompressionResistancePriority(.required, for: .horizontal)

        let buttons: [UIView] = [
            makeAppearanceButton(String(localized: "Light"), .light, in: appearance),
            makeAppearanceButton(String(localized: "Dark"), .dark, in: appearance),
            makeAppearanceButton(String(localized: "System"), .system, in: appearance),
        ]

        let container: UIView
        if accessible {
            let buttonStack = VStackView(spacing: 4, alignment: .leading, arrangedSubviews: buttons)
            container = VStackView(
                spacing: 8,
                alignment: .leading,
                insets: UIEdgeInsets(top: 9, left: 14, bottom: 9, right: 14),
                arrangedSubviews: [label, buttonStack]
            )
        } else {
            let pill = UIView()
            pill.translatesAutoresizingMaskIntoConstraints = false
            pill.backgroundColor = design.sunken.uiColor
            pill.layer.cornerRadius = 16
            pill.layer.cornerCurve = .continuous
            let choicesRow = HStackView(spacing: 0, alignment: .center, arrangedSubviews: buttons)
            pill.addPinnedSubview(choicesRow, inset: 2)

            let spacer = UIView()
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
            container = HStackView(
                spacing: 12,
                alignment: .center,
                insets: UIEdgeInsets(top: 9, left: 14, bottom: 9, right: 14),
                arrangedSubviews: [label, spacer, pill]
            )
        }

        let key = Self.appearanceKey(appearance.wearing)
        container.isAccessibilityElement = false
        container.accessibilityIdentifier = "you.appearance"
        container.accessibilityValue = key
        container.setAmuxReport("you.appearance", value: key)
        return container
    }

    private func makeAppearanceButton(
        _ title: String, _ wanted: AmuxAppCore.Appearance, in view: AppearanceView
    ) -> UIView {
        let chosen = view.wearing == wanted
        let label = AmuxLabel(
            title,
            role: .caption,
            ink: chosen ? design.ground : design.inkMuted,
            lines: 1,
            alignment: .center,
            design: design
        )
        let pill = UIView()
        pill.translatesAutoresizingMaskIntoConstraints = false
        pill.backgroundColor = chosen ? design.ink.uiColor : .clear
        pill.layer.cornerRadius = 13
        pill.layer.cornerCurve = .continuous
        pill.addPinnedSubview(label, insets: UIEdgeInsets(top: 6, left: 10, bottom: 6, right: 10))

        let button = AmuxButton(
            identifier: "you.appearance.\(Self.appearanceKey(wanted))",
            label: title,
            style: .control,
            design: design,
            content: pill
        )
        button.accessibilityValue = chosen ? "chosen" : "not chosen"
        if chosen {
            button.accessibilityTraits.insert(.selected)
        }
        button.onTap(owner: self) { vc in
            if let choice = vc.currentAppearance?.choices.first(where: { $0.appearance == wanted }) {
                vc.phone.press(choice.choose)
            }
        }
        appearanceButtons[wanted] = (button, pill, label)
        return button
    }

    private static func appearanceKey(_ appearance: AmuxAppCore.Appearance) -> String {
        switch appearance {
        case .light: "light"
        case .dark: "dark"
        case .system: "system"
        }
    }

    private func makeSwitchRow(
        title: String,
        caption: String,
        spoken: String,
        line: SwitchLine,
        id: String,
        onToggle: @escaping @MainActor () -> Void
    ) -> (UIView, UISwitch) {
        let titleLabel = AmuxLabel(title, role: .body, ink: design.ink, design: design)
        let captionLabel = AmuxLabel(caption, role: .caption, ink: design.inkMuted, design: design)
        let words = VStackView(spacing: 1, arrangedSubviews: [titleLabel, captionLabel])
        words.isAccessibilityElement = false

        let toggle = UISwitch()
        toggle.translatesAutoresizingMaskIntoConstraints = false
        toggle.onTintColor = design.accent.uiColor
        toggle.isOn = line.on
        toggle.isEnabled = line.flip.ready != nil
        toggle.setContentHuggingPriority(.required, for: .horizontal)
        toggle.setContentCompressionResistancePriority(.required, for: .horizontal)
        toggle.addAction(UIAction { _ in
            onToggle()
        }, for: .valueChanged)

        let row = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 9, left: 14, bottom: 9, right: 14),
            flipsAtAccessibilitySizes: true,
            accessibilityAlignment: .leading,
            accessibilitySpacing: 8,
            arrangedSubviews: [words, toggle]
        )
        row.constrainMinSize(height: 44)
        return (SwitchRowView(content: row, toggle: toggle, identifier: id, label: spoken), toggle)
    }

    private func makeFingerprintRow(_ key: String) -> UIView {
        let titleLabel = AmuxLabel(String(localized: "Fingerprint"), role: .body, ink: design.ink, design: design)
        let valueLabel = AmuxLabel(Fingerprint.grouped(key), role: .monoSmall, ink: design.inkMuted, design: design)
        let stack = VStackView(
            spacing: 4,
            insets: UIEdgeInsets(top: 12, left: 14, bottom: 12, right: 14),
            arrangedSubviews: [titleLabel, valueLabel]
        )
        stack.isAccessibilityElement = true
        stack.accessibilityIdentifier = "you.fingerprint"
        stack.accessibilityLabel = String(localized: "Fingerprint")
        stack.accessibilityValue = key
        stack.accessibilityCustomActions = [
            UIAccessibilityCustomAction(name: String(localized: "Copy")) { [weak self] _ in
                self?.phone.copy(key)
                return true
            }
        ]
        return stack
    }

    // MARK: - Help section

    private func makeHelpSection(export: ExportView?) -> UIView {
        let head = SectionHeadView(title: String(localized: "Help"), design: design)
        let exportOffer = export?.export
        let rows = VStackView(spacing: 0, arrangedSubviews: [
            makeGlyphRow(String(localized: "Contact Support"), glyph: .mail, id: "support") {
                UIApplication.shared.open(Self.supportURL)
            },
            makeRule(inset: 14),
            makeGlyphRow(String(localized: "Report a Problem"), glyph: .bug, id: "report") { [weak self] in
                self?.phone.beginReport()
            },
            makeRule(inset: 14),
            makeGlyphRow(
                String(localized: "Export Diagnostics"),
                glyph: .share,
                id: "dump",
                enabled: exportOffer.map { $0.ready != nil } ?? true
            ) { [weak self] in
                guard let self else { return }
                if let exportOffer {
                    self.phone.press(exportOffer)
                } else {
                    self.phone.act(.reports(.export))
                }
            },
        ])

        var views: [UIView] = [head, rows]
        if let failed = export?.failed {
            let errorLabel = AmuxLabel(
                PhoneNoticeWords.notTaken(failed),
                role: .caption,
                ink: design.removed,
                design: design
            )
            views.append(VStackView(
                spacing: 0,
                insets: UIEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
                arrangedSubviews: [errorLabel]
            ))
        }
        let caption = AmuxLabel(
            String(localized: "A report includes a screenshot and this phone’s diagnostic dump."),
            role: .caption,
            ink: design.inkFaint,
            design: design
        )
        caption.accessibilityIdentifier = "you.help.caption"
        views.append(VStackView(
            spacing: 0,
            insets: UIEdgeInsets(top: 0, left: 14, bottom: 0, right: 14),
            arrangedSubviews: [caption]
        ))
        return VStackView(spacing: 8, arrangedSubviews: views)
    }

    // MARK: - Shared row builders

    private func makePushRow(
        _ title: String,
        value: String,
        id: String,
        mono: Bool = false,
        press: @escaping @MainActor () -> Void
    ) -> UIView {
        let field = SettingsFieldRow(label: title, value: value, mono: mono, design: design)
        let button = AmuxButton(
            identifier: "you.\(id)",
            label: title,
            style: .push,
            design: design,
            content: field
        )
        button.accessibilityValue = value
        button.onTap = press
        return button
    }

    private func makeActionRow(
        _ title: String,
        id: String,
        danger: Bool = false,
        enabled: Bool = true,
        press: @escaping @MainActor () -> Void
    ) -> UIView {
        let field = SettingsFieldRow(
            label: title,
            chevron: false,
            tint: danger ? design.removed.uiColor : design.accent.uiColor,
            design: design
        )
        let button = AmuxButton(
            identifier: "you.\(id)",
            label: title,
            style: .row(),
            design: design,
            content: field
        )
        button.isEnabled = enabled
        button.onTap = press
        return button
    }

    private func makeGlyphRow(
        _ title: String,
        glyph: AmuxIcon,
        id: String,
        enabled: Bool = true,
        press: @escaping @MainActor () -> Void
    ) -> UIView {
        let field = SettingsFieldRow(label: title, glyph: glyph, design: design)
        let button = AmuxButton(
            identifier: "you.\(id)",
            label: title,
            style: .row(),
            design: design,
            content: field
        )
        button.isEnabled = enabled
        button.onTap = press
        return button
    }

    private func makeRule(inset: CGFloat) -> UIView {
        let wrapper = UIView()
        wrapper.translatesAutoresizingMaskIntoConstraints = false
        let hairline = HairlineView(axis: .horizontal, design: design)
        wrapper.addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: wrapper.leadingAnchor, constant: inset),
            hairline.trailingAnchor.constraint(equalTo: wrapper.trailingAnchor),
            hairline.topAnchor.constraint(equalTo: wrapper.topAnchor),
            hairline.bottomAnchor.constraint(equalTo: wrapper.bottomAnchor),
        ])
        return wrapper
    }
}

// MARK: - Account row

/// One account, as a row. Uses `InitialsDiscView` from `Components.swift`.
private final class AccountRowView: AmuxView, UIContextMenuInteractionDelegate {
    private let line: ProfileLine
    private let phone: PhoneDoing

    init(line: ProfileLine, phone: PhoneDoing, design: Design = .app) {
        self.line = line
        self.phone = phone
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false

        let selected = line.inFront
        let signedIn = line.isSignedIn
        let signingIn = line.signingIn
        let name = line.displayName
        let subtitle = line.subtitleLine

        let disc = InitialsDiscView(
            name: name,
            pictureURL: line.pictureURL,
            signedIn: signedIn,
            filled: selected,
            size: 30,
            design: design
        )
        let nameLabel = AmuxLabel(
            name,
            role: .body,
            ink: signedIn ? design.ink : design.inkMuted,
            lines: 1,
            design: design
        )
        let subtitleLabel = AmuxLabel(
            subtitle,
            role: .caption,
            ink: design.inkFaint,
            lines: 1,
            design: design
        )
        let textStack = VStackView(spacing: 1, arrangedSubviews: [nameLabel, subtitleLabel])
        let spacer = UIView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        var rowViews: [UIView] = [disc, textStack, spacer]
        if let trailing = makeTrailing() {
            rowViews.append(trailing)
        }
        let inner = HStackView(
            spacing: 12,
            alignment: .center,
            insets: UIEdgeInsets(top: 11, left: 14, bottom: 11, right: 14),
            arrangedSubviews: rowViews
        )
        inner.constrainMinSize(height: 44)

        let button = AmuxButton(
            identifier: "account.\(line.email)",
            label: "\(name), \(subtitle)",
            style: .row(),
            design: design,
            content: inner
        )
        button.accessibilityValue = signingIn
            ? "signing in"
            : selected ? "selected" : signedIn ? "signed in" : "signed out"
        if selected {
            button.accessibilityTraits.insert(.selected)
        }
        if signingIn {
            // Keep the row legible rather than dimming it while signing in.
            button.accessibilityTraits.insert(.notEnabled)
        }
        if line.remove.shown {
            button.accessibilityCustomActions = [
                UIAccessibilityCustomAction(name: String(localized: "Remove from This Phone")) { [weak self] _ in
                    guard let self else { return false }
                    self.phone.press(self.line.remove)
                    return true
                }
            ]
            button.addInteraction(UIContextMenuInteraction(delegate: self))
        }
        button.onTap(owner: self) { view in
            guard !signingIn else { return }
            if signedIn {
                view.phone.press(view.line.switch)
            } else {
                view.phone.press(view.line.signIn)
            }
        }
        addPinnedSubview(button)
    }

    private func makeTrailing() -> UIView? {
        if line.signingIn {
            let mark = StateMarkView(state: .working, design: design)
            let label = AmuxLabel(SigningIn.title, role: .caption, ink: design.ink, design: design)
            return HStackView(spacing: 6, alignment: .center, arrangedSubviews: [mark, label])
        }
        if line.inFront {
            return AmuxIconView(.check, size: 17, tint: design.accent.uiColor)
        }
        if !line.isSignedIn {
            return AmuxLabel(String(localized: "Sign In"), role: .caption, ink: design.accent, design: design)
        }
        if let waiting = line.seen?.needYou, waiting > 0 {
            let badgeLabel = AmuxLabel("\(waiting)", role: .monoSmall, ink: design.onAccent, design: design)
            let pill = UIView()
            pill.translatesAutoresizingMaskIntoConstraints = false
            pill.backgroundColor = design.accent.uiColor
            pill.layer.cornerRadius = 10
            pill.layer.cornerCurve = .continuous
            pill.addPinnedSubview(badgeLabel, insets: UIEdgeInsets(top: 2, left: 7, bottom: 2, right: 7))
            pill.isAccessibilityElement = true
            pill.accessibilityIdentifier = "account.\(line.email).waiting"
            pill.accessibilityLabel = "\(waiting) need you"
            pill.accessibilityValue = "\(waiting)"
            pill.setAmuxReport(
                "account.\(line.email).waiting",
                label: "\(waiting) need you",
                value: "\(waiting)"
            )
            return pill
        }
        return nil
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard line.remove.shown else { return nil }
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { [weak self] _ in
            guard let self else { return nil }
            var attributes: UIMenuElement.Attributes = [.destructive]
            if self.line.remove.ready == nil {
                attributes.insert(.disabled)
            }
            let removeAction = UIAction(
                title: String(localized: "Remove from This Phone"),
                image: AmuxIcon.circleMinus.uiImage(size: 16),
                attributes: attributes
            ) { [weak self] _ in
                guard let self else { return }
                self.phone.press(self.line.remove)
            }
            return UIMenu(children: [removeAction])
        }
    }
}
