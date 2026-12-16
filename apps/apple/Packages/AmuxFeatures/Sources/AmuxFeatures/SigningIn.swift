import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import Foundation
import SwiftUI

/// What a Sign In shows in its own place while its sign-in is under way: the
/// breathing mark and the words, in ink, the way a pushed page's button
/// becomes a ``WaitingLine``. The browser covers the app while it is up, so
/// this is mostly seen after it closes, while the account that came back is
/// kept — a moment of network the press should not look dropped through.
struct SigningIn: View {
    @Environment(\.design) private var design
    let font: Design.Role

    var body: some View {
        HStack(spacing: 8) {
            Self.mark
            Self.words(font, design)
        }
        .accessibilityElement(children: .combine)
    }

    static let title = String(localized: "Signing in…")

    static var mark: some View { StateMark(state: .working).accessibilityHidden(true) }

    static func words(_ font: Design.Role, _ design: Design) -> some View {
        Text(title)
            .designFont(font, design)
            .foregroundStyle(design.ink.color)
    }
}

/// Asks what a finished sign-in leaves to ask, in the system's own alert and
/// dialog, over whatever the person was looking at when they pressed Sign In.
///
/// Only a refusal and a different account are asked about. A sign-in that was
/// kept says so by the account appearing where the person is, and one
/// abandoned in the browser says nothing at all.
public struct SignInQuestions: View {
    private let end: SignInEnd?
    private let shown: Bool

    public init(end: SignInEnd?, shown: Bool = true) {
        self.end = end
        self.shown = shown
    }

    public var body: some View {
        Color.clear
            .frame(width: 0, height: 0)
            .allowsHitTesting(false)
            .modifier(SignInQuestionsModifier(end: end, shown: shown))
    }
}

extension View {
    /// Asks what a finished sign-in leaves to ask, in the system's own alert
    /// and dialog, over whatever the person was looking at when they pressed
    /// Sign In.
    ///
    /// `shown` is whether this view is the one on top: an alert raised from a
    /// view a sheet covers never appears, so each surface that can be on top
    /// carries this and only the topmost one asks.
    public func signInQuestions(_ end: SignInEnd?, shown: Bool = true) -> some View {
        modifier(SignInQuestionsModifier(end: end, shown: shown))
    }
}

private struct SignInQuestionsModifier: ViewModifier {
    @Environment(\.phone) private var phone
    let end: SignInEnd?
    let shown: Bool

    private var failed: (why: NotTaken, tryAgain: AmuxAppCore.Offer, putAway: AmuxAppCore.Offer)? {
        if case .failed(let why, let tryAgain, let putAway)? = end {
            return (why, tryAgain, putAway)
        }
        return nil
    }

    private var mismatch: (wanted: String, came: String, keep: AmuxAppCore.Offer, letGo: AmuxAppCore.Offer)? {
        if case .somebodyElse(let wanted, let came, let keep, let letGo)? = end {
            return (wanted, came, keep, letGo)
        }
        return nil
    }

