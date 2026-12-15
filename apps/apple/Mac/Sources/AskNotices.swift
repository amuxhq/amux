import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import AmuxWords
import AppKit
import OSLog
import UserNotifications

/// The system's notifications of devices asking to pair: exactly the ones
/// the core lists, each posted and taken back by its ask's token. Kept by
/// the app, not the window, since an app opened only for an ask shows no
/// window. A notice offers no answer of its own: pairing takes checking
/// the number on the other device, so clicking it opens the ask.
@MainActor
final class AskNotices: NSObject, UNUserNotificationCenterDelegate {
    private static let log = Logger(subsystem: "sh.amux.desktop", category: "notices")
    /// Reached only once there is something to tell: a process that is
    /// not an app, as the tests' runner, has no notification centre.
    private lazy var center: UNUserNotificationCenter = {
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        return center
    }()
    private var doing = DeskDoing()
    /// What each notice posted opens, by its id.
    private var posted: [String: DeskOffer] = [:]

    /// Asks once whether the app may post them; the system asks the person
    /// only the first time, ever.
    func askToNotify() {
        center.requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }

    /// Follows the core's list of notices from now on.
    func follow(_ frame: Parts<DeskFrame>, doing: DeskDoing) {
        self.doing = doing
        follow(frame)
    }

    private func follow(_ frame: Parts<DeskFrame>) {
        let notices = withObservationTracking { frame.notices } onChange: { [weak self] in
            Task { @MainActor in self?.follow(frame) }
        }
        let now = Dictionary(notices.map { (Self.id($0.ask), $0) }, uniquingKeysWith: { $1 })
        let over = posted.keys.filter { now[$0] == nil }
        if !over.isEmpty {
            center.removePendingNotificationRequests(withIdentifiers: over)
            center.removeDeliveredNotifications(withIdentifiers: over)
        }
        for (id, notice) in now where posted[id] == nil { post(notice.ask, id: id) }
        posted = now.mapValues(\.open)
    }

    private func post(_ ask: AskView, id: String) {
        let device = PlaceNames.host(ask.name)
        let title = AskWords.wants(device)
        let body = [AskWords.check(device, shows: ask.number), ask.otherProfile.map { AskWords.asks($0) }]
            .compactMap { $0 }.joined(separator: " ")
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default
        let center = center
        Task {
            do {
                try await center.add(UNNotificationRequest(identifier: id, content: content, trigger: nil))
                Self.log.notice("notified: \(title, privacy: .private)")
            } catch {
                // Not allowed, most often: Devices shows the ask.
                Self.log.notice("could not notify: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    private static func id(_ ask: AskView) -> String { ask.token.map { String(format: "%02x", $0) }.joined() }

    private func clicked(_ id: String) {
        guard let open = posted[id] else { return }
        NSApplication.shared.activate()
        doing.press(open)
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        guard response.actionIdentifier == UNNotificationDefaultActionIdentifier else { return }
        let id = response.notification.request.identifier
        await MainActor.run { clicked(id) }
    }

    /// The core lists a notice only while no window of the app's is in
    /// front, so what is posted always shows.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions { [.banner, .list, .sound] }
}
