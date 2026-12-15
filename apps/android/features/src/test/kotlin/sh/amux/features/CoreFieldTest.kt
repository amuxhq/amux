package sh.amux.features

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
import org.junit.Test
import sh.amux.appcore.GivenView
import sh.amux.appcore.Words

class CoreFieldTest {
    private var given = GivenView(rev = 1u, words = Words(text = "", files = emptyList()))
    private val typed = mutableListOf<Pair<Words, ULong>>()
    private val field = CoreField(given = { given }, typed = { words, rev -> typed += words to rev }).also { it.level() }

    @Test
    fun anEditGoesWholeWithTheNumberOfTheWordsItWasMadeTo() {
        field.edited(TextFieldValue("hi", TextRange(2)))
        assertEquals(listOf(Words("hi", emptyList()) to 1uL), typed)
    }

    @Test
    fun nothingCrossesWhileTheKeyboardComposes() {
        field.edited(TextFieldValue("hel", TextRange(3), composition = TextRange(0, 3)))
        given = GivenView(rev = 2u, words = Words(text = "other", files = emptyList()))
        field.level()
        assertEquals(emptyList<Pair<Words, ULong>>(), typed)
        assertEquals("hel", field.value.text)
        field.edited(TextFieldValue("help", TextRange(4)))
        assertEquals(listOf(Words("help", emptyList()) to 1uL), typed)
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
        assertEquals(listOf(Words("ab$FILE_PLACE", listOf(9u)) to 2uL), typed)
    }
}
