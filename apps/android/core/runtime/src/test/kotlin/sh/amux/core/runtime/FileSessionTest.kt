package sh.amux.core.runtime

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.appvalues.ActResult
import sh.amux.uiview.FileBody
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage

@OptIn(ExperimentalCoroutinesApi::class)
class FileSessionTest {
    private val link = FileLink(path = "src/main.rs", line = 2u)

    private fun page(text: String) = FilePage(
        path = "/app/src/main.rs", name = "main.rs", size = text.length.toULong(), cut = false, line = 2u,
        body = FileBody.Text(text),
    )

    @Test
    fun aFileIsReadAsItsLinkWasWrittenAndAgainWhenAsked() = runTest {
        val chat = ReviewChat()
        val model = ChatModel(source = chat, scope = backgroundScope)
        val session = FileSession(link, backgroundScope)

        chat.file = CompletableDeferred()
        session.read(model)
        runCurrent()
        assertTrue(session.state.value.reading)
        assertNull(session.state.value.page)
        chat.file.complete(Result.success(page("one")))
        runCurrent()
        assertEquals(FileSessionState(page = page("one")), session.state.value)

        // The page read before stays while it is read again.
        chat.file = CompletableDeferred()
        session.read(model)
        runCurrent()
        assertEquals(FileSessionState(page = page("one"), reading = true), session.state.value)
        chat.file.complete(Result.success(page("two")))
        runCurrent()
        assertEquals(FileSessionState(page = page("two")), session.state.value)
        assertEquals(listOf(link, link), chat.filesRead)
    }

    @Test
    fun aFailedReadSaysWhyAndKeepsThePageReadBeforeIt() = runTest {
        val chat = ReviewChat()
        val model = ChatModel(source = chat, scope = backgroundScope)
        val session = FileSession(link, backgroundScope)
        val gone = "there is no file at /app/src/main.rs"

        chat.file = CompletableDeferred(Result.failure(RuntimeFailure(gone)))
        session.read(model)
        runCurrent()
        assertEquals(FileSessionState(failure = gone), session.state.value)

        chat.file = CompletableDeferred(Result.success(page("one")))
        session.read(model)
        runCurrent()
        assertEquals(FileSessionState(page = page("one")), session.state.value)

        chat.file = CompletableDeferred(Result.failure(RuntimeFailure(gone)))
        session.read(model)
        runCurrent()
        assertEquals(FileSessionState(page = page("one"), failure = gone), session.state.value)
    }

    @Test
    fun theRuntimesAnswerIsThePageOrTheHostsWords() {
        assertEquals(page("one"), Bridge.expectFile(ActResult.File(page("one"))).getOrThrow())
        assertEquals(
            RuntimeFailure("/app is a folder"),
            Bridge.expectFile(ActResult.Err("/app is a folder")).exceptionOrNull(),
        )
        assertTrue(Bridge.expectFile(ActResult.Unit).isFailure)
    }
}
