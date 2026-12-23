package sh.amux.words

import sh.amux.uistate.ExitCause
import sh.amux.appcore.FleetRow
import sh.amux.appcore.RowState
import java.time.Instant

/**
 * A fleet card's three lines, as every client draws them: where the agent
 * works (its repository, its device too when the fleet is on more than
 * one, a pin when pinned) with the mark of its status at the right; its
 * name; then the agent's own words for where it stands, with its provider's
 * mark at the right. No time is said: what is new reads bright, and the order
 * says the rest.
 *
 * The same face the Apple clients draw (`FleetCardFace.swift`), in the same
 * words and order, so an agent reads alike wherever it is listed. Which words
 * the third line takes is the runtime's choice (`FleetRow.secondLine`); this
 * only words it.
 */
data class FleetCardFace(
    /**
     * The first line's words: where the agent works, "amux", or "amux ·
     * build-box" when the list names devices (`FleetCard.placeAndDevice`).
     */
    val place: String,
    val pinned: Boolean,
    /**
     * Null for an agent at rest with nothing new and nothing half written to
     * it, and for one that finished with something of its left running.
     */
    val status: Status?,
    val name: String,
    /** Every agent but one that needs the person or stopped with something they have not seen. */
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
    /**
     * The glyph a status carries, which each client draws alone, in its own
     * icons, with the status's word kept for the screen reader.
     */
    enum class Mark {
        NeedsYou,
        Working,

        /** Finished, not seen yet, and with nothing left running. */
        Done,
        Failed,
        Offline,

        /** Words wait in its message box that were never sent. */
        Draft,
    }

    /** What a run of words is coloured as. */
    enum class Tone { You, Working, Done, Failure, Caution, Quiet, Faint }

    data class Status(val mark: Mark, val word: String, val tone: Tone)

    data class Words(val text: String, val tone: Tone)

    companion object {
        fun of(row: FleetRow, now: Instant): FleetCardFace {
            val card = row.card
            return FleetCardFace(
                place = card.placeAndDevice,
                pinned = row.pinned,
                status = status(row),
                name = row.name,
                dimmed = card.state != RowState.NeedsYou && !card.unseen,
                words = words(row, now),
                provider = if (row.native) null else card.provider to card.providerName,
            )
        }

        private fun status(row: FleetRow): Status? = when (val state = row.card.state) {
            RowState.NeedsYou -> Status(Mark.NeedsYou, "Needs you", Tone.You)
            RowState.Working -> Status(Mark.Working, "Working", Tone.Working)
            RowState.Starting -> Status(Mark.Working, "Starting", Tone.Working)
            RowState.HostOffline, RowState.HostAway -> Status(Mark.Offline, "Offline", Tone.Faint)
            else -> when {
                state is RowState.Exited && state.v1 is ExitCause.Failed -> Status(Mark.Failed, "Failed", Tone.Failure)
                row.card.done -> Status(Mark.Done, "Done", Tone.Done)
                row.card.draft -> Status(Mark.Draft, "Unsent message", Tone.Faint)
                else -> null
            }
        }

        /** The third line: a close held until the device is back, else the runtime's second line in words. */
        private fun words(row: FleetRow, now: Instant): Words? {
            if (row.card.closeHeld) {
                return Words("Settle held · sends when ${row.hostName} is back", Tone.Caution)
            }
            FleetWords.secondLine(row.secondLine, row.card.providerName, now)?.let {
                return Words(it, Tone.Quiet)
            }
            // A kind this build cannot read says so; the status says the rest.
            if (row.card.state == RowState.Unsupported) {
                return Words(row.card.state.word(PlaceNames.host(row.hostName)), Tone.Quiet)
            }
            return null
        }
    }
}
