import AmuxAppCore
import AmuxDesign
import AmuxFeatures
import AmuxMirror
import AmuxValues
import AmuxWords
import PhotosUI
import UIKit
import UniformTypeIdentifiers

/// The iPhone app's native UIKit shell, driven solely by `PhoneMirror` from
/// `app-phone`: a root `UINavigationController` over a two-tab
/// `UITabBarController` (`Agents`, `Devices`), native modal sheets for New
/// Agent / Settings / Accounts / Pairing / Sign-In Offer, and global
/// alerts/overlays.
@MainActor
public final class PhoneShellController: AmuxViewController,
    UINavigationControllerDelegate,
    UIAdaptivePresentationControllerDelegate
{
    private let mirror: PhoneMirror
    private let phone: PhoneDoing

    private let outerNav: UINavigationController
    private let tabsController: PhoneTabsController
    private var stackControllers: [UInt64: UIViewController] = [:]
    private var stackIDs: [UInt64] = []
    private var reconcilingStack = false

    // Overlays above outerNav
    private let notMadeContainer = FrostedView(
        finish: .panel, cornerRadius: Design.app.metrics.floatRadius, design: .app)
    private let notMadeTitle = AmuxLabel(
        String(localized: "Couldn’t start agent"), role: .bodyEmphasis, ink: Design.app.ink, design: .app)
    private let notMadeDetail = AmuxLabel(
        "", role: .caption, ink: Design.app.inkMuted, lines: 2, design: .app)
    private var notMadeOpenButton: AmuxButton!
    private let deleteAccountOverlay: DeleteAccountOverlayView
    private let reportOverlay: ReportOverlayView

    // Modal sheet tracking
    private enum PresentedSheetKind: Equatable {
        case coreSheet(UInt64)
        case pairing
        case signInOffer
        /// One that the core's toolkit draws.
        case drawn(UInt64)
    }
    private var presentedSheetKind: PresentedSheetKind?
    private weak var presentedSheetNav: UINavigationController?
    private weak var signInOfferController: SignInOfferController?

    // Global alerts & coordinators
    private let agentQuestionCoordinator = AgentQuestionCoordinator()
    private let signInAlertCoordinator = SignInAlertCoordinator()
    private weak var goneAlert: UIAlertController?
    private var lastGoneKey: String?
    private weak var crashesAlert: UIAlertController?
    private var lastCrashesKey: String?
    private var lastOpenPageIds: Set<PhonePageWebs.PageId> = []

    public init(mirror: PhoneMirror, phone: PhoneDoing, design: Design = .app) {
        design.dressNavigationBars()
        self.mirror = mirror
        self.phone = phone
        self.tabsController = PhoneTabsController(mirror: mirror, phone: phone, design: design)
        self.outerNav = UINavigationController(navigationBarClass: StackBar.self, toolbarClass: nil)
        outerNav.viewControllers = [tabsController]
        self.deleteAccountOverlay = DeleteAccountOverlayView(phone: phone, design: design)
        self.reportOverlay = ReportOverlayView(phone: phone, design: design)
        super.init(design: design)
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        view.tintColor = design.accent.uiColor

        outerNav.delegate = self
        addChild(outerNav)
        outerNav.view.translatesAutoresizingMaskIntoConstraints = false
        view.addPinnedSubview(outerNav.view)
        outerNav.didMove(toParent: self)

        setupNotMadeBanner()
        view.addPinnedSubview(deleteAccountOverlay)
        view.addPinnedSubview(reportOverlay)

        setNeedsUpdateProperties()
    }

    private func setupNotMadeBanner() {
        notMadeContainer.translatesAutoresizingMaskIntoConstraints = false
        notMadeContainer.isHidden = true

        let openLabel = AmuxLabel(String(localized: "Open"), role: .caption, ink: design.accent, lines: 1, design: design)
        notMadeOpenButton = AmuxButton(
            identifier: "not-made.open",
            label: String(localized: "Open"),
            design: design,
            content: openLabel
        )
        notMadeOpenButton.onTap(owner: self) { vc in
            vc.phone.press(vc.mirror.frame.offers.newAgent)
        }
        notMadeOpenButton.setContentHuggingPriority(.required, for: .horizontal)

        let textStack = VStackView(spacing: 2, arrangedSubviews: [notMadeTitle, notMadeDetail])
        let row = HStackView(spacing: Space.s, alignment: .center)
        row.addArrangedSubview(textStack)
        row.addArrangedSubview(notMadeOpenButton)
        notMadeContainer.contentView.addPinnedSubview(row, inset: Space.m)

        view.addSubview(notMadeContainer)
        NSLayoutConstraint.activate([
            notMadeContainer.leadingAnchor.constraint(equalTo: view.leadingAnchor, constant: Space.m),
            notMadeContainer.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -Space.m),
            notMadeContainer.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor, constant: -Space.m),
        ])
    }

    public override func updateProperties() {
        super.updateProperties()

        let frame = mirror.frame
        let pages = mirror.shared.pages
        let tab = frame.tab

        // 1. Shell status report for journeys & tests.
        let shellValue: String = if let sheet = frame.sheet {
            switch sheet.kind {
            case .settings, .accounts: "you"
            case .newAgent: tab == .agents ? "agents" : "hosts"
            }
        } else {
            tab == .agents ? "agents" : "hosts"
        }
        view.setAmuxReport("shell", value: shellValue)

        // 2. Sync tabs & floating New Agent button.
        tabsController.syncFromMirror()

        // 3. Reconcile navigation stack (`frame.stack`).
        reconcileStack(frame.stack)

        // 4. Not-made banner.
        if let notMade = frame.notMade {
            let reason = notMadeReason(notMade.why)
            notMadeDetail.text = reason
            notMadeOpenButton.isHidden = frame.offers.newAgent.intent == nil
            notMadeContainer.isHidden = false
            notMadeContainer.setAmuxReport("not-made", value: reason)
        } else {
            notMadeContainer.isHidden = true
            notMadeContainer.amuxReport = nil
        }

        // 5. Full-screen overlays.
        // The core's toolkit asks these on its own pages where it draws them.
        let drawsSheets = phone.drawnSheet() != nil
        deleteAccountOverlay.update(question: drawsSheets ? nil : pages.accounts?.question)
        reportOverlay.update(report: drawsSheets ? nil : pages.report)

        // 6. Keep WKWebView cache in sync with listed pages.
        let listed = openPageIds()
        if listed != lastOpenPageIds {
            lastOpenPageIds = listed
            PhonePageWebs.shared.keep(listed)
        }

        // 7. Reconcile modal sheets (core sheet, pairing sheet, sign-in offer sheet).
        reconcileSheets(frame: frame, pages: pages)

        // 8. Reconcile global alerts & coordinators.
        reconcileGoneAlert(frame.gone)
        reconcileCrashesAlert(pages.crashes, blockedByGone: frame.gone != nil)

        let topPresenter: UIViewController = presentedSheetNav ?? outerNav
        agentQuestionCoordinator.reconcile(
            agents: pages.agents,
            presenter: topPresenter,
            phone: phone,
            design: design
        )
        let hasSignInBlockingAlert = frame.gone != nil || pages.crashes != nil
        let signInShown = !hasSignInBlockingAlert
            && (frame.sheet == nil && pages.devices?.pairing == nil
                ? true
                : (frame.sheet != nil || pages.devices?.pairing != nil))
        signInAlertCoordinator.reconcile(
            end: pages.account?.end,
            shown: signInShown,
            presenter: topPresenter,
            phone: phone
        )
    }

    // MARK: - Navigation Stack Reconciliation

    private func reconcileStack(_ stack: [StackPage]) {
        let wantedIDs = stack.map(\.id)
        // Only a change of pages updates the stack: while they stay, the page
        // on top owns the bar (a folder hides it while searching).
        guard wantedIDs != stackIDs else { return }

        let oldIDs = stackIDs
        stackIDs = wantedIDs

        // Prune dropped controllers.
        let wantedSet = Set(wantedIDs)
        for key in Array(stackControllers.keys) where !wantedSet.contains(key) {
            stackControllers.removeValue(forKey: key)
        }

        // Build target VC array reusing existing controllers by StackPage.id.
        var targetVCs: [UIViewController] = [tabsController]
        for item in stack {
            let vc: UIViewController
            if let existing = stackControllers[item.id] {
                vc = existing
            } else {
                vc = makeStackController(for: item)
                stackControllers[item.id] = vc
            }
            targetVCs.append(vc)
        }

        let animated = !AmuxEnvironment.current.motionDisabled
            && view.window != nil
            && !(oldIDs.isEmpty && wantedIDs.count > 1)

        reconcilingStack = true
        outerNav.setViewControllers(targetVCs, animated: animated)
        reconcilingStack = false
    }

    public func navigationController(
        _ navigationController: UINavigationController,
        didShow viewController: UIViewController,
        animated: Bool
    ) {
        guard navigationController === outerNav, !reconcilingStack else { return }
        let liveCount = max(0, outerNav.viewControllers.count - 1)
        if liveCount < stackIDs.count {
            let dropped = Array(stackIDs.dropFirst(liveCount))
            stackIDs = Array(stackIDs.prefix(liveCount))
            for id in dropped {
                stackControllers.removeValue(forKey: id)
            }
            for id in dropped.reversed() {
                phone.send(.leave(id))
            }
        }
    }

    private func makeStackController(for item: StackPage) -> UIViewController {
        DrawnPageScreen.drawing(.page(item.page), mirror: mirror, phone: phone, design: design)
            ?? makeOwnController(for: item)
    }

    private func makeOwnController(for item: StackPage) -> UIViewController {
        let leave: @MainActor () -> Void = { [weak self] in
            self?.phone.send(.leave(item.id))
        }
        switch item.page {
        case .chat(let chatId), .message(let chatId):
            return CoreChatHostController(
                mirror: mirror, id: chatId, phone: phone, back: leave, design: design)
        case .tool(let chatId, let tool):
            return makeToolController(chatId: chatId, tool: tool, back: leave)
        case .deviceFiles(let of, let tool):
            return makeDeviceFilesController(of: of, tool: tool)
        case .settled:
            return AgentsHomeController(mirror: mirror, scope: .closed, phone: phone, design: design)
        case .usage:
            return CoreUsagePageController(mirror: mirror, phone: phone)
        case .usageAccount:
            return CoreUsagePageController(mirror: mirror, phone: phone, ofAccount: true)
        case .pro:
            return PaywallController(mirror: mirror, phone: phone, close: leave, design: design)
        case .newAgent:
            return NewAgentController(mirror: mirror, phone: phone, close: leave, design: design)
        case .settings:
            return YouScreenController(mirror: mirror, phone: phone, close: leave, design: design)
        }
    }

    private func makeToolController(
        chatId: ChatId, tool: Tool, back: @escaping @MainActor () -> Void
    ) -> UIViewController {
        let chat = mirror.chat(chatId)
        let device = chat?.parts.agent.card?.host ?? ""
        let branch = chat?.parts.agent.card?.branch
        let subject = FilesSubject(device: device, agent: true, branch: branch)
        switch tool {
        case .card:
            return CoreChatHostController(
                mirror: mirror, id: chatId, phone: phone, back: back, design: design)
        case .review:
            return CoreReviewHostController(mirror: mirror, id: chatId, phone: phone, back: back, design: design)
        case .files:
            return CoreFolderPageController(mirror: mirror, of: .agent(chatId), asked: "", subject: subject, phone: phone)
        case .folder(let path):
            return CoreFolderPageController(mirror: mirror, of: .agent(chatId), asked: path, subject: subject, phone: phone)
        case .file(let fileId):
            return CoreFilePageController(mirror: mirror, of: .agent(chatId), fileId: fileId, subject: subject, phone: phone)
        case .terminal(let viewId):
            return CoreTerminalHostController(mirror: mirror, id: chatId, viewId: viewId, phone: phone, toChat: back, design: design)
        case .page(let pageId):
            return CorePageHostController(mirror: mirror, id: chatId, pageId: pageId, phone: phone, design: design)
        }
    }

    private func makeDeviceFilesController(of: FilesOf, tool: Tool) -> UIViewController {
        let deviceName: String = {
            if case .device(_, let host) = of,
               let row = mirror.shared.pages.devices?.rows.first(where: { $0.host == host }) {
                return row.name
            }
            return ""
        }()
        let subject = FilesSubject(device: deviceName, agent: false)
        switch tool {
        case .files:
            return CoreFolderPageController(mirror: mirror, of: of, asked: "", subject: subject, phone: phone)
        case .folder(let path):
            return CoreFolderPageController(mirror: mirror, of: of, asked: path, subject: subject, phone: phone)
        case .file(let fileId):
            return CoreFilePageController(mirror: mirror, of: of, fileId: fileId, subject: subject, phone: phone)
        default:
            return PagePlaceholderController(.waiting(String(localized: "Reading files")), identifier: "folder", design: design)
        }
    }

    // MARK: - Modal Sheet Reconciliation

    private func reconcileSheets(frame: Parts<PhoneFrame>, pages: Parts<Pages>) {
        let wantedKind: PresentedSheetKind?
        let drawn = phone.drawnSheet()
        if let drawn {
            wantedKind = drawn.map { .drawn($0.id) }
        } else if let sheet = frame.sheet {
            wantedKind = .coreSheet(sheet.id)
        } else if pages.devices?.pairing != nil {
            wantedKind = .pairing
        } else if frame.offer, pages.account?.offer != nil {
            wantedKind = .signInOffer
        } else {
            wantedKind = nil
        }

        if wantedKind == presentedSheetKind {
            if case .signInOffer = wantedKind, let offer = pages.account?.offer {
                signInOfferController?.update(offer: offer)
            }
            return
        }

        let animated = !AmuxEnvironment.current.motionDisabled && view.window != nil

        // Dismiss existing sheet if changing or clearing.
        if let existing = presentedSheetNav {
            presentedSheetNav = nil
            signInOfferController = nil
            presentedSheetKind = nil
            if !existing.isBeingDismissed {
                existing.dismiss(animated: animated) { [weak self] in
                    self?.setNeedsUpdateProperties()
                }
                return
            }
        }

        guard let wantedKind, view.window != nil else {
            presentedSheetKind = nil
            return
        }

        // Wait if a system context menu or transient alert is still dismissing
        // on outerNav, otherwise UIKit silently ignores present(_:animated:).
        if outerNav.presentedViewController != nil {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
                self?.setNeedsUpdateProperties()
            }
            return
        }

        let rootVC: UIViewController
        var mediumDetent = false
        var disableInteractiveDismiss = false

        switch wantedKind {
        case .coreSheet:
            guard let sheet = frame.sheet else { return }
            let dismiss: @MainActor () -> Void = { [weak self] in
                guard let self, let current = self.mirror.frame.sheet else { return }
                self.phone.press(current.putAway)
            }
            switch sheet.kind {
            case .newAgent:
                rootVC = NewAgentController(mirror: mirror, phone: phone, close: dismiss, design: design)
            case .settings, .accounts:
                rootVC = YouScreenController(mirror: mirror, phone: phone, close: dismiss, design: design)
            }

        case .pairing:
            rootVC = PairScreenController(mirror: mirror, phone: phone, close: { [weak self] in
                guard let self, let pairing = self.mirror.shared.pages.devices?.pairing else { return }
                self.phone.press(pairing.putAway)
            }, design: design)

        case .drawn:
            guard let sheet = drawn ?? nil,
                  let screen = DrawnPageScreen.drawing(.sheet(sheet.id), mirror: mirror, phone: phone, design: design)
            else { return }
            rootVC = screen
            disableInteractiveDismiss = sheet.shuts == nil

        case .signInOffer:
            guard let offer = pages.account?.offer else { return }
            let vc = SignInOfferController(offer: offer, phone: phone, design: design)
            signInOfferController = vc
            rootVC = vc
            mediumDetent = true
            disableInteractiveDismiss = true
        }

        let nav = UINavigationController(rootViewController: rootVC)
        nav.view.tintColor = design.accent.uiColor
        nav.presentationController?.delegate = self
        nav.isModalInPresentation = disableInteractiveDismiss
        if (drawn ?? nil)?.whole == true {
            nav.modalPresentationStyle = .fullScreen
        } else if let screen = rootVC as? DrawnPageScreen, (drawn ?? nil)?.tall != true {
            nav.sheetPresentationController?.detents = [.custom { screen.tall(within: $0.maximumDetentValue) }]
        } else if mediumDetent {
            nav.sheetPresentationController?.detents = [.medium()]
        }
        presentedSheetKind = wantedKind
        presentedSheetNav = nav
        outerNav.present(nav, animated: animated)
    }

    public func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        let dismissed = presentedSheetKind
        presentedSheetKind = nil
        presentedSheetNav = nil
        signInOfferController = nil
        switch dismissed {
        case .coreSheet:
            if let sheet = mirror.frame.sheet { phone.press(sheet.putAway) }
        case .pairing:
            if let pairing = mirror.shared.pages.devices?.pairing { phone.press(pairing.putAway) }
        case .drawn(let id):
            if let sheet = phone.drawnSheet() ?? nil, sheet.id == id, let shuts = sheet.shuts { phone.send(shuts) }
        case .signInOffer, nil:
            break
        }
    }

    // MARK: - Alerts

    private func reconcileGoneAlert(_ gone: GoneAgent?) {
        let key = gone.map { "\($0.name ?? ""):\($0.why)" }
        if key == lastGoneKey { return }
        lastGoneKey = key
        if let existing = goneAlert, !existing.isBeingDismissed {
            goneAlert = nil
            existing.dismiss(animated: false)
        }
        guard let gone, view.window != nil else { return }
        let title = (gone.name.flatMap { $0.isEmpty ? nil : $0 }) ?? String(localized: "Agent unavailable")
        let message: String = switch gone.why {
        case .deleted: String(localized: "This agent was deleted.")
        case .unlinked: String(localized: "This device is no longer linked.")
        }
        let alert = UIAlertController(title: title, message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: String(localized: "OK"), style: .default) { [weak self] _ in
            self?.goneAlert = nil
            self?.phone.press(gone.putAway)
        })
        goneAlert = alert
        topPresenter().present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }

    private func reconcileCrashesAlert(_ crashes: CrashesView?, blockedByGone: Bool) {
        let active = blockedByGone ? nil : crashes
        let key = active.map { String(describing: $0) }
        if key == lastCrashesKey { return }
        lastCrashesKey = key
        if let existing = crashesAlert, !existing.isBeingDismissed {
            crashesAlert = nil
            existing.dismiss(animated: false)
        }
        guard let active, view.window != nil else { return }
        let message: String = switch active {
        case .maySend:
            String(localized: "Send a report so it can be fixed? It says where amux stopped, never your chats, code, or file names.")
        case .notSent:
            String(localized: "The crash report couldn’t be sent.")
        }
        let alert = UIAlertController(
            title: String(localized: "amux quit unexpectedly"),
            message: message,
            preferredStyle: .alert
        )
        switch active {
        case .maySend(_, let send, let alwaysSend, let dontSend):
            alert.addAction(UIAlertAction(title: String(localized: "Send"), style: .default) { [weak self] _ in
                self?.crashesAlert = nil
                self?.phone.press(send)
            })
            alert.addAction(UIAlertAction(title: String(localized: "Always Send"), style: .default) { [weak self] _ in
                self?.crashesAlert = nil
                self?.phone.press(alwaysSend)
            })
            alert.addAction(UIAlertAction(title: String(localized: "Don’t Send"), style: .cancel) { [weak self] _ in
                self?.crashesAlert = nil
                self?.phone.press(dontSend)
            })
        case .notSent(_, let tryAgain, let dontSend):
            alert.addAction(UIAlertAction(title: String(localized: "Try Again"), style: .default) { [weak self] _ in
                self?.crashesAlert = nil
                self?.phone.press(tryAgain)
            })
            alert.addAction(UIAlertAction(title: String(localized: "Don’t Send"), style: .cancel) { [weak self] _ in
                self?.crashesAlert = nil
                self?.phone.press(dontSend)
            })
        }
        crashesAlert = alert
        topPresenter().present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }

    private func topPresenter() -> UIViewController {
        var top: UIViewController = presentedSheetNav ?? outerNav
        while let next = top.presentedViewController, !next.isBeingDismissed {
            top = next
        }
        return top
    }

    // MARK: - Helpers

    private func openPageIds() -> Set<PhonePageWebs.PageId> {
        var result: Set<PhonePageWebs.PageId> = []
        for (chatId, chat) in mirror.shared.chats {
            for page in chat.parts.previews?.pages ?? [] {
                result.insert(PhonePageWebs.PageId(chat: chatId, page: page.id))
            }
        }
        return result
    }

    private func notMadeReason(_ why: WhyNot) -> String {
        switch why {
        case .refused(let words): words
        case .outOfReach(let words): words ?? String(localized: "The device couldn’t be reached.")
        case .lost: String(localized: "The connection broke before the device answered.")
        case .notKnown: String(localized: "The connection broke, so the agent may have started.")
        }
    }
}

