package sh.amux.features

import androidx.compose.foundation.text.contextmenu.builder.item
import androidx.compose.foundation.text.contextmenu.data.TextContextMenuItem
import androidx.compose.foundation.text.contextmenu.data.TextContextMenuKeys
import androidx.compose.foundation.text.contextmenu.modifier.appendTextContextMenuComponents
import androidx.compose.foundation.text.contextmenu.modifier.filterTextContextMenuComponents
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import android.content.ClipData
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.toClipEntry
import androidx.compose.ui.platform.Clipboard
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.NativeClipboard
import androidx.compose.ui.res.stringResource
import sh.amux.uiformat.InlineRun
import sh.amux.uiformat.ProseBlock
import sh.amux.uiformat.ProsePart
import sh.amux.words.OpenableLink

/**
 * What a selection in a message offers past the system's own actions:
 * Reply, which quotes the selection into the composer, where the composer
 * takes words; and Copy Message, the whole message as it was written.
 */
@Immutable
internal class MessageActions(
    val reply: ((String) -> Unit)?,
    val copyMessage: () -> Unit,
    /** Opens one of the message's web links in the agent's preview; null where it has none to open. */
    val preview: MessagePreview? = null,
) {
    companion object {
        /** The actions for a message of [parts]; [copy] puts text on the clipboard. */
        fun of(
            parts: List<ProsePart>,
            reply: ((String) -> Unit)?,
            copy: (String) -> Unit,
            preview: ChatPreview? = null,
        ): MessageActions {
            val source = parts.mapNotNull { (it as? ProsePart.Text)?.v1?.source }.joinToString("\n\n")
            val links = if (preview == null) emptyList() else MessagePreview.links(parts)
            return MessageActions(
                reply = reply,
                copyMessage = { copy(source) },
                preview = if (preview != null && links.isNotEmpty()) MessagePreview(preview, links) else null,
            )
        }
    }
}

/**
 * Where a chat's links can open as a preview: the device its agent's
 * workspace lives on, and what opens a link there. Null on a chat whose
 * agent has no preview.
 */
@Immutable
class ChatPreview(
    val device: String,
    val open: (OpenableLink) -> Unit,
)

/** A web link in a message, as it reads and where it goes. */
internal data class MessageLink(val text: String, val link: OpenableLink)

/**
 * A message's web links, offered one at a time as a preview when the
 * words selected are one of them. A selection starts from the word under
 * the finger, so a link is found by any part of it.
 */
@Immutable
internal class MessagePreview(val chat: ChatPreview, val links: List<MessageLink>) {
    /** The link [selected] is part of, or holds; the one link when the message has only one. */
    fun linkFor(selected: String): OpenableLink? {
        val words = selected.trim()
        if (words.isNotEmpty()) {
            links.firstOrNull { (text, link) ->
                text == words || link.url == words ||
                    text.contains(words) || link.url.contains(words) ||
                    words.contains(text) || words.contains(link.url)
            }?.let { return it.link }
        }
        return links.singleOrNull()?.link
            ?: OpenableLink.parse(words)?.takeIf { it.uri.scheme?.lowercase() in WEB }
    }

    companion object {
        private val WEB = setOf("http", "https")

        /** Every `http` and `https` link the message's text holds, in order. */
        fun links(parts: List<ProsePart>): List<MessageLink> {
            val found = mutableListOf<MessageLink>()
            fun runs(runs: List<InlineRun>) {
                for (run in runs) {
                    val link = run.link?.let(OpenableLink::parse) ?: continue
                    if (link.uri.scheme?.lowercase() in WEB) found += MessageLink(run.text, link)
                }
            }
            fun blocks(blocks: List<ProseBlock>) {
                for (block in blocks) {
                    when (block) {
                        is ProseBlock.Heading -> runs(block.text)
                        is ProseBlock.Paragraph -> runs(block.text)
                        is ProseBlock.List -> block.items.forEach { blocks(it.blocks) }
                        is ProseBlock.Quote -> blocks(block.blocks)
                        is ProseBlock.Table -> {
                            block.header.forEach(::runs)
                            block.rows.forEach { row -> row.forEach(::runs) }
                        }
                        else -> Unit
                    }
                }
            }
            for (part in parts) {
                (part as? ProsePart.Text)?.let { blocks(it.v1.blocks) }
            }
            return found.distinctBy { it.link.url }
        }
    }
}

