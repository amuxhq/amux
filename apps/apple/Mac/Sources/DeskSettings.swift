import AmuxMacScreens
import SwiftUI

/// The Settings window, once amux is reached.
struct DeskSettings: View {
    let app: MacApp

    var body: some View {
        if let mirror = app.mirror {
            SettingsPart(mirror: mirror)
        } else {
            ProgressView().frame(width: 480, height: 240)
        }
    }
}
