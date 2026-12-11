package sh.amux.features

import androidx.compose.runtime.Immutable
import sh.amux.uistate.AgentKey
import sh.amux.uiview.FleetFilter
import sh.amux.uiview.FleetRow
import sh.amux.uiview.FleetSection
import sh.amux.appvalues.HostView
import sh.amux.appvalues.PendingPair
import sh.amux.wire.ByteKey
import sh.amux.wire.Platform
import sh.amux.uiview.Reach
import sh.amux.appvalues.RelayLink
import sh.amux.wire.RouteKind
import sh.amux.uiview.SectionKind
import sh.amux.uiview.UsageView
import sh.amux.words.atWork
import sh.amux.words.hiddenAtWork

/** Which agents [AgentsHome] displays: the live fleet or the settled archive page. */
enum class HomeScope {
    Fleet,
    Closed,
}

val HostView.isOnline: Boolean
    get() = reach is Reach.Online

val HostView.hasOpenWindow: Boolean
    get() = candidate && pairingOpen && addrs.isNotEmpty()

val HostView.hasClosedWindow: Boolean
    get() = candidate && !pairingOpen && addrs.isNotEmpty()

val Platform.label: String?
    get() = when (this) {
        Platform.MACOS -> "macOS"
        Platform.LINUX -> "Linux"
        Platform.WINDOWS -> "Windows"
        Platform.IOS -> "iOS"
        Platform.ANDROID -> "Android"
        Platform.UNSPECIFIED -> null
    }

/** One account entry rendered in the top-bar avatar and account switcher sheet. */
@Immutable
data class AccountUi(
    val id: String,
    val name: String,
    val email: String,
    val line: String,
    val signedIn: Boolean,
    val selected: Boolean,
) {
    val initials: String
        get() = AccountInitials.from(name = name, email = email)
}

object AccountInitials {
    fun from(name: String?, email: String?): String {
        val source = name?.trim()?.takeIf { it.isNotEmpty() }
            ?: email?.substringBefore('@')?.trim().orEmpty()
        if (source.isEmpty()) return "?"
        val words = source.split(Regex("[\\s._-]+")).filter { it.isNotEmpty() }
        return when {
            words.size >= 2 -> "${words[0].first()}${words[1].first()}".uppercase()
            else -> source.take(2).uppercase()
        }
    }
}

/** Pure UI state rendered by [AgentsHome]. */
@Immutable
data class AgentsHomeState(
    val loaded: Boolean = true,
    val rows: List<FleetRow> = emptyList(),
    val sections: List<FleetSection> = emptyList(),
    val needYou: Int = 0,
    val working: Int = 0,
    val machines: List<HostView> = emptyList(),
    val discoveredHosts: List<HostView> = emptyList(),
    val filter: FleetFilter = FleetFilter(words = "", only = null),
    val orderedAtMs: Long = 0L,
    val accounts: List<AccountUi> = emptyList(),
    val selectedAccount: AccountUi? = null,
    val accountPro: Boolean? = null,
    val relay: RelayLink = RelayLink.OFF,
    val relayTrouble: String? = null,
    val heldAwayHost: String? = null,
    val unreachableHost: String? = null,
    val offerNotifications: Boolean = false,
    /** The cards above the list the person put away, by name ([sh.amux.words.CalloutKey]). */
    val dismissed: Set<String> = emptySet(),
    val signingIn: Boolean = false,
    val scope: HomeScope = HomeScope.Fleet,
    val networkSight: NetworkSight = NetworkSight.Looking,
    /** Whether the agents at work are listed; they are not news until they stop. */
    val showsWorking: Boolean = false,
    /** What is left of the provider accounts, for the bar's glyph. */
    val usage: UsageView? = null,
) {
    val signedIn: Boolean
        get() = accounts.any { it.signedIn }

    val filtering: Boolean
        get() = filter.words.trim().isNotEmpty() || filter.only != null

    val closedSection: FleetSection?
        get() = sections.firstOrNull { it.kind == SectionKind.CLOSED }

    val liveSections: List<FleetSection>
        get() = sections.filter { it.kind != SectionKind.CLOSED && it.rows.isNotEmpty() }

    val offersNewAgent: Boolean
        get() = scope == HomeScope.Fleet && machines.isNotEmpty()

    /** The heads at work the list can leave out, counted for the bar. */
    val atWork: Int
        get() = liveSections.sumOf { section -> section.rows.count { it.atWork } }

    /** The live rows as listed: the heads at work left out, with their members, unless shown or searched for. */
    val listedLive: List<FleetRow>
        get() {
            var hiding = false
            return liveSections.flatMap { it.rows }.filter { row ->
                if (row.depth == 0u) hiding = row.hiddenAtWork(showsWorking, filtering, null)
                !hiding
            }
        }
}

/**
 * Whether this phone can look for computers on its network, for a screen
 * that would otherwise say it is looking for ever.
 */
