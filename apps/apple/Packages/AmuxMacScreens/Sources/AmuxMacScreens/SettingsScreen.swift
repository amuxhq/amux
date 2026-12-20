import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit
import QuartzCore

/// The Settings window as the core has it: this Mac's everyday settings, in
/// the words setting up used, the accounts on it, and its records to save.
public final class SettingsScreenView: MacView {
    private let desk: DeskDoing
    private let onAddFolders: @MainActor () -> Void

    // Three mutually exclusive root views
    private let scrollView = NSScrollView()
    private let documentView = MacView()
    private let formStack = MacVStackView(spacing: 24, alignment: .leading)
    private let unreadEmptyView = MacVStackView(spacing: 8, alignment: .centerX)
    private let connectingView = MacHStackView(spacing: 8, alignment: .centerY)

    // Form sections
    private let staleLabel = MacLabel(
        "amux isn’t answering, so these may be out of date.",
        size: .meta, color: Palette.nsCaution, lines: 0
    )

    // This Mac (persistent rows so the device name field keeps focus/selection)
    private let thisMacGroup = SettingsGroupView("This Mac")
    private let nameField: SettingsNameField
    private let nameRow: SettingRowView
    private let startAtLoginSwitch = AccentSwitchView(title: "Start amux when you log in")
    private let startAtLoginRow: SettingRowView
    private let keepAwakeSwitch = AccentSwitchView(title: "Keep this Mac awake")
    private let keepAwakeRow: SettingRowView
    private var showingStartAtLogin: Bool?

    // Repositories
    private let reposGroup: SettingsGroupView
    private let addRepoButton = MacPillButton("Add Repository…", style: .quiet, small: true)

    // Help improve amux
    private let improveGroup = SettingsGroupView("Help improve amux")
    private let telemetrySwitch = AccentSwitchView(title: "Send usage counts")
    private let autoReportsSwitch = AccentSwitchView(title: "Send reports")
    private let nightlySwitch = AccentSwitchView(title: "Nightly builds")

    // Accounts
    private let accountsGroup: SettingsGroupView
    private let addAccountButton = MacPillButton("Add Account…", style: .quiet, small: true)

    // Experiments
    private let experimentsGroup = SettingsGroupView("Experiments")

    // Troubleshooting
    private let troubleshootingGroup = SettingsGroupView("Troubleshooting")

    // Page-level problem line
    private let problemRow = MacHStackView(spacing: 8, alignment: .firstBaseline)
    private let problemLabel = MacLabel("", size: .body, color: Palette.nsFailure, lines: 0, selectable: true)
    private let problemDismissButton: MacButton
    private var currentProblemPutAway: Offer = .hidden

    // Alert state
    private var currentPage: SettingsPage?
    private var currentAccounts: AccountsView?
    private var activeAlertKey: String?
    private var activeAlertWindow: NSWindow?

    public init(
        page: SettingsPage?,
        accounts: AccountsView?,
        account: AmuxAppCore.AccountView?,
        export: ExportView?,
        desk: DeskDoing,
        onAddFolders: (@MainActor () -> Void)? = nil
    ) {
        self.desk = desk
        self.onAddFolders = onAddFolders ?? { [desk] in
            let panel = NSOpenPanel()
            panel.canChooseDirectories = true
            panel.canChooseFiles = false
            panel.allowsMultipleSelection = true
            panel.prompt = "Add"
            guard panel.runModal() == .OK else { return }
            desk.act(.settings(.addFolders(panel.urls.map(\.standardizedFileURL.path))))
        }

        self.nameField = SettingsNameField(desk: desk)
        self.nameRow = SettingRowView(
            "Name",
            note: "How this Mac appears on your other devices.",
            control: nameField
        )
        self.startAtLoginRow = SettingRowView("Start amux when you log in", control: startAtLoginSwitch)
        self.keepAwakeRow = SettingRowView(
            "Keep this Mac awake while it’s plugged in",
            note: "On battery, only while an agent is working.",
            control: keepAwakeSwitch
        )

        self.reposGroup = SettingsGroupView(
            "Repositories",
            footer: "Agents work in these, whether you start them here or from your phone.",
            trailing: addRepoButton
        )
        self.accountsGroup = SettingsGroupView("Accounts", trailing: addAccountButton)

        let dismissIcon = MacIconView(.x, size: 11, tint: Palette.nsTextSecondary)
        let dismissHolder = NSView()
        dismissHolder.translatesAutoresizingMaskIntoConstraints = false
        dismissHolder.addSubview(dismissIcon)
        dismissIcon.center(in: dismissHolder)
        self.problemDismissButton = MacButton(label: "Dismiss", help: "Dismiss", cornerRadius: Radius.row, content: dismissHolder)

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
        applyAppearance()
        update(page: page, accounts: accounts, account: account, export: export)
    }

