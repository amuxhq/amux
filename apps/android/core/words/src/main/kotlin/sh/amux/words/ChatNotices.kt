package sh.amux.words

import sh.amux.appcore.AskedOfAgent
import sh.amux.appcore.Notice
import sh.amux.appcore.NotDoneView
import sh.amux.appcore.SettingChange
import sh.amux.appcore.NotAttachedWhy
import sh.amux.appcore.ClientCommand
import sh.amux.uistate.Refusal
import sh.amux.uistate.RefusalReason

/** What a chat says when something it was asked to do did not happen, in the iPhone app's words. */
object ChatNotices {
    const val NOT_CONFIRMED: String = "The connection dropped before the agent answered."
    const val CLOSED: String = "This chat is closed."

    /** Why older rows did not arrive once the chat closed under the request. */
    const val PAGING_CLOSED: String = "the chat is closed"

    /** The name a long paste takes as an attachment. */
    const val PASTED_TEXT: String = "Pasted text"

    fun notAttached(name: String, why: String): String = "$name is not attached: $why"

    /** A file over the size every agent allows, [limit] bytes. */
    fun overLimit(name: String, limit: Long): String =
        "$name is not attached because it is over the ${limit / (1024 * 1024)} MB limit for attachments."

    fun notSent(refused: Refusal): String = "Not sent: ${refusal(refused)}"

    /** What the composer says above its field until the next send. [agent] is the agent's program by name. */
    fun notice(notice: Notice, agent: String?): String = when (notice) {
        is Notice.NotSent -> notSent(notice.v1)
        is Notice.NotAttached -> when (val why = notice.v1.why) {
            is NotAttachedWhy.TooLarge ->
                "${notice.v1.name} is not attached because it is over the ${why.limitMb} MB limit for attachments."
            NotAttachedWhy.NoImages -> "This agent takes no images."
            is NotAttachedWhy.Failed -> notAttached(notice.v1.name, why.v1)
        }
        Notice.NoLongerWaiting -> "The agent had already started on it."
        Notice.NotConfirmed -> NOT_CONFIRMED
        is Notice.NoSuchCommand -> noSuchCommand(notice.command, notice.offered, notice.hint, agent)
        is Notice.NoSuchValue -> noSuchValue(notice.command, notice.value, notice.offered)
        is Notice.NotRunning -> when (notice.v1) {
            ClientCommand.MODEL -> "The model can be changed once the agent runs."
            ClientCommand.EFFORT -> "The effort can be changed once the agent runs."
            ClientCommand.RENAME -> "The agent can be renamed once it runs."
        }
        is Notice.NotRenamed -> "Not renamed: ${notice.v1}"
        is Notice.NotRestarted -> "Not started again: ${notice.v1}"
    }

    /** "Codex does not run /status here. It runs /compact, /clear.", or how it takes a skill. */
    fun noSuchCommand(command: String, offered: List<String>, hint: String?, agent: String?): String {
        val name = if (command.startsWith("/")) command else "/$command"
        val who = agent?.takeIf { it.isNotEmpty() } ?: "This agent"
        if (hint != null) return "$who takes a skill as a mention: type $hint."
        val runs = offered.map { if (it.startsWith("/") || it.startsWith("$")) it else "/$it" }
        if (runs.isEmpty()) return "$who does not run $name here."
        return "$who does not run $name here. It runs ${runs.joinToString(", ")}."
    }

    /** "No model named fast. It offers sonnet, opus." */
    fun noSuchValue(command: ClientCommand, value: String, offered: List<String>): String {
        val what = if (command == ClientCommand.EFFORT) "effort level" else "model"
        if (offered.isEmpty()) return "No $what named $value."
        return "No $what named $value. It offers ${offered.joinToString(", ")}."
    }

    /** What was asked of the agent and not done, and why, or that it may not have been. */
    fun notDone(view: NotDoneView): String {
        val (not, mayNot) = when (val asked = view.asked) {
            AskedOfAgent.Stop -> "The agent didn’t stop" to "The agent may not have stopped"
            is AskedOfAgent.Set -> {
                val (what, to) = when (val change = asked.v1) {
                    is SettingChange.Model -> "model" to " to ${change.v1}"
                    is SettingChange.Effort -> "effort" to " to ${change.v1}"
                    else -> "setting" to ""
                }
                "The $what didn’t change$to" to "The $what may not have changed$to"
            }
        }
        return view.why?.let { "$not: ${refusal(it)}" } ?: mayNot
    }

    /** Why something was refused: the agent's own words when it gave some, else the reason's. */
    fun refusal(refused: Refusal): String {
        refused.detail?.trim()?.takeIf { it.isNotEmpty() }?.let { return it }
        return when (refused.reason) {
            RefusalReason.EXITED -> "it had exited"
            RefusalReason.EXITING -> "it was exiting"
            RefusalReason.AGENT_CLOSED -> "it is settled"
            RefusalReason.DRAINING -> "its device is shutting down"
            RefusalReason.HOST_UNREACHABLE -> "its device is away"
            RefusalReason.UNSUPPORTED -> "this agent can’t take it"
            RefusalReason.CLOSED_ASK -> "the ask had already closed"
            RefusalReason.NOT_QUEUED -> "it was no longer queued"
            RefusalReason.TOO_LONG -> "it is longer than the agent takes"
            RefusalReason.UNSPECIFIED -> "it was refused"
        }
    }

    /** A slash command the agent does not run, with what it does run or the mention it takes instead. */
    fun refusedCommand(
        command: String,
        offered: List<String>,
        hint: String? = null,
        agent: String? = null,
    ): String {
        val name = if (command.startsWith("/")) command else "/$command"
        val agent = agent?.takeIf { it.isNotEmpty() } ?: "This agent"
        if (hint != null) {
            return "$agent takes a skill as a mention: type $hint."
        }
        val runs = offered.map { item ->
            if (item.startsWith("/") || item.startsWith("$")) item else "/$item"
        }
        return if (runs.isEmpty()) {
            "$agent does not run $name here."
        } else {
            "$agent does not run $name here. It runs ${runs.joinToString(", ")}."
        }
    }

    /** A client command naming a value the agent does not offer. */
    fun unknownCommand(
        command: ClientCommand,
        value: String,
        offered: List<String>,
    ): String {
        val list = offered.joinToString(", ")
        return when (command) {
            ClientCommand.EFFORT -> if (offered.isEmpty()) {
                "No effort level named $value."
            } else {
                "No effort level named $value. It offers $list."
            }
            ClientCommand.MODEL,
            ClientCommand.RENAME,
            -> if (offered.isEmpty()) {
                "No model named $value."
            } else {
                "No model named $value. It offers $list."
            }
        }
    }
}
