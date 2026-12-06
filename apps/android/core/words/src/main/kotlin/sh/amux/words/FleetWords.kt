package sh.amux.words

import sh.amux.push.PushWords
import sh.amux.push.Said
import sh.amux.uistate.ActivityKind
import sh.amux.uiview.ActivityLine
import sh.amux.uistate.ExitCause
import sh.amux.appvalues.RelayLink
import sh.amux.uiview.SecondLine
import java.time.Instant
import java.time.ZoneId
import java.util.Locale

/**
 * What a fleet row says under its name: the words for the runtime's
 * second line, as every client says them.
 */
object FleetWords {
    /**
     * How loud a second line reads. What an agent asks is the loudest line
     * on home; a line that says the agent cannot go on warns.
     */
    enum class Ink {
        Ask,
        Quiet,
        Warning,
        Error,
    }

    data class Line(
        val text: String,
        val ink: Ink,
    )

    /**
     * Null when there is nothing to say (starting, or nothing known yet),
     * and for what the row's state word already says: that its host is away,
     * or that it exited with no cause.
     *
     * Jobs the agent runs in the background leave it idle, so an idle or
     * working line leads with how many there are, ahead of anything a long
     * line could cut off.
     */
    fun secondLine(
        line: SecondLine,
        provider: String,
        now: Instant = Instant.now(),
        backgroundJobs: Int = 0,
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): Line? {
        if (backgroundJobs > 0) {
            val count = if (backgroundJobs == 1) {
                "1 background job"
            } else {
                "$backgroundJobs background jobs"
            }
            when (line) {
                is SecondLine.LastSaid ->
                    return if (line.v1.isNotEmpty()) {
                        Line("$count · ${line.v1}", Ink.Quiet)
                    } else {
                        Line("$count running", Ink.Quiet)
                    }
                is SecondLine.Step -> return Line("$count · ${step(line.v1)}", Ink.Quiet)
                SecondLine.Blank -> return Line("$count running", Ink.Quiet)
                else -> Unit
            }
        }
        return when (line) {
            is SecondLine.Said -> {
                val ink = if (line.v1 is Said.Ask) Ink.Ask else Ink.Warning
                Line(
                    PushWords.body(
                        line.v1,
                        provider = provider,
                        now = now,
                        zone = zone,
                        locale = locale,
                    ),
                    ink,
                )
            }
            is SecondLine.Step -> Line(step(line.v1), Ink.Quiet)
            is SecondLine.LastSaid -> if (line.v1.isEmpty()) null else Line(line.v1, Ink.Quiet)
            is SecondLine.Exited -> when (val cause = line.v1) {
                is ExitCause.Failed -> Line(ChatWords.exited(cause), Ink.Error)
                ExitCause.Finished, ExitCause.Ended -> null
            }
            SecondLine.HostRevoked -> Line("Unpaired by its device · pair again to reach it", Ink.Warning)
            SecondLine.Blank -> null
        }
    }

    /**
     * The step a working agent is on, as the chat's activity line names it:
     * the step's own subject when it is running one, and while it waits on
     * its subagents and one of them waits on the person, how they stand.
     */
    fun step(line: ActivityLine): String {
        val step = line.step
        if (line.activity.kind is ActivityKind.Running && !step.isNullOrEmpty()) {
            return ChatWords.firstLine(step)
        }
        return ChatWords.activityParts(
            kind = line.activity.kind,
            elapsedMs = 0L,
            subject = null,
            subagents = line.subagents,
        ).words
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
