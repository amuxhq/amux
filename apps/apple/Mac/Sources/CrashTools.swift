import AmuxCore
import AmuxWords
import SwiftUI

/// Asks about the app's own crashes, in its window.
struct CrashTools: ViewModifier {
    let model: AppModel

    func body(content: Content) -> some View {
        let crashes = model.crashes
        content
            .task { crashes.listen() }
            .crashQuestion(asking: crashes.question == .send, notSent: crashes.question?.notSent) { answer in
                if answer == .alwaysSend { Task { await model.apply(.with(autoReports: true)) } }
                if answer == .dontSend { crashes.dismiss() } else { crashes.send() }
            }
    }
}
