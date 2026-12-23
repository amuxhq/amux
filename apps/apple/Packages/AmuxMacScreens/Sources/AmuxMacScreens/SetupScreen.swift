import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import QuartzCore

/// The size of the window while setting up: compact, the words on the left
/// and the drawing on the right.
public enum SetupWindowSize {
    public static let size = CGSize(width: 960, height: 580)
}

/// Setting up, one step a screen, as the core has the step on show: the
/// step's words and choices on the left with Not Now, four dots for where
/// the run is and the step's own action along the bottom; on the right one
/// line drawing that builds across the steps. Escape is Not Now and Return
/// the step's action, as on the terminal.
public final class SetupScreenView: MacWindowGroundView {
    private let desk: DeskDoing
    private var step: SetupStepView
    private var profile: ByteKey
    private var account: AmuxAppCore.AccountView?

    public var configuresWindowChrome: Bool = true
    private var windowChrome: MacWindowChrome?
    private weak var chromeWindow: NSWindow?

    private let scrollView = NSScrollView()
    private let documentView = MacView()
    private let wordsColumn = MacVStackView(spacing: 0, alignment: .leading)
    private let stepHost = MacView()
    private var activeStepKind: StepKind?
    private var welcomeView: SetupWelcomeView?
    private var pairPhoneView: SetupPairPhoneView?
    private var keepReachableView: SetupKeepReachableView?
    private var signInView: SetupSignInView?
    private var repositoriesView: SetupRepositoriesView?
    private let problemView: SetupProblemView
    private let buttonsBar: SetupButtonsBar
    private let leftColumn = MacView()

    private let drawingPanel = MacView()
    private let drawingHairline = MacHairlineView(axis: .vertical)
    private let drawingView: SetupDrawingView

    private enum StepKind: Equatable {
        case welcome, pairPhone, keepReachable, signIn, repositories
    }

    public init(
        step: SetupStepView,
        profile: ByteKey,
        account: AmuxAppCore.AccountView?,
        desk: DeskDoing
    ) {
        self.step = step
        self.profile = profile
        self.account = account
        self.desk = desk
        self.problemView = SetupProblemView(desk: desk)
        self.buttonsBar = SetupButtonsBar(step: step, account: account, desk: desk)
        self.drawingView = SetupDrawingView(scene: SetupScene(step))
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        leftColumn.translatesAutoresizingMaskIntoConstraints = false
        leftColumn.widthAnchor.constraint(greaterThanOrEqualToConstant: 440).isActive = true

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.scrollerStyle = .overlay
        // The window has no title bar band of its own: the words' 64 points
        // already clear the traffic lights.
        scrollView.automaticallyAdjustsContentInsets = false

        documentView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.documentView = documentView

        stepHost.translatesAutoresizingMaskIntoConstraints = false
        wordsColumn.addArrangedSubview(stepHost)
        wordsColumn.addArrangedSubview(problemView)
        wordsColumn.setCustomSpacing(14, after: stepHost)
        stepHost.pinHorizontal(to: wordsColumn)
        problemView.pinHorizontal(to: wordsColumn)

        documentView.addSubview(wordsColumn)
        let maxWordsWidth = wordsColumn.widthAnchor.constraint(lessThanOrEqualToConstant: 460)
        let fillWordsWidth = wordsColumn.widthAnchor.constraint(equalTo: documentView.widthAnchor, constant: -88)
        // Just below the window's own size, so the words fill what the
        // window has rather than the window shrinking to the words, and
        // above the labels' wish to keep to their words' width.
        fillWordsWidth.priority = NSLayoutConstraint.Priority(NSLayoutConstraint.Priority.windowSizeStayPut.rawValue - 1)

        NSLayoutConstraint.activate([
            documentView.topAnchor.constraint(equalTo: scrollView.contentView.topAnchor),
            documentView.leadingAnchor.constraint(equalTo: scrollView.contentView.leadingAnchor),
            documentView.widthAnchor.constraint(equalTo: scrollView.contentView.widthAnchor),
            wordsColumn.topAnchor.constraint(equalTo: documentView.topAnchor, constant: 64),
            wordsColumn.leadingAnchor.constraint(equalTo: documentView.leadingAnchor, constant: 44),
            wordsColumn.trailingAnchor.constraint(lessThanOrEqualTo: documentView.trailingAnchor, constant: -44),
            wordsColumn.bottomAnchor.constraint(equalTo: documentView.bottomAnchor, constant: -24),
            maxWordsWidth,
            fillWordsWidth,
        ])

        leftColumn.addSubview(scrollView)
        leftColumn.addSubview(buttonsBar)
        NSLayoutConstraint.activate([
            scrollView.topAnchor.constraint(equalTo: leftColumn.topAnchor),
            scrollView.leadingAnchor.constraint(equalTo: leftColumn.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: leftColumn.trailingAnchor),
            scrollView.bottomAnchor.constraint(equalTo: buttonsBar.topAnchor),
            buttonsBar.leadingAnchor.constraint(equalTo: leftColumn.leadingAnchor),
            buttonsBar.trailingAnchor.constraint(equalTo: leftColumn.trailingAnchor),
            buttonsBar.bottomAnchor.constraint(equalTo: leftColumn.bottomAnchor),
        ])

        drawingPanel.translatesAutoresizingMaskIntoConstraints = false
        drawingPanel.constrainSize(width: 420)
        drawingPanel.addSubview(drawingView)
        drawingPanel.addSubview(drawingHairline)
        NSLayoutConstraint.activate([
            drawingHairline.topAnchor.constraint(equalTo: drawingPanel.topAnchor),
            drawingHairline.bottomAnchor.constraint(equalTo: drawingPanel.bottomAnchor),
            drawingHairline.leadingAnchor.constraint(equalTo: drawingPanel.leadingAnchor),
            drawingView.leadingAnchor.constraint(equalTo: drawingPanel.leadingAnchor, constant: 8),
            drawingView.trailingAnchor.constraint(equalTo: drawingPanel.trailingAnchor, constant: -8),
            drawingView.topAnchor.constraint(equalTo: drawingPanel.topAnchor),
            drawingView.bottomAnchor.constraint(equalTo: drawingPanel.bottomAnchor),
        ])

        addSubview(leftColumn)
        addSubview(drawingPanel)
        NSLayoutConstraint.activate([
            leftColumn.topAnchor.constraint(equalTo: topAnchor),
            leftColumn.leadingAnchor.constraint(equalTo: leadingAnchor),
            leftColumn.bottomAnchor.constraint(equalTo: bottomAnchor),
            leftColumn.trailingAnchor.constraint(equalTo: drawingPanel.leadingAnchor),
            drawingPanel.topAnchor.constraint(equalTo: topAnchor),
            drawingPanel.trailingAnchor.constraint(equalTo: trailingAnchor),
            drawingPanel.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])

        update(step: step, profile: profile, account: account)
        applyAppearance()
    }

    public func update(step: SetupStepView, profile: ByteKey, account: AmuxAppCore.AccountView?) {
        let stepChanged = self.step.step != step.step
        if stepChanged { leftColumn.crossFade() }
        self.step = step
        self.profile = profile
        self.account = account

        drawingView.update(scene: SetupScene(step), animated: true)
        buttonsBar.update(step: step, account: account)
        problemView.update(problem: step.problem)

        let nextKind: StepKind = switch step.screen {
        case .welcome: .welcome
        case .pairPhone: .pairPhone
        case .keepReachable: .keepReachable
        case .signIn: .signIn
        case .repositories: .repositories
        }

        if nextKind != activeStepKind {
            clearStepViews()
            activeStepKind = nextKind
        }

        switch step.screen {
        case .welcome(let welcome):
            if let existing = welcomeView {
                existing.update(welcome: welcome, profile: profile)
            } else {
                let view = SetupWelcomeView(welcome: welcome, profile: profile, desk: desk)
                welcomeView = view
                stepHost.addPinnedSubview(view)
            }
        case .pairPhone(let pairing):
            if let existing = pairPhoneView {
                existing.update(pairing: pairing, paired: step.paired, account: account)
            } else {
                let view = SetupPairPhoneView(pairing: pairing, paired: step.paired, account: account, desk: desk)
                pairPhoneView = view
                stepHost.addPinnedSubview(view)
            }
        case .keepReachable(let reachable):
            if let existing = keepReachableView {
                existing.update(reachable: reachable)
            } else {
                let view = SetupKeepReachableView(reachable: reachable, desk: desk)
                keepReachableView = view
                stepHost.addPinnedSubview(view)
            }
        case .signIn(let signIn):
            if let existing = signInView {
                existing.update(signIn: signIn, order: step.order, paired: step.paired, account: account)
            } else {
                let view = SetupSignInView(
                    signIn: signIn,
                    order: step.order,
                    paired: step.paired,
                    account: account,
                    desk: desk
                )
                signInView = view
                stepHost.addPinnedSubview(view)
            }
        case .repositories(let repositories):
            if let existing = repositoriesView {
                existing.update(repositories: repositories, profile: profile)
            } else {
                let view = SetupRepositoriesView(repositories: repositories, profile: profile, desk: desk)
                repositoriesView = view
                stepHost.addPinnedSubview(view)
            }
        }

        if stepChanged {
            scrollView.contentView.setBoundsOrigin(.zero)
            scrollView.reflectScrolledClipView(scrollView.contentView)
        }
    }

