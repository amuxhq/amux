package sh.amux.features

import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import sh.amux.design.AmuxColors
import sh.amux.design.AmuxFonts
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxTheme
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.edgeTarget
import sh.amux.uiview.FileLink
import sh.amux.uiview.InlineRun
import sh.amux.uiview.Markdown
import sh.amux.uiview.ProseBlock
import sh.amux.uiview.ProseItem
import sh.amux.uiview.TableAlign
import sh.amux.words.OpenableLink

/**
 * Local test tags for [MarkdownView] components.
 */
object MarkdownViewTags {
    const val ROOT: String = "markdown.root"
    const val CODE_BLOCK: String = "markdown.code"
    const val CODE_COPY: String = "markdown.code.copy"
    const val QUOTE: String = "markdown.quote"
    const val TABLE: String = "markdown.table"
    const val RULE: String = "markdown.rule"

    /** One list item's words, beside its marker. */
    fun item(depth: Int, index: Int): String = "markdown.item.$depth.$index"

    /** One list item's marker. */
    fun marker(depth: Int, index: Int): String = "markdown.marker.$depth.$index"
}

/**
 * Draws agent or prompt prose as the shared view layer parsed it: rows
 * arrive with their words already in blocks, so nothing here reads
 * markdown syntax.
 *
 * Draws headings (levels 1–6), paragraphs with inline styling, clickable
 * [OpenableLink]s and files that open through [LocalOpenFile], ordered, bulleted and task lists whose items hold blocks,
 * horizontally scrollable fenced code blocks with a copy action and diff line
 * colouring, quotes holding blocks, tables whose columns take their width
 * from what they hold, horizontal rules and Codex [workingNote] ink. Every
 * size and space is a proportion of the body size ([Prose]).
 *
 * A [streaming] reply draws nothing extra: the composer's activity line
 * already says the turn is working. TalkBack hears the reply as one stop
 * whose state says it is still streaming.
 */
@Composable
fun MarkdownView(
    markdown: Markdown,
    modifier: Modifier = Modifier,
    workingNote: Boolean = false,
    streaming: Boolean = false,
    title: String? = null,
    inBubble: Boolean = false,
    onOpenLink: (OpenableLink) -> Unit = {},
    onCopyCode: (String) -> Unit = {},
) {
    val colors = AmuxTheme.colors
    val prose = rememberProse()
    val widthModifier = if (inBubble) Modifier else Modifier.fillMaxWidth()
    val ink = if (workingNote) colors.inkMuted else colors.ink

    val streamingLabel = stringResource(R.string.markdown_streaming)
    Column(
        modifier = modifier
            .then(widthModifier)
            .then(
                when {
                    !streaming -> Modifier
                    // Nothing written yet: the reply is only its state, said
                    // as what the stop is.
                    markdown.blocks.isEmpty() && title.isNullOrEmpty() ->
                        Modifier.semantics { contentDescription = streamingLabel }
                    // While it streams, the reply is one stop that says so;
                    // its blocks part again into stops of their own once it
                    // is done.
                    else -> Modifier.semantics(mergeDescendants = true) { stateDescription = streamingLabel }
                },
            )
            .testTag(MarkdownViewTags.ROOT),
    ) {
        val titled = remember(title, markdown.blocks) {
            if (title.isNullOrEmpty()) {
                markdown.blocks
            } else {
                listOf(ProseBlock.Heading(level = 1u, text = listOf(plainRun(title)))) + markdown.blocks
            }
        }
        MarkdownBlocks(
            blocks = titled,
            gap = prose.gap,
            prose = prose,
            ink = ink,
            streaming = streaming,
            onOpenLink = onOpenLink,
            onCopyCode = onCopyCode,
        )
    }
}

/**
 * The measures prose is set in, each a proportion of the body size `B`
 * (docs/PROSE.md): sizes as multiples of it, spaces as multiples of the gap
 * between blocks, `G = 0.75 B`. Taken from the reader's body size, so a
 * larger text size opens the spaces with the words.
 */
@Immutable
internal class Prose(body: TextStyle, density: Density) {
    /** The body size as a length. */
    val b: Dp = with(density) { body.fontSize.toDp() }

    /** Between two blocks: paragraphs, lists, code, quotes, tables. */
    val gap: Dp = b * 0.75f

    /** Above a heading, so it reads with what it heads rather than what came before it. */
    val headingAbove: Dp = gap * 1.6f

    /** Under a heading. */
    val headingBelow: Dp = gap * 0.5f

    /** Above and below a rule. */
    val ruleSpace: Dp = gap * 1.5f

    /** Between the items of a list written without blank lines between them. */
    val tightItems: Dp = gap * 0.25f

    /** From a list's marker column to its items' words. */
    val markerGap: Dp = b * 0.45f

    /** From a quote's edge, its bar included, to its words. */
    val quoteInset: Dp = b * 0.85f

