import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxFeatures
import AmuxPush
import AmuxShell
import AmuxWords
import UIKit
import UserNotifications

/// The iPhone app's UIKit entry point and application delegate.
///
/// Receives background push wakes, notification taps, APNs device tokens, and
/// background suspension notifications, forwarding everything to `PhoneHost`.
@main
@MainActor
final class AppDelegate: UIResponder, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    private static var prestarted: PhoneHost?
    private static var bootstrapped = false

    static func prestart() {
        if prestarted == nil { prestarted = makeHost() }
    }

    static var drawsItsOwnRoot: Bool {
        #if AMUX_DEBUG_TOOLS
        let environment = ProcessInfo.processInfo.environment
        return environment["XCODE_RUNNING_FOR_PREVIEWS"] != "1"
        #else
        return true
        #endif
    }

    lazy var host: PhoneHost = {
        if let prestarted = Self.prestarted {
            Self.prestarted = nil
            return prestarted
        }
        return Self.makeHost()
    }()
    private var suspendTime = UIBackgroundTaskIdentifier.invalid

    private static func makeHost() -> PhoneHost {
        #if AMUX_DEBUG_TOOLS
        return PhoneHost(options: DoorHost.shared.launchOptions())
        #else
        return PhoneHost()
        #endif
    }

    override init() {
        super.init()
        if !Self.bootstrapped {
            Self.bootstrapped = true
            Signposts.emit(.appEntered)
            DispatchQueue.global(qos: .userInitiated).async { BundledFonts.register() }
            #if AMUX_DEBUG_TOOLS
            DoorServer.freshStartIfRequested()
            DoorServer.startIfRequested()
            #endif
            if Self.drawsItsOwnRoot {
                Self.prestart()
            }
        }
    }

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        if Self.drawsItsOwnRoot { _ = host }
        // Discard any disconnected scene sessions left over from an earlier
        // app lifecycle so iOS creates a fresh SceneDelegate session.
        for session in application.openSessions
            where session.scene == nil && session.configuration.delegateClass != SceneDelegate.self
        {
            application.requestSceneSessionDestruction(session, options: nil)
        }
        // If iOS reconnects a persisted scene session whose archived delegate
        // is not SceneDelegate, swap it immediately before UIKit asks the old
        // delegate for restoration state.
        NotificationCenter.default.addObserver(
            self, selector: #selector(sceneWillConnect(_:)),
            name: UIScene.willConnectNotification, object: nil
        )
        NotificationCenter.default.addObserver(
            forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.suspending() }
        }
        return true
    }

    @objc private func sceneWillConnect(_ note: Notification) {
        guard let windowScene = note.object as? UIWindowScene,
              !(windowScene.delegate is SceneDelegate)
        else { return }
        let sceneDelegate = SceneDelegate()
        windowScene.delegate = sceneDelegate
        sceneDelegate.connect(windowScene)
    }

    func application(
        _ application: UIApplication,
        configurationForConnecting connectingSceneSession: UISceneSession,
        options: UIScene.ConnectionOptions
    ) -> UISceneConfiguration {
        let config = UISceneConfiguration(
            name: "Default Configuration", sessionRole: connectingSceneSession.role)
        config.delegateClass = SceneDelegate.self
        return config
    }

    private func suspending() {
        suspended()
        let held = UIApplication.shared.beginBackgroundTask(withName: "suspending") { [weak self] in
            self?.suspended()
        }
        suspendTime = held
        Task {
            await host.suspending()
            if suspendTime == held { suspended() }
        }
    }

    private func suspended() {
        guard suspendTime != .invalid else { return }
        UIApplication.shared.endBackgroundTask(suspendTime)
        suspendTime = .invalid
    }

    func application(
        _ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data
    ) {
        host.platform.receivedPushToken(token)
    }

    func application(
        _ application: UIApplication,
        didReceiveRemoteNotification payload: [AnyHashable: Any]
    ) async -> UIBackgroundFetchResult {
        guard let agent = PushPayload.agent(payload, keys: PushKeychain()) else { return .noData }
        Signposts.emit(.pushWoke)
        let inBackground = application.applicationState == .background
        let result = await host.warmForPush(agent: agent, inBackground: inBackground)
        Signposts.emit(result == .newData ? .pushCurrent : .pushBehind)
        return result
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completion: @escaping @Sendable () -> Void
    ) {
        let subject = PushPayload.subject(
            response.notification.request.content.userInfo, keys: PushKeychain())
        Task { @MainActor in
            self.host.openPushed(subject)
            completion()
        }
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completion: @escaping @Sendable (UNNotificationPresentationOptions) -> Void
    ) {
        let subject = PushPayload.subject(notification.request.content.userInfo, keys: PushKeychain())
        Task { @MainActor in
            let reading = subject.map { self.host.isViewingChat($0) } ?? false
            completion(reading ? [] : [.banner, .list])
        }
    }
}

