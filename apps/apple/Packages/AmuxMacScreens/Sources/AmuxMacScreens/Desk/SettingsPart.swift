import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// The Settings window: this Mac's settings, the accounts, and what is
/// kept.
public final class SettingsPartView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing
    private let onAddFolders: (@MainActor () -> Void)?
    private var screenView: SettingsScreenView?

    public init(
        mirror: DeskMirror,
        desk: DeskDoing,
        onAddFolders: (@MainActor () -> Void)? = nil
    ) {
        self.mirror = mirror
        self.desk = desk
        self.onAddFolders = onAddFolders
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
    }

    public override func updateProperties() {
        let pages = mirror.shared.pages
        if let screenView {
            screenView.update(
                page: pages.settings,
                accounts: pages.accounts,
                account: pages.account,
                export: pages.export
            )
        } else {
            let made = SettingsScreenView(
                page: pages.settings,
                accounts: pages.accounts,
                account: pages.account,
                export: pages.export,
                desk: desk,
                onAddFolders: onAddFolders
            )
            addPinnedSubview(made)
            screenView = made
        }
    }
}
