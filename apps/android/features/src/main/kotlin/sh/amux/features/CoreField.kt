package sh.amux.features

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import sh.amux.appcore.Edit
import sh.amux.appcore.GivenView
import sh.amux.appcore.Words
import sh.amux.appcore.editBetween

/** What stands for a file among a field's words, one for each file in order. */
const val FILE_PLACE: Char = '￼'

/**
 * The words a field last took from the core, as it goes on to edit them, so
 * that it can say where in them each edit was made.
 */
class HeldWords(private var held: GivenView? = null) {
    val rev: ULong? get() = held?.rev

    fun take(given: GivenView) {
        held = given
    }

    /** The edit the field's words becoming [now] is, if they are others. */
    fun typed(now: Words): Edit? {
        val was = held?.takeIf { it.words != now } ?: return null
        held = was.copy(words = now)
        return editBetween(was, now)
    }

    /** The same for a field of plain text. */
    fun typed(now: String): Edit? = typed(Words(text = now, files = emptyList()))
}

/** What a field drawn from [given] itself, which says only its text after each edit, holds of it. */
@Composable
fun rememberHeldWords(given: GivenView): HeldWords {
    val held = remember { HeldWords() }
    if (held.rev != given.rev) held.take(given)
    return held
}

/**
 * Holds what a text field shows and the core's words for it level.
 *
 * The field owns what is being written: its caret, its selection, whatever
 * the keyboard is composing. Each edit is handed to the core as it is made,
 * with the number of the words it was made to. The core hands words back only under a
 * new number, and only then do they replace what the field holds.
 *
 * Edits go to the core as they are typed, even while the keyboard composes,
 * so single-word searches and submits see the word in progress. Core words
 * wait until composition ends so replacing the text never clobbers an active
 * IME composition.
 */
@Stable
class CoreField internal constructor(
    private val given: () -> GivenView?,
    private val typed: (Edit) -> Unit,
) {
    var value: TextFieldValue by mutableStateOf(TextFieldValue())
        private set

    /** The files the marks in [value] stand for, in order. */
    private var files: List<UInt> = emptyList()

    private val held = HeldWords()

    /** The field changed: the person typed, deleted, moved the caret or the keyboard finished a word. */
    fun edited(now: TextFieldValue) {
        files = filesAfter(value.text, now.text, files)
        value = now
        held.typed(Words(text = now.text, files = files))?.let(typed)
        level()
    }

    /** Takes the core's words if they are others than the field was given. */
    fun level() {
        val given = given() ?: return
        if (value.composition != null || given.rev == held.rev) return
        held.take(given)
        val text = given.words.text
        files = given.words.files
        if (text == value.text) return
        value = TextFieldValue(text = text, selection = TextRange(caretIn(text)))
    }

    /**
     * Where the caret goes in other words: before what stood after it, as when
     * something is put in there or ahead of everything, else at the end.
     */
    private fun caretIn(now: String): Int {
        val after = value.text.substring(value.selection.max.coerceAtMost(value.text.length))
        return if (now.endsWith(after)) now.length - after.length else now.length
    }

    private companion object {
        /** The files left once [was] became [now]: those whose marks went in between are gone. */
        fun filesAfter(was: String, now: String, files: List<UInt>): List<UInt> {
            if (files.isEmpty()) return files
            val head = was.commonPrefixWith(now).length
            val tail = was.substring(head).commonSuffixWith(now.substring(head)).length
            val before = was.substring(0, head).count { it == FILE_PLACE }
            val cut = was.substring(head, was.length - tail).count { it == FILE_PLACE }
            return files.take(before) + files.drop(before + cut)
        }
    }
}

/**
 * A [CoreField] over what [given] reads, which hands each edit to [typed].
 * [given] reads the screen's own state, so the words an edit brings back
 * are taken at once, in the same turn, as are those that move on their own.
 */
@Composable
fun rememberCoreField(given: () -> GivenView?, typed: (Edit) -> Unit): CoreField {
    val read by rememberUpdatedState(given)
    val send by rememberUpdatedState(typed)
    val field = remember { CoreField(given = { read() }, typed = { send(it) }).also { it.level() } }
    LaunchedEffect(given()?.rev) { field.level() }
    return field
}
