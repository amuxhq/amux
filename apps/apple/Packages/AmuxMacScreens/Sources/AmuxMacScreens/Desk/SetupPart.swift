import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// Setting up a profile, in the whole window, while that is under way.
public struct SetupPart: View {
    let setup: SetupView
    let pages: Parts<Pages>

    public init(setup: SetupView, pages: Parts<Pages>) {
        self.setup = setup
        self.pages = pages
    }

    public var body: some View {
        Text("Setting up").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