    private func clearStepViews() {
        for view in [welcomeView, pairPhoneView, keepReachableView, signInView, repositoriesView] as [NSView?] {
            view?.removeFromSuperview()
        }
        welcomeView = nil
        pairPhoneView = nil
        keepReachableView = nil
        signInView = nil
        repositoriesView = nil
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if configuresWindowChrome, let window {
            if windowChrome == nil || chromeWindow !== window {
                chromeWindow = window
                windowChrome = MacWindowChrome(window: window)
            }
        } else {
            windowChrome = nil
            chromeWindow = nil
        }
    }

    public override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsContent)
        drawingPanel.layer?.backgroundColor = resolvedCGColor(Palette.nsSidebar)
    }

    public override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let isEscape = (event.keyCode == 53 && mods.isEmpty)
            || (mods == .command && event.charactersIgnoringModifiers == ".")
        let isReturn = (event.keyCode == 36 || event.keyCode == 76) && mods.isEmpty

        // Escape while the Mac is being named puts its name back; the field
        // hears it after this.
        if isEscape, let editor = window?.firstResponder as? NSText, editor.isDescendant(of: self) {
            return super.performKeyEquivalent(with: event)
        }
        if isEscape {
            if let cancelOffer = currentCancelOffer(), cancelOffer.ready != nil {
                desk.press(cancelOffer)
                return true
            }
        }
        if isReturn {
            if let defaultOffer = currentDefaultOffer(), defaultOffer.ready != nil {
                desk.press(defaultOffer)
                return true
            }
        }
        return super.performKeyEquivalent(with: event)
    }

    private func currentCancelOffer() -> Offer? {
        if case .pairPhone(let pairing) = step.screen, let ask = pairing.ask, !ask.waiting {
            return ask.no
        }
        // In the help, Escape goes back to the code.
        if case .pairPhone(let pairing) = step.screen, pairing.wayRound, pairing.ask == nil, step.paired == nil {
            if case .throughAccount = pairing.way {} else { return pairing.showWayRound }
        }
        return step.later.shown ? step.later : nil
    }

    private func currentDefaultOffer() -> Offer? {
        switch step.screen {
        case .welcome, .keepReachable, .repositories:
            return step.next
        case .pairPhone:
            return nil
        case .signIn(let signIn):
            if account?.signingIn != nil { return nil }
            switch signIn.offer {
            case .received(_, _, _, _, _, let accept, _)?: return accept
            case .mayMake(_, _, _, let make, _)?: return make
            case nil: return signIn.signIn
            }
        }
    }
}

extension SetupScene {
    /// The moment of the run a step shows.
    init(_ step: SetupStepView) {
        switch step.screen {
        case .welcome: self = .welcome
        case .pairPhone(let pairing):
            if step.paired != nil {
                self = .paired
            } else if pairing.ask != nil {
                self = .pair
            } else if case .throughAccount = pairing.way {
                self = .pairAccount
            } else if pairing.wayRound {
                self = .pairHelp
            } else {
                self = .pair
            }
        case .keepReachable: self = step.phone ? .paired : .welcome
        case .signIn: self = step.phone ? .signIn : .signInAlone
        case .repositories: self = step.phone ? .repositories : .repositoriesAlone
        }
    }
}

/// A path under the home folder as `~/…`.
func tilde(_ path: String) -> String {
    let home = FileManager.default.homeDirectoryForCurrentUser.path
    guard path == home || path.hasPrefix(home + "/") else { return path }
    return "~" + path.dropFirst(home.count)
}

// MARK: - Shared Setup Subviews

private final class SetupHeadingView: MacView {
    private let titleLabel: MacLabel
    private let subLabel: MacLabel

    init(_ title: String, _ sub: String? = nil) {
        self.titleLabel = MacLabel(title, size: .heading, weight: .semibold, color: Palette.nsText, lines: 0)
        self.subLabel = MacLabel("", size: .callout, color: Palette.nsTextSecondary, lines: 0)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let stack = MacVStackView(spacing: 8, alignment: .leading, arrangedSubviews: [titleLabel, subLabel])
        addPinnedSubview(stack)
        titleLabel.pinHorizontal(to: stack)
        subLabel.pinHorizontal(to: stack)
        update(title, sub)
    }

    func update(_ title: String, _ sub: String? = nil) {
        titleLabel.stringValue = title
        if let sub, !sub.isEmpty {
            let paragraph = NSMutableParagraphStyle()
            paragraph.lineSpacing = 3
            subLabel.attributedStringValue = NSAttributedString(
                string: sub,
                attributes: [
                    .font: Faces.ui(.callout),
                    .foregroundColor: Palette.nsTextSecondary,
                    .paragraphStyle: paragraph,
                ]
            )
            subLabel.isHidden = false
        } else {
            subLabel.isHidden = true
        }
    }
}

private final class SetupProblemView: MacView {
    private let desk: DeskDoing
    private var problem: SetupProblem?
    private let label = MacLabel("", size: .meta, color: Palette.nsFailure, lines: 0, selectable: true)
    private let dismissButton: MacButton

    init(desk: DeskDoing) {
        self.desk = desk
        let icon = MacIconView(.x, size: 11, tint: Palette.nsTextSecondary, optical: false)
        let holder = NSView()
        holder.translatesAutoresizingMaskIntoConstraints = false
        holder.addSubview(icon)
        icon.center(in: holder)
        self.dismissButton = MacButton(label: "Dismiss", help: "Dismiss", cornerRadius: Radius.tag, content: holder)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        dismissButton.constrainSize(width: 20, height: 20)
        dismissButton.onClick = { [weak self] in
            guard let self, let problem = self.problem else { return }
            self.desk.press(problem.putAway)
        }
        let row = MacHStackView(spacing: 8, alignment: .top, arrangedSubviews: [label, dismissButton])
        addPinnedSubview(row)
        isHidden = true
    }

    func update(problem: SetupProblem?) {
        self.problem = problem
        guard let problem else {
            isHidden = true
            return
        }
        isHidden = false
        label.stringValue = NoticeWords.notTaken(problem.why)
        dismissButton.isHidden = !problem.putAway.shown
        dismissButton.isEnabled = problem.putAway.ready != nil
        dismissButton.toolTip = problem.putAway.why.map(ChatWords.why) ?? "Dismiss"
    }
}

private final class SetupButtonsBar: MacView {
    private let desk: DeskDoing
    private var step: SetupStepView
    private var account: AmuxAppCore.AccountView?

    private let hairline = MacHairlineView(axis: .horizontal)
    private let notNowButton = MacPillButton("Not now", style: .quiet)
    private let dots = SetupDotsView()
    private let spinner = NSProgressIndicator()
    private let primaryStack = MacHStackView(spacing: 8, alignment: .centerY)
    private var primaryButtons: [PrimaryButton] = []

    private struct PrimaryButton: Equatable {
        let title: String
        let style: MacPillButton.Style
        let offer: Offer
    }

    init(step: SetupStepView, account: AmuxAppCore.AccountView?, desk: DeskDoing) {
        self.step = step
        self.account = account
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: 60)

        notNowButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.step.later)
        }

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small

        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 8,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 20, bottom: 0, right: 20),
            arrangedSubviews: [notNowButton, dots, spacer, spinner, primaryStack]
        )
        row.setCustomSpacing(18, after: notNowButton)
        row.setCustomSpacing(12, after: spinner)

        addPinnedSubview(row)
        addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.topAnchor.constraint(equalTo: topAnchor),
            hairline.leadingAnchor.constraint(equalTo: leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])

        update(step: step, account: account)
    }

    private var asked: Bool {
        if case .pairPhone(let pairing) = step.screen, let ask = pairing.ask { !ask.waiting } else { false }
    }

    func update(step: SetupStepView, account: AmuxAppCore.AccountView?) {
        self.step = step
        self.account = account

        let showNotNow = step.later.shown && !asked
        notNowButton.isHidden = !showNotNow
        notNowButton.isEnabled = step.later.ready != nil
        notNowButton.toolTip = step.later.why.map(ChatWords.why)

        dots.update(at: max(0, Int(step.part) - 1))

        let working = step.next.working || step.later.working
        spinner.isHidden = !working
        if working {
            spinner.startAnimation(nil)
        } else {
            spinner.stopAnimation(nil)
        }

        let buttons = primary(for: step, account: account).filter(\.offer.shown)
        guard buttons != primaryButtons else { return }
        primaryButtons = buttons
        for subview in primaryStack.arrangedSubviews { subview.removeFromSuperview() }
        for primary in buttons {
            let button = MacPillButton(primary.title, style: primary.style) { [weak self] in
                self?.desk.press(primary.offer)
            }
            button.isEnabled = primary.offer.ready != nil
            button.toolTip = primary.offer.why.map(ChatWords.why)
            primaryStack.addArrangedSubview(button)
        }
    }

    private func primary(for step: SetupStepView, account: AmuxAppCore.AccountView?) -> [PrimaryButton] {
        switch step.screen {
        case .welcome:
            return [PrimaryButton(title: "Get Started", style: .prominent, offer: step.next)]
        case .keepReachable, .repositories:
            return [PrimaryButton(title: "Continue", style: .prominent, offer: step.next)]
        case .pairPhone:
            return []
        case .signIn(let signIn):
            if let signing = account?.signingIn {
                return [PrimaryButton(title: "Cancel", style: .quiet, offer: signing.cancel)]
            }
            switch signIn.offer {
            case .received(_, _, _, _, _, let accept, let decline)?:
                return [
                    PrimaryButton(title: "Use Another Account", style: .quiet, offer: decline),
                    PrimaryButton(title: "Continue", style: .prominent, offer: accept),
                ]
            case .mayMake(_, let device, _, let make, _)?:
                return [PrimaryButton(title: "Sign in \(device)", style: .prominent, offer: make)]
            case nil:
                return [PrimaryButton(title: "Sign In…", style: .prominent, offer: signIn.signIn)]
            }
        }
    }
}

private final class SetupDotsView: MacView {
    private var dots: [MacSurfaceView] = []
    private var widthConstraints: [NSLayoutConstraint] = []
    private var currentIndex = 0

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false
        let row = MacHStackView(spacing: 6, alignment: .centerY)
        for _ in 0..<4 {
            let dot = MacSurfaceView(cornerRadius: 3)
            dot.heightAnchor.constraint(equalToConstant: 6).isActive = true
            let w = dot.widthAnchor.constraint(equalToConstant: 6)
            w.isActive = true
            dots.append(dot)
            widthConstraints.append(w)
            row.addArrangedSubview(dot)
        }
        addPinnedSubview(row)
        setAccessibilityElement(true)
        setAccessibilityRole(.progressIndicator)
        update(at: 0, animated: false)
    }

    func update(at index: Int, animated: Bool = true) {
        currentIndex = index
        setAccessibilityLabel("Part \(index + 1) of 4")
        let apply = {
            for i in 0..<self.dots.count {
                self.widthConstraints[i].constant = i == index ? 18 : 6
                self.dots[i].fillColor =
                    i == index ? Palette.nsText
                    : i < index ? Palette.nsTextSecondary
                    : Palette.nsTextQuaternary
            }
        }
        if animated && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion && window != nil {
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.3
                ctx.allowsImplicitAnimation = true
                apply()
                layoutSubtreeIfNeeded()
            }
        } else {
            apply()
        }
    }
}

private extension NSView {
    /// Across `stack` from its leading edge, as wide as the stack up to the
    /// view's own width cap: the cap stops the view, not the stack, which
    /// keeps the width of the words around it. The pull to fill sits above
    /// the words' wish to keep to their width and below the column's own
    /// pull to fill the window.
    func spanCapped(_ stack: NSView) {
        translatesAutoresizingMaskIntoConstraints = false
        let fill = widthAnchor.constraint(equalTo: stack.widthAnchor)
        fill.priority = NSLayoutConstraint.Priority(400)
        NSLayoutConstraint.activate([
            leadingAnchor.constraint(equalTo: stack.leadingAnchor),
            trailingAnchor.constraint(lessThanOrEqualTo: stack.trailingAnchor),
            fill,
        ])
    }
}

@MainActor
private func makeChoicesBox(arrangedSubviews: [NSView]) -> MacSurfaceView {
    let box = MacSurfaceView(
        fill: Palette.nsRaised,
        border: Palette.nsEdge,
        borderWidth: 1,
        cornerRadius: Radius.card
    )
    let stack = MacVStackView(
        spacing: 12,
        alignment: .leading,
        insets: NSEdgeInsets(top: 14, left: 16, bottom: 14, right: 16),
        arrangedSubviews: arrangedSubviews
    )
    box.addPinnedSubview(stack)
    box.widthAnchor.constraint(lessThanOrEqualToConstant: 400).isActive = true
    for view in arrangedSubviews {
        view.pinHorizontal(to: stack, leading: 16, trailing: 16)
    }
    return box
}

// MARK: - Welcome

private final class SetupWelcomeView: MacView {
    private let desk: DeskDoing
    private var welcome: SetupWelcome

    private let machineRow: MachineNameRowView
    private let agentsStack = MacVStackView(spacing: 0, alignment: .leading)
    private var agentRows: [String: ReadyRowView] = [:]
    private var agentOrder: [String] = []
    private let reportsCheckbox = MacCheckboxView(title: "Send a report automatically when something goes wrong")

    init(
        welcome: SetupWelcome,
        profile: ByteKey,
        desk: DeskDoing
    ) {
        self.welcome = welcome
        self.desk = desk
        self.machineRow = MachineNameRowView(name: welcome.name, keep: welcome.keepName, profile: profile, desk: desk)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let heading = SetupHeadingView(
            "Welcome to amux",
            "Agents run on this Mac. Follow them, answer them and start new ones from your phone."
        )

        let topRule = MacHairlineView(axis: .horizontal)
        let listContainer = MacVStackView(spacing: 0, alignment: .leading, arrangedSubviews: [machineRow, agentsStack])
        // Drawn over the first row, as each row's own rule is over its foot.
        machineRow.addSubview(topRule)
        topRule.pinHorizontal(to: machineRow)
        topRule.topAnchor.constraint(equalTo: machineRow.topAnchor).isActive = true
        machineRow.pinHorizontal(to: listContainer)
        agentsStack.pinHorizontal(to: listContainer)

        reportsCheckbox.onToggle = { [weak self] _ in
            guard let self else { return }
            self.desk.press(self.welcome.reports.turn)
        }

        let noteLabel = MacLabel(
            "amux counts how it’s used, never what you write.",
            size: .meta,
            color: Palette.nsTextTertiary,
            lines: 0
        )
        let noteRow = MacHStackView(spacing: 4, alignment: .centerY, arrangedSubviews: [noteLabel])
        if let page = URL(string: "https://amux.sh/docs/understand/what-amux-sends") {
            let link = MacInlineLink("What amux sends", size: .meta) { Outside.current.open(page) }
            noteRow.addArrangedSubview(link)
        }
        let noteHolder = NSView()
        noteHolder.translatesAutoresizingMaskIntoConstraints = false
        noteHolder.addSubview(noteRow)
        NSLayoutConstraint.activate([
            noteRow.topAnchor.constraint(equalTo: noteHolder.topAnchor),
            noteRow.leadingAnchor.constraint(equalTo: noteHolder.leadingAnchor, constant: 24),
            noteRow.trailingAnchor.constraint(lessThanOrEqualTo: noteHolder.trailingAnchor),
            noteRow.bottomAnchor.constraint(equalTo: noteHolder.bottomAnchor),
        ])

        let root = MacVStackView(
            spacing: 0,
            alignment: .leading,
            arrangedSubviews: [heading, listContainer, reportsCheckbox, noteHolder]
        )
        root.setCustomSpacing(24, after: heading)
        root.setCustomSpacing(20, after: listContainer)
        root.setCustomSpacing(6, after: reportsCheckbox)
        addPinnedSubview(root)

        heading.pinHorizontal(to: root)
        listContainer.pinHorizontal(to: root)
        reportsCheckbox.pinHorizontal(to: root)
        noteHolder.pinHorizontal(to: root)

        update(welcome: welcome, profile: profile)
    }