    /** Above and below a table row's words. */
    val cellPadding: Dp = gap * 0.5f

    /** Between two table columns. */
    val columnGap: Dp = b * 1.2f


    val body: TextStyle = body

    /** Code, inline or in a block: mono a step under the words. */
    val code: TextStyle = body.copy(
        fontFamily = AmuxFonts.Mono,
        fontFeatureSettings = AmuxFonts.MonoFeatures,
        fontSize = body.fontSize * CODE_SCALE,
        lineHeight = body.fontSize * CODE_SCALE * 1.45f,
    )

    /** A table's words, a step under the prose's so a row reads as one line of a ledger. */
    val table: TextStyle = body.copy(
        fontSize = body.fontSize * 0.93f,
        lineHeight = body.lineHeight * 0.93f,
        // Figures of one width, so a column of numbers lines up.
        fontFeatureSettings = "'tnum' 1",
    )

    /** A list's marker: numbers in figures of one width, so `9.` and `10.` end at one edge. */
    val marker: TextStyle = body.copy(fontFeatureSettings = "'tnum' 1")

    private val headings: List<TextStyle> = listOf(1.33f, 1.15f, 1.05f, 1f).mapIndexed { index, scale ->
        val size = body.fontSize * scale
        body.copy(
            fontWeight = FontWeight.SemiBold,
            fontSize = size,
            // At least the body's line, so a heading's lines are never tighter than its paragraph's.
            lineHeight = if (size.value * 1.3f > body.lineHeight.value) size * 1.3f else body.lineHeight,
            letterSpacing = when (index) {
                0 -> (-0.3).sp
                1 -> (-0.2).sp
                else -> body.letterSpacing
            },
            lineBreak = LineBreak.Heading,
        )
    }

    /** A heading's face: 1 to 4 step down to the body size; 5 and 6 share 4's. */
    fun heading(level: Int): TextStyle = headings[(level - 1).coerceIn(0, headings.lastIndex)]

    companion object {
        /** Code's size beside the words around it. */
        const val CODE_SCALE: Float = 0.87f
    }
}

/** The measures for the theme's body size. */
@Composable
internal fun rememberProse(): Prose {
    val body = AmuxTheme.typography.body
    val density = LocalDensity.current
    return remember(body, density) { Prose(body, density) }
}

/** [text] in no style: words amux writes itself, such as a plan's lifted title. */
internal fun plainRun(text: String): InlineRun =
    InlineRun(text = text, strong = false, emphasis = false, strikethrough = false, code = false)

/** The runs' words without their styling: what TalkBack says and a test reads. */
fun List<InlineRun>.plainText(): String = joinToString("") { it.text }

/**
 * Inline runs as a Compose [AnnotatedString] in amux's bundled faces, with
 * clickable [OpenableLink] annotations and, where [LocalOpenFile] opens
 * them, files; [FileMarkedText] draws it.
 */
@Composable
fun rememberInlineRuns(
    runs: List<InlineRun>,
    workingNote: Boolean = false,
    onOpenLink: (OpenableLink) -> Unit = {},
): AnnotatedString {
    val colors = AmuxTheme.colors
    return rememberAnnotated(runs, if (workingNote) colors.inkMuted else colors.ink, onOpenLink)
}

/**
 * Inline runs in their faces with nothing in them to open: words inside a
 * control, whose tap is the control's, or on a card that opens nothing.
 */
@Composable
internal fun rememberInlineWords(runs: List<InlineRun>, workingNote: Boolean = false): AnnotatedString {
    val colors = AmuxTheme.colors
    return remember(runs, colors, workingNote) {
        buildInlineAnnotatedString(runs.map { it.copy(link = null, file = null) }, colors, workingNote)
    }
}

/**
 * Converts inline runs into a Compose [AnnotatedString]. A link is
 * underlined and coloured only when the phone will open it, and a file
 * marked only with an [onOpenFile] to open it; any other target stays as its
 * words.
 */
fun buildInlineAnnotatedString(
    runs: List<InlineRun>,
    colors: AmuxColors,
    workingNote: Boolean = false,
    onOpenFile: ((FileLink) -> Unit)? = null,
    onOpenLink: (OpenableLink) -> Unit = {},
): AnnotatedString =
    annotatedRuns(runs, colors, if (workingNote) colors.inkMuted else colors.ink, onOpenLink, onOpenFile)

@Composable
private fun rememberAnnotated(
    runs: List<InlineRun>,
    ink: Color,
    onOpenLink: (OpenableLink) -> Unit,
    joined: Boolean = true,
): AnnotatedString {
    val colors = AmuxTheme.colors
    val onOpenFile = LocalOpenFile.current
    return remember(runs, colors, ink, onOpenLink, onOpenFile, joined) {
        annotatedRuns(runs, colors, ink, onOpenLink, onOpenFile, joined)
    }
}

