package sh.amux.words

import sh.amux.appvalues.TerminalItem
import sh.amux.appvalues.TerminalRunState
import sh.amux.appvalues.BranchView
import sh.amux.appcore.ChildStanding
import sh.amux.appcore.FamilyChild
import sh.amux.appcore.FamilyHeader
import sh.amux.appcore.FleetCard
import sh.amux.appcore.JobRow
import sh.amux.appcore.Overview
import sh.amux.uistate.PhaseView
import sh.amux.appcore.ServerView
import sh.amux.appcore.TasksView
import sh.amux.wire.BackgroundKind
import sh.amux.wire.ChangeTotals

/**
 * What the overview around a chat says: where the agent works and what it
 * changed, what it has under way, and the terminals open in its folder. Made
 * from what the app already holds about the agent, as `ChatCard.swift` makes
 * it on the Mac and the iPhone.
 */
data class ChatCard(
    val head: Head,
    /** The agent's folder, whole; empty until the fleet has the agent. */
    val folder: String,
    /**
     * The row that opens the review. A subagent its parent's provider runs
     * has none: it works in its parent's folder, so the changes there are its
     * parent's to review.
     */
    val reviews: Boolean,
    /** The row that opens its folder's files, which a subagent in its parent's folder has no more than the review. */
    val files: Boolean,
    val changes: ChangeTotals?,
    val parent: FleetCard?,
    val tasks: TasksView?,
    /**
     * Tool servers the agent is without, over the jobs running: those that
     * failed, then those only waiting to be signed in to.
     */
    val servers: List<ServerView>,
    val jobs: List<JobRow>,
    /** The agents it started that are worth a row, those waiting on the person first. */
    val subagents: List<FamilyChild>,
    /** Those that are over, which are one line between them. */
    val over: List<FleetCard>,
    val terminals: List<Terminal>,
) {
    /** The card's first row. */
    sealed interface Head {
        /**
         * A folder in a repository, on a branch unless it is detached, with
         * the branch that one was made from when it has one of its own.
         */
        data class Branch(val name: String?, val base: String?) : Head

        /** A folder outside any repository, by its name. */
        data class Folder(val name: String) : Head
    }

    /** A terminal the person opened in the agent's folder. */
    data class Terminal(
        val id: String,
        /** The command in it, else its name; empty for one with neither. */
        val words: String,
        val isCommand: Boolean,
        /** How its command went, once it has; null while one runs or none has. */
        val end: End?,
    ) {
        enum class End { EXITED, FAILED }
    }

    companion object {
        /** [git] is null outside a repository. */
        fun of(
            git: BranchView?,
            folder: String,
            native: Boolean,
            changes: ChangeTotals?,
            overview: Overview?,
            family: FamilyHeader?,
            terminals: List<TerminalItem>,
        ): ChatCard {
            val without = overview?.failedServers.orEmpty()
            val children = family?.children.orEmpty()
            return ChatCard(
                head = git?.let { Head.Branch(name = it.name, base = it.base) }
                    ?: Head.Folder(folder.trimEnd('/').substringAfterLast('/')),
                folder = folder,
                reviews = git != null && !native,
                files = folder.isNotEmpty() && !native,
                changes = changes,
                parent = family?.parent,
                tasks = overview?.tasks?.takeIf { it.entries.isNotEmpty() },
                servers = without.filter { !it.needsAuth } + without.filter { it.needsAuth },
                // The provider's own subagents are agents, listed among them.
                jobs = overview?.jobs.orEmpty().filter { it.kind != BackgroundKind.SUBAGENT },
                subagents = children.filter { it.standing != ChildStanding.OVER },
                over = children.filter { it.standing == ChildStanding.OVER }.map { it.card },
                terminals = terminals.map(::terminal),
            )
        }

        private fun terminal(item: TerminalItem): Terminal {
            val isCommand = item.command.isNotEmpty() &&
                (item.state == TerminalRunState.RUNNING || item.exitCode != null)
            return Terminal(
                id = item.id,
                words = if (isCommand) ChatWords.firstLine(item.command) else item.name,
                isCommand = isCommand,
                end = when (item.state) {
                    TerminalRunState.RUNNING -> null
                    TerminalRunState.PROMPT -> item.exitCode?.let { if (it == 0) Terminal.End.EXITED else Terminal.End.FAILED }
                    TerminalRunState.EXITED -> if ((item.exitCode ?: 0) == 0) Terminal.End.EXITED else Terminal.End.FAILED
                },
            )
        }
    }
}

/**
 * What is going on around a chat right now, in the few words the overview's
 * tab has: the one thing most worth knowing. Changed files, a tool server
 * that failed and an open terminal are in the overview too, but none of them
 * is under way, so none of them brings the tab.
 */
sealed interface LiveWork {
    /** Subagents waiting on the person: the one, or how many. */
    data class Waiting(val name: String?, val count: Int) : LiveWork
    data class Tasks(val done: Int, val total: Int) : LiveWork
    data class Subagents(val count: Int) : LiveWork
    data class Background(val count: Int) : LiveWork

    /** It is the person's turn somewhere. */
    val needsYou: Boolean
        get() = this is Waiting

    val words: String
        get() = when (this) {
            is Waiting -> when {
                !name.isNullOrEmpty() -> "$name needs you"
                count == 1 -> "A subagent needs you"
                else -> "$count subagents need you"
            }
            is Tasks -> "$done of $total tasks"
            is Subagents -> ChatWords.subagentGroup(count)
            is Background -> ChatWords.inBackground(count)
        }

    companion object {
        /**
         * Null when nothing is live, and then there is no tab. [phase] is the
         * agent's own: its task list is under way only while it is, however
         * much of the list it left undone.
         */
        fun of(card: ChatCard, phase: PhaseView?): LiveWork? {
            val waiting = card.subagents.filter { it.standing == ChildStanding.WAITING }
            val running = card.subagents.count { it.standing == ChildStanding.RUNNING }
            val tasks = card.tasks
            return when {
                waiting.isNotEmpty() -> Waiting(waiting.singleOrNull()?.card?.name, waiting.size)
                tasks != null && tasks.done < tasks.total &&
                    (phase == PhaseView.Working || phase == PhaseView.NeedsYou) ->
                    Tasks(tasks.done.toInt(), tasks.total.toInt())
                running > 0 -> Subagents(running)
                card.jobs.isNotEmpty() -> Background(card.jobs.size)
                else -> null
            }
        }
    }
}
