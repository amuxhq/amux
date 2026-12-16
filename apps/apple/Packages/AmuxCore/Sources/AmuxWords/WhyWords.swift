import AmuxAppCore
import AmuxValues
import Foundation

/// Why something offered cannot be done just now, said where the person
/// points at it.
extension ChatWords {
    public static func why(_ why: Why) -> String {
        switch why {
        case .nothingWritten: String(localized: "Nothing is written")
        case .noLine: String(localized: "No line is picked")
        case .stillAttaching: String(localized: "Still attaching")
        case .notCurrent(.catchingUp): String(localized: "Catching up")
        case .notCurrent(.detached): String(localized: "Not following the agent")
        case .notCurrent(.reconnecting): String(localized: "Reconnecting")
        case .starting: String(localized: "The agent is starting")
        case .working: String(localized: "Working on it")
        case .notConfirmed: String(localized: "Not confirmed yet")
        case .nothingAnswered: String(localized: "Nothing is answered")
        case .notFilledIn: String(localized: "Something is missing")
        case .gone(.deleted): String(localized: "The agent was deleted")
        case .gone(.unlinked): String(localized: "Its device is no longer paired")
        case .noDeviceSignedIn: String(localized: "No device in reach is signed in")
        case .nightlyNeedsIt: String(localized: "Nightly builds need it on")
        case .notRunning: String(localized: "amux is not running on this device")
        case .noDevice: String(localized: "No device is chosen")
        case .outOfReach: String(localized: "The device is out of reach")
        case .noTerminals: String(localized: "The agent’s device runs no terminals")
        case .noFolder: String(localized: "No folder is chosen")
        case .noAgent: String(localized: "The device has not said which agents it runs")
        case .noImages: String(localized: "The agent takes no images")
        case .needsUpdate: String(localized: "Needs a newer amux")
        case .startedAgain: String(localized: "It was started again")
        case .notAName(let problem): nameProblem(problem)
        case .takesNoMessage: String(localized: "The agent takes no messages")
        case .windowShut: String(localized: "The window is closed")
        case .settingUp: String(localized: "Finish setting up first")
        case .nothingInFront: String(localized: "Nothing is open")
        case .nowhereToGo: String(localized: "There is nowhere to go")
        case .noPreview: String(localized: "No device shows its pages")
        }
    }
}