    func body(content: Content) -> some View {
        // The bindings never answer for the person. The system reports a
        // dialog put away before it reports the press that put it away, and a
        // dialog whose dismissal turned the other account down would let go of
        // its session before Continue could keep it. Every way out of either
        // one is a button: the system presses the cancelling one when the
        // dialog is tapped away.
        content
            .alert(
                String(localized: "Sign-in did not finish"),
                isPresented: Binding(get: { shown && failed != nil }, set: { _ in }),
                presenting: failed
            ) { failed in
                if failed.tryAgain.shown {
                    Button(String(localized: "Try Again")) { phone.press(failed.tryAgain) }
                        .accessibilityIdentifier("sign-in.retry")
                }
                Button(String(localized: "Cancel"), role: .cancel) { phone.press(failed.putAway) }
                    .accessibilityIdentifier("sign-in.dismiss")
            } message: { failed in
                // The cloud's own words. This app does not know what went
                // wrong on amux.sh, and a friendlier sentence would be a
                // guess made on somebody else's behalf.
                Text(PhoneNoticeWords.notTaken(failed.why))
            }
            .confirmationDialog(
                String(localized: "Signed in as another account"),
                isPresented: Binding(get: { shown && mismatch != nil }, set: { _ in }),
                titleVisibility: .visible,
                presenting: mismatch
            ) { mismatch in
                Button(String(localized: "Continue as \(mismatch.came)")) { phone.press(mismatch.keep) }
                    .accessibilityIdentifier("sign-in.keep")
                Button(String(localized: "Cancel"), role: .cancel) { phone.press(mismatch.letGo) }
                    .accessibilityIdentifier("sign-in.discard")
            } message: { mismatch in
                // Which account came back and which one was asked for, so
                // neither press is a guess.
                Text("You signed in as \(mismatch.came), not \(mismatch.wanted).")
            }
    }
}

// MARK: - Shared phone helpers

/// Stable textual identifiers for binary wire keys (`ByteKey`, `AgentKey`),
/// matching UUID formatting for 16-byte IDs so accessibility identifiers stay
/// consistent across the app and UI tests.
enum KeyText {
    static func bytes(_ key: ByteKey) -> String {
        if key.count == 16 {
            let uuid = UUID(uuid: (
                key[0], key[1], key[2], key[3], key[4], key[5], key[6], key[7],
                key[8], key[9], key[10], key[11], key[12], key[13], key[14], key[15]
            ))
            return uuid.uuidString.lowercased()
        }
        return key.map { String(format: "%02x", $0) }.joined()
    }

    static func host(_ key: ByteKey) -> String { bytes(key) }

    static func agent(_ key: AgentKey) -> String { bytes(key.agent) }
}

/// How phone screens word the core's failure enums.
enum PhoneNoticeWords {
    static func notTaken(_ why: NotTaken) -> String {
        switch why {
        case .notRunning: String(localized: "amux isn’t running.")
        case .lost: String(localized: "No answer came, so it may or may not have happened.")
        case .said(let words): words
        }
    }

    static func whyNot(_ why: WhyNot, device: String? = nil) -> String {
        switch why {
        case .refused(let words): words
        case .outOfReach(let words):
            words ?? String(localized: "\(device ?? "The device") can’t be reached.")
        case .lost: String(localized: "No answer came, so it may or may not have happened.")
        case .notKnown: String(localized: "It isn’t known whether it happened.")
        }
    }

    static func notStarted(_ why: WhyNot) -> String {
        switch why {
        case .refused(let words): String(localized: "It wasn’t started: \(words)")
        case .outOfReach(let words):
            String(localized: "It wasn’t started: \(words ?? "its device can’t be reached.")")
        case .lost: String(localized: "No answer came, so it may or may not have started.")
        case .notKnown: String(localized: "It isn’t known whether it started.")
        }
    }

    static func notDone(_ why: NotDone) -> String {
        switch why {
        case .unreachable: String(localized: "Its device can’t be reached.")
        case .notCarried(let words), .unpaired(let words), .refused(let words): words
        case .mayHaveBeen: String(localized: "No answer came, so it may have been done.")
        }
    }

    static func deletion(_ why: DeletionFailure) -> String {
        switch why {
        case .refused(let words): words
        case .couldNotTell: String(localized: "No answer came, so the account may have been deleted.")
        case .unrecognised: String(localized: "That isn’t the account’s email.")
        }
    }

    static func seller(_ seller: Seller) -> String {
        switch seller {
        case .appStore: String(localized: "the App Store")
        case .googlePlay: String(localized: "Google Play")
        case .web: String(localized: "amux.sh")
        }
    }

    static func sellerName(_ seller: Seller) -> String {
        switch seller {
        case .appStore: "app-store"
        case .googlePlay: "google-play"
        case .web: "web"
        }
    }
}
