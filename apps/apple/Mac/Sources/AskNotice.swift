import AmuxMacScreens
import AmuxValues
import AmuxWords
import AppKit
import OSLog
import UserNotifications

/// A device asking this Mac to pair, as the Mac tells a person who is not
/// looking at amux. It offers no answer of its own: pairing takes checking
/// the number on the other device, so clicking it opens the question.
struct AskNotice: Equatable {
    /// The ask's own, so the notice goes when the ask does.
    let id: String
    let title: String
    let body: String
    let profile: String
    let host: [UInt8]

    /// `profile` names the profile asked, when it is not the one on screen.
    init(_ ask: WaitingAsk, profile: ProfileView?) {
        let device = PlaceNames.host(ask.device.name)
        id = Self.id(ask)
        title = AskWords.wants(device)
        body = [AskWords.check(device, shows: ask.digits), profile.map(AskWords.asks)]
            .compactMap { $0 }.joined(separator: " ")
        self.profile = ask.profile
        host = ask.device.hostId
    }

    static func id(_ ask: WaitingAsk) -> String { ask.token.map { String(format: "%02x", $0) }.joined() }
}

/// Where notices go: the system's, or a test's.
@MainActor
protocol Notices: AnyObject {
    func post(_ notice: AskNotice)
    func withdraw(_ ids: [String])
    /// Asks the person, once ever, whether amux may notify them.
    func askPermission()
}

/// The system's notifications.
@MainActor
final class SystemNotices: NSObject, Notices, UNUserNotificationCenterDelegate {
    /// The person clicked a notice: the profile asked, and the device.
    var clicked: ((_ profile: String, _ host: [UInt8]) -> Void)?
    private let center = UNUserNotificationCenter.current()
    private static let log = Logger(subsystem: "sh.amux.desktop", category: "notices")

    override init() {
        super.init()
        center.delegate = self
    }

    func post(_ notice: AskNotice) {
        let content = UNMutableNotificationContent()
        content.title = notice.title
        content.body = notice.body
        content.sound = .default
        content.userInfo = ["profile": notice.profile, "host": Data(notice.host)]
        Task {
            do {
                try await center.add(UNNotificationRequest(identifier: notice.id, content: content, trigger: nil))
                Self.log.notice("notified: \(notice.title, privacy: .private)")
            } catch {
                // Not allowed, most often: the Devices page shows the ask.
                Self.log.notice("could not notify: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    func withdraw(_ ids: [String]) {
        center.removePendingNotificationRequests(withIdentifiers: ids)
        center.removeDeliveredNotifications(withIdentifiers: ids)
    }

    func askPermission() {
        center.requestAuthorization(options: [.alert, .sound]) { _, _ in }
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        let said = response.notification.request.content.userInfo
        guard response.actionIdentifier == UNNotificationDefaultActionIdentifier,
            let profile = said["profile"] as? String, let host = said["host"] as? Data
        else { return }
        await MainActor.run { clicked?(profile, Array(host)) }
    }

    /// The model posts only when no window of the app's is in front, so what
    /// it posts always shows.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions { [.banner, .list, .sound] }
}
