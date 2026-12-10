package sh.amux.words

import sh.amux.uistate.AgentKey
import sh.amux.uistate.ExitCause
import sh.amux.uiview.FleetRow
import sh.amux.uiview.RowState
import java.time.Instant

/**
 * A fleet card's three lines, as every client draws them: where the agent
 * works (its repository, its device too when the list holds agents from more
 * than one, a pin when pinned) with its status or else its age at the right;
 * its name; then the agent's own words for where it stands, with its
 * provider's mark at the right.
 *
 * The same face the Apple clients draw (`FleetCardFace.swift`), in the same
 * words and order, so an agent reads alike wherever it is listed. Which words
 * the third line takes is the runtime's choice (`FleetRow.secondLine`); this
 * only words it.
 */
data class FleetCardFace(
    /** The repository's name, else the folder's, else the device's. */
    val repository: String,
    /** The device it runs on, when the list names devices. */
    val device: String?,
    val pinned: Boolean,
    /** The status the age gives way to; null for an agent at rest. */
    val status: Status?,
    val name: String,
    /** An agent at rest reads quieter than one at work or waiting. */
    val dimmed: Boolean,
    /**
     * The agent's own words: what it asks (or a subagent of its asks), the
     * step it is on, why it failed, else what it last said. Null when it has
     * said nothing yet, and the card goes without the line.
     */
    val words: Words?,
    /** Its provider's id and name, for the mark: none for a provider's subagent, which its parent names. */
    val provider: Pair<String, String>?,
) {
    /** The first line's words: "amux", or "amux · build-box" when the list names devices. */
    val place: String
        get() = device?.let { "$repository · $it" } ?: repository

    /** The glyph a status carries, which each client draws in its own icons. */
    enum class Mark { NeedsYou, Failed, Offline }

    /** What a run of words is coloured as. */
    enum class Tone { You, Working, Failure, Caution, Quiet, Faint }

    data class Status(
        val mark: Mark?,
        val word: String,
        val tone: Tone,
        /** When the state began, for a status that counts up from it ("Working 4m"). */
        val sinceMs: Long?,
    ) {
        fun text(now: Instant): String = sinceMs?.let { "$word ${since(it, now)}" } ?: word
    }

    data class Words(val text: String, val tone: Tone)

    companion object {
        /**
         * [namesDevice] adds the device to the first line: the list holds
         * agents from more than one (`FleetView.namesDevices`) and is not a
         * page of one device's own.
         */
        fun of(row: FleetRow, now: Instant, namesDevice: Boolean = false): FleetCardFace {
            val card = row.card
            val state = row.card.state
            return FleetCardFace(
                repository = repository(row),
                device = if (namesDevice) PlaceNames.host(row.hostName) else null,
                pinned = row.pinned,
                status = status(row),
                name = row.name,
                dimmed = !row.memberAsks && when (state) {
                    RowState.Settled, RowState.Idle -> true
                    is RowState.Exited -> state.v1 == ExitCause.Ended || state.v1 == ExitCause.Finished
                    else -> false
                },
                words = words(row, now),
                provider = if (row.native) null else card.provider to card.providerName,
            )
        }

        /** The repository's name, else the folder's, else the device's: the first line's first words. */
        fun repository(row: FleetRow): String =
            row.card.repository?.name?.takeIf { it.isNotEmpty() } ?: folder(row)

        /** The folder's own name, which is how a person knows a repository; the device's when there is none. */
        fun folder(row: FleetRow): String {
            val folder = row.workingDirectory.trimEnd('/').substringAfterLast('/')
            return folder.ifEmpty { row.hostName }
        }

        /** How long since [ms], in the card's short form: "21s", "4m", "1h". */
        fun since(ms: Long, now: Instant): String {
            val seconds = maxOf(0L, now.epochSecond - ms / 1000)
            return when {
                seconds < 60 -> "${seconds}s"
                seconds < 3600 -> "${seconds / 60}m"
                else -> "${seconds / 3600}h"
            }
        }

        private fun status(row: FleetRow): Status? {
            val state = row.card.state
            if (row.memberAsks || state == RowState.NeedsYou) {
                return Status(Mark.NeedsYou, "Needs you", Tone.You, null)
            }
            return when (state) {
                RowState.Working -> Status(
                    null, "Working", Tone.Working, row.card.phaseSinceMs.takeIf { it > 0 },
                )
                RowState.Starting -> Status(null, "Starting", Tone.Working, null)
                is RowState.Exited -> if (state.v1 is ExitCause.Failed) Status(Mark.Failed, "Failed", Tone.Failure, null) else null
                RowState.HostOffline, RowState.HostAway -> Status(Mark.Offline, "Offline", Tone.Faint, null)
                else -> null
            }
        }

        /** The third line: a close held until the device is back, else the runtime's second line in words. */
        private fun words(row: FleetRow, now: Instant): Words? {
            if (row.card.closeHeld) {
                return Words("Settle held · sends when ${row.hostName} is back", Tone.Caution)
            }
            FleetWords.secondLine(row.secondLine, row.card.providerName, now)?.let {
                return Words(it.text, Tone.Quiet)
            }
            // A kind this build cannot read says so; the status says the rest.
            if (row.card.state == RowState.Unsupported) {
                return Words(row.card.state.word(PlaceNames.host(row.hostName)), Tone.Quiet)
            }
            return null
        }
    }
}

/**
 * An agent at work, which is not news until it stops: a list leaves it out
 * unless the person shows the agents at work. Never a pinned one, which stays
 * where the person put it, nor one speaking for a subagent waiting on the
 * person. The same rule as the Apple clients' `FleetRow.atWork`.
 */
val FleetRow.atWork: Boolean
    get() = !pinned && !memberAsks &&
        (card.state == RowState.Working || card.state == RowState.Starting)

/**
 * Whether a list leaves this row out: at work while the person has not asked
 * to see the agents at work, unless a search is showing everything it finds,
 * or it is the agent open now.
 */
fun FleetRow.hiddenAtWork(showing: Boolean, searching: Boolean, open: AgentKey?): Boolean =
    !showing && !searching && atWork && card.agent != open
