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
        Text("Settings").frame(width: 480, height: 360)
    }
}
