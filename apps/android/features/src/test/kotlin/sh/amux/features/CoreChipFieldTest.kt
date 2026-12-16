package sh.amux.features

import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.text.TextRange
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appcore.Chip
import sh.amux.appcore.GivenView
import sh.amux.appcore.Words
import sh.amux.uiformat.AttachmentView

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CoreChipFieldTest {
    @get:Rule
    val compose = createComposeRule()

    private val note = AttachmentView.Text(name = "notes.txt", lines = 2u, text = "a\nb")

    @Test
    fun theCoresFilesAreChipsAndGoBackInTheirPlaces() {
        val typed = mutableListOf<Pair<Words, ULong>>()
        var given by mutableStateOf(GivenView(rev = 1uL, words = Words(text = "see $FILE_PLACE now", files = listOf(7u))))
        lateinit var field: CoreChipField
        compose.setContent {
            field = rememberCoreChipField(
                given = { given },
                chips = { listOf(Chip(file = 7u, view = note, attaching = false)) },
                typed = { words, rev -> typed += words to rev },
                pasted = { _, _ -> },
            )
        }
        compose.waitForIdle()
        val text = field.state.text.toString()
        val mark = text[4]
        assertTrue(field.isMark(mark))
        assertEquals(note, field.viewAt(mark))
        assertEquals(emptyList<Pair<Words, ULong>>(), typed)

        // Typed after the file, the file keeps its place among the words.
        compose.runOnIdle { field.state.edit { append("!") } }
        compose.waitForIdle()
        assertEquals(Words(text = "see $FILE_PLACE now!", files = listOf(7u)) to 1uL, typed.last())

        // Taken out, it goes from the words and the files both.
        compose.runOnIdle { field.remove(4) }
        compose.waitForIdle()
        assertEquals(Words(text = "see  now!", files = emptyList()) to 1uL, typed.last())

        // Words the core rewrites come in whole, their file a chip again.
        given = GivenView(rev = 2uL, words = Words(text = "$FILE_PLACE", files = listOf(7u)))
        compose.waitForIdle()
        assertEquals(1, field.state.text.length)
        assertTrue(field.isMark(field.state.text[0]))
    }

    @Test
    fun composingSendsToCoreWhileDeferringCoreUpdatesUntilCommit() {
        val typed = mutableListOf<Pair<Words, ULong>>()
        var given by mutableStateOf(GivenView(rev = 1uL, words = Words(text = "", files = emptyList())))
        var composition by mutableStateOf<TextRange?>(null)
        lateinit var field: CoreChipField
        compose.setContent {
            field = remember {
                CoreChipField(
                    given = { given },
                    chips = { emptyList() },
                    typed = { words, rev -> typed += words to rev },
                    pasted = { _, _ -> },
                    composing = { composition },
                ).also { it.level() }
            }
            LaunchedEffect(field) { field.hand() }
            LaunchedEffect(given.rev) { field.level() }
        }
        compose.waitForIdle()

        // While composing, edits still reach the core.
        compose.runOnIdle {
            composition = TextRange(0, 3)
            field.state.edit { append("hel") }
        }
        compose.waitForIdle()
        assertEquals(listOf(Words(text = "hel", files = emptyList()) to 1uL), typed)

        // Core updates do not clobber the active composition.
        given = GivenView(rev = 2uL, words = Words(text = "other", files = emptyList()))
        compose.waitForIdle()
        assertEquals("hel", field.state.text.toString())

        // Once composition finishes, the deferred core update applies without resending typed.
        composition = null
        compose.waitForIdle()
        assertEquals("other", field.state.text.toString())
        assertEquals(listOf(Words(text = "hel", files = emptyList()) to 1uL), typed)
    }
}
