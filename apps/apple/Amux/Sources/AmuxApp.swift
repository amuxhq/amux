import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxPush
import AmuxWords
import SwiftUI
import UIKit
import UserNotifications

@main
struct AmuxApp: App {
    @UIApplicationDelegateAdaptor private var delegate: AppDelegate

    init() {
        Signposts.emit(.appEntered)
        DispatchQueue.global(qos: .userInitiated).async { BundledFonts.register() }
        #if AMUX_DEBUG_TOOLS
        DoorServer.freshStartIfRequested()
        DoorServer.startIfRequested()
        #endif
        if Self.drawsItsOwnRoot {
            AppDelegate.prestart()
        }
    }

    var body: some Scene {
        WindowGroup {
            hostedRoot
        }
    }

    @ViewBuilder private var hostedRoot: some View {
        if Self.drawsItsOwnRoot {
            RootView().readingAssistiveSettings()
        } else {
            Color.clear
        }
    }

    static var drawsItsOwnRoot: Bool {
        #if AMUX_DEBUG_TOOLS
        let environment = ProcessInfo.processInfo.environment
        return environment["XCODE_RUNNING_FOR_PREVIEWS"] != "1"
        #else
        return true
        #endif
    }
}

/// Receives background push wakes, notification taps, APNs device tokens, and
/// background suspension notifications, forwarding everything to `PhoneHost`.
@MainActor
final class AppDelegate: NSObject, UIApplicationDelegate, ObservableObject,
    UNUserNotificationCenterDelegate {
    private static var prestarted: PhoneHost?

    static func prestart() {
        if prestarted == nil { prestarted = makeHost() }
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

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        if AmuxApp.drawsItsOwnRoot { _ = host }
        NotificationCenter.default.addObserver(
            forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.suspending() }
        }
        return true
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
