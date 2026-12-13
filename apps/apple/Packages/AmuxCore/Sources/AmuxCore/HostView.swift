import AmuxValues
import Foundation

extension HostView: Identifiable {
    public var id: HostId? { HostId(bytes: hostId) }

    public var online: Bool { reach.online }
}