    isolated deinit {
        dismissAlert()
    }

    // The window opens with nothing in hand: left to choose, it gives the
    // focus to its first field, the name, whose words then show selected
    // and go with the first key pressed. The page itself holds the focus
    // instead; Tab still reaches the field.
    public override var acceptsFirstResponder: Bool { true }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window {
            window.initialFirstResponder = self
            if window.firstResponder === nameField.currentEditor() {
                window.makeFirstResponder(self)
            }
            reconcileAlerts()
        } else {
            dismissAlert()
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
    }

    private func setupViews() {
        let prefWidth = widthAnchor.constraint(equalToConstant: 540)
        prefWidth.priority = .defaultHigh
        prefWidth.isActive = true
        let minHeight = heightAnchor.constraint(greaterThanOrEqualToConstant: 680)
        minHeight.priority = .defaultHigh
        minHeight.isActive = true

        // Scrollable form
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay

        documentView.translatesAutoresizingMaskIntoConstraints = false
        formStack.edgeInsets = NSEdgeInsets(top: 24, left: 24, bottom: 24, right: 24)
        documentView.addPinnedSubview(formStack)
        scrollView.documentView = documentView
        addPinnedSubview(scrollView)

        let clip = scrollView.contentView
        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: clip.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: clip.leadingAnchor),
            documentView.trailingAnchor.constraint(equalTo: clip.trailingAnchor),
            documentView.widthAnchor.constraint(equalTo: clip.widthAnchor),
        ])

        nameField.widthAnchor.constraint(lessThanOrEqualToConstant: 200).isActive = true
        nameField.widthAnchor.constraint(greaterThanOrEqualToConstant: 120).isActive = true

        addRepoButton.onClick = { [weak self] in self?.onAddFolders() }

        let telemetryRow = SettingRowView(
            "Send usage counts",
            note: "Counts and choices. Never your chats, code, or file names.",
            control: telemetrySwitch
        )
        let reportsRow = SettingRowView(
            "Send a report automatically when something goes wrong",
            note: "Never your chats, code, or file names.",
            control: autoReportsSwitch
        )
        let nightlyRow = SettingRowView(
            "Nightly builds",
            note: "Newer builds every few hours, ahead of stable.",
            control: nightlySwitch
        )
        improveGroup.setRows([telemetryRow, reportsRow, nightlyRow])

        problemDismissButton.constrainSize(width: 20, height: 20)
        problemDismissButton.normalFill = nil
        problemDismissButton.hoverFill = nil
        problemDismissButton.pressedFill = nil
        problemDismissButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.currentProblemPutAway)
        }
        problemRow.addArrangedSubview(problemLabel)
        problemRow.addArrangedSubview(problemDismissButton)

        for section in [
            staleLabel, thisMacGroup, reposGroup, improveGroup,
            accountsGroup, experimentsGroup, troubleshootingGroup, problemRow,
        ] {
            formStack.addArrangedSubview(section)
            section.widthAnchor.constraint(equalTo: formStack.widthAnchor, constant: -48).isActive = true
        }

        // Unread empty state
        let unreadTitle = MacLabel("amux isn’t running", size: .title, weight: .semibold, color: Palette.nsText, lines: 1)
        let unreadDetail = MacLabel(
            "Its settings show once it answers.", size: .body, color: Palette.nsTextSecondary, lines: 0, alignment: .center
        )
        unreadEmptyView.addArrangedSubview(unreadTitle)
        unreadEmptyView.addArrangedSubview(unreadDetail)
        addSubview(unreadEmptyView)
        unreadEmptyView.center(in: self)
        unreadEmptyView.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: Metrics.gutter).isActive = true
        unreadEmptyView.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -Metrics.gutter).isActive = true

        // Connecting state
        let dot = MacWorkingDot(slotSize: 12, dotSize: 6)
        let connectingLabel = MacLabel("Connecting…", size: .body, color: Palette.nsTextSecondary, lines: 1)
        connectingView.addArrangedSubview(dot)
        connectingView.addArrangedSubview(connectingLabel)
        addSubview(connectingView)
        connectingView.center(in: self)
    }

    public func update(
        page: SettingsPage?,
        accounts: AccountsView?,
        account: AmuxAppCore.AccountView?,
        export: ExportView?
    ) {
        currentPage = page
        currentAccounts = accounts

        guard let page, let settings = page.settings else {
            scrollView.isHidden = true
            let unread = page?.unread == true
            unreadEmptyView.isHidden = !unread
            connectingView.isHidden = unread
            reconcileAlerts()
            return
        }

        scrollView.isHidden = false
        unreadEmptyView.isHidden = true
        connectingView.isHidden = true

        staleLabel.isHidden = !page.unread

        // 1. This Mac
        nameField.update(given: settings.name)
        let hasStartAtLogin = settings.startAtLogin != nil
        if showingStartAtLogin != hasStartAtLogin {
            showingStartAtLogin = hasStartAtLogin
            var rows: [NSView] = [nameRow]
            if hasStartAtLogin { rows.append(startAtLoginRow) }
            rows.append(keepAwakeRow)
            thisMacGroup.setRows(rows)
        }
        if let start = settings.startAtLogin {
            applySwitch(startAtLoginSwitch, line: start)
        }
        applySwitch(keepAwakeSwitch, line: settings.keepAwake)

        // 2. Repositories
        var repoRows: [NSView] = []
        if settings.repositories.isEmpty && settings.adding.isEmpty {
            repoRows.append(SettingRowView("No repositories yet", control: nil))
        } else {
            for line in settings.repositories {
                repoRows.append(RepositoryRowView(path: line.path, remove: line.remove, desk: desk))
            }
            for path in settings.adding {
                repoRows.append(RepositoryRowView(path: path, remove: nil, desk: desk))
            }
        }
        reposGroup.setRows(repoRows)

        // 3. Help improve amux
        improveGroup.setFooter(
            settings.nightly.on
                ? "Nightly builds send usage counts and reports, so both stay on while you get them."
                : nil
        )
        applySwitch(telemetrySwitch, line: settings.telemetry)
        applySwitch(autoReportsSwitch, line: settings.autoReports)
        applySwitch(nightlySwitch, line: settings.nightly)

        // 4. Accounts
        if let accounts {
            addAccountButton.apply(accounts.add, desk: desk)
        } else {
            addAccountButton.isHidden = true
        }
        let profileLines = accounts?.accounts ?? account.map { [$0.account] } ?? []
        if profileLines.isEmpty {
            accountsGroup.setRows([SettingRowView("Waiting for amux…", control: nil)])
        } else {
            let rows = profileLines.map { line -> NSView in
                let signing: SigningInView? =
                    (line.signingIn || (line.inFront && account?.signingIn != nil)) ? account?.signingIn : nil
                return AccountLineView(line: line, signing: signing, desk: desk)
            }
            accountsGroup.setRows(rows)
        }

        // 5. Experiments
        if settings.experiments.isEmpty {
            experimentsGroup.isHidden = true
        } else {
            experimentsGroup.isHidden = false
            experimentsGroup.setFooter(
                settings.experiments.contains(where: \.applying)
                    ? "amux restarts to apply the change. Agents keep running."
                    : nil
            )
            let expRows = settings.experiments.map { experiment -> NSView in
                let control: NSView
                if experiment.applying {
                    let spinner = NSProgressIndicator()
                    spinner.translatesAutoresizingMaskIntoConstraints = false
                    spinner.style = .spinning
                    spinner.controlSize = .small
                    spinner.startAnimation(nil)
                    let label = MacLabel("Applying…", size: .body, color: Palette.nsTextSecondary, lines: 1)
                    control = MacHStackView(spacing: 6, alignment: .centerY, arrangedSubviews: [spinner, label])
                } else {
                    let toggle = AccentSwitchView(title: experiment.name.capitalizedFirst)
                    applySwitch(toggle, line: experiment.switch)
                    control = toggle
                }
                return SettingRowView(experiment.name.capitalizedFirst, note: experiment.description, control: control)
            }
            experimentsGroup.setRows(expRows)
        }

        // 6. Troubleshooting
        if let export {
            troubleshootingGroup.isHidden = false
            let saveBtn = MacPillButton("Save…", style: .quiet, small: true)
            saveBtn.apply(export.export, desk: desk)
            var rows: [NSView] = [
                SettingRowView(
                    "Save amux’s records",
                    note: "A file of what amux noted, to send with a problem you report.",
                    control: saveBtn
                ),
            ]
            if let failed = export.failed {
                rows.append(SettingRowView("The records weren’t saved", note: NoticeWords.notTaken(failed), control: nil))
            }
            troubleshootingGroup.setRows(rows)
        } else {
            troubleshootingGroup.isHidden = true
        }

        // 7. Page problem
        if let problem = page.problem {
            problemRow.isHidden = false
            problemLabel.stringValue = "\(NoticeWords.setting(problem.setting)): \(NoticeWords.notTaken(problem.why))"
            currentProblemPutAway = problem.putAway
            problemDismissButton.isHidden = !problem.putAway.shown
            problemDismissButton.isEnabled = problem.putAway.ready != nil
        } else {
            problemRow.isHidden = true
        }

        reconcileAlerts()
    }

    private func applySwitch(_ toggle: AccentSwitchView, line: SwitchLine) {
        toggle.update(isOn: line.on, isEnabled: line.flip.ready != nil)
        toggle.toolTip = line.flip.why.map(ChatWords.why)
        toggle.onToggle = { [desk] in desk.press(line.flip) }
    }

    private func reconcileAlerts() {
        guard let hostWindow = window else { return }

        if let nightly = currentPage?.nightlyQuestion {
            let key = "nightly"
            guard activeAlertKey != key else { return }
            dismissAlert()
            activeAlertKey = key

            let alert = NSAlert()
            alert.messageText = "Turn on nightly builds?"
            alert.informativeText = "Nightly builds send usage counts and reports automatically, so both turn on."
            alert.addButton(withTitle: "Turn On")
            alert.addButton(withTitle: "Cancel")
            activeAlertWindow = alert.window
            alert.beginSheetModal(for: hostWindow) { [weak self, desk] response in
                MainActor.assumeIsolated {
                    self?.activeAlertWindow = nil
                    self?.activeAlertKey = nil
                    if response == .alertFirstButtonReturn {
                        desk.press(nightly.yes)
                    } else {
                        desk.press(nightly.no)
                    }
                }
            }
            return
        }

        if let question = currentAccounts?.question {
            switch question {
            case .remove(_, let email, let remove, let cancel):
                let key = "remove|\(email)"
                guard activeAlertKey != key else { return }
                dismissAlert()
                activeAlertKey = key

                let alert = NSAlert()
                alert.messageText = email.isEmpty ? "Remove this account?" : "Remove \(email)?"
                alert.informativeText = "This Mac forgets the account’s devices. The account and its agents stay."
                let removeBtn = alert.addButton(withTitle: "Remove")
                removeBtn.hasDestructiveAction = true
                alert.addButton(withTitle: "Cancel")
                activeAlertWindow = alert.window
                alert.beginSheetModal(for: hostWindow) { [weak self, desk] response in
                    MainActor.assumeIsolated {
                        self?.activeAlertWindow = nil
                        self?.activeAlertKey = nil
                        if response == .alertFirstButtonReturn {
                            desk.press(remove)
                        } else {
                            desk.press(cancel)
                        }
                    }
                }
                return

            case .renews(_, let email, let at, let stop, let cancel):
                let key = "renews|\(email)"
                guard activeAlertKey != key else { return }
                dismissAlert()
                activeAlertKey = key

                let alert = NSAlert()
                alert.messageText = email.isEmpty ? "The subscription renews" : "\(email)’s subscription renews"
                alert.informativeText = "Nothing is deleted while a subscription renews. Stop it on \(NoticeWords.seller(at)) first."
                alert.addButton(withTitle: "Stop Renewing…")
                alert.addButton(withTitle: "Cancel")
                activeAlertWindow = alert.window
                alert.beginSheetModal(for: hostWindow) { [weak self, desk] response in
                    MainActor.assumeIsolated {
                        self?.activeAlertWindow = nil
                        self?.activeAlertKey = nil
                        if response == .alertFirstButtonReturn {
                            desk.press(stop)
                        } else {
                            desk.press(cancel)
                        }
                    }
                }
                return

            case .delete:
                break
            }
        }

        dismissAlert()
    }

    private func dismissAlert() {
        activeAlertKey = nil
        if let sheet = activeAlertWindow, let parent = sheet.sheetParent {
            parent.endSheet(sheet)
        }
        activeAlertWindow = nil
    }
}

