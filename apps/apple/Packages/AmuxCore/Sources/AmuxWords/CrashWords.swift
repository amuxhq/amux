import Foundation

/// What a person is asked after the app quit on them.
public enum CrashWords {
    public static let question = String(localized: "amux quit unexpectedly")
    public static let detail = String(
        localized: "Send a report so it can be fixed? It says where amux stopped, never your chats, code, or file names.")
    public static let send = String(localized: "Send")
    public static let alwaysSend = String(localized: "Always Send")
    public static let dontSend = String(localized: "Don’t Send")
    public static let notSent = String(localized: "The report wasn’t sent")
    public static let tryAgain = String(localized: "Try Again")
    public static let cancel = String(localized: "Cancel")
}