private fun annotatedRuns(
    runs: List<InlineRun>,
    colors: AmuxColors,
    ink: Color,
    onOpenLink: (OpenableLink) -> Unit,
    onOpenFile: ((FileLink) -> Unit)?,
    /** Code held together ([unbroken]); without, it breaks where [unjoined] lets it. */
    joined: Boolean = true,
): AnnotatedString = buildAnnotatedString {
    for (run in runs) {
        val start = length
        append(
            when {
                !run.code -> run.text
                joined -> unbroken(run.text)
                else -> unjoined(unbroken(run.text))
            },
        )
        val end = length
        val link = run.link?.let(OpenableLink::parse)

        val decorations = mutableListOf<TextDecoration>()
        if (run.strikethrough) decorations.add(TextDecoration.LineThrough)
        if (link != null) decorations.add(TextDecoration.Underline)

        val spanStyle = SpanStyle(
            color = when {
                link != null -> colors.accent
                run.code -> if (ink == colors.inkMuted) colors.ink else colors.inkMuted
                else -> ink
            },
            // Inline code is mono text a step smaller than the words around
            // it, whose lowercase stands taller than theirs at one size,
            // muted, or in the reading ink where those words are muted
            // themselves. It has no box: a box butts against the letters
            // beside it and breaks into slabs where a span wraps. Its size
            // is the words' own times a share, so in a table's smaller
            // words it is smaller too.
            fontFamily = if (run.code) AmuxFonts.Mono else null,
            fontFeatureSettings = if (run.code) AmuxFonts.MonoFeatures else null,
            fontSize = if (run.code) InlineCodeSize else TextUnit.Unspecified,
            fontWeight = if (run.strong) FontWeight.SemiBold else null,
            fontStyle = if (run.emphasis) FontStyle.Italic else null,
            textDecoration = if (decorations.isEmpty()) null else TextDecoration.combine(decorations),
        )
        addStyle(spanStyle, start, end)

        if (link != null) {
            addLink(
                clickable = LinkAnnotation.Clickable(
                    tag = link.url,
                    styles = TextLinkStyles(
                        style = SpanStyle(
                            color = colors.accent,
                            textDecoration = TextDecoration.Underline,
                        ),
                    ),
                    linkInteractionListener = { onOpenLink(link) },
                ),
                start = start,
                end = end,
            )
        }
        val file = run.file
        if (file != null && onOpenFile != null) {
            markFile(start, end)
            addLink(
                clickable = LinkAnnotation.Clickable(
                    tag = file.path,
                    // Said as nothing, or Material draws it as a web address.
                    styles = TextLinkStyles(style = SpanStyle()),
                    linkInteractionListener = { onOpenFile(file) },
                ),
                start = start,
                end = end,
            )
        }
    }
}

/** Inline code's size beside the words around it: a step smaller. */
internal val InlineCodeSize: TextUnit = Prose.CODE_SCALE.em

/**
 * The longest inline code span whose spaces hold too: a short command reads
 * as one thing. A code span never breaks after a `$`, a `.` or a `{`, as the
 * text engine would; it may break after a `/`, where a path or an address
 * reads on, and a longer span at its spaces.
 */
internal const val UNBROKEN_CODE: Int = 24

/** U+2060, which keeps the characters either side of it on one line and draws nothing. */
internal const val WORD_JOINER: Char = '\u2060'

/**
 * A code span as drawn: a [WORD_JOINER] between each two of its characters,
 * so it breaks only after a `/` (not inside `//`) and, past [UNBROKEN_CODE]
 * characters, at its spaces. A copy takes the joiners out again
 * ([asWritten]).
 */
internal fun unbroken(code: String): String {
    val points = code.codePoints().toArray()
    if (points.size < 2) return code
    val long = points.size > UNBROKEN_CODE
    val space = ' '.code
    val slash = '/'.code
    return buildString(code.length * 2) {
        points.forEachIndexed { index, point ->
            appendCodePoint(point)
            val next = points.getOrNull(index + 1) ?: return@forEachIndexed
            if (point == slash && next != slash) return@forEachIndexed
            if (long && (point == space || next == space)) return@forEachIndexed
            append(WORD_JOINER)
        }
    }
}

/** What a code span let go in a narrow cell still holds to the character after it. */
private const val HELD_OPENERS: String = "\$([<{"

/** U+200B, a place a line may break that draws nothing. */
internal const val BREAK_HERE: Char = '\u200B'

/**
 * [drawn] code without the joiners that hold it together, for a table's
 * cell too narrow for its longest span: the span may break where the text
 * engine would, and after a `.` or a `:` too ([BREAK_HERE]), which it would
 * not, so `localhost:3000` breaks before its port rather than inside it.
 * Not inside `..` or `::`, and never after a `$` or an opening bracket,
 * which stays with what it opens.
 */
