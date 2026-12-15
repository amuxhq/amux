package sh.amux.words

import sh.amux.uiview.ClientCommand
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

    /** Something asked of the agent, such as a setting, that it did not do. */
    fun notDone(refused: Refusal): String = "Not done: ${refusal(refused)}"

    /** Something asked of the agent that nobody knows was done. */
    const val MAY_NOT_BE_DONE: String = "The agent didn’t say whether it was done."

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