    func update(welcome: SetupWelcome, profile: ByteKey) {
        self.welcome = welcome
        machineRow.update(name: welcome.name, keep: welcome.keepName, profile: profile)

        let providers = welcome.agents.map(\.provider)
        if providers != agentOrder {
            agentOrder = providers
            for view in agentsStack.arrangedSubviews {
                agentsStack.removeArrangedSubview(view)
                view.removeFromSuperview()
            }
            agentRows.removeAll()
            for agent in welcome.agents {
                let row = ReadyRowView(agent: agent)
                agentRows[agent.provider] = row
                agentsStack.addArrangedSubview(row)
                row.pinHorizontal(to: agentsStack)
            }
        } else {
            for agent in welcome.agents {
                agentRows[agent.provider]?.update(agent: agent)
            }
        }

        reportsCheckbox.isOn = welcome.reports.on
        reportsCheckbox.isEnabled = welcome.reports.turn.ready != nil
        reportsCheckbox.toolTip = welcome.reports.turn.why.map(ChatWords.why)
    }
}

private final class ReadyRowView: MacView {
    private let iconView: MacIconView
    private let nameLabel = MacLabel("", size: .body, color: Palette.nsText, lines: 1)
    private let detailLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 1)
    private let stateStack = MacHStackView(spacing: 4, alignment: .centerY)
    private let signInLabel = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0)

    init(agent: SetupReadiness) {
        self.iconView = MacIconView(
            ProviderMark.glyph(agent.provider) ?? .icon(.agent),
            size: 18,
            tint: Palette.nsTextSecondary,
            brand: true,
            optical: false
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let iconBox = NSView()
        iconBox.translatesAutoresizingMaskIntoConstraints = false
        iconBox.constrainSize(width: 20, height: 20)
        iconBox.addSubview(iconView)
        iconView.center(in: iconBox)

        let textStack = MacVStackView(spacing: 1, alignment: .leading, arrangedSubviews: [nameLabel, detailLabel, signInLabel])
        let spacer = NSView()
        spacer.translatesAutoresizingMaskIntoConstraints = false
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 11, left: 2, bottom: 11, right: 2),
            arrangedSubviews: [iconBox, textStack, spacer, stateStack]
        )
        let hairline = MacHairlineView(axis: .horizontal)
        addPinnedSubview(row)
        addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: trailingAnchor),
            hairline.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        update(agent: agent)
    }

    func update(agent: SetupReadiness) {
        let installed: Bool = if case .notInstalled = agent.state { false } else { true }
        iconView.glyph = ProviderMark.glyph(agent.provider) ?? .icon(.agent)
        iconView.alphaValue = installed ? 1 : 0.72
        nameLabel.stringValue = agent.name
        detailLabel.stringValue = !installed ? "Optional" : (agent.version.isEmpty ? "Installed" : agent.version)

        for subview in stateStack.arrangedSubviews {
            stateStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }
        stateStack.spacing = 5
        signInLabel.isHidden = true
        switch agent.state {
        case .notInstalled(let urlString):
            stateStack.spacing = 0
            stateStack.addArrangedSubview(MacLabel("Not installed", size: .meta, color: Palette.nsTextTertiary, lines: 1))
            if let url = URL(string: urlString), !url.absoluteString.isEmpty {
                stateStack.addArrangedSubview(MacLabel(" · ", size: .meta, color: Palette.nsTextTertiary, lines: 1))
                let installLink = MacInlineLink("Install…", size: .meta) { Outside.current.open(url) }
                stateStack.addArrangedSubview(installLink)
            }
        case .signedOut(let hint):
            let lbl = MacLabel("Not signed in", size: .meta, color: Palette.nsCaution, lines: 1)
            stateStack.addArrangedSubview(lbl)
            let steps = hint.trimmingCharacters(in: CharacterSet(charactersIn: ". \n"))
            signInLabel.stringValue = steps.isEmpty ? "Sign it in from a terminal." : "\(steps) in a terminal."
            signInLabel.isHidden = false
        case .signedIn:
            stateStack.addArrangedSubview(MacIconView(.check, size: 12, tint: Palette.nsTextSecondary))
            stateStack.addArrangedSubview(MacLabel("Signed in", size: .meta, color: Palette.nsTextSecondary, lines: 1))
        case .checking:
            stateStack.addArrangedSubview(MacLabel("Checking…", size: .meta, color: Palette.nsTextTertiary, lines: 1))
        }
    }
}

/// This Mac's name, the one every paired device sees, written in place.
/// Escape puts back the name it had.
private final class MachineNameRowView: MacView, FieldFocusDelegate {
    private let desk: DeskDoing
    private var keepOffer: Offer
    private var profile: ByteKey
    private var held: Given?
    private var isFocused = false
    private weak var registeredKeys: FocusFollower<KeysTarget>?

    private let fieldBox = MacSurfaceView(cornerRadius: Radius.control)
    private let textField = MacTextField()

    init(name: Given, keep: Offer, profile: ByteKey, desk: DeskDoing) {
        self.keepOffer = keep
        self.profile = profile
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainMinSize(height: 50)

        let iconBox = NSView()
        iconBox.translatesAutoresizingMaskIntoConstraints = false
        iconBox.constrainSize(width: 20, height: 20)
        let icon = MacIconView(.laptop, size: 16, tint: Palette.nsTextSecondary)
        iconBox.addSubview(icon)
        icon.center(in: iconBox)

        textField.translatesAutoresizingMaskIntoConstraints = false
        textField.isBordered = false
        textField.drawsBackground = false
        textField.focusRingType = .none
        textField.font = Faces.ui(.body, weight: .semibold)
        textField.textColor = Palette.nsText
        textField.placeholderString = "This Mac"
        textField.cell?.usesSingleLineMode = true
        textField.cell?.isScrollable = true
        textField.delegate = self

        fieldBox.constrainSize(height: 26)
        fieldBox.addSubview(textField)
        NSLayoutConstraint.activate([
            textField.leadingAnchor.constraint(equalTo: fieldBox.leadingAnchor, constant: 6),
            textField.trailingAnchor.constraint(equalTo: fieldBox.trailingAnchor, constant: -6),
            textField.centerYAnchor.constraint(equalTo: fieldBox.centerYAnchor),
        ])

        let fieldWrapper = NSView()
        fieldWrapper.translatesAutoresizingMaskIntoConstraints = false
        fieldWrapper.addSubview(fieldBox)
        NSLayoutConstraint.activate([
            fieldBox.topAnchor.constraint(equalTo: fieldWrapper.topAnchor),
            fieldBox.leadingAnchor.constraint(equalTo: fieldWrapper.leadingAnchor, constant: -6),
            fieldBox.trailingAnchor.constraint(equalTo: fieldWrapper.trailingAnchor),
            fieldBox.bottomAnchor.constraint(equalTo: fieldWrapper.bottomAnchor),
        ])

        let sub = MacLabel("The name your phone will see", size: .meta, color: Palette.nsTextSecondary, lines: 1)
        let textStack = MacVStackView(spacing: 1, alignment: .leading, arrangedSubviews: [fieldWrapper, sub])
        textStack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        textStack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        fieldWrapper.pinHorizontal(to: textStack)

        let row = MacHStackView(
            spacing: 12,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 8, left: 2, bottom: 8, right: 2),
            arrangedSubviews: [iconBox, textStack]
        )
        textStack.trailingAnchor.constraint(equalTo: row.trailingAnchor, constant: -22).isActive = true
        let hairline = MacHairlineView(axis: .horizontal)
        addPinnedSubview(row)
        addSubview(hairline)
        NSLayoutConstraint.activate([
            hairline.leadingAnchor.constraint(equalTo: leadingAnchor),
            hairline.trailingAnchor.constraint(equalTo: trailingAnchor),
            hairline.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])

