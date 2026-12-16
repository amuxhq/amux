package sh.amux.words

import sh.amux.appcore.AgentStanding
import sh.amux.appcore.CallPhase
import sh.amux.uistate.Composer
import sh.amux.appcore.GroupState
import sh.amux.uistate.JobStop
import sh.amux.appcore.OpenedAgent
import sh.amux.appcore.SubagentGroupSummary

/** `"running"`, `"waiting on you"`, `"done"`, as the row's meta. */
val AgentStanding.words: String
    get() = when (this) {
        AgentStanding.RUNNING -> "running"
        AgentStanding.NEEDS_YOU -> "waiting on you"
        AgentStanding.IDLE -> "idle"
        AgentStanding.DONE -> "done"
        AgentStanding.STOPPED -> "stopped"
        AgentStanding.FAILED -> "failed"
    }

/** Whole localized phrase for one standing bucket in a group summary. */
fun AgentStanding.countWords(count: Int): String = when (this) {
    AgentStanding.RUNNING -> "$count running"
    AgentStanding.NEEDS_YOU -> "$count waiting on you"
    AgentStanding.IDLE -> "$count idle"
    AgentStanding.DONE -> "$count done"
    AgentStanding.STOPPED -> "$count stopped"
    AgentStanding.FAILED -> "$count failed"
}

/** Still at work, so a row draws it bright. */
val AgentStanding.live: Boolean
    get() = this == AgentStanding.RUNNING

/** The agent [opened] when the fleet holds it, else the call's [call]. */
fun agentStandingOf(opened: OpenedAgent?, call: CallPhase): AgentStanding =
    opened?.standing ?: when (call) {
        CallPhase.PENDING, CallPhase.RUNNING -> AgentStanding.RUNNING
        CallPhase.ASKING -> AgentStanding.NEEDS_YOU
        CallPhase.SUCCEEDED -> AgentStanding.DONE
        CallPhase.FAILED -> AgentStanding.FAILED
        CallPhase.CANCELLED, CallPhase.DENIED -> AgentStanding.STOPPED
    }

/** No agents at all: what a chat whose rows open none comes to. */
val EMPTY_GROUP_STATE: GroupState = GroupState(
    agents = 0u,
    running = 0u,
    needsYou = 0u,
    idle = 0u,
    finished = 0u,
    ended = 0u,
    failed = 0u,
    unknown = 0u,
    summary = SubagentGroupSummary(total = 0u, parts = emptyList(), standing = AgentStanding.DONE),
)

data class SubagentGroupPart(
    val count: Int,
    val standing: AgentStanding,
)

/** `"4 subagents"`: the one row the calls of a turn fold into. */
fun ChatWords.subagentGroup(count: Int): String =
    if (count == 1) "1 subagent" else "$count subagents"

/**
 * `"2 running · 1 waiting on you · 1 done"`: what a group's agents come to,
 * by where each stands, in Rust's canonical action order.
 */
fun ChatWords.subagentGroupState(state: GroupState): String =
    state.summary.parts.joinToString(" · ") { it.standing.countWords(it.count.toInt()) }

/**
 * `"3 subagents · 2 running · 1 waiting on you"`: the activity line while the
 * agent waits on its subagents and one of them waits on the person.
 */
fun ChatWords.subagentActivity(live: GroupState): String =
    "${subagentGroup(live.agents.toInt())} · ${subagentGroupState(live)}"

/**
 * The counts [subagentGroupState] says, apart, so a client can ink each.
 * Agents this client's fleet does not hold yet are left unsaid rather than
 * guessed at.
 */
fun ChatWords.subagentGroupParts(state: GroupState): List<SubagentGroupPart> =
    state.summary.parts.map { SubagentGroupPart(count = it.count.toInt(), standing = it.standing) }

/**
 * The one standing a group's mark takes, computed once in Rust.
 */
fun ChatWords.subagentGroupStanding(state: GroupState): AgentStanding =
    state.summary.standing

/**
 * `"Claude runs this subagent"`: the head of a provider subagent's composer,
 * which has no text box because the provider lets only the parent's model
 * talk to it.
 */
fun ChatWords.nativeRunner(provider: String?): String =
    if (provider.isNullOrEmpty()) "Its provider runs this subagent" else "$provider runs this subagent"

/** Under the head: why there is nowhere to type. */
const val NATIVE_TAKES_NO_MESSAGES: String = "It takes no messages."

val ChatWords.nativeTakesNoMessages: String
    get() = NATIVE_TAKES_NO_MESSAGES

/**
 * A provider subagent's own Stop, when the chat is one; null for every other
 * chat, which has a text box.
 */
val Composer.nativeStop: JobStop?
    get() = (this as? Composer.Native)?.stop