internal fun unjoined(drawn: String): String {
    if (drawn.indexOf(WORD_JOINER) < 0) return drawn
    return buildString(drawn.length) {
        drawn.forEachIndexed { index, char ->
            if (char != WORD_JOINER) {
                append(char)
                return@forEachIndexed
            }
            val before = drawn.getOrNull(index - 1)
            val after = drawn.getOrNull(index + 1)
            when {
                // A `$` or an opening bracket stays with what it opens.
                before != null && before in HELD_OPENERS -> append(WORD_JOINER)
                (before == '.' || before == ':') && after != before -> append(BREAK_HERE)
            }
        }
    }
}

/**
 * Text as it was written: the joiners that hold code spans together and the
 * breaks [unjoined] put in taken out. What a copy and a reply's quote take.
 */
fun asWritten(drawn: String): String =
    if (drawn.indexOf(WORD_JOINER) < 0 && drawn.indexOf(BREAK_HERE) < 0) {
        drawn
    } else {
        drawn.replace(WORD_JOINER.toString(), "").replace(BREAK_HERE.toString(), "")
    }

/**
 * Blocks one under another, [gap] apart: a heading has more room above it
 * than below it, so it reads with what it heads; a rule stands further
 * apart; and the first block has nothing above it.
 */
@Composable
private fun ColumnScope.MarkdownBlocks(
    blocks: List<ProseBlock>,
    gap: Dp,
    prose: Prose,
    ink: Color,
    streaming: Boolean,
    onOpenLink: (OpenableLink) -> Unit,
    onCopyCode: (String) -> Unit,
) {
    blocks.forEachIndexed { index, block ->
        if (index > 0) {
            Spacer(modifier = Modifier.height(spacing(blocks[index - 1], block, gap, prose)))
        }
        MarkdownBlockView(
            block = block,
            prose = prose,
            ink = ink,
            streaming = streaming,
            onOpenLink = onOpenLink,
            onCopyCode = onCopyCode,
        )
    }
}

/** The space between [above] and [below], blocks otherwise [gap] apart. */
internal fun spacing(above: ProseBlock, below: ProseBlock, gap: Dp, prose: Prose): Dp = when {
    above is ProseBlock.Rule || below is ProseBlock.Rule -> prose.ruleSpace
    below is ProseBlock.Heading -> prose.headingAbove
    above is ProseBlock.Heading -> prose.headingBelow
    else -> gap
}

@Composable
private fun MarkdownBlockView(
    block: ProseBlock,
    prose: Prose,
    ink: Color,
    streaming: Boolean,
    onOpenLink: (OpenableLink) -> Unit,
    onCopyCode: (String) -> Unit,
) {
    when (block) {
        is ProseBlock.Heading -> MarkdownHeadingBlock(
            level = block.level.toInt(),
            text = block.text,
            prose = prose,
            ink = ink,
            onOpenLink = onOpenLink,
        )
        is ProseBlock.Paragraph -> MarkdownParagraphBlock(
            text = block.text,
            prose = prose,
            ink = ink,
            onOpenLink = onOpenLink,
        )
        is ProseBlock.List -> MarkdownListBlockView(
            list = block,
            prose = prose,
            ink = ink,
            streaming = streaming,
            onOpenLink = onOpenLink,
            onCopyCode = onCopyCode,
        )
        is ProseBlock.Code -> MarkdownCodeBlockView(
            language = block.language,
            text = block.code,
            prose = prose,
            onCopyCode = onCopyCode,
            // Only a fence the text ends inside is still being written; every
            // other block of a streaming reply is finished.
            streaming = streaming && !block.closed,
        )
        is ProseBlock.Quote -> MarkdownQuoteBlockView(
            blocks = block.blocks,
            prose = prose,
            streaming = streaming,
            onOpenLink = onOpenLink,
            onCopyCode = onCopyCode,
        )
        is ProseBlock.Table -> MarkdownTableBlockView(
            alignments = block.alignments,
            header = block.header,
            rows = block.rows,
            prose = prose,
            onOpenLink = onOpenLink,
        )
        ProseBlock.Rule -> AmuxHairline(
            modifier = Modifier
                .fillMaxWidth()
                .testTag(MarkdownViewTags.RULE),
        )
    }
}

/**
 * A heading: semibold, stepping down from `1.33 B` at level 1 to the body
 * size at 4. Levels 5 and 6 are rare enough to share one look, 4's in the
 * secondary ink.
 */
@Composable
private fun MarkdownHeadingBlock(
    level: Int,
    text: List<InlineRun>,
    prose: Prose,
    ink: Color,
    onOpenLink: (OpenableLink) -> Unit,
) {
    val colors = AmuxTheme.colors
    val headingInk = if (level >= 5 && ink == colors.ink) colors.inkMuted else ink
    val annotated = rememberAnnotated(text, headingInk, onOpenLink)
    FileMarkedText(
        text = annotated,
        style = prose.heading(level),
        color = headingInk,
        modifier = Modifier.semantics { heading() },
    )
}