// MARK: - Device name field

private final class SettingsNameField: NSTextField, NSTextFieldDelegate {
    private let desk: DeskDoing
    private var rev: UInt64?
    private var lastGivenText = ""

    init(desk: DeskDoing) {
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        isBordered = false
        drawsBackground = false
        focusRingType = .none
        alignment = .right
        font = Faces.ui(.body)
        textColor = Palette.nsText
        placeholderString = "Name"
        cell?.usesSingleLineMode = true
        cell?.isScrollable = true
        delegate = self
        setAccessibilityLabel("Name")
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    func update(given: Given) {
        lastGivenText = given.words.text
        guard given.rev != rev else { return }
        rev = given.rev
        if stringValue != given.words.text {
            stringValue = given.words.text
        }
    }

    func controlTextDidChange(_ obj: Notification) {
        guard let rev else { return }
        let now = stringValue
        guard now != lastGivenText else { return }
        lastGivenText = now
        desk.act(fieldTyped(field: .deviceName, words: AmuxAppCore.Words(text: now, files: []), rev: rev))
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        desk.act(.settings(.takeName))
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        switch commandSelector {
        case #selector(NSResponder.insertNewline(_:)):
            desk.act(.settings(.takeName))
            window?.makeFirstResponder(nil)
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            desk.act(.settings(.leaveName))
            window?.makeFirstResponder(nil)
            return true
        default:
            return false
        }
    }
}

// MARK: - Group & rows

/// A titled group of settings on one card, split by hairlines, as the
/// host page groups its facts; a footnote and an action may follow it.
private final class SettingsGroupView: MacView {
    private let titleLabel: MacLabel
    private let card = MacSurfaceView(
        fill: Palette.nsCard,
        border: Palette.nsLine,
        borderWidth: 1,
        cornerRadius: Radius.card,
        clipsToBounds: true
    )
    private let separated = MacSeparatedView()
    private let footerRow = MacHStackView(spacing: 12, alignment: .firstBaseline)
    private let footerLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0)
    private let trailingView: NSView?