// MARK: - StackBar

/// The navigation bar of the stack the tabs stand at the bottom of.
///
/// It is never hidden, though it has nothing to show over the tabs: when a
/// bar appears as part of a push, UIKit drops the bar's scroll edge effect
/// until the push ends, and a chat, which opens already scrolled, shows its
/// rows sharp behind the title. Over the tabs it is as good as not there:
/// touches go through to the tab's own bar beneath, and VoiceOver passes it by.
private final class StackBar: UINavigationBar {
    private var overTabs: Bool { (items?.count ?? 0) < 2 }

    override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        overTabs ? nil : super.hitTest(point, with: event)
    }

    override var accessibilityElementsHidden: Bool {
        get { overTabs || super.accessibilityElementsHidden }
        set { super.accessibilityElementsHidden = newValue }
    }
}

// MARK: - PhoneTabsController

@MainActor
private final class PhoneTabsController: UITabBarController, UITabBarControllerDelegate,
    UINavigationControllerDelegate
{
    private let mirror: PhoneMirror
    private let phone: PhoneDoing
    private let design: Design

    private let agentsNav: UINavigationController
    private let devicesNav: UINavigationController
    /// The device whose drawn page is over the list, or on its way there.
    private var device: (host: ByteKey, page: UIViewController)?

    // Floating New Agent glass button
    private let newAgentGlass: FrostedView
    private let newAgentButton: AmuxButton
    private var lastTabIconState: (tab: AmuxAppCore.Tab, agentsDot: Bool, devicesDot: Bool, style: UIUserInterfaceStyle)?

    init(mirror: PhoneMirror, phone: PhoneDoing, design: Design) {
        self.mirror = mirror
        self.phone = phone
        self.design = design

        let agentsVC = AgentsHomeController(mirror: mirror, scope: .fleet, phone: phone, design: design)
        self.agentsNav = UINavigationController(rootViewController: agentsVC)
        agentsNav.navigationBar.prefersLargeTitles = true
        agentsNav.view.tintColor = design.accent.uiColor

        let hostsVC = HostsTabController(mirror: mirror, phone: phone, design: design)
        self.devicesNav = UINavigationController(rootViewController: hostsVC)
        devicesNav.navigationBar.prefersLargeTitles = true
        devicesNav.view.tintColor = design.accent.uiColor

        self.newAgentGlass = FrostedView(
            finish: .glass,
            wash: 0,
            capsule: true,
            interactive: true,
            design: design
        )
        self.newAgentButton = AmuxButton(
            identifier: "home.newAgent",
            label: String(localized: "New Agent")
        )
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        delegate = self
        tabBar.tintColor = design.ink.uiColor
        viewControllers = [agentsNav, devicesNav]

        setupNewAgentButton()
        registerForTraitChanges([UITraitUserInterfaceStyle.self]) { (self: Self, _) in
            self.lastTabIconState = nil
            self.syncFromMirror()
        }
        syncFromMirror()
    }

    /// The stack's bar stands empty over the tabs, whose own bars go where it
    /// is: its height is taken back out of their room.
    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        guard let window = view.window else { return }
        let given = view.safeAreaInsets.top - additionalSafeAreaInsets.top
        let over = window.safeAreaInsets.top - given
        if additionalSafeAreaInsets.top != over { additionalSafeAreaInsets.top = over }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        view.bringSubviewToFront(newAgentGlass)
    }

    private func setupNewAgentButton() {
        newAgentGlass.translatesAutoresizingMaskIntoConstraints = false
        newAgentButton.translatesAutoresizingMaskIntoConstraints = false
        let plusView = AmuxIconView(.plus, size: 26, fixed: true, tint: design.ink.uiColor)
        let plusHolder = UIView()
        plusHolder.translatesAutoresizingMaskIntoConstraints = false
        plusHolder.addSubview(plusView)
        plusView.center(in: plusHolder)
        newAgentButton.setContent(plusHolder)
        newAgentButton.onTap(owner: self) { vc in
            vc.phone.press(vc.mirror.frame.offers.newAgent)
        }
        newAgentGlass.contentView.addPinnedSubview(newAgentButton)
        view.addSubview(newAgentGlass)
        // Level with iOS 26's floating tab bar pill: 62 pt tall, 21 pt from
        // the bottom-trailing edges, matching the original SwiftUI placement.
        NSLayoutConstraint.activate([
            newAgentGlass.widthAnchor.constraint(equalToConstant: 62),
            newAgentGlass.heightAnchor.constraint(equalToConstant: 62),
            newAgentGlass.trailingAnchor.constraint(equalTo: view.trailingAnchor, constant: -21),
            newAgentGlass.bottomAnchor.constraint(equalTo: view.bottomAnchor, constant: -21),
        ])
    }

    /// The tabs are here before there is a core to draw them.
    private func drawTabs() {
        for (tab, nav) in [(AmuxAppCore.Tab.agents, agentsNav), (.devices, devicesNav)]
        where !(nav.viewControllers.first is DrawnPageScreen) {
            guard let drawn = DrawnPageScreen.drawing(.tab(tab), mirror: mirror, phone: phone, design: design)
            else { return }
            nav.viewControllers = [drawn]
            nav.delegate = self
        }
        slideDevice()
    }

    /// The page of the device that is open slides over the list of them.
    private func slideDevice() {
        let open = mirror.shared.pages.devices?.open
        guard open != device?.host else { return }
        let animated = !AmuxEnvironment.current.motionDisabled && devicesNav.view.window != nil
        if let open, let page = DrawnPageScreen.drawing(
            .device(open), mirror: mirror, phone: phone, design: design)
        {
            device = (open, page)
            devicesNav.setViewControllers([devicesNav.viewControllers[0], page], animated: animated)
        } else {
            device = nil
            devicesNav.popToRootViewController(animated: animated)
        }
    }

    /// The person went back from it.
    func navigationController(
        _ navigationController: UINavigationController, didShow viewController: UIViewController, animated: Bool
    ) {
        guard navigationController === devicesNav, let device, viewController !== device.page else { return }
        self.device = nil
        if let devices = mirror.shared.pages.devices, devices.open == device.host { phone.press(devices.addDevice) }
    }

    func syncFromMirror() {
        drawTabs()
        let frame = mirror.frame
        let pages = mirror.shared.pages
        let tab = frame.tab
        let wantedIndex = tab == .agents ? 0 : 1
        if selectedIndex != wantedIndex {
            selectedIndex = wantedIndex
        }

        let agentsNeedYou = (pages.fleet?.needYou ?? 0) > 0
        let devicesNew = pages.devicesAround.new
        let style = traitCollection.userInterfaceStyle

        let iconState = (tab: tab, agentsDot: agentsNeedYou, devicesDot: devicesNew, style: style)
        if lastTabIconState.map({
            $0.tab == iconState.tab && $0.agentsDot == iconState.agentsDot
                && $0.devicesDot == iconState.devicesDot && $0.style == iconState.style
        }) != true {
            lastTabIconState = iconState
            agentsNav.tabBarItem = UITabBarItem(
                title: String(localized: "Agents"),
                image: tabImage(.home, solid: false, dot: agentsNeedYou),
                selectedImage: tabImage(.home, solid: true, dot: agentsNeedYou)
            )
            agentsNav.tabBarItem.accessibilityValue = agentsNeedYou ? String(localized: "Needs you") : ""

            devicesNav.tabBarItem = UITabBarItem(
                title: String(localized: "Devices"),
                image: tabImage(.devices, solid: false, dot: devicesNew),
                selectedImage: tabImage(.devices, solid: true, dot: devicesNew)
            )
            devicesNav.tabBarItem.accessibilityValue = devicesNew ? String(localized: "New") : ""
        }

        let hasPairedDevice: Bool = switch pages.fleet?.nothing {
        case .none(let paired)?: paired
        case .unknown?: false
        case .noneFound?, nil: pages.fleet != nil
        }
        let showNewAgent = tab == .agents && frame.offers.newAgent.intent != nil && hasPairedDevice
        newAgentGlass.isHidden = !showNewAgent
    }

    private func tabImage(_ icon: AmuxIcon, solid: Bool, dot: Bool) -> UIImage? {
        let base = icon.uiImage(size: 26, solid: solid)
        guard dot else { return base.withRenderingMode(.alwaysTemplate) }
        let canvas = CGSize(width: 36, height: 28)
        let format = UIGraphicsImageRendererFormat()
        format.scale = AmuxIcon.pixelsPerPoint
        format.opaque = false
        let inkColor = design.ink.uiColor.resolvedColor(with: traitCollection)
        let dotColor = design.accent.uiColor.resolvedColor(with: traitCollection)
        let rendered = UIGraphicsImageRenderer(size: canvas, format: format).image { ctx in
            let tinted = base.withTintColor(inkColor, renderingMode: .alwaysOriginal)
            tinted.draw(in: CGRect(x: 5, y: 1, width: 26, height: 26))
            let dotRect = CGRect(x: canvas.width - 8, y: 0, width: 8, height: 8)
            ctx.cgContext.setFillColor(dotColor.cgColor)
            ctx.cgContext.fillEllipse(in: dotRect)
        }
        return rendered.withRenderingMode(.alwaysOriginal)
    }

    func tabBarController(
        _ tabBarController: UITabBarController,
        shouldSelect viewController: UIViewController
    ) -> Bool {
        let next: AmuxAppCore.Tab = (viewController === devicesNav) ? .devices : .agents
        if let entry = mirror.frame.tabs.first(where: { $0.tab == next }) {
            phone.press(entry.select)
        } else {
            phone.send(.tab(next))
        }
        return true
    }

    func tabBarController(
        _ tabBarController: UITabBarController,
        didSelect viewController: UIViewController
    ) {
        let next: AmuxAppCore.Tab = (viewController === devicesNav) ? .devices : .agents
        if mirror.frame.tab != next {
            if let entry = mirror.frame.tabs.first(where: { $0.tab == next }) {
                phone.press(entry.select)
            } else {
                phone.send(.tab(next))
            }
        }
    }
}

