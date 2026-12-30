package sh.amux.features

import sh.amux.uistate.DeleteWarning
import sh.amux.uistate.WorkspaceGoes

/**
 * What deleting an agent says goes with it, in the words the delete
 * confirmation uses, and whether confirming agrees to lose uncommitted
 * changes.
 *
 * Only the agent's host knows whether its workspace goes with it, and what
 * that holds now, so a confirmation opens checking and asks the runtime,
 * which asks the host. It says it is checking until the answer comes, and
 * confirming before then keeps a worktree with changes on disk, because
 * nothing it drew named them.
 */
internal object DeleteWords {
    data class Lines(
        val workspace: String,
        val branch: String?,
        val branchKept: Boolean,
        val settled: Boolean,
    )

    /** Whether a confirmation drawing [warning] is waiting on an answer. */
    fun awaitsAnswer(warning: DeleteWarning?): Boolean = warning is DeleteWarning.Checking

    /**
     * What a confirmation says of the workspace: its line, the branch's line
     * when the host named one and whether the branch stays, and whether the
     * host has said the worktree goes, which makes the line a loss rather
     * than an open question. Null when the workspace stays.
     */
    fun lines(warning: DeleteWarning?): Lines? = when (warning) {
        null -> null
        is DeleteWarning.Goes -> Lines(
            workspace = workspace(warning.v1),
            branch = branch(warning.v1),
            branchKept = branchKept(warning.v1),
            settled = true,
        )
        DeleteWarning.Checking -> Lines(
            workspace = "Checking whether its worktree is removed too\u2026",
            branch = null,
            branchKept = true,
            settled = false,
        )
        DeleteWarning.Unknown -> Lines(
            workspace = "Its worktree couldn\u2019t be checked. If it\u2019s removed too, it stays on disk while it has uncommitted changes.",
            branch = null,
            branchKept = true,
            settled = false,
        )
    }

    /**
     * `"Its worktree is removed too, with 3 uncommitted files (+42 −7)."`, or
     * `"Its worktree is removed too."` when nothing in it is uncommitted.
     */
    fun workspace(goes: WorkspaceGoes): String {
        val uncommitted = goes.uncommitted ?: return "Its worktree is removed too."
        val files = uncommitted.files.toInt()
        val counts = ChatWords.counts(added = uncommitted.added.toInt(), removed = uncommitted.removed.toInt())
        return when {
            files == 1 && counts.isNotEmpty() -> "Its worktree is removed too, with 1 uncommitted file ($counts)."
            files == 1 -> "Its worktree is removed too, with 1 uncommitted file."
            counts.isNotEmpty() -> "Its worktree is removed too, with $files uncommitted files ($counts)."
            else -> "Its worktree is removed too, with $files uncommitted files."
        }
    }

    /**
     * What becomes of the workspace's branch: the host deletes one with no
     * commits of its own and keeps any other; when the host could not count
     * them, words true either way.
     */
    fun branch(goes: WorkspaceGoes): String? {
        val branch = goes.branch ?: return null
        return when (val commits = goes.branchCommits?.toInt()) {
            0 -> "The branch $branch is deleted too, since nothing was committed to it."
            1 -> "The branch $branch keeps its 1 commit."
            null -> "The branch $branch stays if anything was committed to it."
            else -> "The branch $branch keeps its $commits commits."
        }
    }

    /**
     * Whether the branch is kept: unless the host counted no commits of its
     * own, which is when it goes with the workspace.
     */
    fun branchKept(goes: WorkspaceGoes): Boolean = goes.branchCommits != 0u

    /**
     * Whether confirming agrees to lose uncommitted changes: only when the
     * confirmation drew them from the host's answer. A delete without that
     * consent keeps such a workspace on disk.
     */
    fun discards(warning: DeleteWarning?): Boolean =
        warning is DeleteWarning.Goes && warning.v1.uncommitted != null
}
