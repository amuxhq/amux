package sh.amux.features

import android.content.Context
import android.text.InputType
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.View
import android.view.WindowInsets
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import sh.amux.appcore.TerminalKeyPress
import sh.amux.appcore.TerminalNamedKey

/**
 * What the keyboard types a terminal through: a view that draws nothing and
 * holds no text, and hands on each key as it is pressed.
 *
 * Compose's fields edit text of their own, which a terminal has none of: the
 * shell's line is the host's. The keyboard is told it is in a visible
 * password field, the one kind every Android keyboard leaves uncorrected,
 * so what is typed is what arrives.
 */
internal class TerminalInputView(context: Context) : View(context) {
    var onPress: (TerminalKeyPress) -> Unit = {}
    var onPaste: (String) -> Unit = {}
    var onFocused: (Boolean) -> Unit = {}

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    /** The keyboard is to be up and is not yet: a menu or a dialog, which are windows of their own, has it. */
    var owed = false
        private set

    fun showKeyboard() {
        requestFocus()
        owed = true
        if (hasWindowFocus()) keyboard()?.showSoftInput(this, 0)
    }

    fun keyboardCame() {
        owed = false
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (!isFocused) return
        // The window's own connection to the keyboard is made after this.
        if (hasWindowFocus && owed) post { showKeyboard() }
        if (!hasWindowFocus && rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == true) owed = true
    }

    fun hideKeyboard() {
        owed = false
        keyboard()?.hideSoftInputFromWindow(windowToken, 0)
    }

    private fun keyboard(): InputMethodManager? = context.getSystemService(InputMethodManager::class.java)

    override fun onFocusChanged(gainFocus: Boolean, direction: Int, previouslyFocusedRect: android.graphics.Rect?) {
        super.onFocusChanged(gainFocus, direction, previouslyFocusedRect)
        // Android leaves the keyboard up when the view it types into goes away
        // with its page, over a next page that may have nothing to type into.
        if (!gainFocus) hideKeyboard()
        onFocused(gainFocus)
    }

    override fun onCheckIsTextEditor(): Boolean = true

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT or
            InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or
            EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_ACTION_NONE
        outAttrs.initialSelStart = 0
        outAttrs.initialSelEnd = 0
        return Typing()
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        return type(event) || super.onKeyDown(keyCode, event)
    }

    /** An accent typed on its own, as the dead keys of many layouts do, waiting for its letter. */
    private var accent = 0

    /** Types a key pressed; false for one that is the phone's. */
    private fun type(event: KeyEvent): Boolean {
        val typed = event.unicodeChar
        if (typed and KeyCharacterMap.COMBINING_ACCENT != 0 && accent == 0) {
            accent = typed and KeyCharacterMap.COMBINING_ACCENT_MASK
            return true
        }
        val waiting = accent
        if (waiting != 0 && typed != 0) {
            accent = 0
            val letter = typed and KeyCharacterMap.COMBINING_ACCENT_MASK
            val both = KeyCharacterMap.getDeadChar(waiting, letter)
            if (both != 0) {
                onPress(TerminalKeyPress.Text(String(Character.toChars(both))))
                return true
            }
            // A letter that takes no such accent comes after it.
            onPress(TerminalKeyPress.Text(String(Character.toChars(waiting))))
        }
        onPress(TerminalKeys.of(event) ?: return false)
        accent = 0
        return true
    }

    /** The text field is always empty: what reaches it is sent and forgotten. */
    private inner class Typing : BaseInputConnection(this@TerminalInputView, true) {
        /** A word the keyboard is still changing, all of it already typed into the terminal. */
        private var composing = ""

        override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
            become(text.toString())
            return true
        }

        override fun setComposingRegion(start: Int, end: Int): Boolean = true

        override fun finishComposingText(): Boolean {
            composing = ""
            return true
        }

        override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
            become(text.toString())
            composing = ""
            return true
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            repeat(beforeLength) { onPress(TerminalKeys.plain(TerminalNamedKey.BACKSPACE)) }
            repeat(afterLength) { onPress(TerminalKeys.plain(TerminalNamedKey.DELETE)) }
            composing = composing.dropLast(beforeLength)
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (event.action == KeyEvent.ACTION_DOWN) type(event)
            return true
        }

        override fun performEditorAction(editorAction: Int): Boolean {
            onPress(TerminalKeys.plain(TerminalNamedKey.ENTER))
            return true
        }

        /** The word typed so far becomes [text]: what changed of it is rubbed out and typed again. */
        private fun become(text: String) {
            val kept = composing.commonPrefixWith(text)
            repeat(composing.codePointCount(kept.length, composing.length)) {
                onPress(TerminalKeys.plain(TerminalNamedKey.BACKSPACE))
            }
            composing = text
            val typed = text.substring(kept.length)
            when {
                typed.isEmpty() -> Unit
                typed == "\n" -> onPress(TerminalKeys.plain(TerminalNamedKey.ENTER))
                // Only the keyboard's own clipboard writes a line break among words.
                '\n' in typed -> onPaste(typed)
                else -> onPress(TerminalKeyPress.Text(typed))
            }
        }
    }
}