// MARK: - Core Stack Page Hosts (Reactive Chat Lookup + Native Pickers)

/// Hosts `ChatScreenController` once `mirror.chat(id)` is available, and wires
/// native `PHPickerViewController` + `UIDocumentPickerViewController` for
/// chat attachments.
@MainActor
private final class CoreChatHostController: AmuxViewController,
    PHPickerViewControllerDelegate,
    UIDocumentPickerDelegate
{
    private let mirror: PhoneMirror
    private let chatId: ChatId
    private let phone: PhoneDoing
    private let back: @MainActor () -> Void

    private var chatController: ChatScreenController?
    private let placeholder = PagePlaceholderView(
        .waiting(String(localized: "Opening this chat")), identifier: "chat")
    private var photoCount = 0

    init(
        mirror: PhoneMirror,
        id: ChatId,
        phone: PhoneDoing,
        back: @escaping @MainActor () -> Void,
        design: Design
    ) {
        self.mirror = mirror
        self.chatId = id
        self.phone = phone
        self.back = back
        super.init(design: design)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        view.addPinnedSubview(placeholder)
        mountChatIfReady()
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()
        mountChatIfReady()
    }

    private func mountChatIfReady() {
        guard let chat = mirror.chat(chatId) else {
            placeholder.isHidden = false
            chatController?.view.isHidden = true
            return
        }
        placeholder.isHidden = true
        if chatController == nil {
            let child = ChatScreenController(
                chat: chat,
                id: chatId,
                mirror: mirror,
                phone: phone,
                back: back,
                onPickPhotos: { [weak self] in self?.presentPhotoPicker() },
                onPickFiles: { [weak self] in self?.presentFilePicker() },
                design: design
            )
            addChild(child)
            child.view.translatesAutoresizingMaskIntoConstraints = false
            view.insertSubview(child.view, belowSubview: placeholder)
            child.view.pin(to: view)
            child.didMove(toParent: self)
            chatController = child
            if let scroll = child.contentScrollView(for: .top) {
                setContentScrollView(scroll, for: [.top, .bottom])
            }
        }
        chatController?.view.isHidden = false
        if let child = chatController {
            copyBar(from: child)
        }
    }

    private func presentPhotoPicker() {
        var config = PHPickerConfiguration(photoLibrary: .shared())
        config.filter = .images
        config.selectionLimit = 1
        let picker = PHPickerViewController(configuration: config)
        picker.delegate = self
        present(picker, animated: !AmuxEnvironment.current.motionDisabled)
    }

    private func presentFilePicker() {
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.item], asCopy: true)
        picker.delegate = self
        present(picker, animated: !AmuxEnvironment.current.motionDisabled)
    }

    func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        picker.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
        guard let provider = results.first?.itemProvider else { return }
        let types = provider.registeredContentTypes
        let targetType = types.first(where: { $0.conforms(to: .image) }) ?? .image
        provider.loadDataRepresentation(forTypeIdentifier: targetType.identifier) { [weak self] data, _ in
            guard let data else { return }
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.photoCount += 1
                let converted = PickedAttachment.photo(data, types: types, index: self.photoCount)
                let picked = self.phone.picked.bytes(converted.data, name: converted.name, mime: converted.mime)
                self.phone.act(.composer(self.chatId, .write(.attach(files: [picked], at: nil))))
            }
        }
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        guard let url = urls.first else { return }
        let picked = phone.picked.file(url)
        phone.act(.composer(chatId, .write(.attach(files: [picked], at: nil))))
    }
}

