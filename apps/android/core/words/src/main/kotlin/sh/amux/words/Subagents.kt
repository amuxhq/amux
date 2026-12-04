package sh.amux.words

import sh.amux.values.AgentStanding
import sh.amux.values.CallPhase
import sh.amux.values.Composer
import sh.amux.values.GroupState
import sh.amux.values.JobStop
import sh.amux.values.OpenedAgent
import sh.amux.values.SubagentGroupSummary

/** `"running"`, `"waiting on you"`, `"done"`, as the row's meta. */
val AgentStanding.words: String
    get() = when (this) {
        AgentStanding.Running -> "running"
        AgentStanding.NeedsYou -> "waiting on you"
        AgentStanding.Idle -> "idle"
        AgentStanding.Done -> "done"
        AgentStanding.Stopped -> "stopped"
        AgentStanding.Failed -> "failed"
    }

/** Whole localized phrase for one standing bucket in a group summary. */
fun AgentStanding.countWords(count: Int): String = when (this) {
    AgentStanding.Running -> "$count running"
    AgentStanding.NeedsYou -> "$count waiting on you"
    AgentStanding.Idle -> "$count idle"
    AgentStanding.Done -> "$count done"
    AgentStanding.Stopped -> "$count stopped"
    AgentStanding.Failed -> "$count failed"
}

/** Still at work, so a row draws it bright. */
val AgentStanding.live: Boolean
    get() = this == AgentStanding.Running

/** The agent [opened] when the fleet holds it, else the call's [call]. */
fun agentStandingOf(opened: OpenedAgent?, call: CallPhase): AgentStanding =
    opened?.standing ?: when (call) {
        CallPhase.Pending, CallPhase.Running -> AgentStanding.Running
        CallPhase.Asking -> AgentStanding.NeedsYou
        CallPhase.Succeeded -> AgentStanding.Done
        CallPhase.Failed -> AgentStanding.Failed
        CallPhase.Cancelled, CallPhase.Denied -> AgentStanding.Stopped
    }

/** No agents at all: what a chat whose rows open none comes to. */
val EMPTY_GROUP_STATE: GroupState = GroupState(
    agents = 0,
    running = 0,
    needsYou = 0,
    idle = 0,
    finished = 0,
    ended = 0,
    failed = 0,
    unknown = 0,
    summary = SubagentGroupSummary(total = 0, parts = emptyList(), standing = AgentStanding.Done),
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
    state.summary.parts.joinToString(" · ") { it.standing.countWords(it.count) }

/**
 * `"3 subagents · 2 running · 1 waiting on you"`: the activity line while the
 * agent waits on its subagents and one of them waits on the person.
 */
fun ChatWords.subagentActivity(live: GroupState): String =
    "${subagentGroup(live.agents)} · ${subagentGroupState(live)}"

/**
 * The counts [subagentGroupState] says, apart, so a client can ink each.
 * Agents this client's fleet does not hold yet are left unsaid rather than
 * guessed at.
 */
fun ChatWords.subagentGroupParts(state: GroupState): List<SubagentGroupPart> =
    state.summary.parts.map { SubagentGroupPart(count = it.count, standing = it.standing) }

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