        update(name: name, keep: keep, profile: profile)
        updateFocusChrome()
    }

    func update(name: Given, keep: Offer, profile: ByteKey) {
        keepOffer = keep
        if profile != self.profile {
            registeredKeys?.unmount(.field(.setupName(self.profile)))
            self.profile = profile
            if window != nil { mountKeys() }
        }
        guard name.rev != held?.rev else { return }
        held = name
        if textField.stringValue != name.words.text {
            textField.stringValue = name.words.text
        }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            mountKeys()
        } else {
            registeredKeys?.unmount(.field(.setupName(profile)))
            registeredKeys = nil
        }
    }

    private func mountKeys() {
        let keys = MacEnvironment.current.keys
        registeredKeys = keys
        let target: KeysTarget = .field(.setupName(profile))
        keys?.mount(target) { [weak self] in
            guard let self, let window = self.window else { return false }
            return window.makeFirstResponder(self.textField)
        }
    }

    private func updateFocusChrome() {
        fieldBox.fillColor = isFocused ? Palette.nsWell : nil
        fieldBox.borderColor = isFocused ? Palette.nsAccent.withAlphaComponent(0.6) : nil
        fieldBox.borderWidth = isFocused ? 1 : 0
    }

    func fieldTookFocus() {
        isFocused = true
        updateFocusChrome()
        (registeredKeys ?? MacEnvironment.current.keys)?.took(.field(.setupName(profile)))
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        isFocused = false
        updateFocusChrome()
        (registeredKeys ?? MacEnvironment.current.keys)?.lost(.field(.setupName(profile)))
    }

    func controlTextDidChange(_ obj: Notification) {
        if let act = held?.typed(textField.stringValue, in: .setupName(profile)) { desk.act(act) }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            desk.press(keepOffer)
            return true
        }
        return false
    }
}

// MARK: - Connect your phone

private final class SetupPairPhoneView: MacView {
    private let desk: DeskDoing
    private let stack = MacVStackView(spacing: 0, alignment: .leading)

    init(pairing: SetupPairing, paired: String?, account: AmuxAppCore.AccountView?, desk: DeskDoing) {
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(stack)
        update(pairing: pairing, paired: paired, account: account)
    }

    private var lastPairState: (SetupPairing, String?, String?)?
    private var codeViews: [CGFloat: PairingCodeView] = [:]

    func update(pairing: SetupPairing, paired: String?, account: AmuxAppCore.AccountView?) {
        let email = account?.account.email
        if let last = lastPairState, last.0 == pairing, last.1 == paired, last.2 == email {
            return
        }
        lastPairState = (pairing, paired, email)
        crossFade(0.2)
        for subview in stack.arrangedSubviews {
            stack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }

        if let paired {
            let heading = SetupHeadingView("Paired with \(paired)", "Your agents are on your phone now.")
            stack.addArrangedSubview(heading)
            heading.pinHorizontal(to: stack)
        } else if let ask = pairing.ask {
            let asked = makeAskedView(ask)
            stack.addArrangedSubview(asked)
            asked.pinHorizontal(to: stack)
        } else {
            switch pairing.way {
            case .throughAccount(let free):
                let body = makeThroughAccountView(pairing: pairing, account: account, free: free)
                stack.addArrangedSubview(body)
                body.pinHorizontal(to: stack)
            case .code:
                addCodeSection(pairing: pairing, putOff: false)
            case .accountPutOff:
                addCodeSection(pairing: pairing, putOff: true)
            }
        }

        if let other = pairing.otherPaired {
            let note = MacLabel(
                "\(other) paired with this Mac too. Your phone pairs the same way.",
                size: .meta,
                color: Palette.nsTextTertiary,
                lines: 0
            )
            if let last = stack.arrangedSubviews.last {
                stack.setCustomSpacing(14, after: last)
            }
            stack.addArrangedSubview(note)
            note.pinHorizontal(to: stack)
        }
    }

    private func addCodeSection(pairing: SetupPairing, putOff: Bool) {
        let heading = SetupHeadingView(
            "Connect your phone",
            putOff
                ? "Without an account, your phone pairs on the same network as this Mac."
                : "Answer and start agents from your iPhone or Android phone."
        )
        stack.addArrangedSubview(heading)
        heading.pinHorizontal(to: stack)

        if pairing.wayRound {
            let helpCard = makeHelpCard(pairing)
            stack.setCustomSpacing(20, after: heading)
            stack.addArrangedSubview(helpCard)
            helpCard.spanCapped(stack)
        } else {
            let codeRow = makeCodeRow(
                link: pairing.code,
                joining: pairing.joining,
                size: 150,
                detail: "A phone without amux is shown where to get it. Then scan again, or press Pair in the app."
            )
            stack.setCustomSpacing(22, after: heading)
            stack.addArrangedSubview(codeRow)
            codeRow.pinHorizontal(to: stack)

            if let toggle = pairing.showWayRound.ready {
                let link = MacInlineLink("Phone can’t find this Mac?", size: .meta) { [desk] in
                    desk.act(toggle)
                }
                stack.setCustomSpacing(18, after: codeRow)
                stack.addArrangedSubview(link)
            }
        }
    }

    private func makeHelpCard(_ pairing: SetupPairing) -> NSView {
        let card = MacSurfaceView(
            fill: Palette.nsRaised,
            border: Palette.nsEdge,
            borderWidth: 1,
            cornerRadius: Radius.card
        )
        let title = MacLabel(
            "Your phone needs to reach this Mac on the same network.",
            size: .body,
            weight: .medium,
            color: Palette.nsText,
            lines: 0
        )
        let bulletRows = [
            "Is it on the same Wi-Fi? Guest and office networks often keep devices apart.",
            "A VPN on either device can hide it.",
        ].map { said in
            // The dot stands apart, so a second line starts under the first.
            let dot = MacLabel("•", size: .body, color: Palette.nsTextSecondary, lines: 1)
            dot.setContentHuggingPriority(.required, for: .horizontal)
            dot.setContentCompressionResistancePriority(.required, for: .horizontal)
            let label = MacLabel(said, size: .body, color: Palette.nsTextSecondary, lines: 0)
            return MacHStackView(spacing: 8, alignment: .firstBaseline, arrangedSubviews: [dot, label])
        }
        let bullets = MacVStackView(spacing: 4, alignment: .leading, arrangedSubviews: bulletRows)
        for row in bulletRows { row.pinHorizontal(to: bullets) }

        let inner = MacVStackView(
            spacing: 10,
            alignment: .leading,
            insets: NSEdgeInsets(top: 16, left: 16, bottom: 16, right: 16),
            arrangedSubviews: [title, bullets]
        )
        title.pinHorizontal(to: inner, leading: 16, trailing: 16)
        bullets.pinHorizontal(to: inner, leading: 16, trailing: 16)

        if pairing.throughAccount.shown {
            let proNote = MacLabel(
                "Or pair through your amux account, from any network: sign in here and on your phone. That needs Pro.",
                size: .body,
                color: Palette.nsTextSecondary,
                lines: 0
            )
            inner.addArrangedSubview(proNote)
            proNote.pinHorizontal(to: inner, leading: 16, trailing: 16)
        }

        let buttons = MacHStackView(spacing: 8, alignment: .centerY)
        // The way back is first, where the link into the help was, so a
        // second click of a double click cannot start pairing by account.
        if pairing.showWayRound.shown {
            let btn = MacPillButton("Show the Code Again", style: .quiet) { [desk] in
                desk.press(pairing.showWayRound)
            }
            btn.isEnabled = pairing.showWayRound.ready != nil
            btn.toolTip = pairing.showWayRound.why.map(ChatWords.why)
            buttons.addArrangedSubview(btn)
        }
        if pairing.throughAccount.shown {
            let btn = MacPillButton("Pair Through My Account", style: .prominent) { [desk] in
                desk.press(pairing.throughAccount)
            }
            btn.isEnabled = pairing.throughAccount.ready != nil
            btn.toolTip = pairing.throughAccount.why.map(ChatWords.why)
            buttons.addArrangedSubview(btn)
        }
        if let last = inner.arrangedSubviews.last {
            inner.setCustomSpacing(14, after: last)
        }
        inner.addArrangedSubview(buttons)

        card.addPinnedSubview(inner)
        card.widthAnchor.constraint(lessThanOrEqualToConstant: 440).isActive = true
        return card
    }