    init(_ title: String, footer: String? = nil, trailing: NSView? = nil) {
        self.titleLabel = MacLabel(title, size: .meta, weight: .medium, color: Palette.nsTextSecondary, lines: 1)
        self.trailingView = trailing
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let titleWrap = NSView()
        titleWrap.translatesAutoresizingMaskIntoConstraints = false
        titleWrap.addPinnedSubview(titleLabel, insets: NSEdgeInsets(top: 0, left: 2, bottom: 0, right: 0))

        card.addPinnedSubview(separated)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        footerRow.edgeInsets = NSEdgeInsets(top: 0, left: 2, bottom: 0, right: 2)
        footerRow.addArrangedSubview(footerLabel)
        footerRow.addArrangedSubview(spacer)
        if let trailing {
            footerRow.addArrangedSubview(trailing)
        }

        let stack = MacVStackView(spacing: 8, alignment: .leading, arrangedSubviews: [titleWrap, card, footerRow])
        titleWrap.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        card.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        footerRow.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        addPinnedSubview(stack)

        setFooter(footer)
    }

    func setRows(_ rows: [NSView]) {
        separated.setRows(rows)
    }

    func setFooter(_ footer: String?) {
        if let footer, !footer.isEmpty {
            footerLabel.stringValue = footer
            footerLabel.isHidden = false
        } else {
            footerLabel.isHidden = true
        }
        footerRow.isHidden = footerLabel.isHidden && trailingView == nil
    }
}

