import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// What a Sign In shows in its own place while its sign-in is under way.
enum SigningIn {
    static let title = String(localized: "Signing in…")
}

/// Presents native `UIAlertController` alerts/action sheets for finished
/// sign-in errors and account mismatches on the topmost view controller.
@MainActor
public final class SignInAlertCoordinator {
    private weak var presentedAlert: UIAlertController?
    private var presentedEnd: SignInEnd?

    public init() {}

    public func reconcile(
        end: SignInEnd?,
        shown: Bool,
        presenter: UIViewController?,
        phone: PhoneDoing
    ) {
        let active: SignInEnd? = shown ? end : nil
        if active == presentedEnd {
            if active != nil && presentedAlert?.presentingViewController == nil {
                presentedAlert = nil
                presentedEnd = nil
            } else {
                return
            }
        }
        if let existing = presentedAlert {
            existing.dismiss(animated: false)
            presentedAlert = nil
            presentedEnd = nil
        }
        guard let active, let presenter else { return }
        var top = presenter
        while let next = top.presentedViewController, !next.isBeingDismissed {
            top = next
        }
        let alert: UIAlertController
        switch active {
        case .failed(let why, let tryAgain, let putAway):
            alert = UIAlertController(
                title: String(localized: "Sign-in did not finish"),
                message: PhoneNoticeWords.notTaken(why),
                preferredStyle: .alert
            )
            if tryAgain.shown {
                let retry = UIAlertAction(title: String(localized: "Try Again"), style: .default) { _ in
                    phone.press(tryAgain)
                }
                retry.accessibilityIdentifier = "sign-in.retry"
                alert.addAction(retry)
            }
            let cancel = UIAlertAction(title: String(localized: "Cancel"), style: .cancel) { _ in
                phone.press(putAway)
            }
            cancel.accessibilityIdentifier = "sign-in.dismiss"
            alert.addAction(cancel)
        case .somebodyElse(let wanted, let came, let keep, let letGo):
            alert = UIAlertController(
                title: String(localized: "Signed in as another account"),
                message: String(localized: "You signed in as \(came), not \(wanted)."),
                preferredStyle: .actionSheet
            )
            let keepAction = UIAlertAction(title: String(localized: "Continue as \(came)"), style: .default) { _ in
                phone.press(keep)
            }
            keepAction.accessibilityIdentifier = "sign-in.keep"
            alert.addAction(keepAction)
            let cancel = UIAlertAction(title: String(localized: "Cancel"), style: .cancel) { _ in
                phone.press(letGo)
            }
            cancel.accessibilityIdentifier = "sign-in.discard"
            alert.addAction(cancel)
        }
        presentedAlert = alert
        presentedEnd = active
        top.present(alert, animated: !AmuxEnvironment.current.motionDisabled)
    }
}

// MARK: - Shared phone helpers

/// Stable textual identifiers for binary wire keys (`ByteKey`, `AgentKey`).
public enum KeyText {
    public static func bytes(_ key: ByteKey) -> String {
        if key.count == 16 {
            let uuid = UUID(uuid: (
                key[0], key[1], key[2], key[3], key[4], key[5], key[6], key[7],
                key[8], key[9], key[10], key[11], key[12], key[13], key[14], key[15]
            ))
            return uuid.uuidString.lowercased()
        }
        return key.map { String(format: "%02x", $0) }.joined()
    }

    public static func host(_ key: ByteKey) -> String { bytes(key) }

    public static func agent(_ key: AgentKey) -> String { bytes(key.agent) }
}

/// How phone screens word the core's failure enums.
public enum PhoneNoticeWords {
    public static func notTaken(_ why: NotTaken) -> String {
        switch why {
        case .notRunning: String(localized: "amux isn’t running.")
        case .lost: String(localized: "No answer came, so it may or may not have happened.")
        case .said(let words): words
        }
    }

    public static func whyNot(_ why: WhyNot, device: String? = nil) -> String {
        switch why {
        case .refused(let words): words
        case .outOfReach(let words):
            words ?? String(localized: "\(device ?? "The device") can’t be reached.")
        case .lost: String(localized: "No answer came, so it may or may not have happened.")
        case .notKnown: String(localized: "It isn’t known whether it happened.")
        }
    }

    public static func notStarted(_ why: WhyNot) -> String {
        switch why {
        case .refused(let words): String(localized: "It wasn’t started: \(words)")
        case .outOfReach(let words):
            String(localized: "It wasn’t started: \(words ?? "its device can’t be reached.")")
        case .lost: String(localized: "No answer came, so it may or may not have started.")
        case .notKnown: String(localized: "It isn’t known whether it started.")
        }
    }

    public static func notDone(_ why: NotDone) -> String {
        switch why {
        case .unreachable: String(localized: "Its device can’t be reached.")
        case .notCarried(let words), .unpaired(let words), .refused(let words): words
        case .mayHaveBeen: String(localized: "No answer came, so it may have been done.")
        }
    }

    public static func deletion(_ why: DeletionFailure) -> String {
        switch why {
        case .refused(let words): words
        case .couldNotTell: String(localized: "No answer came, so the account may have been deleted.")
        case .unrecognised: String(localized: "That isn’t the account’s email.")
        }
    }

    public static func seller(_ seller: Seller) -> String {
        switch seller {
        case .appStore: String(localized: "the App Store")
        case .googlePlay: String(localized: "Google Play")
        case .web: String(localized: "amux.sh")
        }
    }

    public static func sellerName(_ seller: Seller) -> String {
        switch seller {
        case .appStore: "app-store"
        case .googlePlay: "google-play"
        case .web: "web"
        }
    }
}
