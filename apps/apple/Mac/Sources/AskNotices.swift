import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import AmuxWords
import AppKit
import OSLog
import SwiftUI
import UserNotifications

/// The system's notifications of devices asking to pair, while the app is
/// not in front. A notice offers no answer of its own: pairing takes
/// checking the number on the other device, so clicking it brings the
/// window forward on Devices, where the ask is.
struct AskNotices: ViewModifier {
    let pages: Parts<Pages>
    /// Where Devices is opened from when a notice is clicked.
    let frame: Parts<DeskFrame>
    @Environment(\.desk) private var desk
    @State private var notices = SystemNotices()

    func body(content: Content) -> some View {
        content
            .onAppear {
                notices.listen { [desk, frame] in
                    NSApplication.shared.activate()
                    desk.send(.window(.show))
                    desk.press(frame.menu.devices)
                }
            }
            .onChange(of: pages.devicesAround.asks, initial: true) { _, asks in notices.moved(asks) }
    }
}

/// The system's notifications, one for each ask nobody has said yes to yet.
@MainActor
private final class SystemNotices: NSObject, UNUserNotificationCenterDelegate {
    /// Reached only once there is something to tell: a process that is
    /// not an app, as the tests' runner, has no notification centre.
    private lazy var center: UNUserNotificationCenter = {
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        return center
    }()
    private static let log = Logger(subsystem: "sh.amux.desktop", category: "notices")
    private var clicked: (@MainActor () -> Void)?
    /// The asks seen so far that wait on somebody here, by their notices'
    /// ids: each is told at most once, and only while nobody is looking.
    private var seen: Set<String> = []
    private var permissionAsked = false

    /// Takes the clicks on notices, which bring `clicked` about.
    func listen(clicked: @escaping @MainActor () -> Void) {
        self.clicked = clicked
    }

    /// The asks moved: a new one is told to a person not looking at amux,
    /// and one over or answered is told no longer.
    func moved(_ asks: [AskView]) {
        let waiting = asks.filter { !$0.waiting }
        let now = Set(waiting.map(Self.id))
        let over = seen.subtracting(now)
        if !over.isEmpty {
            center.removePendingNotificationRequests(withIdentifiers: Array(over))
            center.removeDeliveredNotifications(withIdentifiers: Array(over))
        }
        let inFront = Self.inFront()
        for ask in waiting where !seen.contains(Self.id(ask)) && !inFront { post(ask) }
        seen = now
    }

    private func post(_ ask: AskView) {
        // The system asks the person only the first time, ever.
        if !permissionAsked {
            permissionAsked = true
            center.requestAuthorization(options: [.alert, .sound]) { _, _ in }
        }
        let device = PlaceNames.host(ask.name)
        let id = Self.id(ask)
        let title = AskWords.wants(device)
        let body = [AskWords.check(device, shows: ask.number), ask.otherProfile.map { AskWords.asks($0) }]
            .compactMap { $0 }.joined(separator: " ")
        Task {
            let content = UNMutableNotificationContent()
            content.title = title
            content.body = body
            content.sound = .default
            do {
                try await center.add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
                Self.log.notice("notified: \(title, privacy: .private)")
            } catch {
                // Not allowed, most often: Devices shows the ask.
                Self.log.notice("could not notify: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// A window of the app's is in front of the person.
    private static func inFront() -> Bool {
        let app = NSApplication.shared
        return app.isActive && app.windows.contains { $0.isVisible && $0.canBecomeMain }
    }

    private static func id(_ ask: AskView) -> String { ask.token.map { String(format: "%02x", $0) }.joined() }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        guard response.actionIdentifier == UNNotificationDefaultActionIdentifier else { return }
        await MainActor.run { clicked?() }
    }

    /// Notices are posted only while no window of the app's is in front, so
    /// what is posted always shows.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions { [.banner, .list, .sound] }
}
