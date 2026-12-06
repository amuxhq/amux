package sh.amux.words

import sh.amux.uistate.AgentKey
import sh.amux.uistate.ExitCause
import sh.amux.uiview.FleetRow
import sh.amux.uiview.RowState
import java.time.Instant

/**
 * A fleet card's three lines, as every client draws them: where the agent
 * works (its repository, a pin when pinned) with its status or else its age
 * at the right; its name; then what it is doing or asking while it is live,
 * else its branch and device, with its provider's mark at the right.
 *
 * The same face the Apple clients draw (`FleetCardFace.swift`), in the same
 * words and order, so an agent reads alike wherever it is listed.
 */
data class FleetCardFace(
    /** The repository's name, else the folder's, else the device's. */
    val repository: String,
    val pinned: Boolean,
    /** The status the age gives way to; null for an agent at rest. */
    val status: Status?,
    val name: String,
    /** An agent at rest reads quieter than one at work or waiting. */
    val dimmed: Boolean,
    /** What the agent is doing or asking, in place of where it works. */
    val doing: Words?,
    /** "fix-scroll · build-box": its branch and device, or its folder. */
    val place: String,
    /** What it last said or is doing, whichever the card shows: for a reader who hears the card. */
    val said: String,
    /** Its provider's id and name, for the mark: none for a provider's subagent, which its parent names. */
    val provider: Pair<String, String>?,
) {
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
        /** [hostShown] leaves the device out of the place where it goes without saying. */
        fun of(row: FleetRow, now: Instant, hostShown: Boolean = false): FleetCardFace {
            val card = row.card
            val state = row.card.state
            val parts = buildList {
                card.branch?.takeIf { it.isNotEmpty() }?.let(::add)
                if (!hostShown) add(PlaceNames.host(row.hostName))
                if (isEmpty()) add(PlaceNames.path(row.workingDirectory))
            }
            return FleetCardFace(
                repository = card.repository?.name?.takeIf { it.isNotEmpty() } ?: folder(row),
                pinned = row.pinned,
                status = status(row),
                name = row.name,
                dimmed = !row.speaksForAMember && when (state) {
                    RowState.Settled, RowState.Idle -> true
                    is RowState.Exited -> state.v1 == ExitCause.Ended || state.v1 == ExitCause.Finished
                    else -> false
                },
                doing = doing(row, now),
                place = parts.joinToString(" · "),
                said = said(row, now).text,
                provider = if (row.native) null else card.provider to card.providerName,
            )
        }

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
            if (row.speaksForAMember || state == RowState.NeedsYou) {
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

        /**
         * The words the third line takes in place of the place, if any: a
         * close held until the device is back, an ask (its own or a
         * member's), why it stopped, the step at work, or that its device is
         * out of reach.
         */
        private fun doing(row: FleetRow, now: Instant): Words? {
            if (row.card.closeHeld) {
                return Words("Settle held · sends when ${row.hostName} is back", Tone.Caution)
            }
            val loud = row.loud
            if (loud != null) {
                val line = FleetWords.secondLine(loud.secondLine, row.card.providerName, now)
                if (line != null && line.ink == FleetWords.Ink.Ask) {
                    return Words("${loud.name}: ${line.text}", Tone.You)
                }
            }
            return when (val state = row.card.state) {
                RowState.NeedsYou -> said(row, now).let { Words(it.text, if (it.tone == Tone.You) Tone.You else Tone.Quiet) }
                RowState.Working, RowState.Starting, RowState.HostOffline, RowState.HostAway, RowState.Unsupported ->
                    Words(said(row, now).text, Tone.Quiet)
                is RowState.Exited -> if (state.v1 is ExitCause.Failed) Words(said(row, now).text, Tone.Quiet) else null
                else -> null
            }
        }

        private fun said(row: FleetRow, now: Instant): Words {
            val loud = row.loud
            if (loud != null) {
                FleetWords.secondLine(loud.secondLine, row.card.providerName, now)?.let {
                    return Words("${loud.name}: ${it.text}", tone(it.ink))
                }
            }
            FleetWords.secondLine(
                row.secondLine, row.card.providerName, now, row.card.backgroundJobs.toInt(),
            )?.let { return Words(it.text, tone(it.ink)) }
            val host = PlaceNames.host(row.hostName)
            val word = row.card.state.word(host)
            return Words(if (row.card.state.namesTheHost) word else "$word · $host", Tone.Quiet)
        }

        private fun tone(ink: FleetWords.Ink): Tone = when (ink) {
            FleetWords.Ink.Ask -> Tone.You
            FleetWords.Ink.Quiet -> Tone.Quiet
            FleetWords.Ink.Warning -> Tone.Caution
            FleetWords.Ink.Error -> Tone.Failure
        }
    }
}

/**
 * A family's head at work, which is not news until it stops: a list leaves
 * it out unless the person shows the agents at work. Never a pinned head,
 * which stays where the person put it, nor one speaking for a member waiting
 * on the person. The same rule as the Apple clients' `FleetRow.atWork`.
 */
val FleetRow.atWork: Boolean
    get() = depth == 0u && !pinned && !speaksForAMember &&
        (card.state == RowState.Working || card.state == RowState.Starting)

/**
 * Whether a list leaves this row out: at work while the person has not asked
 * to see the agents at work, unless a search is showing everything it finds,
 * or it is the agent open now.
 */
fun FleetRow.hiddenAtWork(showing: Boolean, searching: Boolean, open: AgentKey?): Boolean =
    !showing && !searching && atWork && card.agent != open
