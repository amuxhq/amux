import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The provider accounts beside the middle, while Usage is in front.
public struct UsageSidebarPart: View {
    let mirror: DeskMirror

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        Text("Usage").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// What the accounts have left and what the agents used, in the middle.
public struct UsagePart: View {
    let mirror: DeskMirror

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        Text("Usage").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
