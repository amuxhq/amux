package sh.amux.words

import sh.amux.values.ExitCause
import sh.amux.values.RowState

/*
 * How the app words a fleet row's state. The state itself comes on the card
 * (`FleetCard.state`), decided once in the shared view layer from the agent's
 * attention, how it ended, how it was filed, whether this build reads its
 * kind and whether its host can be reached, so every client draws the same
 * one.
 *
 * A row draws one mark that asks for the person, the accent dot, for the one
 * state that waits on them; everything else is said in words on the third
 * line.
 */

/** The word the third line opens with, [machine] being the agent's host as a place name. */
fun RowState.word(machine: String): String = when (this) {
    RowState.NeedsYou -> "Needs you"
    RowState.Working -> "Working"
    RowState.Starting -> "Starting"
    RowState.HostOffline -> "$machine offline"
    RowState.HostAway -> "$machine away"
    RowState.Unsupported -> "Unknown agent"
    // Nobody stopped one that failed: it ended, and the second line says why.
    is RowState.Exited -> when (value) {
        ExitCause.Finished -> "Finished"
        ExitCause.Ended -> "Stopped"
        is ExitCause.Failed -> "Ended"
    }
    RowState.Settled -> "Settled"
    RowState.Idle -> "Idle"
}

/**
 * What follows the word, where it says more than the place. Why an agent
 * exited is the row's second line, not this.
 */
val RowState.elaboration: String?
    get() = when (this) {
        RowState.Unsupported -> "update amux to open it"
        RowState.HostAway -> "not live"
        else -> null
    }

/** Whether the word already names the host. */
val RowState.namesTheHost: Boolean
    get() = this == RowState.HostOffline || this == RowState.HostAway

val RowState.needsYou: Boolean
    get() = this == RowState.NeedsYou

/** The same, as TalkBack says it. */
fun RowState.spoken(machine: String): String? = when (this) {
    RowState.NeedsYou -> "Needs you"
    RowState.Working -> "Working"
    RowState.Starting -> "Starting"
    RowState.HostOffline -> "$machine is offline"
    RowState.HostAway -> "$machine is away, not live"
    RowState.Unsupported -> "Unknown agent, update amux to open it"
    is RowState.Exited -> when (value) {
        ExitCause.Finished -> "Finished"
        is ExitCause.Failed -> null // The second line says it, with why.
        ExitCause.Ended -> "Stopped"
    }
    RowState.Settled -> "Settled"
    RowState.Idle -> "Idle"
}

/** What a test driver reads the row's state as. */
val RowState.name: String
    get() = when (this) {
        RowState.NeedsYou -> "needs-you"
        RowState.Working -> "working"
        RowState.Starting -> "starting"
        RowState.HostOffline -> "host-offline"
        RowState.HostAway -> "host-away"
        RowState.Unsupported -> "unsupported"
        is RowState.Exited -> "exited"
        RowState.Settled -> "settled"
        RowState.Idle -> "idle"
    }
