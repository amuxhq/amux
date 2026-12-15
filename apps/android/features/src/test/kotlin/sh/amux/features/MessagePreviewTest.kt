package sh.amux.features

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import sh.amux.testsupport.words
import sh.amux.uiformat.Markdown
import sh.amux.uiformat.ProseBlock
import sh.amux.uiformat.ProseItem
import sh.amux.uiformat.ProsePart
import sh.amux.words.OpenableLink

class MessagePreviewTest {
    private fun link(text: String, url: String = text) = words(text).copy(link = url)

    private fun message(vararg blocks: ProseBlock) =
        listOf(ProsePart.Text(Markdown(source = "", blocks = blocks.toList())))

    private val opened = mutableListOf<OpenableLink>()
    private val chat = ChatPreview(device = "desk", open = { opened += it })

    @Test
    fun aMessagesWebLinksAreFoundWhereverTheyAre() {
        val parts = message(
            ProseBlock.Paragraph(listOf(words("See "), link("the app", "http://myapp.test:3000/"), words("."))),
            ProseBlock.List(
                ordered = false,
                start = 1uL,
                depth = 0u,
                tight = true,
                items = listOf(ProseItem(task = null, blocks = listOf(ProseBlock.Paragraph(listOf(link("https://example.com/a")))))),
            ),
            ProseBlock.Paragraph(listOf(link("write", "mailto:ada@example.com"))),
        )
        assertEquals(
            listOf("http://myapp.test:3000/", "https://example.com/a"),
            MessagePreview.links(parts).map { it.link.url },
        )
    }

    @Test
    fun theWordsSelectedPickTheLinkTheyArePartOf() {
        val preview = MessagePreview(
            chat,
            MessagePreview.links(
                message(
                    ProseBlock.Paragraph(
                        listOf(link("http://myapp.test:3000/"), words(" and "), link("the docs", "https://docs.example.com/")),
                    ),
                ),
            ),
        )
        // A long press selects the word under the finger, part of a link.
        assertEquals("http://myapp.test:3000/", preview.linkFor("myapp.test")?.url)
        assertEquals("https://docs.example.com/", preview.linkFor("docs")?.url)
        assertNull(preview.linkFor("and"))
    }

    @Test
    fun aMessageWithOneLinkOpensItWhateverIsSelected() {
        val preview = MessagePreview(
            chat,
            MessagePreview.links(message(ProseBlock.Paragraph(listOf(words("Running at "), link("http://myapp.test:3000/"))))),
        )
        assertEquals("http://myapp.test:3000/", preview.linkFor("Running")?.url)
    }

    @Test
    fun aMessageWithNoWebLinkOffersNoPreview() {
        val actions = MessageActions.of(
            message(ProseBlock.Paragraph(listOf(words("No links here.")))),
            reply = null,
            copy = {},
            preview = chat,
        )
        assertNull(actions.preview)
    }
}
