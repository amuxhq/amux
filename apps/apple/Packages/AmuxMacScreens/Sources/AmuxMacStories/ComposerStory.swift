import AmuxDeskScreens
import AmuxMacScreens
import AmuxMirror
import AppKit

extension Stories {
    static let composer = Story("composer.states", window: .sheet, size: CGSize(width: 720, height: 2000)) {
        composerStates()
    }

    /// The composer alone in each state that changes how it is drawn, one
    /// over another, each as the app's core makes it.
    @MainActor private static func composerStates() -> NSView {
        let names = ["empty", "written", "files", "commands", "refused", "working", "queued", "exited", "away"]
        let column = NSStackView()
        column.orientation = .vertical
        column.alignment = .leading
        column.spacing = 20
        column.edgeInsets = NSEdgeInsets(top: 24, left: 24, bottom: 24, right: 24)
        column.translatesAutoresizingMaskIntoConstraints = false
        for name in names {
            let window = DeskScreens.window("composer-" + name)
            guard let chat = window.chat else { continue }
            let label = NSTextField(labelWithString: name)
            label.font = .preferredFont(forTextStyle: .caption1)
            label.textColor = .tertiaryLabelColor
            let composer = ChatComposerView(chat, desk: DeskDoing(holding: DeskScreens.held("composer-" + name)))
            composer.translatesAutoresizingMaskIntoConstraints = false
            let one = NSStackView(views: [label, composer])
            one.orientation = .vertical
            one.alignment = .leading
            one.spacing = 6
            column.addArrangedSubview(one)
            composer.widthAnchor.constraint(equalToConstant: 720 - 48).isActive = true
        }
        let root = NSView()
        root.addSubview(column)
        NSLayoutConstraint.activate([
            column.topAnchor.constraint(equalTo: root.topAnchor),
            column.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            column.widthAnchor.constraint(equalToConstant: 720),
        ])
        return root
    }
}