/// One setting: its title over a quiet note on the left, its control on
/// the right, centred against both.
private final class SettingRowView: MacView {
    init(_ title: String, note: String? = nil, control: NSView?) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(height: 44)

        let titleLabel = MacLabel(title, size: .body, color: Palette.nsText, lines: 0)
        var textViews: [NSView] = [titleLabel]
        if let note, !note.isEmpty {
            textViews.append(MacLabel(note, size: .meta, color: Palette.nsTextSecondary, lines: 0))
        }
        let textStack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: textViews)
        textStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textStack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        for v in textViews {
            v.widthAnchor.constraint(lessThanOrEqualTo: textStack.widthAnchor).isActive = true
        }

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 12).isActive = true

        var rowViews: [NSView] = [textStack, spacer]
        if let control {
            control.translatesAutoresizingMaskIntoConstraints = false
            control.setContentHuggingPriority(.required, for: .horizontal)
            control.setContentCompressionResistancePriority(.required, for: .horizontal)
            rowViews.append(control)
        }

        let row = MacHStackView(
            spacing: 0,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 10, left: 14, bottom: 10, right: 14),
            arrangedSubviews: rowViews
        )
        addPinnedSubview(row)
    }
}

/// A repository new agents start in: its name over where it is, and a
/// remove button while the pointer is on it; one still being added has a
/// spinner in its place.
private final class RepositoryRowView: MacView {
    private var removeButton: MacButton?
    private var trackingArea: NSTrackingArea?

