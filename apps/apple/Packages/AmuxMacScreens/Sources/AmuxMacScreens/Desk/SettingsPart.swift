import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The Settings window: this Mac's settings, the accounts, and what is
/// kept.
public struct SettingsPart: View {
    let mirror: DeskMirror

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        let pages = mirror.shared.pages
        SettingsScreen(page: pages.settings, accounts: pages.accounts, account: pages.account, export: pages.export)
    }
}