/** The actions of the message being drawn; null outside one. */
internal val LocalMessageActions = staticCompositionLocalOf<MessageActions?> { null }

private object ReplyKey
private object CopyMessageKey
private object OpenPreviewKey

/**
 * The clipboard as the container below it sees it: the system's, except
 * that while [take] is set the next text copied is handed to it instead.
 * Compose keeps a selection's words to itself; its own Copy is the one
 * public way to have them, and Reply must not leave them on the clipboard.
 *
 * Either way the words go as they were written ([asWritten]): the joiners
 * that hold a short code span on one line are drawn, never copied.
 */
private class TakingClipboard(private val system: Clipboard) : Clipboard {
    var take: ((String) -> Unit)? = null

    override val nativeClipboard: NativeClipboard get() = system.nativeClipboard

    override suspend fun getClipEntry(): ClipEntry? = system.getClipEntry()

    override suspend fun setClipEntry(clipEntry: ClipEntry?) {
        val text = clipEntry?.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString()
        val taker = take
        if (taker == null) {
            val written = text?.let(::asWritten)
            system.setClipEntry(
                if (written == null || written == text) clipEntry else ClipData.newPlainText("", written).toClipEntry(),
            )
            return
        }
        take = null
        text?.let(::asWritten)?.takeIf { it.isNotBlank() }?.let(taker)
    }
}

/**
 * A selection container for one run of a message's text: inside a message
 * the system's menu for a selection gains Reply, which quotes the selected
 * words into the composer, and Copy Message. Outside one it is the plain
 * container.
 */
@Composable
internal fun MessageSelectionContainer(
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val actions = LocalMessageActions.current
    val system = LocalClipboard.current
    val clipboard = remember(system) { TakingClipboard(system) }
    if (actions == null) {
        CompositionLocalProvider(LocalClipboard provides clipboard) {
            SelectionContainer(modifier = modifier, content = content)
        }
        return
    }
    // The system's Copy for this selection, kept as the menu is built so
    // Reply can run it into [clipboard].
    val copy = remember { arrayOfNulls<TextContextMenuItem>(1) }
    val replyLabel = stringResource(R.string.chat_selection_reply)
    val copyLabel = stringResource(R.string.chat_selection_copy_message)
    val preview = actions.preview
    val previewLabel = preview?.let { stringResource(R.string.chat_selection_open_preview, it.chat.device) }
    CompositionLocalProvider(LocalClipboard provides clipboard) {
        SelectionContainer(
            modifier = modifier
                .filterTextContextMenuComponents { component ->
                    if (component is TextContextMenuItem && component.key == TextContextMenuKeys.CopyKey) {
                        copy[0] = component
                    }
                    true
                }
                .appendTextContextMenuComponents {
                    separator()
                    val reply = actions.reply
                    if (reply != null) {
                        item(ReplyKey, replyLabel) {
                            val systemCopy = copy[0]
                            if (systemCopy != null) {
                                clipboard.take = reply
                                systemCopy.onClick(this)
                            }
                            close()
                        }
                    }
                    item(CopyMessageKey, copyLabel) {
                        actions.copyMessage()
                        close()
                    }
                    if (preview != null && previewLabel != null) {
                        item(OpenPreviewKey, previewLabel) {
                            val systemCopy = copy[0]
                            if (systemCopy != null) {
                                clipboard.take = { words -> preview.linkFor(words)?.let(preview.chat.open) }
                                systemCopy.onClick(this)
                            } else {
                                preview.linkFor("")?.let(preview.chat.open)
                            }
                            close()
                        }
                    }
                },
            content = content,
        )
    }
}
