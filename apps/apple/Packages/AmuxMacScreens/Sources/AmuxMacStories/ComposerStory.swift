import AmuxDeskScreens
import AmuxMacScreens
import AmuxMirror
import SwiftUI

extension Stories {
    static let composer = Story("composer.states", window: .sheet, size: CGSize(width: 720, height: 2000)) {
        ComposerStates()
    }
}

/// The composer alone in each state that changes how it is drawn, one over
/// another, each as the app's core makes it.
private struct ComposerStates: View {
    @State private var composers = [
        "empty", "written", "files", "commands", "refused", "working", "queued", "exited", "away",
    ].map { (name: $0, window: DeskScreens.window("composer-" + $0), held: DeskScreens.held("composer-" + $0)) }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            ForEach(composers, id: \.name) { one in
                VStack(alignment: .leading, spacing: 6) {
                    Text(one.name).font(.caption).foregroundStyle(.tertiary)
                    if let chat = one.window.chat {
                        ChatComposer(chat, files: PickedFiles(), bytes: { one.held.pictures[$0.hash] }, act: { _ in })
                    }
                }
            }
        }
        .padding(24)
        .frame(width: 720, alignment: .topLeading)
    }
}
