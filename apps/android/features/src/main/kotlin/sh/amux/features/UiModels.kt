package sh.amux.features

import androidx.compose.runtime.Immutable
import sh.amux.uistate.AgentKey
import sh.amux.appcore.FleetFilter
import sh.amux.appcore.FleetRow
import sh.amux.appcore.FleetSection
import sh.amux.appvalues.HostView
import sh.amux.appvalues.PairOthers
import sh.amux.wire.ByteKey
import sh.amux.appvalues.RelayLink
import sh.amux.appcore.PairEnd
import sh.amux.appcore.SectionKind
import sh.amux.wire.Platform

/** Which agents [AgentsHome] displays: the live fleet or the settled archive page. */
enum class HomeScope {
    Fleet,
    Closed,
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
    /** Devices ready to pair, offered here only while nothing is paired. */
    val readyHosts: List<HostView> = emptyList(),
    val nowMs: Long = 0L,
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

    /**
     * The agents at work, which are not news until they stop: last, a line
     * each. A search lists what it finds in full, whatever each is doing.
     */
    val atWork: List<FleetRow>
        get() = if (filtering) emptyList() else sections.firstOrNull { it.kind == SectionKind.WORKING }?.rows.orEmpty()

    /** The rest of the live rows, in order, with those at work among them while a search lists them. */
    val listedLive: List<FleetRow>
        get() = liveSections.filter { filtering || it.kind != SectionKind.WORKING }.flatMap { it.rows }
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
    data class Pair(val hostId: ByteKey) : HomeAction
    data object SendInstallLink : HomeAction
    data object OpenWifiSettings : HomeAction
    data object LookAgain : HomeAction
    data object TurnOnNotifications : HomeAction
    /** Put a card above the list away, by its name: an offer stays away, a status while it lasts. */
    data class Dismiss(val key: String) : HomeAction

    /** Forget statuses put away whose cards are gone, so they come back if their conditions do. */
    data class Forget(val keys: Set<String>) : HomeAction
    data object OpenHosts : HomeAction
    data object Refresh : HomeAction
    data object Back : HomeAction
}

/** Pure UI state rendered by [HostsTab]. */
@Immutable
data class HostsTabState(
    val hosts: List<HostView> = emptyList(),
    val ready: List<HostView> = emptyList(),
    val ignored: List<HostView> = emptyList(),
    val accountPro: Boolean? = null,
    val awayHostName: String? = null,
    val nowMs: Long = 0L,
)

/** Actions emitted by [HostsTab]. */
sealed interface HostsAction {
    data class Open(val hostId: ByteKey) : HostsAction
    data class Pair(val hostId: ByteKey) : HostsAction
    /** Keep a device nobody paired out of what is offered, or offer it again. */
    data class Ignore(val hostId: ByteKey, val ignored: Boolean) : HostsAction
    data object Subscribe : HostsAction
}

/** Phase rendered inside [PairingSheetContent]. */
@Immutable
sealed interface PairingPhaseUi {
    /** Reaching the device. */
    data object Connecting : PairingPhaseUi

    /** The person's turn; a scanned code already proved the device, so it has no number. */
    data class Comparing(val digits: String?, val others: PairOthers) : PairingPhaseUi

    /** They said yes, and the other device's person has not yet. */
    data class Waiting(val digits: String?) : PairingPhaseUi

    /**
     * [introducing] are the person's other devices that will pair with it
     * too; with [nameTaken] another of their devices has its name.
     */
    data class Paired(
        val introducing: List<String> = emptyList(),
        val nameTaken: Boolean = false,
    ) : PairingPhaseUi
    data class Ended(val end: PairEnd) : PairingPhaseUi

    /** A code for a device only a relayed connection reaches, on a phone with no account. */
    data class NeedsAccount(val signingIn: Boolean = false) : PairingPhaseUi
}

/** Pure UI state rendered by [PairingSheetContent]. */
@Immutable
data class PairingSheetState(
    val phase: PairingPhaseUi = PairingPhaseUi.Connecting,
    /** The device's name, once anything has said it. */
    val name: String? = null,
    /** What the device is, for its icon, once it or the list has said. */
    val platform: Platform? = null,
    /** The pairing was opened by a code rather than by pressing Pair. */
    val scanned: Boolean = false,
)

/** Actions emitted by [PairingSheetContent]. */
sealed interface PairingAction {
    /**
     * The numbers match, or the scanned device is the right one; with
     * [introduce] it is paired with their other devices too.
     */
    data class Agree(val introduce: Boolean) : PairingAction

    /** Ask the same device again. */
    data object Again : PairingAction
    data object Close : PairingAction
    data object SignIn : PairingAction
    data object Subscribe : PairingAction

    /** "Pair Through My Account": sign in here, and pair with the device from Devices. */
    data object PairThroughAccount : PairingAction
}
