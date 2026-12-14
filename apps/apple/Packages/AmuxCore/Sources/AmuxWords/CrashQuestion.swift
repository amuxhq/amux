import SwiftUI

/// What a person answers when asked about a crash.
public enum CrashAnswer: Sendable {
    /// Send this one.
    case send
    /// Send this one, and from now on every report without asking.
    case alwaysSend
    case dontSend
}

extension View {
    /// Asks, once the app is open again, whether to send the crash that
    /// closed it, and says so when sending it did not work: `notSent` is why.
    public func crashQuestion(
        asking: Bool, notSent: String?, answer: @escaping @MainActor (CrashAnswer) -> Void
    ) -> some View {
        alert(
            notSent == nil ? CrashWords.question : CrashWords.notSent,
            // An answer is what ends the question, whichever button gave it.
            isPresented: Binding(get: { asking || notSent != nil }, set: { _ in })
        ) {
            if notSent == nil {
                Button(CrashWords.send) { answer(.send) }
                Button(CrashWords.alwaysSend) { answer(.alwaysSend) }
                Button(CrashWords.dontSend, role: .cancel) { answer(.dontSend) }
            } else {
                Button(CrashWords.tryAgain) { answer(.send) }
                Button(CrashWords.cancel, role: .cancel) { answer(.dontSend) }
            }
        } message: {
            Text(notSent ?? CrashWords.detail)
        }
    }
}