@Composable
private fun MarkdownParagraphBlock(
    text: List<InlineRun>,
    prose: Prose,
    ink: Color,
    onOpenLink: (OpenableLink) -> Unit,
    modifier: Modifier = Modifier,
) {
    val annotated = rememberAnnotated(text, ink, onOpenLink)
    MessageSelectionContainer(modifier = modifier) {
        FileMarkedText(
            text = annotated,
            style = prose.body,
            color = ink,
        )
    }
}

/**
 * A list: each item's marker sits in a column as wide as the list's widest
 * marker, numbers right-aligned in it (`9.` over `10.`), so every item's
 * words start at one edge, and on the baseline of the item's first line.
 * A list written without blank lines between its items keeps them close;
 * one written with them parts them as paragraphs are parted, and the blocks
 * inside an item the same.
 */
@Composable
private fun MarkdownListBlockView(
    list: ProseBlock.List,
    prose: Prose,
    ink: Color,
    streaming: Boolean,
    onOpenLink: (OpenableLink) -> Unit,
    onCopyCode: (String) -> Unit,
) {
    val colors = AmuxTheme.colors
    val ordered = list.ordered
    val start = list.start.toLong()
    val depth = list.depth.toInt()
    val items = list.items
    val markers = remember(ordered, start, items) {
        items.mapIndexed { index, item ->
            when (item.task) {
                true -> "✓"
                false -> "○"
                null -> if (ordered) "${start + index}." else "•"
            }
        }
    }
    // A task's glyph says nothing spoken, so it is read as words.
    val doneLabel = stringResource(R.string.markdown_task_done)
    val openLabel = stringResource(R.string.markdown_task_not_done)
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val column = remember(markers, prose, density) {
        with(density) {
            markers.maxOfOrNull { measurer.measure(it, style = prose.marker).size.width }?.toDp() ?: 0.dp
        }
    }
    val itemGap = if (list.tight) prose.tightItems else prose.gap
    Column {
        items.forEachIndexed { index, item ->
            if (index > 0) Spacer(modifier = Modifier.height(itemGap))
            // A task that is done recedes, as its marker does.
            val done = item.task == true
            val itemInk = if (done) colors.inkFaint else ink
            Row {
                Text(
                    text = markers[index],
                    style = prose.marker,
                    color = if (done) colors.inkFaint else colors.inkMuted,
                    textAlign = TextAlign.End,
                    modifier = Modifier
                        .alignByBaseline()
                        .width(column)
                        .testTag(MarkdownViewTags.marker(depth, index))
                        .then(
                            when (item.task) {
                                true -> Modifier.semantics { contentDescription = doneLabel }
                                false -> Modifier.semantics { contentDescription = openLabel }
                                null -> Modifier
                            },
                        ),
                )
                Spacer(modifier = Modifier.width(prose.markerGap))
                Column(
                    modifier = Modifier
                        .alignByBaseline()
                        .weight(1f, fill = false)
                        .testTag(MarkdownViewTags.item(depth, index)),
                ) {
                    MarkdownBlocks(
                        blocks = item.blocks,
                        gap = itemGap,
                        prose = prose,
                        ink = itemInk,
                        streaming = streaming,
                        onOpenLink = onOpenLink,
                        onCopyCode = onCopyCode,
                    )
                }
            }
        }
    }
}

/**
 * A code block's language line, when it names one: tall enough that the copy
 * control's target, centred on it, stays clear of the target of a one-line
 * block a gap above.
 */
private val CodeHeaderHeight = 36.dp

/** The copy control's room on the well, which its 48 dp target spills past. */
private val CopyControl = 24.dp

/** From the copy control to the well's right edge. */
private val CopyInset = Space.s

/** How far a long first line fades out before the copy control. */
private val CopyFade = 20.dp

/**
 * A fenced block on the well: mono at `0.87 B`, unwrapped, scrolling
 * sideways. A block that names its language has a line saying so, with the
 * copy control on it; one that names none has only the control, floating at
 * the well's top-right corner on the first line, which fades out under it
 * where it is long enough to reach it, rather than the well growing a row
 * for it.
 */
