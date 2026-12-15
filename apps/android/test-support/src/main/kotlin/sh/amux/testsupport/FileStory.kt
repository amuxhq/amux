package sh.amux.testsupport

import sh.amux.appcore.FileBody
import sh.amux.uiformat.CodeScope
import sh.amux.appcore.FileCrumb
import sh.amux.uiformat.FileLink
import sh.amux.appcore.FileMarks
import sh.amux.appcore.LinesChanged
import sh.amux.appcore.MarkedLines
import sh.amux.appcore.FilePage
import sh.amux.uiformat.InlineRun
import sh.amux.uiformat.Markdown
import sh.amux.uiformat.ProseBlock
import sh.amux.uiformat.ProseItem

/** The files the storybook opens, as the shared view would hand them over. */
internal object FileStory {
    const val FOLDER = "/Users/ada/src/amux"

    val link = FileLink(path = "crates/link/src/lease.rs", line = 12u, lastLine = 14u)

    private val source = """
        //! How long a relay's lease on a link lasts.

        use std::time::{Duration, Instant};

        pub struct Lease {
            granted: Instant,
            lasts: Duration,
        }

        impl Lease {
            /// Whether the lease has run out at `now`, with the grace a phone coming back from sleep is given.
            pub fn lapsed(&self, now: Instant) -> bool {
                now.duration_since(self.granted) > self.lasts + GRACE
            }
        }

        const GRACE: Duration = Duration::from_secs(5);
    """.trimIndent() + "\n"

    val code = page("crates/link/src/lease.rs", FileBody.Text(source), source.length)
        .copy(
            line = 12u,
            lastLine = 14u,
            scopes = listOf(
                CodeScope(line = 10u, labels = listOf("impl Lease")),
                CodeScope(line = 11u, labels = listOf("impl Lease", "pub fn lapsed")),
                CodeScope(line = 15u, labels = listOf("impl Lease")),
                CodeScope(line = 16u, labels = emptyList()),
            ),
        )

    /** What the agent changed in it: a line added, and one gone from over the grace. */
    val marks = FileMarks(
        path = code.path,
        changed = LinesChanged(added = 2u, removed = 1u),
        lines = listOf(MarkedLines(start = 11u, count = 2u, removed = 0u), MarkedLines(start = 18u, count = 0u, removed = 1u)),
    )

    private val proseSource = """
        # Links

        A link carries every channel between two devices. The lease is in `src/lease.rs`, and
        [the wire format](../../docs/WIRE.md) says what crosses it.

        - A link with no lease is closed.
        - A lapsed lease keeps carrying a direct path.
    """.trimIndent() + "\n"

    private fun run(text: String, file: String? = null, code: Boolean = false) = InlineRun(
        text = text,
        strong = false,
        emphasis = false,
        strikethrough = false,
        code = code,
        file = file?.let { FileLink(path = it) },
    )

    private fun item(text: String) = ProseItem(task = null, blocks = listOf(ProseBlock.Paragraph(listOf(run(text)))))

    val prose = page(
        "crates/link/README.md",
        FileBody.Prose(
            Markdown(
                source = proseSource,
                blocks = listOf(
                    ProseBlock.Heading(level = 1u, text = listOf(run("Links"))),
                    ProseBlock.Paragraph(
                        listOf(
                            run("A link carries every channel between two devices. The lease is in "),
                            run("src/lease.rs", file = "src/lease.rs", code = true),
                            run(", and "),
                            run("the wire format", file = "../../docs/WIRE.md"),
                            run(" says what crosses it."),
                        ),
                    ),
                    ProseBlock.List(
                        ordered = false,
                        start = 1uL,
                        depth = 0u,
                        tight = true,
                        items = listOf(
                            item("A link with no lease is closed."),
                            item("A lapsed lease keeps carrying a direct path."),
                        ),
                    ),
                ),
            ),
        ),
        proseSource.length,
    )

    val archive = page("target/link-fixtures.zip", FileBody.Other, 4_404_019)

    fun picture(png: ByteArray) = page("docs/link-states.png", FileBody.Image("image/png", png), png.size)

    /** The folders from the repository to [path], as the page shows them. */
    fun crumbs(path: String): List<FileCrumb> {
        val parts = path.split('/').filter { it.isNotEmpty() }
        return listOf(FileCrumb("amux", FOLDER)) +
            parts.mapIndexed { index, name -> FileCrumb(name, "$FOLDER/" + parts.take(index + 1).joinToString("/")) }
    }

    private fun page(path: String, body: FileBody, size: Int) = FilePage(
        path = "$FOLDER/$path",
        name = path.substringAfterLast('/'),
        place = path,
        crumbs = crumbs(path),
        scopes = emptyList(),
        size = size.toULong(),
        cut = false,
        body = body,
    )
}
