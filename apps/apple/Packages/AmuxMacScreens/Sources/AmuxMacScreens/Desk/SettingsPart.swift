import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// The Settings window: this Mac's settings, the accounts, and what is
/// kept.
public final class SettingsPartView: MacView {
    private let mirror: DeskMirror
    private let screenView: SettingsScreenView

    public init(
        mirror: DeskMirror,
        desk: DeskDoing,
        onAddFolders: (@MainActor () -> Void)? = nil
    ) {
        self.mirror = mirror
        let pages = mirror.shared.pages
        self.screenView = SettingsScreenView(
            page: pages.settings,
            accounts: pages.accounts,
            account: pages.account,
            export: pages.export,
            desk: desk,
            onAddFolders: onAddFolders
        )
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addPinnedSubview(screenView)
    }

    public override func updateProperties() {
        let pages = mirror.shared.pages
        screenView.update(
            page: pages.settings,
            accounts: pages.accounts,
            account: pages.account,
            export: pages.export
        )
    }
}