@Suppress("DEPRECATION")
@Composable
private fun MarkdownCodeBlockView(
    language: String,
    text: String,
    prose: Prose,
    onCopyCode: (String) -> Unit,
    /** The block still being written: the open fence of text still arriving. */
    streaming: Boolean = false,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val metrics = AmuxTheme.metrics
    val clipboard = LocalClipboardManager.current
    var copied by remember(text) { mutableStateOf(false) }

    LaunchedEffect(copied) {
        if (copied) {
            delay(1500)
            copied = false
        }
    }

    val isDiff = remember(language) { language.equals("diff", ignoreCase = true) }
    val copyLabel = stringResource(if (copied) R.string.markdown_code_copied else R.string.markdown_copy_code)
    val shape = RoundedCornerShape(metrics.controlRadius)
    val named = language.isNotEmpty()
    val codePadding = Space.s + Space.xxs

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(MarkdownViewTags.CODE_BLOCK),
    ) {
        Surface(
            modifier = Modifier.fillMaxWidth(),
            shape = shape,
            color = colors.sunken,
            contentColor = colors.ink,
            border = BorderStroke(metrics.hairline, colors.hairline),
        ) {
            Column(modifier = Modifier.fillMaxWidth()) {
                if (named) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(CodeHeaderHeight)
                            .padding(start = Space.m, end = CopyControl + CopyInset + Space.s),
                        contentAlignment = Alignment.CenterStart,
                    ) {
                        Text(
                            text = language,
                            style = typography.sectionTitle,
                            color = colors.inkFaint,
                            maxLines = 1,
                        )
                    }
                    AmuxHairline(color = colors.hairline.copy(alpha = 0.6f))
                }
                MessageSelectionContainer {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .horizontalScroll(rememberScrollState())
                            .padding(horizontal = Space.m, vertical = codePadding),
                    ) {
                        if (isDiff) {
                            DiffCodeLines(text = text, style = prose.code)
                        } else {
                            // Drawn plain at once, then in the colours of its
                            // tokens as the shared view answers.
                            val answer = rememberHighlighted(
                                CodeHighlighting.Request.Block(code = text, info = language, streaming = streaming),
                            )
                            val coloured = remember(text, answer, colors) {
                                answer?.let { colors.codeText(it.runsFor(codeLines(text))) }
                            }
                            Text(
                                text = coloured ?: AnnotatedString(text),
                                style = prose.code,
                                color = colors.ink,
                                softWrap = false,
                            )
                        }
                    }
                }
            }
        }
        // On the language line's middle, or on the first code line's.
        val density = LocalDensity.current
        val line = with(density) { prose.code.lineHeight.toDp() }
        val middle = if (named) CodeHeaderHeight / 2 else codePadding + line / 2
        val ground = colors.sunken
        Box(
            modifier = Modifier
                .align(Alignment.TopEnd)
                .padding(top = middle - CopyControl / 2, end = CopyInset)
                .then(
                    if (named) {
                        Modifier
                    } else {
                        // Over a first line long enough to reach it, the code
                        // fades into the well's colour under the control
                        // rather than running into the glyph.
                        Modifier.drawBehind {
                            val fade = CopyFade.toPx()
                            // Short of the well's edge, clear of its border where the corner curves.
                            val right = size.width + CopyInset.toPx() - Space.xxs.toPx()
                            drawRect(
                                brush = Brush.horizontalGradient(
                                    0f to ground.copy(alpha = 0f),
                                    1f to ground,
                                    startX = -fade,
                                    endX = 0f,
                                ),
                                topLeft = Offset(-fade, 0f),
                                size = Size(fade, size.height),
                            )
                            drawRect(color = ground, topLeft = Offset.Zero, size = Size(right, size.height))
                        }
                    },
                )
                .edgeTarget(CopyControl)
                .clickable(role = Role.Button) {
                    clipboard.setText(AnnotatedString(text))
                    copied = true
                    onCopyCode(text)
                }
                .semantics { contentDescription = copyLabel }
                .testTag(MarkdownViewTags.CODE_COPY),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                icon = if (copied) AmuxIcon.Check else AmuxIcon.Copy,
                contentDescription = null,
                tint = if (copied) colors.added else colors.inkMuted,
                modifier = Modifier.size(IconSize.Inline),
            )
        }
    }
}

@Composable
private fun DiffCodeLines(text: String, style: TextStyle) {
    val colors = AmuxTheme.colors
    val lines = remember(text) { text.split('\n') }

    Column(modifier = Modifier.width(IntrinsicSize.Max)) {
        lines.forEach { line ->
            val isAdded = line.startsWith("+") && !line.startsWith("+++")
            val isRemoved = line.startsWith("-") && !line.startsWith("---")
            val isHunk = line.startsWith("@@")
            val lineColor = when {
                isAdded -> colors.added
                isRemoved -> colors.removed
                isHunk -> colors.inkFaint
                else -> colors.ink
            }
            val lineBackground = when {
                isAdded -> colors.added.copy(alpha = 0.10f)
                isRemoved -> colors.removed.copy(alpha = 0.10f)
                else -> Color.Transparent
            }
            Text(
                text = line,
                style = style,
                color = lineColor,
                softWrap = false,
                modifier = Modifier
                    .fillMaxWidth()
                    .background(lineBackground)
                    .padding(horizontal = Space.xs),
            )
        }
    }
}