enum class NetworkSight {
    Looking,

    /** No Wi-Fi or Ethernet: there is no network near the phone to look on. */
    NoLocalNetwork,

    /** The system refused to look. */
    BrowseFailed,
}

/** Actions emitted by [AgentsHome] without touching navigation or networking. */
sealed interface HomeAction {
    data class Open(val agent: AgentKey) : HomeAction
    data class Filter(val filter: FleetFilter) : HomeAction
    data class ToggleFamily(val head: AgentKey) : HomeAction
    data class Pin(val agent: AgentKey) : HomeAction
    data class Unfile(val agent: AgentKey) : HomeAction
    data class Settle(val agent: AgentKey) : HomeAction
    data class CancelSettle(val agent: AgentKey) : HomeAction
    data class Rename(val agent: AgentKey, val name: String) : HomeAction
    data class Delete(val agent: AgentKey, val discardingChanges: Boolean = false) : HomeAction
    data object ShowSettled : HomeAction
    data object NewAgent : HomeAction
    data object OpenAccountMenu : HomeAction
    data class SwitchAccount(val accountId: String) : HomeAction
    data object AddAccount : HomeAction
    data object SignIn : HomeAction
    data class SignInAgain(val accountId: String) : HomeAction
    data object Subscribe : HomeAction
    data object OpenSettings : HomeAction
    data object OpenUsage : HomeAction
    data class Pair(val hostId: ByteKey) : HomeAction
    data object SendInstallLink : HomeAction
    data object OpenWifiSettings : HomeAction
    data object LookAgain : HomeAction
    data object TurnOnNotifications : HomeAction
    /** Put a card above the list away, by its name: an offer stays away, a status while it lasts. */
    data class Dismiss(val key: String) : HomeAction

    /** Forget statuses put away whose cards are gone, so they come back if their conditions do. */
    data class Forget(val keys: Set<String>) : HomeAction
    data class ShowWorking(val shown: Boolean) : HomeAction
    data object OpenHosts : HomeAction
    data object Refresh : HomeAction
    data object Back : HomeAction
}

/** Pure UI state rendered by [HostsTab]. */
@Immutable
data class HostsTabState(
    val hosts: List<HostView> = emptyList(),
    val discovered: List<HostView> = emptyList(),
    val accountPro: Boolean? = null,
    val awayHostName: String? = null,
    val foundButUnreachableIds: Set<ByteKey> = emptySet(),
    val wentOfflineAtMs: Map<ByteKey, Long> = emptyMap(),
    val nowMs: Long = 0L,
)

/** Actions emitted by [HostsTab]. */
sealed interface HostsAction {
    data class Open(val hostId: ByteKey) : HostsAction
    data class Pair(val hostId: ByteKey) : HostsAction
    data object Subscribe : HostsAction
}

/** Phase rendered inside [PairingSheetContent]. */
@Immutable
sealed interface PairingPhaseUi {
    data object Entering : PairingPhaseUi
    data class Checking(val viaLink: Boolean = false) : PairingPhaseUi
    data class Confirming(
        val pending: PendingPair,
        val platformName: String? = null,
    ) : PairingPhaseUi

    data class Trusted(val name: String) : PairingPhaseUi
    data class Refused(
        val message: String? = null,
        val viaLink: Boolean = false,
    ) : PairingPhaseUi

    data object NeedsSubscription : PairingPhaseUi
    data class NeedsAccount(val signingIn: Boolean = false) : PairingPhaseUi

    /**
     * None of the device's addresses answered. [device] is its name, from
     * the code when it was scanned; [throughAccount] once the person chose
     * to pair through their account instead.
     */
    data class Unreachable(
        val device: String? = null,
        val throughAccount: Boolean = false,
        val signedIn: Boolean = false,
        val signingIn: Boolean = false,
    ) : PairingPhaseUi
}

/** Pure UI state rendered by [PairingSheetContent]. */
@Immutable
data class PairingSheetState(
    val digits: String = "",
    val phase: PairingPhaseUi = PairingPhaseUi.Entering,
    val machine: HostView? = null,
    val offerWindow: String = "5 minutes",
    val nowMs: Long = 0L,
) {
    val takingDigits: Boolean
        get() = phase is PairingPhaseUi.Entering ||
            (phase is PairingPhaseUi.Refused && !phase.viaLink)
}

/** Actions emitted by [PairingSheetContent]. */
sealed interface PairingAction {
    data class Digits(val typed: String) : PairingAction
    data class Confirm(val pending: PendingPair) : PairingAction
    data class Abandon(val pending: PendingPair) : PairingAction
    data object Cancel : PairingAction
    data object SignIn : PairingAction
    data object Subscribe : PairingAction

    /** "Pair Through My Account": sign in here, and pair with the device from Devices. */
    data object PairThroughAccount : PairingAction

    /** Devices, where a device signed in to the same account shows to pair. */
    data object ShowDevices : PairingAction
}
