package sh.amux.features

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
import org.junit.Test
import sh.amux.appcore.Edit
import sh.amux.appcore.GivenView
import sh.amux.appcore.Words

class CoreFieldTest {
    private var given = GivenView(rev = 1u, words = Words(text = "", files = emptyList()))
    private val typed = mutableListOf<Edit>()
    private val field = CoreField(given = { given }, typed = { typed += it }).also { it.level() }

    @Test
    fun anEditGoesWithTheNumberOfTheWordsItWasMadeTo() {
        field.edited(TextFieldValue("hi", TextRange(2)))
        assertEquals(listOf(Edit(1uL, 0u, 0u, Words("hi", emptyList()))), typed)
    }

    @Test
    fun composingSendsToCoreWhileDeferringCoreUpdatesUntilCommit() {
        field.edited(TextFieldValue("hel", TextRange(3), composition = TextRange(0, 3)))
        assertEquals(listOf(Edit(1uL, 0u, 0u, Words("hel", emptyList()))), typed)
        given = GivenView(rev = 2u, words = Words(text = "other", files = emptyList()))
        field.level()
        assertEquals("hel", field.value.text)
        assertEquals(TextRange(0, 3), field.value.composition)
        // Ending composition without changing the text does not resend typed,
        // and lets the deferred core update apply.
        field.edited(TextFieldValue("hel", TextRange(3)))
        assertEquals(listOf(Edit(1uL, 0u, 0u, Words("hel", emptyList()))), typed)
        assertEquals("other", field.value.text)
    }

    @Test
    fun composingCommitWithChangedTextSendsUpdatedWords() {
        field.edited(TextFieldValue("hel", TextRange(3), composition = TextRange(0, 3)))
        field.edited(TextFieldValue("help", TextRange(4)))
        assertEquals(
            listOf(
                Edit(1uL, 0u, 0u, Words("hel", emptyList())),
                Edit(1uL, 3u, 3u, Words("p", emptyList())),
            ),
            typed,
        )
        assertEquals("help", field.value.text)
    }

    @Test
    fun theCoresWordsReplaceTheFieldsOnlyUnderANewNumber() {
        field.edited(TextFieldValue("draft", TextRange(5)))
        given = GivenView(rev = 1u, words = Words(text = "stale", files = emptyList()))
        field.level()
        assertEquals("draft", field.value.text)
        given = GivenView(rev = 2u, words = Words(text = "", files = emptyList()))
        field.level()
        assertEquals("", field.value.text)
    }

    @Test
    fun aFileWhoseMarkIsDeletedGoes() {
        given = GivenView(rev = 2u, words = Words(text = "a${FILE_PLACE}b${FILE_PLACE}", files = listOf(7u, 9u)))
        field.level()
        field.edited(TextFieldValue("ab$FILE_PLACE", TextRange(1)))
        assertEquals(listOf(Edit(2uL, 1u, 2u, Words("", emptyList()))), typed)
    }
}
