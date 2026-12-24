import AmuxDesign
import AmuxTerminal
import AmuxValues
import AmuxWords
import GameController
import UIKit

/// A terminal of the agent's workspace, over its chat: the shell runs on the
/// agent's device, and what is typed goes straight to it, so its
/// suggestions, completion and history are its own. The row above the
/// keyboard has the keys the keyboard lacks.
///
/// A terminal out of reach keeps its last screen, dimmed, until it answers
/// again. Nothing raises a question over someone typing.
public final class TerminalPageController: AmuxViewController {
    private let surface: any TerminalSurface
    /// The terminal to open, where the page was opened for one; else the one
    /// used last, or a new one.
    private let wanted: String?
    /// Whether the row of keys stands above the keyboard, when a still says.
    private let told: Bool?
    private let openLink: @MainActor (TerminalLink) -> Void
    /// Back to the chat, which has what was sent to it, or once the shell
    /// finished.
    private let toChat: @MainActor () -> Void

    private let hands = TerminalHands()
    private var size: (cols: Int, rows: Int)?
    /// What this page opened last, to leave it by.
    private var opening: Int?
    /// The terminal the page was showing when something covered it.
    private var last: String?
    /// The terminal whose keyboard was raised, once each.
    private var raised: String?
    /// A keyboard is connected to the phone, which has the row's keys; the
    /// row still stands over the phone's own keyboard when that is up.
    private var attached = GCKeyboard.coalesced != nil

    private var lastHeaderId: String?
    private var didNotifyFinished = false
    private var wasExited = false
    private var lastDark: Bool?
    private var observers: [NSObjectProtocol] = []

    // Subviews
    private lazy var groundView = GroundView(design: design)
    private let topStack = VStackView(spacing: 0)
    private lazy var sizedElsewhereBar = TerminalNoteBarView(identifier: "terminal.raise", design: design)
    private let gridContainer = UIView()
    private let gridView = TerminalGridView()
    private let bottomBackdrop = UIView()
    private let bottomDock = VStackView(spacing: 0)
    private lazy var exitedBar = TerminalNoteBarView(identifier: "terminal.new", design: design)
    private lazy var keyRowView = TerminalKeyRowView(design: design)

    // Coming / problem overlay
    private let comingContainer = UIView()
    private lazy var openingLine = WaitingLineView(title: String(localized: "Opening a terminal"), design: design)
    private lazy var problemLabel = AmuxLabel("", role: .body, ink: design.inkMuted, alignment: .center, design: design)
    private lazy var tryAgainButton = ActionButton(
        String(localized: "Try Again"),
        kind: .outline,
        fill: false,
        identifier: "terminal.again",
        accessibilityLabel: String(localized: "Try Again"),
        design: design
    )
    private lazy var problemStack = VStackView(
        spacing: Space.m,
        alignment: .center,
        insets: UIEdgeInsets(
            top: design.metrics.gutter, left: design.metrics.gutter,
            bottom: design.metrics.gutter, right: design.metrics.gutter),
        arrangedSubviews: [problemLabel, tryAgainButton]
    )

    // Navigation chrome
    private lazy var switcherTitleLabel = AmuxLabel(
        String(localized: "Terminal"), role: .bodyEmphasis, ink: design.ink, lines: 1, design: design)
    private lazy var switcherChevron = AmuxIconView(.chevronDown, size: 14, fixed: true, tint: design.inkMuted.uiColor)
    private lazy var switcherUnderLabel = AmuxLabel("", role: .caption, ink: design.inkMuted, lines: 1, design: design)
    private lazy var switcherButton = AmuxMenuButton(
        identifier: "terminal.switcher", label: String(localized: "Terminal"), design: design)
    private lazy var moreBarButton = UIBarButtonItem(
        image: AmuxIcon.ellipsis.uiImage(size: 22), menu: nil)

    public init(
        surface: any TerminalSurface,
        terminal: String? = nil,
        keyRow: Bool? = nil,
        openLink: @escaping @MainActor (TerminalLink) -> Void,
        toChat: @escaping @MainActor () -> Void,
        design: Design = .app
    ) {
        self.surface = surface
        self.wanted = terminal
        self.told = keyRow
        self.openLink = openLink
        self.toChat = toChat
        super.init(design: design)
        navigationItem.largeTitleDisplayMode = .never
        navigationItem.backButtonDisplayMode = .minimal
    }

