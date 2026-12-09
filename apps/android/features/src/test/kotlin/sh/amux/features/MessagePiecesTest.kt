package sh.amux.features

import org.junit.Assert.assertEquals
import org.junit.Test
import sh.amux.testsupport.words
import sh.amux.uiview.AttachmentView
import sh.amux.uiview.Markdown
import sh.amux.uiview.ProseBlock
import sh.amux.uiview.ProsePart
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey

class MessagePiecesTest {
    private fun picture(seed: Int, size: ULong = 200_000uL) =
        BlobRef(hash = ByteKey.of(seed), name = "p$seed.png", mime = "image/png", size = size)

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
    fun aPictureTooLargeToDrawIsAChipInTheLine() {
        val huge = picture(3, size = 17uL * 1024uL * 1024uL)
        val pieces = messagePieces(listOf(text("See "), image(huge)))

        val words = pieces.single() as MessagePiece.Words
        assertEquals(WordsItem.Chip(AttachmentView.Image(huge)), words.items.last())
    }

    @Test
    fun aPasteStandsWhereItWasPasted() {
        val paste = AttachmentView.Text(name = "Pasted text", lines = 3u, text = "a\nb\nc")
        val pieces = messagePieces(listOf(text("Before\n"), ProsePart.Attachment(paste), text("\nafter")))

        assertEquals(3, pieces.size)
        assertEquals(MessagePiece.Paste("a\nb\nc"), pieces[1])
    }

    @Test
    fun aPasteShowsEightLinesAndSaysWhetherItLeftAnyOut() {
        val long = (1..12).joinToString("\n") { "line $it" }
        val (start, whole) = PasteCut.cut(long)
        assertEquals((1..8).joinToString("\n") { "line $it" }, start)
        assertEquals(false, whole)
        assertEquals("short" to true, PasteCut.cut("short\n"))
    }
}
