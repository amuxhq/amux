import AmuxValues
import Foundation

extension HostGroup {
    /// What a driver reads a host's group as.
    public var name: String {
        switch self {
        case .thisDevice: "this-device"
        case .local: "local"
        case .direct: "direct"
        case .ssh: "ssh"
        case .relayed: "relayed"
        case .online: "online"
        case .connecting: "connecting"
        case .away: "away"
        case .offline: "offline"
        }
    }
}

extension Reach {
    /// A link stands to the host now.
    public var online: Bool {
        if case .online = self { return true }
        return false
    }
}

extension Platform {
    /// The system's name for itself, as a person reads it; nil when the
    /// host never said.
    public var name: String? {
        switch self {
        case .macos: "macOS"
        case .linux: "Linux"
        case .windows: "Windows"
        case .ios: "iOS"
        case .android: "Android"
        case .unspecified: nil
        }
    }
}

extension HostView: Identifiable {
    public var id: HostId? { HostId(bytes: hostId) }

    public var online: Bool { reach.online }
}