    isolated deinit {
        for observer in observers {
            NotificationCenter.default.removeObserver(observer)
        }
    }

    private var isDark: Bool { traitCollection.userInterfaceStyle == .dark }
    private var header: TerminalHeader? { surface.terminal?.header }
    private var screenTitle: String { header.map { TerminalWords.name($0.item) } ?? String(localized: "Terminal") }

    private struct SwitcherMenuKey: Equatable {
        let terminals: [TerminalItem]
        let activeId: String?
    }

    private struct MoreMenuKey: Equatable {
        let id: String
        let name: String
        let state: TerminalRunState
        let exited: Bool
    }

    private var lastSwitcherMenuKey: SwitcherMenuKey?
    private var lastMoreMenuKey: MoreMenuKey?
    private var hasBuiltMoreMenu = false

    public override func viewDidLoad() {
        super.viewDidLoad()
        view.addPinnedSubview(groundView)

        setupNavigation()
        setupHierarchy()
        setupGridCallbacks()
        setupKeyboardNotifications()

        view.setAmuxReport("terminal", value: "opening")
        applyAppearance()
        setNeedsUpdateProperties()
    }

    public override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        if size != nil, surface.terminal == nil {
            open(last)
        }
        syncDarkAppearance()
    }

    public override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        last = header?.id ?? last
        if let opening {
            surface.leaveTerminal(opening)
            self.opening = nil
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        let bg = UIColor(cgColor: TerminalTheme.appearance(dark: isDark).background.cgColor)
        gridContainer.backgroundColor = bg
        bottomBackdrop.backgroundColor = bg
        syncDarkAppearance()
    }

    private func syncDarkAppearance() {
        let dark = isDark
        guard lastDark != dark else { return }
        lastDark = dark
        surface.terminalAppearance(dark: dark)
    }

    private func setupNavigation() {
        switcherTitleLabel.lineBreakMode = .byTruncatingTail
        switcherUnderLabel.lineBreakMode = .byTruncatingHead
        switcherUnderLabel.isHidden = true
        let titleRow = HStackView(
            spacing: Space.xxs, alignment: .center,
            arrangedSubviews: [switcherTitleLabel, switcherChevron]
        )
        let switcherStack = VStackView(
            spacing: 0, alignment: .leading,
            arrangedSubviews: [titleRow, switcherUnderLabel]
        )
        switcherStack.maximumContentSizeCategory = .extraLarge
        switcherButton.setContent(switcherStack)
        switcherButton.accessibilityHint = String(localized: "Shows the workspace’s terminals")
        navigationItem.titleView = switcherButton

        moreBarButton.tintColor = design.ink.uiColor
        moreBarButton.accessibilityIdentifier = "terminal.more"
        moreBarButton.accessibilityLabel = String(localized: "More")
        navigationItem.rightBarButtonItem = moreBarButton
    }

    private func setupHierarchy() {
        topStack.translatesAutoresizingMaskIntoConstraints = false
        sizedElsewhereBar.isHidden = true
        topStack.addArrangedSubview(sizedElsewhereBar)

        gridContainer.translatesAutoresizingMaskIntoConstraints = false
        gridView.translatesAutoresizingMaskIntoConstraints = false
        gridContainer.addSubview(gridView)
        NSLayoutConstraint.activate([
            gridView.topAnchor.constraint(equalTo: gridContainer.topAnchor, constant: Space.xs),
            gridView.leadingAnchor.constraint(equalTo: gridContainer.leadingAnchor),
            gridView.trailingAnchor.constraint(equalTo: gridContainer.trailingAnchor),
            gridView.bottomAnchor.constraint(equalTo: gridContainer.bottomAnchor),
        ])

        comingContainer.translatesAutoresizingMaskIntoConstraints = false
        openingLine.accessibilityIdentifier = "terminal.opening"
        problemLabel.accessibilityIdentifier = "terminal.problem"
        tryAgainButton.button.onTap(owner: self) { controller in
            controller.open(controller.last ?? controller.wanted)
        }
        comingContainer.addSubview(openingLine)
        openingLine.center(in: comingContainer)
        comingContainer.addSubview(problemStack)
        problemStack.center(in: comingContainer)
        problemStack.leadingAnchor.constraint(greaterThanOrEqualTo: comingContainer.leadingAnchor).isActive = true
        problemStack.trailingAnchor.constraint(lessThanOrEqualTo: comingContainer.trailingAnchor).isActive = true
        gridContainer.addPinnedSubview(comingContainer)

        bottomBackdrop.translatesAutoresizingMaskIntoConstraints = false
        bottomDock.translatesAutoresizingMaskIntoConstraints = false
        exitedBar.isHidden = true
        keyRowView.isHidden = true
        bottomDock.addArrangedSubview(exitedBar)
        bottomDock.addArrangedSubview(keyRowView)

        view.addSubview(bottomBackdrop)
        view.addSubview(topStack)
        view.addSubview(gridContainer)
        view.addSubview(bottomDock)

        NSLayoutConstraint.activate([
            topStack.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            topStack.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            topStack.trailingAnchor.constraint(equalTo: view.trailingAnchor),

            gridContainer.topAnchor.constraint(equalTo: topStack.bottomAnchor),
            gridContainer.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            gridContainer.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            gridContainer.bottomAnchor.constraint(equalTo: bottomDock.topAnchor),

            bottomDock.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            bottomDock.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            bottomDock.bottomAnchor.constraint(equalTo: view.keyboardLayoutGuide.topAnchor),

            bottomBackdrop.topAnchor.constraint(equalTo: bottomDock.topAnchor),
            bottomBackdrop.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            bottomBackdrop.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            bottomBackdrop.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])

        keyRowView.onPress = { [weak self] key in
            guard let self else { return }
            self.hands.typed()
            self.surface.terminalRowKey(key)
        }
        keyRowView.onArm = { [weak self] twice in
            self?.surface.terminalControl(double: twice)
        }
        keyRowView.onKeyboard = { [weak self] in
            guard let self else { return }
            if self.hands.typing { self.hands.putDown() } else { self.hands.type() }
        }
    }

    private func setupGridCallbacks() {
        hands.view = gridView
        gridView.surface = surface
        gridView.sized = { [weak self] cols, rows in self?.sized(cols, rows) }
        gridView.openLink = openLink
        gridView.send = { [weak self] of in self?.send(of) }
        gridView.confirmPaste = { [weak self] text in self?.presentPasteConfirmation(text) }
        gridView.keyboardMoved = { [weak self] shown in
            guard let self, self.hands.typing != shown else { return }
            self.hands.typing = shown
            self.setNeedsUpdateProperties()
        }
        gridView.keyboardOnGlass = { [weak self] shown in
            guard let self, self.hands.onGlass != shown else { return }
            self.hands.onGlass = shown
            self.setNeedsUpdateProperties()
        }
    }

    private func setupKeyboardNotifications() {
        let center = NotificationCenter.default
        observers.append(
            center.addObserver(forName: .GCKeyboardDidConnect, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.attached = true
                    self?.setNeedsUpdateProperties()
                }
            }
        )
        observers.append(
            center.addObserver(forName: .GCKeyboardDidDisconnect, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.attached = GCKeyboard.coalesced != nil
                    self?.setNeedsUpdateProperties()
                }
            }
        )
    }

    public override func updateProperties() {
        super.updateProperties()
        let screen = surface.terminal
        _ = screen?.revision
        let header = screen?.header
        let terminals = surface.terminals
        let problem = surface.terminalProblem
        let unsent = surface.terminalUnsent
        let typing = hands.typing
        let onGlass = hands.onGlass
        let dark = isDark

        view.setAmuxReport(
            "terminal",
            value: header.map { $0.connected ? "connected" : "reconnecting" } ?? "opening"
        )

        // Grid & appearance
        let bg = UIColor(cgColor: TerminalTheme.appearance(dark: dark).background.cgColor)
        gridContainer.backgroundColor = bg
        bottomBackdrop.backgroundColor = bg
        gridView.alpha = header?.connected == false ? 0.45 : 1
        gridView.show(screen: screen, dark: dark)

        // Coming / problem overlay
        comingContainer.isHidden = screen != nil
        if screen == nil {
            if let problem {
                openingLine.isHidden = true
                problemStack.isHidden = false
                problemLabel.text = problem
                problemLabel.accessibilityValue = problem
            } else {
                openingLine.isHidden = false
                problemStack.isHidden = true
            }
        }

        // Top note (sized elsewhere)
        if let header, header.connected, !header.sizedHere, !header.exited {
            sizedElsewhereBar.isHidden = false
            sizedElsewhereBar.update(
                said: TerminalWords.sizedFor(header.sizedFor),
                action: String(localized: "Use This Phone")
            ) { [weak self] in
                self?.surface.raiseTerminal()
            }
        } else {
            sizedElsewhereBar.isHidden = true
        }

        // Bottom dock (exited note or key row)
        if let header {
            if header.exited {
                exitedBar.isHidden = false
                keyRowView.isHidden = true
                exitedBar.update(
                    said: TerminalWords.ended(header.exitCode),
                    action: String(localized: "New Terminal")
                ) { [weak self] in
                    self?.open(nil, new: true)
                }
            } else if told ?? !(attached && !onGlass) {
                exitedBar.isHidden = true
                keyRowView.isHidden = false
                keyRowView.update(keys: header.keys, control: header.control, typing: typing)
            } else {
                exitedBar.isHidden = true
                keyRowView.isHidden = true
            }
        } else {
            exitedBar.isHidden = true
            keyRowView.isHidden = true
        }

        // Navigation title & menus
        let title = header.map { TerminalWords.name($0.item) } ?? String(localized: "Terminal")
        let under = TerminalWords.under(header, unsent: unsent)
        switcherTitleLabel.text = title
        switcherButton.accessibilityLabel = title
        switcherUnderLabel.text = under
        switcherUnderLabel.isHidden = under == nil
        updateSwitcherMenu(terminals: terminals?.terminals ?? [], activeId: header?.id)
        updateMoreMenu(header: header)

        // State-transition side effects
        if header?.id != lastHeaderId {
            lastHeaderId = header?.id
            raiseKeyboard(for: header?.id)
        }
        if header?.finished == true {
            if !didNotifyFinished {
                didNotifyFinished = true
                toChat()
            }
        } else {
            didNotifyFinished = false
        }
        let exitedNow = header?.exited == true
        if exitedNow && !wasExited {
            hands.putDown()
        }
        wasExited = exitedNow
    }

    private func updateSwitcherMenu(terminals: [TerminalItem], activeId: String?) {
        let key = SwitcherMenuKey(terminals: terminals, activeId: activeId)
        guard lastSwitcherMenuKey != key else { return }
        lastSwitcherMenuKey = key
        let shellActions: [UIMenuElement] = terminals.map { item in
            UIAction(
                title: TerminalWords.line(item),
                subtitle: TerminalWords.said(item),
                state: item.id == activeId ? .on : .off
            ) { [weak self] _ in
                self?.open(item.id)
            }
        }
        let newAction = UIAction(
            title: String(localized: "New Terminal"),
            image: AmuxIcon.plus.uiImage(size: 20)
        ) { [weak self] _ in
            self?.open(nil, new: true)
        }
        var sections: [UIMenuElement] = []
        if !shellActions.isEmpty {
            sections.append(UIMenu(options: .displayInline, children: shellActions))
        }
        sections.append(UIMenu(options: .displayInline, children: [newAction]))
        switcherButton.menu = UIMenu(children: sections)
    }

    private func updateMoreMenu(header: TerminalHeader?) {
        let key = header.map {
            MoreMenuKey(id: $0.id, name: $0.item.name, state: $0.item.state, exited: $0.exited)
        }
        guard !hasBuiltMoreMenu || lastMoreMenuKey != key else { return }
        hasBuiltMoreMenu = true
        lastMoreMenuKey = key
        var actions: [UIMenuElement] = [
            UIAction(
                title: String(localized: "New Terminal"),
                image: AmuxIcon.plus.uiImage(size: 20)
            ) { [weak self] _ in
                self?.open(nil, new: true)
            },
        ]
        if let header {
            actions.append(
                UIAction(
                    title: String(localized: "Send Screen to Chat"),
                    image: AmuxIcon.messageSquareText.uiImage(size: 20)
                ) { [weak self] _ in
                    self?.send(.screen)
                }
            )
            actions.append(
                UIAction(
                    title: String(localized: "Rename…"),
                    image: AmuxIcon.pencil.uiImage(size: 20)
                ) { [weak self] _ in
                    self?.presentRenameAlert(id: header.id, currentName: header.item.name)
                }
            )
            if !header.exited {
                actions.append(
                    UIAction(
                        title: String(localized: "End Terminal"),
                        image: AmuxIcon.x.uiImage(size: 20),
                        attributes: .destructive
                    ) { [weak self] _ in
                        guard let self else { return }
                        if header.item.state == .running {
                            self.presentEndAlert(header.item)
                        } else {
                            self.surface.endTerminal(header.id)
                        }
                    }
                )
            }
        }
        moreBarButton.menu = UIMenu(children: actions)
    }

    /// The grid's first size opens the terminal at it; each after resizes it.
    private func sized(_ cols: Int, _ rows: Int) {
        let first = size == nil
        size = (cols, rows)
        if first { open(wanted) } else { surface.resizeTerminal(cols: cols, rows: rows) }
    }

    private func open(_ id: String?, new: Bool = false) {
        guard let size else { return }
        opening = surface.openTerminal(id, new: new, cols: size.cols, rows: size.rows, dark: isDark)
    }

    /// The keyboard comes up by itself where there is a prompt to type at;
    /// a command already running is there to be watched.
    private func raiseKeyboard(for id: String?) {
        guard let id, raised != id else { return }
        raised = id
        if header?.item.state == .prompt { hands.type() }
    }

    private func send(_ of: TerminalCaptureOf) {
        surface.sendToChat(of)
        toChat()
    }

    // MARK: - Alerts

    private func presentEndAlert(_ item: TerminalItem) {
        let alert = UIAlertController(
            title: String(localized: "End Terminal?"),
            message: TerminalWords.endQuestion(running: item.command),
            preferredStyle: .alert
        )
        alert.addAction(UIAlertAction(title: String(localized: "Cancel"), style: .cancel))
        alert.addAction(UIAlertAction(title: String(localized: "End"), style: .destructive) { [weak self] _ in
            self?.surface.endTerminal(item.id)
        })
        present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }

    private func presentRenameAlert(id: String, currentName: String) {
        let alert = UIAlertController(
            title: String(localized: "Rename Terminal"),
            message: nil,
            preferredStyle: .alert
        )
        alert.addTextField { field in
            field.placeholder = String(localized: "Name")
            field.text = currentName
        }
        alert.addAction(UIAlertAction(title: String(localized: "Cancel"), style: .cancel))
        alert.addAction(UIAlertAction(title: String(localized: "Rename"), style: .default) { [weak self, weak alert] _ in
            let name = alert?.textFields?.first?.text ?? ""
            self?.surface.renameTerminal(id, to: name)
        })
        present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }

    private func presentPasteConfirmation(_ text: String) {
        let alert = UIAlertController(
            title: String(localized: "Paste Several Lines?"),
            message: String(localized: "Each line runs as a command as soon as it is pasted."),
            preferredStyle: .alert
        )
        alert.addAction(UIAlertAction(title: String(localized: "Cancel"), style: .cancel))
        alert.addAction(UIAlertAction(title: String(localized: "Paste"), style: .default) { [weak self] _ in
            self?.surface.pasteTerminal(text)
        })
        present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }
}