    init(path: String, remove: Offer?, desk: DeskDoing) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let icon = MacIconView(.folder, size: 14, tint: Palette.nsTextSecondary, optical: false)
        let nameLabel = MacLabel((path as NSString).lastPathComponent, size: .body, color: Palette.nsText, lines: 1)
        let dirLabel = MacLabel(
            tilde((path as NSString).deletingLastPathComponent),
            size: .meta,
            color: Palette.nsTextSecondary,
            lines: 1,
            lineBreakMode: .byTruncatingMiddle
        )
        dirLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let textStack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [nameLabel, dirLabel])
        textStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textStack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        textStack.toolTip = path

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        spacer.widthAnchor.constraint(greaterThanOrEqualToConstant: 12).isActive = true

        let trailing: NSView
        if let remove {
            let xIcon = MacIconView(.x, size: 12, tint: Palette.nsTextSecondary)
            let holder = NSView()
            holder.translatesAutoresizingMaskIntoConstraints = false
            holder.addSubview(xIcon)
            xIcon.center(in: holder)
            let label = "Remove \(tilde(path))"
            let btn = MacButton(label: label, help: label, cornerRadius: Radius.row, content: holder)
            btn.constrainSize(width: 24, height: 24)
            btn.apply(remove, desk: desk, defaultHelp: label)
            btn.alphaValue = 0
            removeButton = btn
            trailing = btn
        } else {
            let spinner = NSProgressIndicator()
            spinner.translatesAutoresizingMaskIntoConstraints = false
            spinner.style = .spinning
            spinner.controlSize = .small
            spinner.startAnimation(nil)
            let box = NSView()
            box.translatesAutoresizingMaskIntoConstraints = false
            box.constrainSize(width: 24, height: 24)
            box.addSubview(spinner)
            spinner.center(in: box)
            trailing = box
        }

        let row = MacHStackView(
            spacing: 10,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 8, left: 14, bottom: 8, right: 8),
            arrangedSubviews: [icon, textStack, spacer, trailing]
        )
        addPinnedSubview(row)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
        guard removeButton != nil else { return }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        removeButton?.alphaValue = removeButton?.isEnabled == true ? 1 : 0.4
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        removeButton?.alphaValue = 0
    }
}