    private func makeThroughAccountView(
        pairing: SetupPairing,
        account: AmuxAppCore.AccountView?,
        free: Bool
    ) -> NSView {
        let email = account?.account.email ?? ""
        let signIn = email.isEmpty ? "sign in to the same account" : "sign in as \(email)"
        let computer = pairing.computer.isEmpty ? "this Mac" : pairing.computer

        let heading = SetupHeadingView(
            "Pair through your account",
            "On your phone, open amux and \(signIn). Press Pair beside \(computer) under Devices, and both show a number to compare."
        )
        let waiting = WaitingWordsView("Waiting for your phone")
        let note = MacLabel(
            free
                ? "From another network, your phone reaches this Mac through amux’s relay, encrypted end to end. Your plan doesn’t include that: it needs Pro."
                : "From another network, your phone reaches this Mac through amux’s relay, encrypted end to end.",
            size: .meta,
            color: Palette.nsTextTertiary,
            lines: 0
        )

        var views: [NSView] = [heading, waiting]
        if pairing.code != nil {
            views.append(
                makeCodeRow(
                    link: pairing.code,
                    joining: pairing.joining,
                    size: 104,
                    detail: "That works on the same Tailscale network."
                )
            )
        }
        views.append(note)

        let v = MacVStackView(spacing: 18, alignment: .leading, arrangedSubviews: views)
        for view in views {
            view.pinHorizontal(to: v)
        }
        return v
    }

    private func makeAskedView(_ ask: AskView) -> NSView {
        let title = MacLabel(AskWords.wants(ask.name), size: .display, weight: .semibold, color: Palette.nsText, lines: 0)
        let number = PairingNumberView(digits: ask.number)
        let question = MacLabel(
            "Does \(ask.name) show the same number? Confirm on both.",
            size: .title,
            color: Palette.nsTextSecondary,
            lines: 0
        )

        var views: [NSView] = [title, number, question]
        if ask.waiting {
            views.append(WaitingWordsView("Waiting for \(ask.name)"))
        } else {
            if !ask.others.names.isEmpty {
                let offer = ask.others.on ? ask.others.turnOff : ask.others.turnOn
                let tick = OthersTickView(
                    what: .pair,
                    names: ask.others.names,
                    on: ask.others.on,
                    enabled: offer.ready != nil
                ) { [desk] on in
                    desk.press(on ? ask.others.turnOn : ask.others.turnOff)
                }
                tick.toolTip = offer.why.map(ChatWords.why)
                views.append(tick)
            }
            let buttons = MacHStackView(spacing: 8, alignment: .centerY)
            if ask.yes.shown {
                let yes = MacPillButton("They Match", style: .prominent) { [desk] in desk.press(ask.yes) }
                yes.isEnabled = ask.yes.ready != nil
                yes.toolTip = ask.yes.why.map(ChatWords.why)
                buttons.addArrangedSubview(yes)
            }
            if ask.no.shown {
                let no = MacPillButton("Not Now", style: .quiet) { [desk] in desk.press(ask.no) }
                no.isEnabled = ask.no.ready != nil
                no.toolTip = ask.no.why.map(ChatWords.why)
                buttons.addArrangedSubview(no)
            }
            views.append(buttons)
        }

        let v = MacVStackView(spacing: 18, alignment: .leading, arrangedSubviews: views)
        title.pinHorizontal(to: v)
        question.pinHorizontal(to: v)
        return v
    }

    private func makeCodeRow(link: String?, joining: String?, size: CGFloat, detail: String) -> NSView {
        let qr = codeViews[size] ?? PairingCodeView(size: size)
        codeViews[size] = qr
        qr.update(link: link, joining: joining != nil)
        let right = MacVStackView(spacing: 4, alignment: .leading)
        right.widthAnchor.constraint(lessThanOrEqualToConstant: 260).isActive = true
        if let joining {
            right.addArrangedSubview(WaitingWordsView("\(joining) is pairing"))
        } else {
            let head = MacLabel("Scan with the phone’s camera", size: .row, weight: .medium, color: Palette.nsText, lines: 0)
            let sub = MacLabel(detail, size: .body, color: Palette.nsTextSecondary, lines: 0)
            right.addArrangedSubview(head)
            right.addArrangedSubview(sub)
            head.pinHorizontal(to: right)
            sub.pinHorizontal(to: right)
        }
        return MacHStackView(spacing: 24, alignment: .centerY, arrangedSubviews: [qr, right])
    }
}

// MARK: - Keep it ready

private final class SetupKeepReachableView: MacView {
    private let desk: DeskDoing
    private var reachable: SetupReachable

    private let heading = SetupHeadingView("", "So your phone can reach it whenever you need it.")
    private let startCheckbox = MacCheckboxView(title: "Start amux when you log in")
    private let awakeCheckbox = MacCheckboxView(
        title: "Keep this Mac awake while it’s plugged in",
        detail: "On battery, only while an agent is working."
    )

    init(reachable: SetupReachable, desk: DeskDoing) {
        self.reachable = reachable
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        startCheckbox.onToggle = { [weak self] _ in
            guard let self, let start = self.reachable.startAtLogin else { return }
            self.desk.press(start.turn)
        }
        awakeCheckbox.onToggle = { [weak self] _ in
            guard let self else { return }
            self.desk.press(self.reachable.keepAwake.turn)
        }

        let box = makeChoicesBox(arrangedSubviews: [startCheckbox, awakeCheckbox])
        let root = MacVStackView(spacing: 18, alignment: .leading, arrangedSubviews: [heading, box])
        addPinnedSubview(root)
        heading.pinHorizontal(to: root)
        box.spanCapped(root)

        update(reachable: reachable)
    }

    func update(reachable: SetupReachable) {
        self.reachable = reachable
        let computer = reachable.computer.isEmpty ? "this Mac" : reachable.computer
        heading.update("Keep \(computer) ready", "So your phone can reach it whenever you need it.")

        if let start = reachable.startAtLogin {
            startCheckbox.isHidden = false
            startCheckbox.isOn = start.on
            startCheckbox.isEnabled = start.turn.ready != nil
            startCheckbox.toolTip = start.turn.why.map(ChatWords.why)
        } else {
            startCheckbox.isHidden = true
        }

        awakeCheckbox.isOn = reachable.keepAwake.on
        awakeCheckbox.isEnabled = reachable.keepAwake.turn.ready != nil
        awakeCheckbox.toolTip = reachable.keepAwake.turn.why.map(ChatWords.why)
    }
}

// MARK: - Reach it from anywhere

private final class SetupSignInView: MacView {
    private let desk: DeskDoing
    private let stack = MacVStackView(spacing: 0, alignment: .leading)
    private var shown: (SetupSignIn, SetupOrder, String?, SigningInView?)?

    init(
        signIn: SetupSignIn,
        order: SetupOrder,
        paired: String?,
        account: AmuxAppCore.AccountView?,
        desk: DeskDoing
    ) {
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(stack)
        update(signIn: signIn, order: order, paired: paired, account: account)
    }