/// A one-line note above or below the terminal grid with a trailing action.
private final class TerminalNoteBarView: AmuxView {
    private let saidLabel: AmuxLabel
    private let actionLabel: AmuxLabel
    private let actionButton: AmuxButton

    init(identifier: String, design: Design = .app) {
        self.saidLabel = AmuxLabel("", role: .detail, ink: design.inkMuted, lines: 1, design: design)
        self.actionLabel = AmuxLabel("", role: .detail, ink: design.accent, weight: .medium, lines: 1, design: design)
        self.actionButton = AmuxButton(identifier: identifier, label: "", style: .control, design: design)
        super.init(design: design)
        translatesAutoresizingMaskIntoConstraints = false
        actionLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        actionLabel.setContentHuggingPriority(.required, for: .horizontal)
        actionButton.setContent(actionLabel)
        actionButton.constrainMinSize(height: 44)
        let row = HStackView(
            spacing: Space.s,
            alignment: .center,
            insets: UIEdgeInsets(top: 0, left: design.metrics.gutter, bottom: 0, right: design.metrics.gutter),
            arrangedSubviews: [saidLabel, UIView(), actionButton]
        )
        addPinnedSubview(row)
    }

    func update(said: String, action: String, onTap: @escaping @MainActor () -> Void) {
        saidLabel.text = said
        actionLabel.text = action
        actionButton.accessibilityLabel = action
        actionButton.onTap = onTap
    }
}