@MainActor
private final class CoreReviewHostController: AmuxViewController {
    private let mirror: PhoneMirror
    private let chatId: ChatId
    private let phone: PhoneDoing
    private let back: @MainActor () -> Void
    private var reviewController: ReviewScreenController?
    private let placeholder = PagePlaceholderView(
        .waiting(String(localized: "Reading changes")), identifier: "review")

    init(
        mirror: PhoneMirror, id: ChatId, phone: PhoneDoing,
        back: @escaping @MainActor () -> Void, design: Design
    ) {
        self.mirror = mirror
        self.chatId = id
        self.phone = phone
        self.back = back
        super.init(design: design)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        view.addPinnedSubview(placeholder)
        mountReviewIfReady()
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()
        mountReviewIfReady()
    }

    private func mountReviewIfReady() {
        guard let chat = mirror.chat(chatId) else {
            placeholder.isHidden = false
            reviewController?.view.isHidden = true
            return
        }
        placeholder.isHidden = true
        if reviewController == nil {
            let child = ReviewScreenController(
                chat: chat, id: chatId, phone: phone, back: back, design: design)
            addChild(child)
            child.view.translatesAutoresizingMaskIntoConstraints = false
            view.insertSubview(child.view, belowSubview: placeholder)
            child.view.pin(to: view)
            child.didMove(toParent: self)
            reviewController = child
            if let scroll = child.contentScrollView(for: .top) {
                setContentScrollView(scroll, for: [.top, .bottom])
            }
        }
        reviewController?.view.isHidden = false
        if let child = reviewController {
            copyBar(from: child)
        }
    }
}