/// Manages the main `UIWindow`, scene lifecycle, URL/universal-link handoff,
/// and mounts `RootController`.
@MainActor
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    private var appDelegate: AppDelegate? {
        UIApplication.shared.delegate as? AppDelegate
    }

    func scene(
        _ scene: UIScene,
        willConnectTo session: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        guard let windowScene = scene as? UIWindowScene else { return }
        connect(
            windowScene,
            urlContexts: connectionOptions.urlContexts,
            userActivities: connectionOptions.userActivities
        )
    }

    func connect(
        _ windowScene: UIWindowScene,
        urlContexts: Set<UIOpenURLContext> = [],
        userActivities: Set<NSUserActivity> = []
    ) {
        let window = UIWindow(windowScene: windowScene)
        window.tintColor = Design.app.accent.uiColor
        if AppDelegate.drawsItsOwnRoot, let delegate = appDelegate {
            let root = RootController(delegate: delegate, window: window)
            window.rootViewController = root
            #if AMUX_DEBUG_TOOLS
            DoorHost.shared.adopt(delegate)
            if let link = DoorHost.linkAsLaunchAsks {
                delegate.host.open(url: link)
            }
            #endif
            for context in urlContexts {
                delegate.host.open(url: context.url)
            }
            for activity in userActivities
                where activity.activityType == NSUserActivityTypeBrowsingWeb {
                if let url = activity.webpageURL {
                    delegate.host.open(url: url)
                }
            }
        } else {
            window.rootViewController = UIViewController()
        }
        self.window = window
        window.makeKeyAndVisible()
    }

    func scene(_ scene: UIScene, openURLContexts URLContexts: Set<UIOpenURLContext>) {
        guard let host = appDelegate?.host else { return }
        for context in URLContexts {
            host.open(url: context.url)
        }
    }

    func scene(_ scene: UIScene, continue userActivity: NSUserActivity) {
        guard userActivity.activityType == NSUserActivityTypeBrowsingWeb,
              let url = userActivity.webpageURL
        else { return }
        appDelegate?.host.open(url: url)
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        appDelegate?.host.setSceneState(foreground: true, active: true)
    }

    func sceneWillResignActive(_ scene: UIScene) {
        appDelegate?.host.setSceneState(foreground: true, active: false)
    }

    func sceneWillEnterForeground(_ scene: UIScene) {
        appDelegate?.host.setSceneState(foreground: true, active: false)
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        appDelegate?.host.setSceneState(foreground: false, active: false)
    }
}

/// Hosts either `StoreFailureController` or `PhoneShellController`, synchronizes
/// window appearance, attachment preview presentation, and background
/// notifications via UIKit's native `updateProperties()`.
@MainActor
final class RootController: AmuxViewController {
    private let delegate: AppDelegate
    private var host: PhoneHost { delegate.host }
    private weak var hostWindow: UIWindow?
    private let previewCoordinator = AttachmentPreviewCoordinator()

    private var currentChild: UIViewController?
    private var showingFailure = false
    private var lastFailureMessage: String?
    private var lastAnswered: [AgentKey]?
    private var lastActiveProfile: ByteKey?
    private var lastAllCurrent = false
    private var emittedPresented = false

    init(delegate: AppDelegate, window: UIWindow) {
        self.delegate = delegate
        self.hostWindow = window
        super.init(design: .app)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        setNeedsUpdateProperties()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if !emittedPresented {
            emittedPresented = true
            Signposts.emitWhenPresented(.shellPresented)
        }
    }

    override func updateProperties() {
        super.updateProperties()

        // 1. Switch between StoreFailureController and PhoneShellController.
        let failedMessage = host.failedMessage
        if let message = failedMessage {
            if !showingFailure || lastFailureMessage != message {
                showingFailure = true
                lastFailureMessage = message
                let failure = StoreFailureController(message: message) { [weak self] in
                    self?.host.start()
                }
                embed(failure)
            }
        } else if showingFailure || currentChild == nil {
            showingFailure = false
            lastFailureMessage = nil
            let shell = PhoneShellController(mirror: host.mirror, phone: host.doing)
            embed(shell)
        }

        // 2. Apply appearance override on window.
        let style: UIUserInterfaceStyle
        #if AMUX_DEBUG_TOOLS
        style = DoorHost.shared.worn?.uiInterfaceStyle ?? .unspecified
        #else
        switch host.mirror.shared.pages.appearance?.wearing {
        case .light?: style = .light
        case .dark?: style = .dark
        case .system?, nil: style = .unspecified
        }
        #endif
        if let win = hostWindow ?? view.window, win.overrideUserInterfaceStyle != style {
            win.overrideUserInterfaceStyle = style
        }

        // 3. Attachment preview modal.
        let previewURL = host.previewURL
        previewCoordinator.reconcile(url: previewURL, from: self, design: design) { [weak self] in
            self?.host.previewURL = nil
        }

        // 4. Side effects previously in StaleNotifications.
        let answered = host.mirror.shared.pages.agents?.notices.answered
        if answered != lastAnswered {
            lastAnswered = answered
            host.clearSettledNotifications()
        }

        let activeProfile = host.activeProfile
        if activeProfile != lastActiveProfile {
            lastActiveProfile = activeProfile
            host.flushPending()
        }

        let allCurrent = host.mirror.shared.pages.devicesAround.allCurrent
        if allCurrent && !lastAllCurrent {
            lastAllCurrent = true
            host.markReconciled()
        } else if !allCurrent {
            lastAllCurrent = false
        }
    }

    private func embed(_ child: UIViewController) {
        if let existing = currentChild {
            existing.willMove(toParent: nil)
            existing.view.removeFromSuperview()
            existing.removeFromParent()
        }
        addChild(child)
        child.view.translatesAutoresizingMaskIntoConstraints = false
        view.addPinnedSubview(child.view)
        child.didMove(toParent: self)
        currentChild = child
    }
}