/// The keys a phone's keyboard has not, above it: the shell's, or a
/// full-screen program's while one has the screen, as the runtime lists
/// them. ⌃ is armed for one key by a tap and locked by two: filled while it
/// applies, with a bar under it while it stays.
final class TerminalKeyRowView: AmuxView {
    var onPress: (@MainActor (TerminalRowKey) -> Void)?
    var onArm: (@MainActor (_ twice: Bool) -> Void)?
    var onKeyboard: (@MainActor () -> Void)?

    private let stack = HStackView(
        spacing: Space.xs,
        alignment: .fill,
        distribution: .fillEqually,
        insets: UIEdgeInsets(top: Space.xs, left: Space.s, bottom: Space.xs, right: Space.s)
    )
    private var currentKeys: [TerminalRowKey] = []
    private var buttons: [TerminalRowKey: TerminalKeyButton] = [:]
    /// When ⌃ was last tapped: the first tap arms it at once rather than
    /// waiting to see whether another follows.
    private var armedAt: Date?

    /// The keys held to go on.
    private static let repeats: Set<TerminalRowKey> = [.up, .down, .left, .right, .space]

    override init(design: Design = .app, frame: CGRect = .zero) {
        super.init(design: design, frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(stack)
    }

    func update(keys: [TerminalRowKey], control: TerminalControlKey, typing: Bool) {
        if keys != currentKeys {
            currentKeys = keys
            for subview in stack.arrangedSubviews {
                stack.removeArrangedSubview(subview)
                subview.removeFromSuperview()
            }
            buttons.removeAll()
            for key in keys {
                let button = TerminalKeyButton(
                    key: key,
                    repeats: Self.repeats.contains(key),
                    design: design
                ) { [weak self] in
                    self?.pressed(key)
                }
                buttons[key] = button
                stack.addArrangedSubview(button)
            }
        }
        for key in keys {
            guard let button = buttons[key] else { continue }
            let armed = key == .control && control != .off
            let locked = key == .control && control == .locked
            button.update(
                armed: armed,
                locked: locked,
                typing: typing,
                label: Self.spoken(key, typing: typing),
                value: armed ? (locked ? String(localized: "Locked on") : String(localized: "On for the next key")) : nil
            )
        }
    }

    private func pressed(_ key: TerminalRowKey) {
        switch key {
        case .control:
            let now = Date.now
            let twice = armedAt.map { now.timeIntervalSince($0) < 0.35 } ?? false
            armedAt = twice ? nil : now
            onArm?(twice)
        case .keyboard:
            onKeyboard?()
        default:
            onPress?(key)
        }
    }

    static func label(_ key: TerminalRowKey) -> String {
        switch key {
        case .tab: String(localized: "Tab")
        case .right: "→"
        case .up: "↑"
        case .down: "↓"
        case .left: "←"
        case .controlC: "^C"
        case .escape: String(localized: "Esc")
        case .control: String(localized: "Ctrl")
        case .quit: "q"
        case .space: String(localized: "Space")
        case .keyboard: ""
        }
    }

    static func spoken(_ key: TerminalRowKey, typing: Bool) -> String {
        switch key {
        case .tab: String(localized: "Tab")
        case .right: String(localized: "Right arrow")
        case .up: String(localized: "Up arrow")
        case .down: String(localized: "Down arrow")
        case .left: String(localized: "Left arrow")
        case .controlC: String(localized: "Control C")
        case .escape: String(localized: "Escape")
        case .control: String(localized: "Control")
        case .quit: String(localized: "Q, quit")
        case .space: String(localized: "Space")
        case .keyboard: typing ? String(localized: "Hide keyboard") : String(localized: "Show keyboard")
        }
    }
}

private final class TerminalKeyButton: UIControl {
    private let key: TerminalRowKey
    private let repeats: Bool
    private let design: Design
    private let fire: @MainActor () -> Void

