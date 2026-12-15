package sh.amux.fixtures

import sh.amux.appvalues.HostProvider
import sh.amux.appvalues.HostView
import sh.amux.appcore.DeviceLine
import sh.amux.appcore.DevicePlace
import sh.amux.appcore.Offline
import sh.amux.appcore.Reach
import sh.amux.wire.ByteKey
import sh.amux.wire.Platform
import sh.amux.wire.RouteKind

/**
 * A device as the runtime lists it, for the storybook and the tests: its
 * line follows from how it is reached unless the caller says otherwise.
 */
fun deviceFixture(
    hostId: ByteKey,
    name: String,
    place: DevicePlace = DevicePlace.PAIRED,
    reach: Reach = Reach.Online(RouteKind.DIRECT),
    addrs: List<String> = emptyList(),
    line: DeviceLine = standing(place, reach, nearby = addrs.isNotEmpty()),
    fresh: Boolean = false,
    pairedAtMs: Long? = null,
    lastSeenMs: Long? = null,
    introducedBy: String? = null,
    unpairOthers: List<String> = emptyList(),
    link: ULong = 0uL,
    platform: Platform? = Platform.MACOS,
    version: String? = null,
    lastDialError: String? = null,
    signedIn: Boolean? = null,
    current: Boolean = true,
    providers: List<HostProvider> = emptyList(),
): HostView = HostView(
    hostId = hostId,
    name = name,
    place = place,
    line = line,
    fresh = fresh,
    pairedAtMs = pairedAtMs,
    lastSeenMs = lastSeenMs,
    introducedBy = introducedBy,
    unpairOthers = unpairOthers,
    reach = reach,
    link = link,
    platform = platform,
    version = version,
    lastDialError = lastDialError,
    addrs = addrs,
    signedIn = signedIn,
    current = current,
    providers = providers,
)

private fun standing(place: DevicePlace, reach: Reach, nearby: Boolean): DeviceLine = when (place) {
    DevicePlace.THIS_DEVICE -> DeviceLine.ThisDevice
    DevicePlace.READY -> if (nearby) DeviceLine.Nearby else DeviceLine.OnAccount
    DevicePlace.IGNORED -> if (nearby) DeviceLine.Nearby else DeviceLine.NotAround
    DevicePlace.PAIRED -> when (reach) {
        is Reach.Online -> when (reach.v1) {
            RouteKind.LOCAL -> DeviceLine.Local
            RouteKind.DIRECT -> DeviceLine.Direct
            RouteKind.RELAY -> DeviceLine.Relayed
            RouteKind.SSH -> DeviceLine.Ssh
            RouteKind.UNSPECIFIED -> DeviceLine.Online
        }
        Reach.Away -> DeviceLine.Away
        is Reach.Offline -> when (reach.v1) {
            Offline.REVOKED -> DeviceLine.Unpaired
            Offline.SIGNED_OUT -> DeviceLine.SignedOut
            Offline.PLAIN -> DeviceLine.Offline
        }
    }
}
