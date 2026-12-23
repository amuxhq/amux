package sh.amux.features

import org.junit.Assert.assertEquals
import org.junit.Test
import sh.amux.testsupport.words
import sh.amux.uiformat.AttachmentView
import sh.amux.uiformat.Markdown
import sh.amux.uiformat.ProseBlock
import sh.amux.uiformat.ProsePart
import sh.amux.uiformat.TerminalCard
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey

class MessagePiecesTest {
    private fun picture(seed: Int, size: ULong = 200_000uL, width: UInt = 600u, height: UInt = 400u) =
        BlobRef(hash = ByteKey.of(seed), name = "p$seed.png", mime = "image/png", size = size, width = width, height = height)

    /** Words as a run between attachments arrives: parsed alone, their spaces in the source. */
    private fun text(said: String) = ProsePart.Text(
        Markdown(source = said, blocks = said.trim().takeIf { it.isNotEmpty() }?.let { listOf(ProseBlock.Paragraph(listOf(words(it)))) }.orEmpty()),
    )

    private fun image(blob: BlobRef) = ProsePart.Attachment(AttachmentView.Image(blob))

    @Test
    fun picturesWithWordsGoingOnAfterThemSitInTheLine() {
        val a = picture(1)
        val b = picture(2)
        val pieces = messagePieces(listOf(text("Compare "), image(a), text(" with "), image(b), text(" please.")))

        val words = pieces.single() as MessagePiece.Words
        assertEquals(
            listOf(WordsItem.Picture(a), WordsItem.Picture(b)),
            words.items.filterIsInstance<WordsItem.Picture>(),
        )
        // The spaces around each picture are kept from the words as written.
        val between = words.items.subList(words.items.indexOf(WordsItem.Picture(a)) + 1, words.items.indexOf(WordsItem.Picture(b)))
        assertEquals(" with ", between.joinToString("") { item ->
            when (item) {
                is WordsItem.Plain -> item.text
                is WordsItem.Runs -> item.runs.joinToString("") { it.text }
                else -> "?"
            }
        })
    }

    @Test
    fun aPictureEndingItsLineStandsOnItsOwn() {
        val a = picture(1)
        val b = picture(2)
        val pieces = messagePieces(listOf(text("The screens:\n"), image(a), image(b)))

        assertEquals(MessagePiece.Pictures(listOf(a, b)), pieces.last())
        assertEquals(2, pieces.size)
    }

    @Test
    fun aVideoStandsAsAPictureDoes() {
        val video = BlobRef(hash = ByteKey.of(4), name = "demo.mp4", mime = "video/mp4", size = 200_000uL)
        val pieces = messagePieces(listOf(text("Watch:\n"), ProsePart.Attachment(AttachmentView.Video(video))))

        assertEquals(MessagePiece.Pictures(listOf(video)), pieces.last())
    }

    @Test
    fun aPictureTooLargeToDrawIsAChipInTheLine() {
        val huge = picture(3, size = 17uL * 1024uL * 1024uL)
        val pieces = messagePieces(listOf(text("See "), image(huge)))

        val words = pieces.single() as MessagePiece.Words
        assertEquals(WordsItem.Chip(AttachmentView.Image(huge)), words.items.last())
    }

    @Test
    fun aPictureOfNoKnownSizeIsAChipInTheLine() {
        val torn = picture(3, width = 0u, height = 0u)
        val words = messagePieces(listOf(text("See "), image(torn))).single() as MessagePiece.Words
        assertEquals(WordsItem.Chip(AttachmentView.Image(torn)), words.items.last())
    }

    @Test
    fun aPasteStandsWhereItWasPasted() {
        val paste = AttachmentView.Text(name = "Pasted text", lines = 3u, text = "a\nb\nc")
        val pieces = messagePieces(listOf(text("Before\n"), ProsePart.Attachment(paste), text("\nafter")))

        assertEquals(3, pieces.size)
        assertEquals(MessagePiece.Paste("a\nb\nc"), pieces[1])
    }

    @Test
    fun aTerminalsOutputStandsWhereItWasSent() {
        val output = AttachmentView.Terminal(
            TerminalCard(
                name = "cargo-output.txt",
                command = "cargo test",
                exitCode = 101,
                durationMs = null,
                cwd = "",
                text = "FAILED",
                file = null,
                tail = emptyList(),
            ),
        )
        val pieces = messagePieces(listOf(text("Why "), ProsePart.Attachment(output), text(" does it fail?")))

        assertEquals(3, pieces.size)
        assertEquals(MessagePiece.Terminal(output), pieces[1])
        assertEquals("output in the message opens in its card", false, opensAttachment(output))
    }

    @Test
    fun aPasteShowsEightLinesAndSaysWhetherItLeftAnyOut() {
        val long = (1..12).joinToString("\n") { "line $it" }
        val (start, whole) = PasteCut.cut(long)
        assertEquals((1..8).joinToString("\n") { "line $it" }, start)
        assertEquals(false, whole)
        assertEquals("short" to true, PasteCut.cut("short\n"))
    }

    @Test
    fun eachParagraphOfAMessageIsABlockOfItsOwn() {
        val said = ProsePart.Text(
            Markdown(
                source = "First.\n\nSecond.",
                blocks = listOf(ProseBlock.Paragraph(listOf(words("First."))), ProseBlock.Paragraph(listOf(words("Second.")))),
            ),
        )
        val pieces = messagePieces(listOf(said))
        assertEquals(
            listOf(
                MessagePiece.Words(listOf(WordsItem.Runs(listOf(words("First."))))),
                MessagePiece.Words(listOf(WordsItem.Runs(listOf(words("Second."))))),
            ),
            pieces,
        )
    }

    @Test
    fun aBlankLineBesideAnAttachmentPartsParagraphsToo() {
        val a = picture(9, size = 17uL * 1024uL * 1024uL)
        val pieces = messagePieces(listOf(text("Before.\n\n"), image(a), text(" after.")))
        assertEquals(2, pieces.size)
        assertEquals(listOf(WordsItem.Runs(listOf(words("Before.")))), (pieces[0] as MessagePiece.Words).items)
        assertEquals(WordsItem.Chip(AttachmentView.Image(a)), (pieces[1] as MessagePiece.Words).items.first())
    }
}