/** A quote's bar. */
private val QuoteBar = 3.dp

/** A quote: its blocks in the secondary ink, `0.85 B` in from a bar, a gap apart as outside it. */
@Composable
private fun MarkdownQuoteBlockView(
    blocks: List<ProseBlock>,
    prose: Prose,
    streaming: Boolean,
    onOpenLink: (OpenableLink) -> Unit,
    onCopyCode: (String) -> Unit,
) {
    val colors = AmuxTheme.colors
    val bar = colors.inkFaint.copy(alpha = 0.45f)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .drawBehind {
                val width = QuoteBar.toPx()
                drawRoundRect(
                    color = bar,
                    topLeft = Offset.Zero,
                    size = Size(width, size.height),
                    cornerRadius = CornerRadius(width / 2, width / 2),
                )
            }
            .padding(start = prose.quoteInset)
            .testTag(MarkdownViewTags.QUOTE),
    ) {
        MarkdownBlocks(
            blocks = blocks,
            gap = prose.gap,
            prose = prose,
            ink = colors.inkMuted,
            streaming = streaming,
            onOpenLink = onOpenLink,
            onCopyCode = onCopyCode,
        )
    }
}

/**
 * A table, open on the page: no box and no ground, the header over a rule
 * in the line colour and the rows parted by fainter hairlines, its first
 * column on the prose's left edge. Its words are set a step under the
 * prose's, the header's semibold in full ink.
 *
 * Its columns take their width from what they hold ([tableColumns]); one
 * whose narrowest layout is wider than the page scrolls sideways rather
 * than breaking words.
 */
@Composable
private fun MarkdownTableBlockView(
    alignments: List<TableAlign>,
    header: List<List<InlineRun>>,
    rows: List<List<List<InlineRun>>>,
    prose: Prose,
    onOpenLink: (OpenableLink) -> Unit,
) {
    val colors = AmuxTheme.colors
    val metrics = AmuxTheme.metrics
    val columns = maxOf(header.size, rows.maxOfOrNull { it.size } ?: 0)
    if (columns == 0) return
    val all = remember(header, rows, columns) {
        (listOf(header) + rows).map { row -> List(columns) { row.getOrNull(it).orEmpty() } }
    }
    val lines = remember { TableLines() }
    val headerRule = colors.hairline
    val rowRule = colors.hairline.copy(alpha = 0.5f)
    val headerStyle = remember(prose) { prose.table.copy(fontWeight = FontWeight.SemiBold) }
    val texts = all.mapIndexed { rowIndex, row ->
        row.map { cell -> rememberAnnotated(cell, colors.ink, onOpenLink) to (if (rowIndex == 0) headerStyle else prose.table) }
    }
    // Each cell's longest word, measured here rather than asked of the
    // text's intrinsic width, whose word breaks need not be the ones its
    // layout keeps (a code span is held together but after a `/`).
    val measurer = rememberTextMeasurer()
    val words = remember(texts, measurer) {
        texts.map { row -> row.map { (text, style) -> longestWord(text, style, measurer) } }
    }
    val least = remember(words) { IntArray(columns) { column -> words.maxOf { it[column] } } }
    // The cells whose held code is wider than the column they were given,
    // by row-major index: drawn without the joiners, so the text engine
    // breaks their code where it would (`localhost:` | `3000`) rather than
    // at any character. Decided by the layout, which knows the columns.
    var loose by remember(texts) { mutableStateOf(emptySet<Int>()) }

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
            .testTag(MarkdownViewTags.TABLE),
        // The page's width reaches the table as the least it may be.
        propagateMinConstraints = true,
    ) {
        MessageSelectionContainer {
            Layout(
                modifier = Modifier.drawBehind {
                    val hairline = metrics.hairline.toPx()
                    lines.rules.forEachIndexed { index, y ->
                        drawRect(
                            color = if (index == 0) headerRule else rowRule,
                            topLeft = Offset(0f, y - hairline / 2),
                            size = Size(lines.width.toFloat(), hairline),
                        )
                    }
                },
                content = {
                    texts.forEachIndexed { rowIndex, row ->
                        row.forEachIndexed { index, (text, style) ->
                            val unjoined = rememberAnnotated(all[rowIndex][index], colors.ink, onOpenLink, joined = false)
                            FileMarkedText(
                                text = if (rowIndex * columns + index in loose) unjoined else text,
                                style = style,
                                color = colors.ink,
                                textAlign = when (alignments.getOrNull(index)) {
                                    TableAlign.RIGHT -> TextAlign.End
                                    TableAlign.CENTER -> TextAlign.Center
                                    else -> TextAlign.Start
                                },
                            )
                        }
                    }
                },
            ) { measurables, constraints ->
                val gap = prose.columnGap.roundToPx()
                val padding = prose.cellPadding.roundToPx()
                // A sideways scroll measures with no right edge; the room on
                // the page is the width it still asks to be at least.
                val room = if (constraints.hasBoundedWidth) constraints.maxWidth else constraints.minWidth
                val most = least.copyOf()
                measurables.forEachIndexed { index, cell ->
                    val column = index % columns
                    most[column] = maxOf(most[column], cell.maxIntrinsicWidth(Constraints.Infinity))
                }
                val widths = tableColumns(least, most, room = room, gap = gap, narrowest = NarrowestColumn.roundToPx())
                val narrow = measurables.indices.filter { words[it / columns][it % columns] > widths[it % columns] }.toSet()
                if (narrow != loose) loose = narrow
                val placeables = measurables.mapIndexed { index, cell ->
                    cell.measure(Constraints.fixedWidth(widths[index % columns]))
                }
                val rowCount = measurables.size / columns
                val heights = IntArray(rowCount) { row ->
                    (0 until columns).maxOf { placeables[row * columns + it].height } + padding * 2
                }
                val width = widths.sum() + gap * (columns - 1)
                val height = heights.sum()
                lines.width = width
                lines.rules = (0 until rowCount - 1).runningFold(0) { y, row -> y + heights[row] }.drop(1).map(Int::toFloat)
                layout(maxOf(width, constraints.minWidth), height) {
                    var y = 0
                    for (row in 0 until rowCount) {
                        var x = 0
                        for (column in 0 until columns) {
                            placeables[row * columns + column].place(x, y + padding)
                            x += widths[column] + gap
                        }
                        y += heights[row]
                    }
                }
            }
        }
    }
}

