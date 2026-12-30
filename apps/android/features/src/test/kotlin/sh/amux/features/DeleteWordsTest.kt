package sh.amux.features

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.wire.ChangeTotals
import sh.amux.uistate.DeleteWarning
import sh.amux.uistate.WorkspaceGoes

class DeleteWordsTest {
    private val dirty = WorkspaceGoes(
        branch = "fix-scroll",
        branchCommits = null,
        uncommitted = ChangeTotals(files = 3u, added = 42u, removed = 7u),
    )

    @Test
    fun uncommittedChangesAndTheBranchAreBothNamed() {
        assertEquals(
            "Its worktree is removed too, with 3 uncommitted files (+42 \u22127).",
            DeleteWords.workspace(dirty),
        )
        assertEquals(
            "Its worktree is removed too, with 3 uncommitted files (+42 \u22127).",
            DeleteWords.lines(DeleteWarning.Goes(dirty))?.workspace,
        )
        assertEquals(
            "The branch fix-scroll stays if anything was committed to it.",
            DeleteWords.branch(dirty),
        )
    }

    @Test
    fun theBranchLineSaysWhatTheHostCounted() {
        fun counted(commits: Int?) = WorkspaceGoes(
            branch = "fix-scroll",
            branchCommits = commits?.toUInt(),
            uncommitted = null,
        )
        assertEquals(
            "The branch fix-scroll is deleted too, since nothing was committed to it.",
            DeleteWords.branch(counted(0)),
        )
        assertFalse(DeleteWords.branchKept(counted(0)))
        assertEquals("The branch fix-scroll keeps its 1 commit.", DeleteWords.branch(counted(1)))
        assertTrue(DeleteWords.branchKept(counted(1)))
        assertEquals("The branch fix-scroll keeps its 3 commits.", DeleteWords.branch(counted(3)))
        assertEquals(
            "The branch fix-scroll stays if anything was committed to it.",
            DeleteWords.branch(counted(null)),
        )
        assertTrue(DeleteWords.branchKept(counted(null)))
    }

    @Test
    fun oneUncommittedFileIsSingular() {
        val one = WorkspaceGoes(
            branch = null,
            branchCommits = null,
            uncommitted = ChangeTotals(files = 1u, added = 0u, removed = 4u),
        )
        assertEquals("Its worktree is removed too, with 1 uncommitted file (\u22124).", DeleteWords.workspace(one))
        val uncountedOne = WorkspaceGoes(
            branch = null,
            branchCommits = null,
            uncommitted = ChangeTotals(files = 1u, added = 0u, removed = 0u),
        )
        assertEquals("Its worktree is removed too, with 1 uncommitted file.", DeleteWords.workspace(uncountedOne))
        val uncounted = WorkspaceGoes(
            branch = null,
            branchCommits = null,
            uncommitted = ChangeTotals(files = 2u, added = 0u, removed = 0u),
        )
        assertEquals("Its worktree is removed too, with 2 uncommitted files.", DeleteWords.workspace(uncounted))
    }

    @Test
    fun aCleanWorktreeOnlySaysItGoes() {
        val clean = WorkspaceGoes(branch = "fix-scroll", branchCommits = null, uncommitted = null)
        assertEquals("Its worktree is removed too.", DeleteWords.workspace(clean))
    }

    @Test
    fun aBranchWithNothingOfItsOwnIsNotMentioned() {
        val unbranched = WorkspaceGoes(
            branch = null,
            branchCommits = null,
            uncommitted = ChangeTotals(files = 3u, added = 42u, removed = 7u),
        )
        assertNull(DeleteWords.branch(unbranched))
    }

    @Test
    fun aWorkspaceThatStaysKeepsStandardWords() {
        assertNull(DeleteWords.lines(null))
    }

    @Test
    fun checkingAndUnknownWarningsBehaveSafely() {
        val checking: DeleteWarning = DeleteWarning.Checking
        assertTrue(DeleteWords.awaitsAnswer(checking))
        assertFalse(DeleteWords.discards(checking))
        val checkingLines = DeleteWords.lines(checking)
        assertEquals("Checking whether its worktree is removed too\u2026", checkingLines?.workspace)
        assertNull(checkingLines?.branch)
        assertEquals(false, checkingLines?.settled)

        val unknown = DeleteWarning.Unknown
        assertFalse(DeleteWords.awaitsAnswer(unknown))
        assertFalse(DeleteWords.discards(unknown))
        val unknownLines = DeleteWords.lines(unknown)
        assertEquals(
            "Its worktree couldn\u2019t be checked. If it\u2019s removed too, it stays on disk while it has uncommitted changes.",
            unknownLines?.workspace,
        )
        // Nothing is said to go, so the line is not drawn as a loss.
        assertEquals(false, unknownLines?.settled)
    }

    @Test
    fun onlyNamedChangesAreDiscarded() {
        val clean = WorkspaceGoes(branch = "fix-scroll", branchCommits = null, uncommitted = null)
        assertTrue(DeleteWords.discards(DeleteWarning.Goes(dirty)))
        assertFalse(DeleteWords.discards(DeleteWarning.Goes(clean)))
        assertFalse(DeleteWords.discards(DeleteWarning.Checking))
        assertFalse(DeleteWords.discards(DeleteWarning.Unknown))
        assertFalse(DeleteWords.discards(null))
    }
}
