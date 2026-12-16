import AmuxAppCore
import AmuxValues
import AmuxWords
import Foundation

/// What the window says of something that did not happen, in the words of
/// setting up, Settings, accounts, starting an agent and reports.
enum NoticeWords {
    /// Why something asked of amux was not done.
    static func notTaken(_ why: NotTaken) -> String {
        switch why {
        case .notRunning: "amux isn’t running."
        case .lost: "No answer came, so it may or may not have happened."
        case .said(let words): words
        }
    }

    /// Why a device did not do what was asked of it.
    static func whyNot(_ why: WhyNot, device: String? = nil) -> String {
        switch why {
        case .refused(let words): words
        case .outOfReach(let name):
            "\(name ?? device ?? "The device") can’t be reached."
        case .lost: "No answer came, so it may or may not have happened."
        case .notKnown: "It isn’t known whether it happened."
        }
    }

    /// Why an agent was not started.
    static func notStarted(_ why: WhyNot) -> String {
        switch why {
        case .refused(let words): "It wasn’t started: \(words)"
        case .outOfReach(let name): "It wasn’t started: \(name ?? "its device") can’t be reached."
        case .lost: "No answer came, so it may or may not have started."
        case .notKnown: "It isn’t known whether it started."
        }
    }

    static func notDone(_ why: NotDone) -> String {
        switch why {
        case .unreachable: "Its device can’t be reached."
        case .notCarried(let words), .unpaired(let words), .refused(let words): words
        case .mayHaveBeen: "No answer came, so it may have been done."
        }
    }

    /// What was done to an agent that did not take: "Not renamed".
    static func change(_ what: Change) -> String {
        switch what {
        case .pin: "Not pinned"
        case .unpin: "Not unpinned"
        case .settle: "Not settled"
        case .putBack: "Not put back"
        case .rename: "Not renamed"
        case .delete: "Not deleted"
        }
    }

    static func accountChange(_ what: AccountChange, email: String) -> String {
        let account = email.isEmpty ? "the account" : email
        return switch what {
        case .signOut: "Couldn’t sign out of \(account)"
        case .remove: "Couldn’t remove \(account)"
        case .openPage: "Couldn’t open the account’s page"
        }
    }

    static func offerFailure(_ why: OfferFailure, device: String) -> String {
        switch why {
        case .outOfReach: "\(device) is offline. Open amux there, then try again."
        case .other(let why): notTaken(why)
        }
    }

    static func deletion(_ why: DeletionFailure) -> String {
        switch why {
        case .refused(let words): words
        case .couldNotTell: "No answer came, so the account may have been deleted."
        case .unrecognised: "That isn’t the account’s email."
        }
    }

    static func nameProblem(_ problem: AgentNameProblem) -> String {
        switch problem {
        case .empty: "A name needs at least one letter."
        case .tooLong: "That name is too long."
        case .characters: "A name can have letters, numbers, dashes and dots."
        }
    }

    static func seller(_ seller: Seller) -> String {
        switch seller {
        case .appStore: "the App Store"
        case .googlePlay: "Google Play"
        case .web: "amux.sh"
        }
    }

    static func setting(_ setting: Setting) -> String {
        switch setting {
        case .name: "The name wasn’t changed"
        case .switch: "The setting wasn’t changed"
        case .experiment(let name): "\(name.capitalizedFirst) wasn’t switched"
        case .repository(let path): "\(PlaceNames.path(path)) wasn’t changed"
        }
    }
}
