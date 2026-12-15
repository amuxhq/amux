package sh.amux.testsupport

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import java.io.ByteArrayOutputStream
import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.DraftPart
import sh.amux.uiformat.AttachmentView
import sh.amux.uiformat.Markdown
import sh.amux.uiformat.ProseBlock
import sh.amux.uiformat.ProsePart
import sh.amux.appcore.Row
import sh.amux.appcore.RowKind
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey

/**
 * Messages and drafts with pictures and files among their words, for the
 * stories that show attachments where they were put: the pictures are drawn
 * here, so each story shows real ones.
 */
object StoryPictures {
    const val PASTE_ROW: String = "m05"

    private val dark = blob(1, "dark-theme.png", 1_284_000uL)
    private val light = blob(2, "light-theme.png", 1_197_000uL)
    private val phone = blob(3, "pairing-sheet.png", 842_000uL)
    private val log = BlobRef(hash = ByteKey.of(9, 4), name = "night-run.log", mime = "text/plain", size = 48_200uL)

    /** The pictures' bytes, by hash. */
    fun bytes(): Map<ByteKey, ByteArray> = buildMap {
        picture(320, 200, 0xFF1E1E22.toInt(), 0xFFD95D39.toInt())?.let { put(dark.hash, it) }
        picture(320, 200, 0xFFF6F6F5.toInt(), 0xFF3B6FD9.toInt())?.let { put(light.hash, it) }
        picture(180, 360, 0xFFFFFFFF.toInt(), 0xFF2F9E6E.toInt())?.let { put(phone.hash, it) }
    }

    /** A conversation of sent messages with attachments among their words, and the agent's answers. */
    fun messages(): List<Row> = listOf(
        ScriptedChat.row(
            "m01",
            1,
            prompt(text("Compare "), image(dark), text(" with "), image(light), text(" and tell me which reads better.")),
        ),
        ScriptedChat.row("m02", 2, reply("The dark one: its accent holds up against the ground, and the light one's washes out.")),
        ScriptedChat.row(
            "m03",
            3,
            prompt(text("Here is last night's log "), file(log), text(" and the screen it stopped on:\n"), image(phone)),
        ),
        ScriptedChat.row("m04", 4, reply("It stopped at the pairing sheet; the log shows the relay timing out first.")),
    )

    /** A sent message with a long paste where it was pasted, and the answer. */
    fun paste(): List<Row> = listOf(
        ScriptedChat.row(PASTE_ROW, 5, prompt(text("Why does this fail?\n"), paste(30), text("\nIt started after the relay update."))),
        ScriptedChat.row("m06", 6, reply("Every dial waits longer than the last: the relay's backoff never resets.")),
    )

    /** A draft with a picture and a file among its words, long enough to scroll in the field. */
    fun draft(): Draft = Draft(
        parts = listOf(
            DraftPart.Text("Put "),
            DraftPart.Attachment(DraftAttachment.Image(dark)),
            DraftPart.Text(" beside "),
            DraftPart.Attachment(DraftAttachment.File(log)),
            DraftPart.Text(
                " in the docs, then:\n" + (1..10).joinToString("\n") { "- step $it of the release check" },
            ),
        ),
    )

    /** A new agent's first message, a picture among its words. */
    fun firstMessage(): Draft = Draft(
        parts = listOf(
            DraftPart.Text("Fix the overflow in "),
            DraftPart.Attachment(DraftAttachment.Image(phone)),
            DraftPart.Text(" and add a test for it."),
        ),
    )

    private fun blob(seed: Int, name: String, size: ULong) =
        BlobRef(hash = ByteKey.of(7, seed), name = name, mime = "image/png", size = size)

    /** Words as a message's run between two attachments arrives: parsed on their own, their edges in the source. */
    private fun text(said: String): ProsePart = ProsePart.Text(
        Markdown(
            source = said,
            blocks = said.trim().takeIf { it.isNotEmpty() }?.let { listOf(ProseBlock.Paragraph(listOf(words(it)))) }.orEmpty(),
        ),
    )

    private fun image(blob: BlobRef): ProsePart = ProsePart.Attachment(AttachmentView.Image(blob))

    private fun file(blob: BlobRef): ProsePart = ProsePart.Attachment(AttachmentView.File(blob))

    private fun paste(lines: Int): ProsePart {
        val text = (1..lines).joinToString("\n") { "2026-12-09T03:1${it % 10}:0$it relay: dial timed out after ${it * 250} ms" } + "\n"
        return ProsePart.Attachment(AttachmentView.Text(name = "Pasted text", lines = lines.toUInt(), text = text))
    }

    private fun prompt(vararg parts: ProsePart): RowKind = RowKind.Prompt(text = parts.toList(), steered = false)

    private fun reply(words: String): RowKind =
        RowKind.Prose(text = listOf(ProsePart.Text(plainMarkdown(words))), streaming = false, workingNote = false)

    /** A picture of a screen: a ground, a bar across its top and a few rows, in [ink]. */
    private fun picture(width: Int, height: Int, ground: Int, ink: Int): ByteArray? = runCatching {
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        canvas.drawColor(ground)
        val inkPaint = Paint().apply { color = ink }
        val faint = Paint().apply { color = ink; alpha = 70 }
        canvas.drawRect(0f, 0f, width.toFloat(), height * 0.14f, faint)
        for (row in 0 until 4) {
            val top = height * (0.24f + row * 0.18f)
            canvas.drawRoundRect(RectF(width * 0.08f, top, width * (0.5f + row * 0.1f), top + height * 0.08f), 8f, 8f, if (row == 0) inkPaint else faint)
        }
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
        bitmap.recycle()
        out.toByteArray()
    }.getOrNull()
}