    func update(signIn: SetupSignIn, order: SetupOrder, paired: String?, account: AmuxAppCore.AccountView?) {
        let signing = account?.signingIn
        if let shown, shown.0 == signIn, shown.1 == order, shown.2 == paired, shown.3 == signing { return }
        shown = (signIn, order, paired, signing)
        for subview in stack.arrangedSubviews {
            stack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }

        switch signIn.offer {
        case .mayMake(_, let device, let email, _, _)?:
            let heading = SetupHeadingView(
                "Sign in \(device) too",
                email.isEmpty
                    ? "Sign \(device) in to this Mac’s account, so with Pro it can reach this Mac from any network."
                    : "Sign \(device) in as \(email), so with Pro it can reach this Mac from any network."
            )
            let note = MacLabel("Your phone will ask you to confirm.", size: .meta, color: Palette.nsTextTertiary, lines: 0)
            stack.addArrangedSubview(heading)
            stack.setCustomSpacing(12, after: heading)
            stack.addArrangedSubview(note)
            heading.pinHorizontal(to: stack)
            note.pinHorizontal(to: stack)

        case .received(_, let device, let email, let name, let failed, let accept, _)?:
            let acct = email.isEmpty ? name : email
            let heading = SetupHeadingView(
                "Reach it from anywhere",
                "You’re signed in to amux on \(device). Use the same account here, and with Pro your phone can reach this Mac on any network."
            )
            stack.addArrangedSubview(heading)
            heading.pinHorizontal(to: stack)

            let badge = MacSurfaceView(fill: Palette.nsWell, cornerRadius: 14)
            badge.constrainSize(width: 28, height: 28)
            let initial = MacLabel(String(acct.prefix(1)).uppercased(), size: .body, weight: .semibold, color: Palette.nsText, lines: 1)
            badge.addSubview(initial)
            initial.center(in: badge)

            let acctLbl = MacLabel(acct, size: .body, color: Palette.nsText, lines: 1)
            let fromLbl = MacLabel("Offered by \(device)", size: .meta, color: Palette.nsTextSecondary, lines: 1)
            let acctText = MacVStackView(spacing: 1, alignment: .leading, arrangedSubviews: [acctLbl, fromLbl])
            let cardRow = MacHStackView(
                spacing: 12,
                alignment: .centerY,
                insets: NSEdgeInsets(top: 14, left: 14, bottom: 14, right: 14),
                arrangedSubviews: [badge, acctText]
            )
            let card = MacSurfaceView(fill: Palette.nsRaised, border: Palette.nsEdge, borderWidth: 1, cornerRadius: Radius.card)
            card.addPinnedSubview(cardRow)
            card.widthAnchor.constraint(lessThanOrEqualToConstant: 400).isActive = true

            stack.setCustomSpacing(20, after: heading)
            stack.addArrangedSubview(card)
            card.spanCapped(stack)

            if accept.working {
                let waiting = WaitingWordsView("Signing in…")
                stack.setCustomSpacing(12, after: card)
                stack.addArrangedSubview(waiting)
            } else if let failed {
                let err = MacLabel(NoticeWords.offerFailure(failed, device: device), size: .meta, color: Palette.nsFailure, lines: 0)
                stack.setCustomSpacing(12, after: card)
                stack.addArrangedSubview(err)
                err.pinHorizontal(to: stack)
            }

        case nil:
            let throughAccount = if case .accountFirst = order { true } else { false }
            let heading = SetupHeadingView(
                throughAccount ? "Sign in to pair from anywhere" : "Reach it from anywhere",
                throughAccount
                    ? "Sign in here and on your phone, and they can find each other on any network. That needs Pro."
                    : "Optional. \(paired ?? "Your phone") connects on this network without an account. With Pro, signing in lets it connect from anywhere else too, through amux’s relay."
            )
            stack.addArrangedSubview(heading)
            heading.pinHorizontal(to: stack)

            if let signing = account?.signingIn {
                let card = MacSurfaceView(fill: Palette.nsRaised, border: Palette.nsEdge, borderWidth: 1, cornerRadius: Radius.card)
                let prompt = MacLabel(
                    "Continue in your browser. Check the code matches:",
                    size: .meta,
                    color: Palette.nsTextSecondary,
                    lines: 0,
                    alignment: .center
                )
                let cardStack = MacVStackView(
                    spacing: 10,
                    alignment: .centerX,
                    insets: NSEdgeInsets(top: 18, left: 20, bottom: 18, right: 20),
                    arrangedSubviews: [prompt]
                )
                if let code = signing.code, !code.code.isEmpty {
                    let codeLabel = MacLabel("", size: .title, weight: .semibold, mono: true, color: Palette.nsText, lines: 1, selectable: true)
                    codeLabel.attributedStringValue = NSAttributedString(
                        string: code.code,
                        attributes: [
                            .font: Faces.mono(.title, weight: .semibold),
                            .foregroundColor: Palette.nsText,
                            .kern: 1.5,
                        ]
                    )
                    cardStack.addArrangedSubview(codeLabel)
                }
                card.addPinnedSubview(cardStack)
                card.widthAnchor.constraint(lessThanOrEqualToConstant: 400).isActive = true

                let spinner = NSProgressIndicator()
                spinner.translatesAutoresizingMaskIntoConstraints = false
                spinner.style = .spinning
                spinner.controlSize = .small
                spinner.startAnimation(nil)
                let waitLbl = MacLabel("Waiting for the browser…", size: .meta, color: Palette.nsTextSecondary, lines: 1)
                let waitRow = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [spinner, waitLbl])

                let waitBox = MacVStackView(spacing: 14, alignment: .centerX, arrangedSubviews: [card, waitRow])
                card.pinHorizontal(to: waitBox)
                waitBox.widthAnchor.constraint(lessThanOrEqualToConstant: 400).isActive = true

                stack.setCustomSpacing(20, after: heading)
                stack.addArrangedSubview(waitBox)
                waitBox.spanCapped(stack)
            } else {
                var lastView: NSView = heading
                if let also = signIn.also {
                    let cb = MacCheckboxView(
                        title: "Also sign in \(also.name)",
                        detail: "Your phone asks you to confirm. No second trip through the browser.",
                        isOn: also.tick.on
                    ) { [desk] _ in
                        desk.press(also.tick.turn)
                    }
                    cb.isEnabled = also.tick.turn.ready != nil
                    cb.toolTip = also.tick.turn.why.map(ChatWords.why)
                    let box = makeChoicesBox(arrangedSubviews: [cb])
                    stack.setCustomSpacing(20, after: heading)
                    stack.addArrangedSubview(box)
                    box.spanCapped(stack)
                    lastView = box
                } else {
                    let note = MacLabel("Signing in opens your browser.", size: .meta, color: Palette.nsTextTertiary, lines: 0)
                    stack.setCustomSpacing(14, after: heading)
                    stack.addArrangedSubview(note)
                    note.pinHorizontal(to: stack)
                    lastView = note
                }
                let relayNote = MacLabel(
                    "The relay carries encrypted traffic. It can’t read your chats or code.",
                    size: .meta,
                    color: Palette.nsTextTertiary,
                    lines: 0
                )
                stack.setCustomSpacing(12, after: lastView)
                stack.addArrangedSubview(relayNote)
                relayNote.pinHorizontal(to: stack)
            }
        }
    }
}

// MARK: - Where should agents work?

private final class SetupRepositoriesView: MacView {
    private let desk: DeskDoing
    private var repositories: SetupRepositories
    private var profile: ByteKey

    private let listCard = MacSurfaceView(
        fill: Palette.nsRaised,
        border: Palette.nsEdge,
        borderWidth: 1,
        cornerRadius: Radius.card,
        clipsToBounds: true
    )
    private let listScroll = NSScrollView()
    private let listDoc = MacView()
    private let listStack = MacVStackView(spacing: 0, alignment: .leading)
    private var rows: [String: SetupRepositoryRowView] = [:]
    private var shownRows: [SetupRepository]?
    private var listHeightConstraint: NSLayoutConstraint!
    private let dropTarget: FolderDropTargetView
    private let bringInCheckbox = MacCheckboxView(title: "", detail: "")