    private let titleLabel = UILabel()
    private var iconView: AmuxIconView?
    private let lockBar = UIView()
    private var armed = false
    private var repeatDelay: Timer?
    private var repeatTick: Timer?

    init(key: TerminalRowKey, repeats: Bool, design: Design, fire: @escaping @MainActor () -> Void) {
        self.key = key
        self.repeats = repeats
        self.design = design
        self.fire = fire
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: 40)
        layer.cornerRadius = 8
        layer.cornerCurve = .continuous
        isAccessibilityElement = true
        accessibilityTraits = [.button]
        accessibilityIdentifier = "terminal.key.\(key)"

        if key == .keyboard {
            let icon = AmuxIconView(.keyboard, size: 20, fixed: true, tint: design.ink.uiColor)
            icon.isUserInteractionEnabled = false
            addSubview(icon)
            icon.center(in: self)
            iconView = icon
        } else {
            titleLabel.translatesAutoresizingMaskIntoConstraints = false
            titleLabel.text = TerminalKeyRowView.label(key)
            titleLabel.font = Faces.font(family: design.faces.body, size: 15, weight: .medium, italic: false)
            titleLabel.textAlignment = .center
            titleLabel.isUserInteractionEnabled = false
            addSubview(titleLabel)
            titleLabel.center(in: self)
        }