@MainActor
private final class CoreTerminalHostController: AmuxViewController {
    private let mirror: PhoneMirror
    private let chatId: ChatId
    private let viewId: UInt64
    private let phone: PhoneDoing
    private let toChat: @MainActor () -> Void
    private var terminalController: CoreTerminalPageController?
    private let placeholder = PagePlaceholderView(
        .waiting(String(localized: "Opening terminal")), identifier: "terminal")

    init(
        mirror: PhoneMirror, id: ChatId, viewId: UInt64, phone: PhoneDoing,
        toChat: @escaping @MainActor () -> Void, design: Design
    ) {
        self.mirror = mirror
        self.chatId = id
        self.viewId = viewId
        self.phone = phone
        self.toChat = toChat
        super.init(design: design)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        view.addPinnedSubview(placeholder)
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()
        guard let chat = mirror.chat(chatId) else {
            placeholder.isHidden = false
            terminalController?.view.isHidden = true
            return
        }
        placeholder.isHidden = true
        if terminalController == nil {
            let child = CoreTerminalPageController(
                chat: chat, id: chatId, viewId: viewId, phone: phone, toChat: toChat)
            addChild(child)
            child.view.translatesAutoresizingMaskIntoConstraints = false
            view.insertSubview(child.view, belowSubview: placeholder)
            child.view.pin(to: view)
            child.didMove(toParent: self)
            terminalController = child
        }
        terminalController?.view.isHidden = false
        if let child = terminalController {
            copyBar(from: child)
        }
    }
}

