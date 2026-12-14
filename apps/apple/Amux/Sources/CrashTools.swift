import AmuxCore
import AmuxWords
import SwiftUI

/// Hands the app's own crashes to the profile on screen and asks about them.
///
/// A modifier of its own, so a profile opening redraws this and not the
/// root it sits on.
struct CrashTools: ViewModifier {
    let composition: Composition

    func body(content: Content) -> some View {
        let crashes = composition.crashes
        content
            .task { crashes.listen() }
            .task(id: composition.runtime.profile.map(ObjectIdentifier.init)) {
                await crashes.report(to: composition.runtime.profile)
            }
            .crashQuestion(asking: crashes.question == .send, notSent: crashes.question?.notSent) { answer in
                if answer == .alwaysSend { composition.autoReports = true }
                if answer == .dontSend { crashes.dismiss() } else { crashes.send() }
            }
    }
}
