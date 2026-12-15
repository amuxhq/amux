import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The devices beside the middle, while Devices is in front.
public struct DevicesSidebarPart: View {
    let mirror: DeskMirror

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        Text("Devices").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The device picked, or adding one, in the middle; a device's files over
/// it while they are looked through.
public struct DevicesPart: View {
    let mirror: DeskMirror

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        Text("Devices").frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
