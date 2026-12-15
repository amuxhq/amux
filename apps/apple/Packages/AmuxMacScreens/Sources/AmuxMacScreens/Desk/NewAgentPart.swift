import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The New Agent page in the middle of the window.
public struct NewAgentPart: View {
    let mirror: DeskMirror

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        Text("New Agent").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