private final class AccountLineView: MacView {
    init(line: ProfileLine, signing: SigningInView?, desk: DeskDoing) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(height: 44)

        let shownName = Self.shownName(line)
        let picture = ProfilePictureView(url: line.pictureUrl, name: shownName, size: 28)

        let nameLabel = MacLabel(shownName, size: .body, color: Palette.nsText, lines: 1)
        nameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        var titleViews: [NSView] = [nameLabel]
        if line.inFront && signing == nil {
            let badge = MacLabel("In front", size: .caption, color: Palette.nsTextTertiary, lines: 1)
            badge.setContentCompressionResistancePriority(.required, for: .horizontal)
            titleViews.append(badge)
        }
        let titleRow = MacHStackView(spacing: 6, alignment: .centerY, arrangedSubviews: titleViews)

        let subline: NSView
        if let signing {
            let prompt = MacLabel("Continue in your browser…", size: .meta, color: Palette.nsTextSecondary, lines: 1)
            var views: [NSView] = [prompt]
            if let code = signing.code, !code.code.isEmpty {
                let codeLabel = MacLabel("", size: .meta, weight: .semibold, mono: true, color: Palette.nsText, lines: 1, selectable: true)
                codeLabel.attributedStringValue = NSAttributedString(
                    string: code.code,
                    attributes: [
                        .font: Faces.mono(.meta, weight: .semibold),
                        .foregroundColor: Palette.nsText,
                        .kern: 1.0,
                    ]
                )
                let pill = MacSurfaceView(fill: Palette.nsWell, cornerRadius: Radius.well)
                pill.addPinnedSubview(codeLabel, insets: NSEdgeInsets(top: 1, left: 6, bottom: 1, right: 6))
                views.append(pill)
            }
            subline = MacHStackView(spacing: 6, alignment: .centerY, arrangedSubviews: views)
        } else {
            let detailLabel = MacLabel(Self.detail(line), size: .meta, color: Palette.nsTextSecondary, lines: 1)
            detailLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            subline = detailLabel
        }

        let infoStack = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [titleRow, subline])
        infoStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        infoStack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        var actionButtons: [NSView] = []
        if let signing {
            let cancel = MacPillButton("Cancel", style: .quiet, small: true)
            cancel.apply(signing.cancel, desk: desk)
            if !cancel.isHidden { actionButtons.append(cancel) }
        } else {
            for (title, offer) in [
                ("Use", line.switch),
                ("Get Pro…", line.getPro),
                ("Sign In…", line.signIn),
                ("Sign Out", line.signOut),
                ("Remove…", line.remove),
            ] where offer.shown {
                let btn = MacPillButton(title, style: .quiet, small: true)
                btn.apply(offer, desk: desk)
                actionButtons.append(btn)
            }
        }

        var rowViews: [NSView] = [picture, infoStack, spacer]
        rowViews.append(contentsOf: actionButtons)
        let row = MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 10, left: 14, bottom: 10, right: 14),
            arrangedSubviews: rowViews
        )
        addPinnedSubview(row)
    }

    private static func shownName(_ line: ProfileLine) -> String {
        if !line.name.isEmpty { return line.name }
        if !line.email.isEmpty { return line.email }
        return line.label
    }

    private static func detail(_ line: ProfileLine) -> String {
        let email = line.name.isEmpty || line.email.isEmpty ? nil : line.email
        let standing: String =
            switch line.standing {
            case .noAccount: "Not signed in. Sign in to reach this Mac from your phone on any network, with Pro."
            case .signedOut: line.email.isEmpty ? "Signed out" : "Signed out of \(line.email)"
            case .connecting: "Connecting…"
            case .free: "Free"
            case .pro: "Pro"
            case .retrying: "Can’t reach amux’s service. Trying again…"
            case .signInAgain: "Sign in again to stay connected"
            case .needsUpdate: "Update amux to stay connected"
            }
        return [email, standing].compactMap { $0 }.joined(separator: " · ")
    }
}

