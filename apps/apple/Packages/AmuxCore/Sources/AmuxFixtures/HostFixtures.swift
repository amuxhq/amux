import AmuxAppCore
import AmuxValues

extension HostView {
    /// A device as the runtime lists it, for the storybooks, the catalogue
    /// and the client tests: its line follows from how it is reached unless
    /// the caller says otherwise.
    public static func fixture(
        _ hostId: [UInt8], _ name: String, place: DevicePlace = .paired, line: DeviceLine? = nil,
        fresh: Bool = false, pairedAtMs: Int64? = nil, lastSeenMs: Int64? = nil,
        introducedBy: String? = nil, reach: Reach = .online(.direct), link: UInt64 = 0,
        platform: Platform? = .macos, version: String? = nil, lastDialError: String? = nil,
        addrs: [String] = [], signedIn: Bool? = nil, current: Bool = true, providers: [HostProvider] = [],
        unpairOthers: [String] = []
    ) -> HostView {
        HostView(
            hostId: hostId, name: name, place: place,
            line: line ?? standing(place, reach, nearby: !addrs.isEmpty),
            fresh: fresh, pairedAtMs: pairedAtMs, lastSeenMs: lastSeenMs, introducedBy: introducedBy,
            unpairOthers: unpairOthers, reach: reach, link: link, platform: platform, version: version, lastDialError: lastDialError,
            addrs: addrs, signedIn: signedIn, current: current, providers: providers)
    }

    private static func standing(_ place: DevicePlace, _ reach: Reach, nearby: Bool) -> DeviceLine {
        switch place {
        case .thisDevice: return .thisDevice
        case .ready: return nearby ? .nearby : .onAccount
        case .ignored: return nearby ? .nearby : .notAround
        case .paired: break
        }
        return switch reach {
        case .online(.local): .local
        case .online(.direct): .direct
        case .online(.relay): .relayed
        case .online(.ssh): .ssh
        case .online(.unspecified): .online
        case .away: .away
        case .offline(.revoked): .unpaired
        case .offline(.signedOut): .signedOut
        case .offline(.plain): .offline
        }
    }
}
