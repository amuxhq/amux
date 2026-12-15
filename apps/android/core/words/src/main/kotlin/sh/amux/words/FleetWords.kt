package sh.amux.words

import sh.amux.push.PushWords
import sh.amux.uistate.ExitCause
import sh.amux.appvalues.RelayLink
import sh.amux.appcore.SecondLine
import java.time.Instant
import java.time.ZoneId
import java.util.Locale

/**
 * What a fleet row says under its name: the words for the runtime's
 * second line, as every client says them.
 */
object FleetWords {
    /**
     * Null when there is nothing to say (starting, or nothing known yet),
     * and for what the row's state word already says: that its host is away,
     * or that it exited with no cause.
     */
    fun secondLine(
        line: SecondLine,
        provider: String,
        now: Instant = Instant.now(),
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): String? = when (line) {
        is SecondLine.Said -> PushWords.body(line.v1, provider = provider, now = now, zone = zone, locale = locale)
        is SecondLine.Step -> ChatWords.firstLine(line.v1.words)
        is SecondLine.LastSaid -> line.v1.ifEmpty { null }
        is SecondLine.Exited -> when (val cause = line.v1) {
            is ExitCause.Failed -> ChatWords.exited(cause)
            ExitCause.Finished, ExitCause.Ended -> null
        }
        SecondLine.HostRevoked -> "Unpaired by its device · pair again to reach it"
        SecondLine.Blank -> null
    }

    /** What home says under its title: who needs you, else how many work. */
    fun subtitle(needYou: Int, working: Int, agents: Int): String {
        if (needYou <= 0) return "Nothing needs you · $working working"
        val noun = if (agents == 1) "agent" else "agents"
        return "$needYou need you · $agents $noun"
    }

    /** Why the relay cannot reach this account's computers, when the person can fix it. */
    fun relayTrouble(relay: RelayLink): String? = when (relay) {
        RelayLink.SIGN_IN_AGAIN -> "Sign in again for relayed connections"
        RelayLink.VERSION_MISMATCH -> "Update amux for relayed connections"
        RelayLink.OFF,
        RelayLink.CONNECTING,
        RelayLink.RETRYING,
        RelayLink.CONNECTED,
        -> null
    }
}