/// A switch in ink whether or not the window is in front, as the
/// main window's controls are; the system's goes grey in a background
/// window. It draws the switch alone: the row says what it switches, and
/// the label stays as its accessible name.
final class AccentSwitchView: MacView {
    var onToggle: (@MainActor () -> Void)?

    private(set) var isOn: Bool
    private(set) var isEnabled: Bool

    private let trackLayer = CALayer()
    private let knobLayer = CALayer()

    init(
        title: String,
        isOn: Bool = false,
        isEnabled: Bool = true,
        onToggle: (@MainActor () -> Void)? = nil
    ) {
        self.isOn = isOn
        self.isEnabled = isEnabled
        self.onToggle = onToggle
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: 34, height: 20)

        trackLayer.cornerRadius = 10
        layer?.addSublayer(trackLayer)

        knobLayer.cornerRadius = 8
        knobLayer.shadowColor = NSColor.black.cgColor
        knobLayer.shadowOpacity = 0.2
        knobLayer.shadowRadius = 1
        knobLayer.shadowOffset = CGSize(width: 0, height: -0.5)
        layer?.addSublayer(knobLayer)

        setAccessibilityElement(true)
        setAccessibilityRole(.checkBox)
        setAccessibilityLabel(title)
        update(isOn: isOn, isEnabled: isEnabled, animated: false)
    }

    func update(isOn: Bool, isEnabled: Bool, animated: Bool = true) {
        let changed = self.isOn != isOn
        self.isOn = isOn
        self.isEnabled = isEnabled
        alphaValue = isEnabled ? 1 : 0.45
        setAccessibilityEnabled(isEnabled)
        setAccessibilityValue(isOn ? 1 : 0)
        applyVisuals(animated: animated && changed)
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        trackLayer.frame = bounds
        knobLayer.frame = knobFrame(on: isOn)
        CATransaction.commit()
    }

    override func applyAppearance() {
        super.applyAppearance()
        applyVisuals(animated: false)
    }

    override func mouseUp(with event: NSEvent) {
        guard isEnabled else { return }
        if bounds.contains(convert(event.locationInWindow, from: nil)) {
            onToggle?()
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard isEnabled else { return false }
        onToggle?()
        return true
    }

    private func knobFrame(on: Bool) -> CGRect {
        CGRect(x: on ? 16 : 2, y: 2, width: 16, height: 16)
    }

    private func applyVisuals(animated: Bool) {
        let trackColor = isOn
            ? resolvedCGColor(Palette.nsPrimary)
            : resolvedCGColor(Palette.nsText.withAlphaComponent(0.16))
        let knobColor = isOn
            ? resolvedCGColor(Palette.nsOnPrimary)
            : NSColor.white.cgColor
        let targetKnob = knobFrame(on: isOn)

        CATransaction.begin()
        if animated {
            CATransaction.setAnimationDuration(0.15)
            CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(name: .easeOut))
        } else {
            CATransaction.setDisableActions(true)
        }
        trackLayer.backgroundColor = trackColor
        knobLayer.backgroundColor = knobColor
        knobLayer.frame = targetKnob
        CATransaction.commit()
    }
}
