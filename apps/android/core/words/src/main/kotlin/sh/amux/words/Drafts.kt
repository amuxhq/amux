package sh.amux.words

import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.DraftPart
import sh.amux.uiformat.AttachmentView
import sh.amux.uiformat.TerminalCard
import sh.amux.wire.BlobRef

// A draft is the person's message before it goes: runs of words with each
// attachment where it was put among them. The composer, the chat model and
// the New Agent page all read and write it in these terms.

/** The draft with nothing in it. */
val EMPTY_DRAFT: Draft = Draft(parts = emptyList())

/** Words followed by attachments. */
fun draftOf(words: String, attachments: List<DraftAttachment> = emptyList()): Draft =
    Draft(parts = (if (words.isEmpty()) emptyList() else listOf(DraftPart.Text(words))) + attachments.map(DraftPart::Attachment))

/**
 * The prompt's text as its host receives it: each attachment's place marked
 * with U+FFFC, so the agent reads each attachment where it was put.
 */
val Draft.text: String
    get() = parts.joinToString(separator = "") { part ->
        when (part) {
            is DraftPart.Text -> part.v1
            is DraftPart.Attachment -> OBJECT_REPLACEMENT
        }
    }

/** The words alone, without the attachments among them. */
val Draft.words: String
    get() = parts.mapNotNull { (it as? DraftPart.Text)?.v1 }.joinToString(separator = "")

/** The draft's attachments in order. */
val Draft.attachments: List<DraftAttachment>
    get() = parts.mapNotNull { (it as? DraftPart.Attachment)?.v1 }

/** Nothing to send: no attachment, and no words but spaces. */
val Draft.isBlank: Boolean
    get() = parts.all { it is DraftPart.Text && it.v1.isBlank() }

/** The draft without the spaces and line breaks around all of it. */
fun Draft.trimmed(): Draft {
    val kept = parts.toMutableList()
    while (true) {
        val first = kept.firstOrNull() as? DraftPart.Text ?: break
        val left = first.v1.trimStart()
        if (left.isEmpty()) kept.removeAt(0) else { kept[0] = DraftPart.Text(left); break }
    }
    while (true) {
        val last = kept.lastOrNull() as? DraftPart.Text ?: break
        val left = last.v1.trimEnd()
        if (left.isEmpty()) kept.removeAt(kept.lastIndex) else { kept[kept.lastIndex] = DraftPart.Text(left); break }
    }
    return Draft(parts = kept)
}

/**
 * The draft with [attachment] put in at [at], counted as [text] counts: a
 * character of words, or one attachment. Nil puts it after everything.
 */
fun Draft.inserting(attachment: DraftAttachment, at: Int?): Draft {
    val out = mutableListOf<DraftPart>()
    var cursor = 0
    var placed = false
    for (part in parts) {
        if (!placed && at != null && cursor >= at) {
            out += DraftPart.Attachment(attachment)
            placed = true
        }
        when (part) {
            is DraftPart.Attachment -> {
                out += part
                cursor += 1
            }
            is DraftPart.Text -> {
                val split = if (!placed && at != null) at - cursor else -1
                if (split in 1 until part.v1.length) {
                    out += DraftPart.Text(part.v1.substring(0, split))
                    out += DraftPart.Attachment(attachment)
                    out += DraftPart.Text(part.v1.substring(split))
                    placed = true
                } else {
                    out += part
                }
                cursor += part.v1.length
            }
        }
    }
    if (!placed) out += DraftPart.Attachment(attachment)
    return Draft(parts = out)
}

/** The draft without the attachments [drop] says go. */
fun Draft.without(drop: (DraftAttachment) -> Boolean): Draft = Draft(
    parts = parts.filterNot { it is DraftPart.Attachment && drop(it.v1) }.joinedText(),
)

/** The draft with neighbouring runs of words as one and no empty ones, as a draft holds them. */
fun Draft.joined(): Draft = Draft(parts = parts.joinedText())

private fun List<DraftPart>.joinedText(): List<DraftPart> {
    val out = mutableListOf<DraftPart>()
    for (part in this) {
        val last = out.lastOrNull()
        if (part is DraftPart.Text && last is DraftPart.Text) {
            out[out.lastIndex] = DraftPart.Text(last.v1 + part.v1)
        } else if (part !is DraftPart.Text || part.v1.isNotEmpty()) {
            out += part
        }
    }
    return out
}

/**
 * The file a picture or a file attachment names; a paste and a page's
 * comments travel in the message itself.
 */
val DraftAttachment.blob: BlobRef?
    get() = when (this) {
        is DraftAttachment.Image -> v1
        is DraftAttachment.File -> v1
        is DraftAttachment.Text, is DraftAttachment.Page -> null
        // Captured on the agent's host, which holds it already: the phone
        // neither stores it nor reads it back.
        is DraftAttachment.Terminal -> null
    }

/** Whether it holds a video: the shared view gives every attached video a type that says so. */
val BlobRef.isVideo: Boolean
    get() = mime.startsWith("video/")

/** The file drawn as itself where its bytes are here: a picture, or a video by one of its frames. */
val AttachmentView.pictured: BlobRef?
    get() = when (this) {
        is AttachmentView.Image -> v1
        is AttachmentView.Video -> v1
        else -> null
    }

/** The attachment as a chip shows it. */
val DraftAttachment.view: AttachmentView
    get() = when (this) {
        is DraftAttachment.Image -> AttachmentView.Image(v1)
        is DraftAttachment.File -> if (v1.isVideo) AttachmentView.Video(v1) else AttachmentView.File(v1)
        is DraftAttachment.Text -> AttachmentView.Text(name = name, lines = lines(text).toUInt(), text = text)
        // The rows its card draws stay in the bytes the host made: a draft
        // shows a chip, which names it.
        is DraftAttachment.Terminal -> AttachmentView.Terminal(
            TerminalCard(
                name = v1.name,
                command = v1.command,
                exitCode = v1.exitCode,
                durationMs = null,
                cwd = "",
                text = v1.text,
                file = v1.file,
                tail = emptyList(),
            ),
        )
        is DraftAttachment.Page -> AttachmentView.Page(
            title = v1.title.ifEmpty { v1.url },
            comments = v1.comments.size.toUInt(),
            images = v1.comments.mapNotNull { it.image },
        )
    }

/** Lines as the chat counts them: a last line break ends a line rather than starting one. */
fun lines(text: String): Int {
    val parts = text.split('\n')
    return if (parts.lastOrNull()?.isEmpty() == true) parts.size - 1 else parts.size
}

private const val OBJECT_REPLACEMENT = "￼"
