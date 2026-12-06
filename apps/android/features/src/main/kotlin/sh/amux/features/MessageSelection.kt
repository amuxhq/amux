package sh.amux.features

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.text.contextmenu.builder.item
import androidx.compose.foundation.text.contextmenu.modifier.appendTextContextMenuComponents
import androidx.compose.foundation.text.selection.Selection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import sh.amux.uiview.ProsePart

/**
 * What a selection in a message offers past the system's own actions:
 * Reply, which quotes the selection into the composer, where the composer
 * takes words; and Copy Message, the whole message as it was written.
 */
@Immutable
internal class MessageActions(
    val reply: ((String) -> Unit)?,
    val copyMessage: () -> Unit,
) {
    companion object {
        /** The actions for a message of [parts]; [copy] puts text on the clipboard. */
        fun of(parts: List<ProsePart>, reply: ((String) -> Unit)?, copy: (String) -> Unit): MessageActions {
            val source = parts.mapNotNull { (it as? ProsePart.Text)?.v1?.source }.joinToString("\n\n")
            return MessageActions(reply = reply, copyMessage = { copy(source) })
        }
    }
}

/** The actions of the message being drawn; null outside one. */
internal val LocalMessageActions = staticCompositionLocalOf<MessageActions?> { null }

private object ReplyKey
private object CopyMessageKey

/**
 * A selection container for one run of a message's text, [text] when it
 * draws one string: inside a message the system's menu for a selection
 * gains Reply (quoting the selected words, which only a single string can
 * name) and Copy Message. Outside one it is the plain container.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun MessageSelectionContainer(
    text: AnnotatedString?,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val actions = LocalMessageActions.current
    if (actions == null) {
        SelectionContainer(modifier = modifier, content = content)
        return
    }
    var selection by remember { mutableStateOf<Selection?>(null) }
    val replyLabel = stringResource(R.string.chat_selection_reply)
    val copyLabel = stringResource(R.string.chat_selection_copy_message)
    SelectionContainer(
        modifier = modifier.appendTextContextMenuComponents {
            val reply = actions.reply
            val words = selection?.let { held -> text?.let { selected(it, held) } }
            if (reply != null && !words.isNullOrBlank()) {
                item(ReplyKey, replyLabel) { session ->
                    reply(words)
                    selection = null
                    session.close()
                }
            }
            item(CopyMessageKey, copyLabel) { session ->
                actions.copyMessage()
                session.close()
            }
            separator()
        },
        selection = selection,
        onSelectionChange = { selection = it },
        children = content,
    )
}

/** The words [selection] holds of [text], whichever way its handles cross. */
private fun selected(text: AnnotatedString, selection: Selection): String? {
    val from = minOf(selection.start.offset, selection.end.offset).coerceIn(0, text.length)
    val to = maxOf(selection.start.offset, selection.end.offset).coerceIn(0, text.length)
    return if (to > from) text.text.substring(from, to) else null
}