    init(repositories: SetupRepositories, profile: ByteKey, desk: DeskDoing) {
        self.repositories = repositories
        self.profile = profile
        self.desk = desk
        self.dropTarget = FolderDropTargetView()
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        let heading = SetupHeadingView(
            "Where should agents work?",
            repositories.ran
                ? "Where your agents ran lately. New agents offer these first."
                : "New agents offer these folders first."
        )

        listScroll.translatesAutoresizingMaskIntoConstraints = false
        listScroll.drawsBackground = false
        listScroll.borderType = .noBorder
        listScroll.hasVerticalScroller = true
        listScroll.autohidesScrollers = true
        listScroll.scrollerStyle = .overlay

        listDoc.translatesAutoresizingMaskIntoConstraints = false
        listDoc.addPinnedSubview(listStack)
        listScroll.documentView = listDoc

        listCard.addPinnedSubview(listScroll)
        listCard.widthAnchor.constraint(lessThanOrEqualToConstant: 440).isActive = true
        listHeightConstraint = listCard.heightAnchor.constraint(equalToConstant: 48)
        listHeightConstraint.isActive = true

        NSLayoutConstraint.activate([
            listDoc.topAnchor.constraint(equalTo: listScroll.contentView.topAnchor),
            listDoc.leadingAnchor.constraint(equalTo: listScroll.contentView.leadingAnchor),
            listDoc.widthAnchor.constraint(equalTo: listScroll.contentView.widthAnchor),
        ])

        dropTarget.onChoose = { [weak self] in self?.chooseFolders() }
        dropTarget.onDropFolders = { [weak self] urls in self?.addFolders(urls) }
        dropTarget.widthAnchor.constraint(lessThanOrEqualToConstant: 440).isActive = true

        bringInCheckbox.onToggle = { [weak self] _ in
            guard let self, let bringIn = self.repositories.bringIn else { return }
            self.desk.press(bringIn.turn)
        }

        let root = MacVStackView(
            spacing: 0,
            alignment: .leading,
            arrangedSubviews: [heading, listCard, dropTarget, bringInCheckbox]
        )
        root.setCustomSpacing(18, after: heading)
        root.setCustomSpacing(10, after: listCard)
        root.setCustomSpacing(16, after: dropTarget)
        addPinnedSubview(root)

        heading.pinHorizontal(to: root)
        listCard.spanCapped(root)
        dropTarget.spanCapped(root)
        bringInCheckbox.pinHorizontal(to: root)

        update(repositories: repositories, profile: profile)
    }

    func update(repositories: SetupRepositories, profile: ByteKey) {
        self.repositories = repositories
        self.profile = profile

        if repositories.rows != shownRows {
            shownRows = repositories.rows
            showRows(repositories.rows)
        }

        if let bringIn = repositories.bringIn {
            let count = repositories.recentChats
            bringInCheckbox.isHidden = false
            bringInCheckbox.update(
                title: count == 1 ? "Bring in 1 recent chat" : "Bring in \(count) recent chats",
                detail: "From your agents in these repositories, over the last 30 days. Write to one to continue a copy here or on your phone.",
                isOn: bringIn.on,
                enabled: bringIn.turn.ready != nil
            )
            bringInCheckbox.toolTip = bringIn.turn.why.map(ChatWords.why)
        } else {
            bringInCheckbox.isHidden = true
        }
    }

    private func showRows(_ next: [SetupRepository]) {
        let kept = rows
        rows = [:]
        for view in listStack.arrangedSubviews { listStack.removeArrangedSubview(view) }
        for view in listStack.subviews where !(view is SetupRepositoryRowView) { view.removeFromSuperview() }
        for (path, view) in kept where !next.contains(where: { $0.path == path }) { view.removeFromSuperview() }
        for row in next {
            let view = kept[row.path] ?? SetupRepositoryRowView(row, desk: desk)
            view.update(row, last: row.path == next.last?.path)
            rows[row.path] = view
            listStack.addArrangedSubview(view)
            view.pinHorizontal(to: listStack)
        }
        if next.isEmpty {
            let empty = MacLabel("Nothing yet. Drop a folder below.", size: .body, color: Palette.nsTextSecondary, lines: 1)
            let holder = NSView()
            holder.translatesAutoresizingMaskIntoConstraints = false
            holder.addPinnedSubview(empty, inset: 14)
            listStack.addArrangedSubview(holder)
            holder.pinHorizontal(to: listStack)
        }
        listHeightConstraint.constant = min(200, ceil(listStack.fittingSize.height))
    }

    private func chooseFolders() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.prompt = "Add"
        panel.message = "Choose folders for agents to work in."
        guard panel.runModal() == .OK else { return }
        addFolders(panel.urls)
    }

    private func addFolders(_ folders: [URL]) {
        for folder in folders {
            desk.act(.setup(profile, .addFolder(folder.resolvingSymlinksInPath().standardizedFileURL.path)))
        }
    }
}

/// A repository agents have worked in, and whether new ones are offered it.
private final class SetupRepositoryRowView: MacView {
    private let desk: DeskDoing
    private var row: SetupRepository
    private let tile: RepositoryTileView
    private let checkbox: MacCheckboxView
    private let hairline = MacHairlineView(axis: .horizontal)

    init(_ row: SetupRepository, desk: DeskDoing) {
        self.row = row
        self.desk = desk
        let folder = (row.path as NSString).lastPathComponent
        tile = RepositoryTileView(repository: row.mark, size: 22)
        let name = MacLabel(folder, size: .body, color: Palette.nsText, lines: 1)
        let parent = MacLabel(
            tilde((row.path as NSString).deletingLastPathComponent),
            size: .meta,
            color: Palette.nsTextSecondary,
            lines: 1,
            lineBreakMode: .byTruncatingHead
        )
        let words = MacVStackView(spacing: 1, alignment: .leading, arrangedSubviews: [name, parent])
        words.setContentHuggingPriority(.defaultLow, for: .horizontal)
        words.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let content = MacHStackView(spacing: 10, alignment: .centerY, arrangedSubviews: [tile, words])
        content.toolTip = row.path
        checkbox = MacCheckboxView(label: folder, content: content, isOn: row.tick.on, trailing: true)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        checkbox.onToggle = { [weak self] _ in
            guard let self else { return }
            self.desk.press(self.row.tick.turn)
        }
        addPinnedSubview(checkbox, insets: NSEdgeInsets(top: 8, left: 14, bottom: 8, right: 14))
        addSubview(hairline)
        hairline.pinHorizontal(to: self)
        hairline.bottomAnchor.constraint(equalTo: bottomAnchor).isActive = true
    }

    func update(_ row: SetupRepository, last: Bool) {
        self.row = row
        tile.update(repository: row.mark)
        checkbox.isOn = row.tick.on
        checkbox.isEnabled = row.tick.turn.ready != nil
        hairline.isHidden = last
    }
}

private final class FolderDropTargetView: MacView {
    var onChoose: (@MainActor () -> Void)?
    var onDropFolders: (@MainActor ([URL]) -> Void)?

    private let borderLayer = CAShapeLayer()
    private var isDropping = false {
        didSet { applyAppearance() }
    }

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.card
        layer?.cornerCurve = .continuous

        borderLayer.fillColor = nil
        borderLayer.lineWidth = 1.5
        borderLayer.lineDashPattern = [5, 4]
        layer?.addSublayer(borderLayer)

        let icon = MacIconView(.folder, size: 14, tint: Palette.nsTextSecondary)
        let label = MacLabel("Drop folders here, or", size: .meta, color: Palette.nsTextSecondary, lines: 1)
        let chooseLink = MacInlineLink("Choose…", size: .meta) { [weak self] in
            self?.onChoose?()
        }

        let row = MacHStackView(spacing: 8, alignment: .centerY, arrangedSubviews: [icon, label, chooseLink])
        addSubview(row)
        NSLayoutConstraint.activate([
            row.centerXAnchor.constraint(equalTo: centerXAnchor),
            row.topAnchor.constraint(equalTo: topAnchor, constant: 11),
            row.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -11),
        ])

        registerForDraggedTypes([.fileURL])
        applyAppearance()
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        borderLayer.frame = bounds
        borderLayer.path = CGPath(
            roundedRect: bounds.insetBy(dx: 0.75, dy: 0.75),
            cornerWidth: Radius.card,
            cornerHeight: Radius.card,
            transform: nil
        )
        CATransaction.commit()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = isDropping ? resolvedCGColor(Palette.nsHover) : nil
        borderLayer.strokeColor = resolvedCGColor(isDropping ? Palette.nsTextSecondary : Palette.nsTextQuaternary)
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        let folders = Self.droppedFolders(from: sender)
        guard !folders.isEmpty else { return [] }
        isDropping = true
        return .copy
    }

    override func draggingExited(_ sender: (any NSDraggingInfo)?) {
        isDropping = false
    }

    override func draggingEnded(_ sender: any NSDraggingInfo) {
        isDropping = false
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        isDropping = false
        let folders = Self.droppedFolders(from: sender)
        guard !folders.isEmpty else { return false }
        onDropFolders?(folders)
        return true
    }

    private static func droppedFolders(from sender: any NSDraggingInfo) -> [URL] {
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        guard let urls = sender.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: options) as? [URL] else {
            return []
        }
        return urls.filter(\.hasDirectoryPath)
    }
}