/**
 * The widest word of [text] in [style]: a run a line keeps whole, ended by a
 * space or by the break a code span allows after a `/` ([unbroken]).
 */
private fun longestWord(text: AnnotatedString, style: TextStyle, measurer: TextMeasurer): Int {
    val plain = text.text
    var widest = 0
    fun measure(start: Int, end: Int) {
        if (end <= start) return
        val width = measurer.measure(text.subSequence(start, end), style, softWrap = false, maxLines = 1).size.width
        widest = maxOf(widest, width)
    }
    var start = 0
    for (index in plain.indices) {
        val char = plain[index]
        when {
            char.isWhitespace() -> {
                measure(start, index)
                start = index + 1
            }
            char == '/' && plain.getOrNull(index + 1).let { it != null && it != '/' && it != WORD_JOINER } -> {
                measure(start, index + 1)
                start = index + 1
            }
        }
    }
    measure(start, plain.length)
    return widest
}

/** Where a table's rules fall, from its last layout, for drawing. */
private class TableLines {
    var width: Int = 0
    var rules: List<Float> = emptyList()
}

/** The least a column's cap on its longest word comes to, however many columns share the page. */
private val NarrowestColumn = 48.dp

/**
 * Each column's width in [room], [gap] apart: [least] is its longest word,
 * [most] its words on one line. When every column fits on one line, each
 * takes that. Otherwise a word longer than a good part of the room breaks
 * inside itself rather than pushing the table off the page: each column's
 * longest word counts for at most the larger of [narrowest] and the smaller
 * of 0.4 of the room and an even share of it, so one long address cannot
 * starve the column of words beside it. If even those do not fit, the
 * table is that wide and scrolls. Otherwise every column is as wide as one
 * level, never under its longest word nor over its words on one line: a
 * narrow column takes all it needs, and the wide ones share what it leaves
 * evenly.
 */
internal fun tableColumns(least: IntArray, most: IntArray, room: Int, gap: Int, narrowest: Int = 0): IntArray {
    val count = least.size
    if (count == 0) return IntArray(0)
    val gaps = gap * (count - 1)
    val wanted = IntArray(count) { maxOf(most[it], least[it]) }
    if (wanted.sum() + gaps <= room) return wanted
    val cap = maxOf(narrowest.toDouble(), minOf(room * 0.4, room.toDouble() / count))
    val capped = DoubleArray(count) { minOf(least[it].toDouble(), cap) }
    if (capped.sum() + gaps >= room) return IntArray(count) { kotlin.math.ceil(capped[it]).toInt() }
    val space = (room - gaps).toDouble()
    fun at(level: Double, column: Int) = minOf(maxOf(level, capped[column]), maxOf(capped[column], wanted[column].toDouble()))
    fun width(level: Double) = (0 until count).sumOf { at(level, it) }
    var low = 0.0
    var high = maxOf(wanted.max().toDouble(), space)
    repeat(40) {
        val mid = (low + high) / 2
        if (width(mid) > space) high = mid else low = mid
    }
    // The search ends a hair under the level; don't floor that to a pixel less.
    return IntArray(count) { kotlin.math.floor(at(low, it) + 0.01).toInt() }
}
