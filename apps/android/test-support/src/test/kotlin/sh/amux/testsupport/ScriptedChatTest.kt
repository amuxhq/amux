package sh.amux.testsupport

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.core.runtime.ChatBridge
import sh.amux.core.runtime.ChatModel
import sh.amux.core.runtime.ChatPaging
import sh.amux.core.runtime.text
import sh.amux.uiview.AskBody
import sh.amux.uiview.AskCard
import sh.amux.uiview.CallPhase
import sh.amux.uiview.CardState
import sh.amux.uiview.CommandMatch
import sh.amux.uiview.CommandView
import sh.amux.uiview.Comparison
import sh.amux.uiview.ExploreVerb
import sh.amux.uiview.FileBody
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FormField
import sh.amux.uiview.FormProblem
import sh.amux.uiview.FormValue
import sh.amux.wire.Kind
import sh.amux.appvalues.PageOutcome
import sh.amux.uiview.Placement
import sh.amux.uiview.RowKind
import sh.amux.uiview.Segment
import sh.amux.uiview.SettingChange
import sh.amux.uiview.ProsePart

class ScriptedChatTest {
    private val noJniBridge = object : ChatBridge {
        override fun commandMatches(commands: List<CommandView>, draft: String): List<CommandMatch> = emptyList()
        override fun pastesAsAttachment(text: String): Boolean = text.lines().size >= 8
        override fun formProblems(fields: List<FormField>, values: List<FormValue>): List<FormProblem> = emptyList()
    }

    @Test
    fun scriptedChatDrivesChatModelWithoutNativeRuntime() = runBlocking {
        val runRows = ScriptedChat.run(
            listOf(
                ScriptedChat.row("s1", 1, RowKind.Explore(ExploreVerb.READ, "A.kt", CallPhase.SUCCEEDED, "")),
                ScriptedChat.row("s2", 2, RowKind.Explore(ExploreVerb.READ, "B.kt", CallPhase.SUCCEEDED, "")),
            ),
        )
        val scripted = ScriptedChat(
            rows = runRows,
            frame = ScriptedChat.frame(hasOlder = true),
            card = AskCard(
                kind = Kind.CLAUDE,
                key = "ask:1",
                itemKey = "s2",
                position = 1u,
                count = 1u,
                body = AskBody.Command("rm -rf /tmp/x", "/repo", "clean up", "Remove temp dir"),
                choices = emptyList(),
                replyInstead = false,
                stopsTurn = true,
                defaultToNo = true,
                state = CardState.Open,
            ),
        )
        val model = ChatModel(
            source = scripted,
            scope = this,
            bridge = noJniBridge,
            loadingHintAfterMs = -1L,
        )

        // The folded run hands over only its newest step, as the run's line;
        // opening it splices the older step in under the line.
        assertEquals(listOf("s2"), model.keys)
        assertTrue(model.cell("s2").row!!.placement is Placement.Folded)
        model.toggleRun(model.cell("s2").row!!.run!!)
        scripted.deliver(model)
        assertEquals(listOf("s1", "s2"), model.keys)
        assertTrue(model.cell("s1").row!!.placement is Placement.Under)

        // Held arrivals while reading in history release on jumpToNewest.
        model.reading(atNewest = false)
        scripted.append(
            listOf(
                ScriptedChat.row("s3", 3, RowKind.Prose(listOf(ProsePart.Text(plainMarkdown("done"))), false, false)),
            ),
        )
        scripted.deliver(model)
        assertTrue(model.newActivity)
        assertEquals(listOf("s1", "s2"), model.keys)

        model.jumpToNewest()
        scripted.deliver(model)
        assertEquals(listOf("s1", "s2", "s3"), model.keys)
        assertFalse(model.newActivity)

        // Held page waits deterministically for answerPage().
        scripted.holdsPage = true
        scripted.pagedOutcome = PageOutcome.OriginUnreachable
        val pageJob = model.reachedTop()
        assertNotNull(pageJob)
        assertEquals(ChatPaging.Fetching, model.snapshot.paging)
        scripted.answerPage()
        pageJob!!.join()
        assertEquals(ChatPaging.Unreachable, model.snapshot.paging)

        // Acts record cleanly.
        model.setDraft("hello")
        model.send()!!.join()
        assertEquals(listOf("hello"), scripted.sent.map { it.text })

        model.answer(choice = 0)!!.join()
        assertEquals(1, scripted.answers.size)

        model.change(SettingChange.Effort("high"))!!.join()
        assertEquals(listOf(SettingChange.Effort("high")), scripted.changed)

        model.openOverview(Comparison.UNCOMMITTED).await()

        // A file opens on the lines its link names; one not scripted is not there.
        val readme = FilePage(path = "/repo/README.md", name = "README.md", size = 2uL, cut = false, body = FileBody.Text("hi"))
        scripted.filePages = mapOf("README.md" to readme)
        val link = FileLink(path = "README.md", line = 1u)
        assertEquals(readme.copy(line = 1u), model.readFile(link).getOrThrow())
        assertTrue(model.readFile(FileLink(path = "gone.md")).isFailure)
        assertEquals(listOf(link, FileLink(path = "gone.md")), scripted.filesRead)
        scripted.close()
        assertTrue(scripted.closed)
    }
}