@MainActor
private final class CorePageHostController: AmuxViewController {
    private let mirror: PhoneMirror
    private let chatId: ChatId
    private let pageId: UInt64
    private let phone: PhoneDoing
    private var pageController: CorePageController?
    private let placeholder = PagePlaceholderView(
        .waiting(String(localized: "Opening page")), identifier: "browser")

    init(mirror: PhoneMirror, id: ChatId, pageId: UInt64, phone: PhoneDoing, design: Design) {
        self.mirror = mirror
        self.chatId = id
        self.pageId = pageId
        self.phone = phone
        super.init(design: design)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        view.addPinnedSubview(placeholder)
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()
        guard let chat = mirror.chat(chatId) else {
            placeholder.isHidden = false
            pageController?.view.isHidden = true
            return
        }
        placeholder.isHidden = true
        if pageController == nil {
            let child = CorePageController(chat: chat, id: chatId, pageId: pageId, phone: phone)
            addChild(child)
            child.view.translatesAutoresizingMaskIntoConstraints = false
            view.insertSubview(child.view, belowSubview: placeholder)
            child.view.pin(to: view)
            child.didMove(toParent: self)
            pageController = child
        }
        pageController?.view.isHidden = false
        if let child = pageController {
            copyBar(from: child)
        }
    }
}