        lockBar.translatesAutoresizingMaskIntoConstraints = false
        lockBar.layer.cornerRadius = 1
        lockBar.isHidden = true
        lockBar.isUserInteractionEnabled = false
        addSubview(lockBar)
        NSLayoutConstraint.activate([
            lockBar.widthAnchor.constraint(equalToConstant: 14),
            lockBar.heightAnchor.constraint(equalToConstant: 2),
            lockBar.centerXAnchor.constraint(equalTo: centerXAnchor),
            lockBar.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -Space.xs),
        ])

        if repeats {
            addTarget(self, action: #selector(touchBegan), for: .touchDown)
            addTarget(
                self, action: #selector(touchEnded),
                for: [.touchUpInside, .touchUpOutside, .touchCancel, .touchDragExit])
        } else {
            addAction(UIAction { [weak self] _ in self?.fire() }, for: .touchUpInside)
        }
        applyVisuals()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    isolated deinit {
        repeatDelay?.invalidate()
        repeatTick?.invalidate()
    }

    func update(armed: Bool, locked: Bool, typing: Bool, label: String, value: String?) {
        self.armed = armed
        accessibilityLabel = label
        accessibilityValue = value
        iconView?.icon = typing ? .keyboardOff : .keyboard
        lockBar.isHidden = !locked
        applyVisuals()
    }

    override var isHighlighted: Bool {
        didSet { if isHighlighted != oldValue { alpha = isHighlighted ? 0.5 : 1 } }
    }

    override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
        bounds.insetBy(dx: -Space.xs / 2, dy: -Space.xs / 2).contains(point)
    }