/** Android's key events as a terminal takes them. */
internal object TerminalKeys {
    fun plain(key: TerminalNamedKey): TerminalKeyPress =
        TerminalKeyPress.Named(key = key, shift = false, control = false, alt = false, command = false)

    /** What a key pressed sends; null for one that is the phone's, such as Back or the volume. */
    fun of(event: KeyEvent): TerminalKeyPress? {
        named(event.keyCode)?.let { key ->
            return TerminalKeyPress.Named(
                key = key,
                shift = event.isShiftPressed,
                control = event.isCtrlPressed,
                alt = event.isAltPressed,
                command = event.isMetaPressed,
            )
        }
        if (event.isSystem) return null
        val chorded = event.isCtrlPressed || event.isAltPressed || event.isMetaPressed
        // The character the key has without the modifiers held with it.
        val bare = event.getUnicodeChar(event.metaState and KeyEvent.META_SHIFT_MASK)
        val typed = event.unicodeChar
        // Alt types characters of its own on many layouts; those are text.
        if (typed > 0 && !event.isCtrlPressed && !event.isMetaPressed && (!event.isAltPressed || typed != bare)) {
            return TerminalKeyPress.Text(String(Character.toChars(typed)))
        }
        if (!chorded || bare <= 0) return null
        return TerminalKeyPress.Chord(
            character = String(Character.toChars(bare)),
            shift = event.isShiftPressed,
            control = event.isCtrlPressed,
            alt = event.isAltPressed,
            command = event.isMetaPressed,
        )
    }

    private fun named(code: Int): TerminalNamedKey? = when (code) {
        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> TerminalNamedKey.ENTER
        KeyEvent.KEYCODE_TAB -> TerminalNamedKey.TAB
        KeyEvent.KEYCODE_DEL -> TerminalNamedKey.BACKSPACE
        KeyEvent.KEYCODE_FORWARD_DEL -> TerminalNamedKey.DELETE
        KeyEvent.KEYCODE_ESCAPE -> TerminalNamedKey.ESCAPE
        KeyEvent.KEYCODE_DPAD_UP -> TerminalNamedKey.UP
        KeyEvent.KEYCODE_DPAD_DOWN -> TerminalNamedKey.DOWN
        KeyEvent.KEYCODE_DPAD_LEFT -> TerminalNamedKey.LEFT
        KeyEvent.KEYCODE_DPAD_RIGHT -> TerminalNamedKey.RIGHT
        KeyEvent.KEYCODE_MOVE_HOME -> TerminalNamedKey.HOME
        KeyEvent.KEYCODE_MOVE_END -> TerminalNamedKey.END
        KeyEvent.KEYCODE_PAGE_UP -> TerminalNamedKey.PAGE_UP
        KeyEvent.KEYCODE_PAGE_DOWN -> TerminalNamedKey.PAGE_DOWN
        KeyEvent.KEYCODE_INSERT -> TerminalNamedKey.INSERT
        in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 ->
            TerminalNamedKey.entries[TerminalNamedKey.F1.ordinal + code - KeyEvent.KEYCODE_F1]
        else -> null
    }
}
