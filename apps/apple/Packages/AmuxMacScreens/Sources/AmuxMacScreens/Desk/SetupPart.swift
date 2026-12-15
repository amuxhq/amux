import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// Setting up a profile, in the whole window, while a step is on show.
public struct SetupPart: View {
    let setup: SetupView
    let pages: Parts<Pages>

    public init(setup: SetupView, pages: Parts<Pages>) {
        self.setup = setup
        self.pages = pages
    }

    public var body: some View {
        if let step = setup.step {
            SetupScreen(step: step, profile: setup.profile, account: pages.account)
        }
    }
}
