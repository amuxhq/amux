import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// One of the tool window's terminals: a bar with the folder its shell is
/// in and what can be done to it, the grid, and what the core says of it
/// around them. Off screen it lets go of its shell; come back to, it shows
/// as it was left until the shell answers.
final class TerminalPaneView: MacView {
    private var chat: ChatId
    private var view: UInt64
    private var terminals: TerminalsView
    private var lines: [AmuxAppCore.TerminalLine]
    private let desk: DeskDoing

    private let rootStack = MacFillVStackView(spacing: 0)
    private let barView = MacView()
    private let underLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1, lineBreakMode: .byTruncatingHead)
    private let multiDeviceIcon = MacIconView(.devices, size: 14, tint: Palette.nsTextTertiary)
    private let moreMenuButton: MacMenuButton

    private let problemBanner = MacSurfaceView(fill: Palette.nsWell)
    private let problemLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let problemDismissButton: MacButton

    private let sizedBanner = MacSurfaceView(fill: Palette.nsWell)
    private let sizedLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let sizedTakeButton: MacButton
    private let sizedTakeLabel = MacLabel("Use This Window", size: .meta, weight: .medium, color: Palette.nsAccent, lines: 1)

    private let gridContainer = MacView()
    let gridView = TerminalGridView()
    private let comingOverlay = MacView()
    private let comingSpinner = NSProgressIndicator()
    private let failedStack = MacVStackView(spacing: 10, alignment: .centerX)
    private let failedLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 0, lineBreakMode: .byWordWrapping, alignment: .center)
    private let tryAgainButton = MacPillButton("Try Again", style: .quiet)

    private let exitedBanner = MacSurfaceView(fill: Palette.nsWell)
    private let exitedLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let exitedNewButton: MacButton
    private let exitedNewLabel = MacLabel("New Terminal", size: .meta, weight: .medium, color: Palette.nsAccent, lines: 1)

    private var activePastePrompt: UInt32?
    private var activeEndingPrompt = false

    init(
        chat: ChatId,
        view: UInt64,
        terminals: TerminalsView,
        lines: [AmuxAppCore.TerminalLine],
        desk: DeskDoing
    ) {
        self.chat = chat
        self.view = view
        self.terminals = terminals
        self.lines = lines
        self.desk = desk

        let moreIcon = MacIconView(.ellipsis, size: 15, tint: Palette.nsTextSecondary, optical: false)
        let moreHolder = NSView()
        moreHolder.translatesAutoresizingMaskIntoConstraints = false
        moreHolder.constrainSize(width: 28, height: 26)
        moreHolder.addSubview(moreIcon)
        moreIcon.center(in: moreHolder)
        self.moreMenuButton = MacMenuButton(label: "More", help: "More", cornerRadius: Radius.row, content: moreHolder)

        let dismissIcon = MacIconView(.x, size: 12, tint: Palette.nsTextSecondary, optical: false)
        let dismissHolder = NSView()
        dismissHolder.translatesAutoresizingMaskIntoConstraints = false
        dismissHolder.constrainSize(width: 20, height: 20)
        dismissHolder.addSubview(dismissIcon)
        dismissIcon.center(in: dismissHolder)
        self.problemDismissButton = MacButton(label: "Dismiss", help: "Dismiss", cornerRadius: Radius.tag, content: dismissHolder)

        self.sizedTakeButton = MacButton(label: "Use This Window", cornerRadius: Radius.tag, content: sizedTakeLabel)
        sizedTakeButton.hoverFill = nil
        sizedTakeButton.pressedFill = nil

        self.exitedNewButton = MacButton(label: "New Terminal", cornerRadius: Radius.tag, content: exitedNewLabel)
        exitedNewButton.hoverFill = nil
        exitedNewButton.pressedFill = nil

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setupViews()
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    func update(chat: ChatId, view: UInt64, terminals: TerminalsView, lines: [AmuxAppCore.TerminalLine]) {
        self.chat = chat
        self.view = view
        self.terminals = terminals
        self.lines = lines
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    private var screen: TerminalScreenView? { terminals.screen.flatMap { $0.view == view ? $0 : nil } }
    private var tab: TerminalTab? { terminals.tabs.first { $0.view == view } }
    private var state: TerminalState? { screen?.state ?? tab?.state }
    private var ended: Bool {
        if case .ended = state { true } else { false }
    }

    private func setupViews() {
        // Bar
        barView.translatesAutoresizingMaskIntoConstraints = false
        barView.constrainSize(height: 36)
        underLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        multiDeviceIcon.toolTip = "Open on another device too"
        multiDeviceIcon.setAccessibilityElement(true)
        multiDeviceIcon.setAccessibilityLabel("Open on another device too")

        let barSpacer = NSView()
        barSpacer.translatesAutoresizingMaskIntoConstraints = false
        barSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let barRow = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: TerminalGridView.gutter, bottom: 0, right: 8),
            arrangedSubviews: [underLabel, barSpacer, multiDeviceIcon, moreMenuButton]
        )
        barView.addPinnedSubview(barRow)
        moreMenuButton.buildMenu = { [weak self] in self?.buildMoreMenu() }

        // Problem banner
        problemBanner.constrainSize(height: 28)
        let probSpacer = NSView()
        probSpacer.translatesAutoresizingMaskIntoConstraints = false
        probSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        problemBanner.addPinnedSubview(
            MacHStackView(
                spacing: 8, alignment: .centerY,
                insets: NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12),
                arrangedSubviews: [problemLabel, probSpacer, problemDismissButton]
            )
        )

        // Sized elsewhere banner
        sizedBanner.constrainSize(height: 28)
        let sizedSpacer = NSView()
        sizedSpacer.translatesAutoresizingMaskIntoConstraints = false
        sizedSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        sizedBanner.addPinnedSubview(
            MacHStackView(
                spacing: 8, alignment: .centerY,
                insets: NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12),
                arrangedSubviews: [sizedLabel, sizedSpacer, sizedTakeButton]
            )
        )

        // Grid + overlay
        gridContainer.translatesAutoresizingMaskIntoConstraints = false
        gridContainer.setContentHuggingPriority(.defaultLow, for: .vertical)
        gridContainer.addPinnedSubview(gridView)

        comingOverlay.translatesAutoresizingMaskIntoConstraints = false
        comingSpinner.translatesAutoresizingMaskIntoConstraints = false
        comingSpinner.style = .spinning
        comingSpinner.controlSize = .small
        comingOverlay.addSubview(comingSpinner)
        comingSpinner.center(in: comingOverlay)

        failedStack.addArrangedSubview(failedLabel)
        failedStack.addArrangedSubview(tryAgainButton)
        comingOverlay.addSubview(failedStack)
        NSLayoutConstraint.activate([
            failedStack.centerXAnchor.constraint(equalTo: comingOverlay.centerXAnchor),
            failedStack.centerYAnchor.constraint(equalTo: comingOverlay.centerYAnchor),
            failedStack.leadingAnchor.constraint(greaterThanOrEqualTo: comingOverlay.leadingAnchor, constant: 24),
            failedStack.trailingAnchor.constraint(lessThanOrEqualTo: comingOverlay.trailingAnchor, constant: -24),
        ])
        gridContainer.addPinnedSubview(comingOverlay)

        // Exited banner
        exitedBanner.constrainSize(height: 32)
        let exitSpacer = NSView()
        exitSpacer.translatesAutoresizingMaskIntoConstraints = false
        exitSpacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        exitedBanner.addPinnedSubview(
            MacHStackView(
                spacing: 8, alignment: .centerY,
                insets: NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12),
                arrangedSubviews: [exitedLabel, exitSpacer, exitedNewButton]
            )
        )

        rootStack.addArrangedSubview(barView)
        rootStack.addArrangedSubview(problemBanner)
        rootStack.addArrangedSubview(sizedBanner)
        rootStack.addArrangedSubview(gridContainer)
        rootStack.addArrangedSubview(exitedBanner)
        addPinnedSubview(rootStack)
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
        syncGrid()
    }

    override func updateProperties() {
        super.updateProperties()
        syncAll()
    }

    private func syncAll() {
        // Under text
        let underText = under
        underLabel.stringValue = underText ?? ""
        underLabel.isHidden = underText == nil
        multiDeviceIcon.isHidden = !((screen?.views ?? 0) > 1)

        // Problem banner
        if let problem = terminals.problem {
            problemLabel.stringValue = Self.words(problem)
            problemDismissButton.apply(terminals.dismiss, desk: desk, defaultHelp: "Dismiss")
            problemBanner.isHidden = false
        } else {
            problemBanner.isHidden = true
        }

        // Sized elsewhere banner
        if case .for(let device, let take) = screen?.sized, !ended {
            sizedLabel.stringValue = device.isEmpty
                ? String(localized: "Sized for another window")
                : String(localized: "Sized for \(device)")
            sizedTakeButton.apply(take, desk: desk)
            sizedBanner.isHidden = false
        } else {
            sizedBanner.isHidden = true
        }

        // Exited banner
        if case .ended(let code) = state {
            exitedLabel.stringValue = code.map { $0 != 0 } == true
                ? String(localized: "Ended with exit \(code ?? 0)")
                : String(localized: "Ended")
            if let screen {
                exitedNewButton.apply(screen.new, desk: desk)
            } else {
                exitedNewButton.isHidden = true
            }
            exitedBanner.isHidden = false
        } else {
            exitedBanner.isHidden = true
        }

        // Grid + overlay
        syncGrid()
        gridView.alphaValue = state == .lost ? 0.45 : 1

        switch state {
        case .failed(let why)?:
            comingOverlay.isHidden = false
            comingSpinner.stopAnimation(nil)
            comingSpinner.isHidden = true
            failedStack.isHidden = false
            failedLabel.stringValue = Self.words(why)
            if let screen {
                tryAgainButton.isHidden = !screen.tryAgain.shown
                tryAgainButton.isEnabled = screen.tryAgain.ready != nil
                tryAgainButton.toolTip = screen.tryAgain.why.map(ChatWords.why)
                tryAgainButton.onClick = { [desk, offer = screen.tryAgain] in desk.press(offer) }
            } else {
                tryAgainButton.isHidden = true
            }
        case .making?, nil:
            comingOverlay.isHidden = false
            failedStack.isHidden = true
            comingSpinner.isHidden = false
            comingSpinner.startAnimation(nil)
        case .coming? where lines.isEmpty:
            comingOverlay.isHidden = false
            failedStack.isHidden = true
            comingSpinner.isHidden = false
            comingSpinner.startAnimation(nil)
        default:
            comingSpinner.stopAnimation(nil)
            comingOverlay.isHidden = true
        }

        // Alerts
        syncAlerts()
    }

    private func syncGrid() {
        let codeSize = CGFloat(CodeSize.clamped(MacEnvironment.current.codeSize))
        let keys = MacEnvironment.current.keys
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let currentChat = chat
        let currentDesk = desk
        gridView.act = { currentDesk.act(.terminals(currentChat, $0)) }
        gridView.target = .terminal(chat, view)
        gridView.keys = keys
        gridView.sends = screen?.sendScreen.ready != nil
        gridView.show(
            view: view,
            screen: screen,
            lines: screen == nil ? [] : lines,
            fontSize: codeSize,
            dark: isDark
        )
    }

    private var under: String? {
        if screen?.unsent == true, !ended { return String(localized: "What you typed wasn’t sent") }
        if state == .lost { return String(localized: "Reconnecting…") }
        let folder = tab?.shell?.cwd ?? ""
        return folder.isEmpty ? nil : PlaceNames.path(folder)
    }

    private func buildMoreMenu() -> NSMenu {
        let menu = NSMenu()
        if let item = desk.menuItem("New Terminal", offer: terminals.new, keyEquivalent: "t", modifiers: [.command]) {
            menu.addItem(item)
        }
        if let screen {
            menu.addItem(.separator())
            if screen.rename.shown {
                menu.addItem(
                    NSMenuItem(
                        title: "Rename…",
                        enabled: screen.rename.ready != nil,
                        toolTip: screen.rename.why.map(ChatWords.why)
                    ) { [weak self] in
                        self?.presentRenameAlert()
                    }
                )
            }
            if let item = desk.menuItem("Send Screen to Chat", offer: screen.sendScreen) {
                menu.addItem(item)
            }
            if let item = desk.menuItem("End Terminal", offer: screen.end) {
                menu.addItem(item)
            }
        }
        return menu
    }

    private func syncAlerts() {
        if let ask = screen?.paste {
            if activePastePrompt != ask.lines, let window {
                activePastePrompt = ask.lines
                let alert = NSAlert()
                alert.messageText = "Paste \(ask.lines) lines?"
                alert.informativeText = "Each line runs as a command as soon as it is pasted."
                alert.addButton(withTitle: "Paste")
                alert.addButton(withTitle: "Cancel")
                alert.beginSheetModal(for: window) { [weak self] response in
                    MainActor.assumeIsolated {
                        guard let self else { return }
                        self.activePastePrompt = nil
                        if response == .alertFirstButtonReturn {
                            self.desk.press(ask.paste)
                        } else {
                            self.desk.press(ask.keep)
                        }
                    }
                }
            }
        } else {
            activePastePrompt = nil
        }

        if let ask = screen?.ending {
            if !activeEndingPrompt, let window {
                activeEndingPrompt = true
                let alert = NSAlert()
                alert.messageText = "End Terminal?"
                alert.informativeText = ask.command.isEmpty
                    ? String(localized: "The command running in it stops.")
                    : String(localized: "\(ask.command) is running, and stops with it.")
                let endBtn = alert.addButton(withTitle: "End")
                endBtn.hasDestructiveAction = true
                alert.addButton(withTitle: "Cancel")
                alert.beginSheetModal(for: window) { [weak self] response in
                    MainActor.assumeIsolated {
                        guard let self else { return }
                        self.activeEndingPrompt = false
                        if response == .alertFirstButtonReturn {
                            self.desk.press(ask.end)
                        } else {
                            self.desk.press(ask.keep)
                        }
                    }
                }
            }
        } else {
            activeEndingPrompt = false
        }
    }

    private func presentRenameAlert() {
        guard let window, case .ready(.terminals(let renameChat, .rename(let renameView, _))) = screen?.rename else {
            return
        }
        let alert = NSAlert()
        alert.messageText = "Rename Terminal"
        alert.addButton(withTitle: "Rename")
        alert.addButton(withTitle: "Cancel")
        let field = NSTextField(string: tab?.shell?.name ?? "")
        field.placeholderString = "Name"
        field.frame = NSRect(x: 0, y: 0, width: 260, height: 24)
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.beginSheetModal(for: window) { [weak self] response in
            MainActor.assumeIsolated {
                guard let self, response == .alertFirstButtonReturn else { return }
                self.desk.act(.terminals(renameChat, .rename(view: renameView, name: field.stringValue)))
            }
        }
    }

    // MARK: - Words

    static func words(_ why: TerminalProblem) -> String {
        switch why {
        case .unreachable: String(localized: "The device couldn’t be reached in time.")
        case .notOffered: String(localized: "This device doesn’t run terminals.")
        case .ended: String(localized: "The device no longer has this terminal.")
        case .unreadable: String(localized: "Not all of it could be read in time.")
        case .said(let said): said
        }
    }

    static func words(_ problem: TerminalsProblem) -> String {
        let did = switch problem.did {
        case .send: String(localized: "Couldn’t send it to the chat")
        case .copy: String(localized: "Couldn’t copy it")
        case .end: String(localized: "Couldn’t end the terminal")
        case .rename: String(localized: "Couldn’t rename the terminal")
        }
        return "\(did): \(words(problem.why))"
    }
}