    override var accessibilityFrame: CGRect {
        get {
            let base = super.accessibilityFrame
            guard !base.isNull, !base.isEmpty else { return base }
            let dx = min(0, (base.width - AmuxButton.minimumTouchTarget) / 2)
            let dy = min(0, (base.height - AmuxButton.minimumTouchTarget) / 2)
            return base.insetBy(dx: dx, dy: dy)
        }
        set { super.accessibilityFrame = newValue }
    }

    override func accessibilityActivate() -> Bool {
        fire()
        return true
    }

    private func applyVisuals() {
        backgroundColor = armed ? design.ink.uiColor : design.sunken.uiColor
        let fg = armed ? design.ground.uiColor : design.ink.uiColor
        titleLabel.textColor = fg
        iconView?.tintColor = fg
        lockBar.backgroundColor = fg
    }

    @objc private func touchBegan() {
        stopRepeat()
        fire()
        repeatDelay = Timer.scheduledTimer(withTimeInterval: 0.4, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.fire()
                self.repeatTick = Timer.scheduledTimer(withTimeInterval: 0.08, repeats: true) { [weak self] _ in
                    MainActor.assumeIsolated { self?.fire() }
                }
            }
        }
    }

    @objc private func touchEnded() {
        stopRepeat()
    }

    private func stopRepeat() {
        repeatDelay?.invalidate()
        repeatDelay = nil
        repeatTick?.invalidate()
        repeatTick = nil
    }
}
