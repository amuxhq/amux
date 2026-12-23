package sh.amux.features

import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.coerceIn
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxFonts
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.design.thumbTarget
import sh.amux.uiformat.AttachmentView
import sh.amux.uiformat.InlineRun
import sh.amux.uiformat.Markdown
import sh.amux.uiformat.ProseBlock
import sh.amux.uiformat.ProsePart
import sh.amux.wire.BlobRef
import sh.amux.words.ChatWords
import sh.amux.words.OpenableLink
import sh.amux.words.isVideo
import sh.amux.words.lines
import sh.amux.words.pictured

/** What a sent message is drawn as, top to bottom. */
@Immutable
internal sealed interface MessagePiece {
    /** Words with the attachments sent among them set in the line. */
    data class Words(val items: List<WordsItem>) : MessagePiece

    /** Markdown that stands as a block of its own: code, a list, a quote. */
    data class Block(val block: ProseBlock) : MessagePiece

    /** A long paste, where it was pasted. */
    data class Paste(val text: String) : MessagePiece

    /** A terminal's output, where it was put. */
    data class Terminal(val view: AttachmentView.Terminal) : MessagePiece

    /** Pictures that end their line, at a size to be seen, where they were put. */
    data class Pictures(val blobs: List<BlobRef>) : MessagePiece
}

/** One thing in a line of a sent message's words. */
@Immutable
internal sealed interface WordsItem {
    /** Spaces and line breaks as they were written, or between paragraphs. */
    data class Plain(val text: String) : WordsItem

    /** A paragraph's styled words. */
    data class Runs(val runs: List<InlineRun>) : WordsItem

    /** An attachment as a chip in the line. */
    data class Chip(val view: AttachmentView) : WordsItem

    /** A picture small enough to sit in the line. */
    data class Picture(val blob: BlobRef) : WordsItem
}

/**
 * Whether the picture or video [blob] holds is drawn at all, rather than
 * named in a chip: one too large to fetch unasked is not, nor a picture whose
 * size could not be read.
 */
internal fun drawsPicture(blob: BlobRef): Boolean =
    blob.size <= RowGridMetrics.THUMBNAIL_SIZE_LIMIT.toULong() &&
        (blob.isVideo || (blob.width > 0u && blob.height > 0u))

/**
 * How many times as wide as it is tall [blob] is drawn: a picture says so
 * before its bytes are here, a video once one of its [frame]s is.
 */
private fun aspect(blob: BlobRef, frame: ImageBitmap?): Float? = when {
    blob.width > 0u && blob.height > 0u -> blob.width.toFloat() / blob.height.toFloat()
    else -> frame?.let { it.width.toFloat() / it.height.coerceAtLeast(1) }
}

/**
 * A message's parts as it was written: its attachments stay where they were
 * put among the words.
 *
 * Each run of words between two attachments arrives parsed on its own, so
 * the spaces and line breaks at its ends, which markdown drops, are put back
 * from the words as written: a chip in the middle of a sentence stays in it.
 *
 * Pictures stand at their places too. Where words go on after one on the
 * same line, it is a thumbnail in the line, and so are the rest of the
 * message's, so a sentence about two of them reads on and neither is drawn
 * larger than the other. Otherwise each ends its line, drawn larger, and
 * pictures side by side share a row.
 */
internal fun messagePieces(parts: List<ProsePart>): List<MessagePiece> {
    fun drawn(part: ProsePart): BlobRef? =
        (part as? ProsePart.Attachment)?.v1?.pictured?.takeIf(::drawsPicture)

    val inLine = parts.indices.any { drawn(parts[it]) != null && goesOn(after = it, parts = parts, past = { p -> drawn(p) != null }) }
    val pieces = mutableListOf<MessagePiece>()
    var line = mutableListOf<WordsItem>()

    fun flush() {
        val trimmed = line.trimmed()
        if (trimmed.isNotEmpty()) pieces += MessagePiece.Words(trimmed)
        line = mutableListOf()
    }

    for (part in parts) {
        when (part) {
            is ProsePart.Attachment -> when (val view = part.v1) {
                is AttachmentView.Text -> {
                    flush()
                    pieces += MessagePiece.Paste(view.text)
                }
                is AttachmentView.Terminal -> {
                    flush()
                    pieces += MessagePiece.Terminal(view)
                }
                is AttachmentView.Image, is AttachmentView.Video -> {
                    val blob = drawn(part)
                    when {
                        blob == null -> line += WordsItem.Chip(view)
                        inLine -> line += WordsItem.Picture(blob)
                        else -> {
                            flush()
                            val last = pieces.lastOrNull()
                            if (last is MessagePiece.Pictures) {
                                pieces[pieces.lastIndex] = MessagePiece.Pictures(last.blobs + blob)
                            } else {
                                pieces += MessagePiece.Pictures(listOf(blob))
                            }
                        }
                    }
                }
                else -> line += WordsItem.Chip(view)
            }
            is ProsePart.Text -> {
                val (before, after) = part.v1.source.edges()
                // A blank line between the words and an attachment parts
                // paragraphs as one inside the words does.
                fun space(text: String) {
                    if (BlankLine.containsMatchIn(text)) flush() else line += WordsItem.Plain(text)
                }
                space(before)
                var paragraphBefore = false
                for (block in part.v1.blocks) {
                    if (block is ProseBlock.Paragraph) {
                        // Each paragraph is a block of its own, a gap from
                        // the one before, as in the agent's replies; the
                        // first goes on the line an attachment began.
                        if (paragraphBefore) flush()
                        line += WordsItem.Runs(block.text)
                        paragraphBefore = true
                    } else {
                        flush()
                        pieces += MessagePiece.Block(block)
                        paragraphBefore = false
                    }
                }
                space(after)
            }
        }
    }
    flush()
    return pieces
}

/** A line with nothing on it: where one paragraph ends and the next begins. */
private val BlankLine = Regex("\n[ \t]*\n")

/**
 * Whether words, or a chip, stand after the part at [after] on its own line,
 * going [past] the pictures beside it.
 */
private fun goesOn(after: Int, parts: List<ProsePart>, past: (ProsePart) -> Boolean): Boolean {
    for (part in parts.drop(after + 1)) {
        if (past(part)) continue
        when (part) {
            is ProsePart.Attachment -> return part.v1 !is AttachmentView.Text && part.v1 !is AttachmentView.Terminal
            is ProsePart.Text -> {
                val first = part.v1.source.firstOrNull { !it.isWhitespace() || it == '\n' } ?: continue
                return first != '\n'
            }
        }
    }
    return false
}

/** The spaces and line breaks the words start and end with; all of it once, when there is nothing else. */
private fun String.edges(): Pair<String, String> {
    val before = takeWhile(Char::isWhitespace)
    if (before.length == length) return before to ""
    return before to takeLastWhile(Char::isWhitespace)
}

/** The line without the spaces and line breaks around all of it. */
private fun List<WordsItem>.trimmed(): List<WordsItem> {
    val kept = filterNot { it is WordsItem.Plain && it.text.isEmpty() }.toMutableList()
    while (kept.isNotEmpty()) {
        val first = kept.first() as? WordsItem.Plain ?: break
        val left = first.text.trimStart()
        if (left.isEmpty()) kept.removeAt(0) else { kept[0] = WordsItem.Plain(left); break }
    }
    while (kept.isNotEmpty()) {
        val last = kept.last() as? WordsItem.Plain ?: break
        val left = last.text.trimEnd()
        if (left.isEmpty()) kept.removeAt(kept.lastIndex) else { kept[kept.lastIndex] = WordsItem.Plain(left); break }
    }
    // Words alone with nothing visible in them say nothing.
    val shows = kept.any { item ->
        when (item) {
            is WordsItem.Plain -> item.text.isNotBlank()
            is WordsItem.Runs -> item.runs.any { it.text.isNotBlank() }
            is WordsItem.Chip, is WordsItem.Picture -> true
        }
    }
    return if (shows) kept else emptyList()
}

/** A long paste shows this many lines, and no more of one long line than fills about as many, until it is opened. */
internal object PasteCut {
    const val LINES = 8
    const val CHARACTERS = 900

    /** The start of a paste, and whether anything was left out. */
    fun cut(text: String): Pair<String, Boolean> {
        val body = text.removeSuffix("\n")
        val first = body.split('\n').take(LINES).joinToString("\n")
        if (first.length > CHARACTERS) return (first.take(CHARACTERS) + "…") to false
        return first to (first.length == body.length)
    }
}

/**
 * A sent message's body: its words with chips and small pictures in the
 * line, its blocks, its pastes and its pictures, each where it was put.
 * A tap on a chip or a picture opens it; a review's chip opens its round.
 * [onToggleExpand] opens and closes the message's long pastes and terminal
 * output, which [expanded] says are open.
 */
@Composable
internal fun MessageBody(
    parts: List<ProsePart>,
    expanded: Boolean,
    imageBytes: (BlobRef) -> ByteArray?,
    onOpenAttachment: (AttachmentView) -> Unit,
    onOpenLink: (OpenableLink) -> Unit,
    onCopyCode: (String) -> Unit,
    onToggleExpand: (() -> Unit)?,
    modifier: Modifier = Modifier,
) {
    val pieces = remember(parts) { messagePieces(parts) }
    // Paragraphs and blocks a gap apart, as in a reply.
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(rememberProse().gap)) {
        for (piece in pieces) {
            when (piece) {
                is MessagePiece.Words -> MessageWords(
                    items = piece.items,
                    imageBytes = imageBytes,
                    onOpenAttachment = onOpenAttachment,
                    onOpenLink = onOpenLink,
                )
                is MessagePiece.Block -> MarkdownView(
                    markdown = remember(piece) { Markdown(source = "", blocks = listOf(piece.block)) },
                    inBubble = true,
                    onOpenLink = onOpenLink,
                    onCopyCode = onCopyCode,
                )
                is MessagePiece.Paste -> PasteView(text = piece.text, expanded = expanded, onToggle = onToggleExpand)
                is MessagePiece.Terminal -> TerminalCardView(
                    card = piece.view.v1,
                    expanded = expanded,
                    onOpen = if (opensAttachment(piece.view)) {
                        { onOpenAttachment(piece.view) }
                    } else {
                        onToggleExpand
                    },
                )
                is MessagePiece.Pictures -> MessagePictures(
                    blobs = piece.blobs,
                    imageBytes = imageBytes,
                    onOpenAttachment = onOpenAttachment,
                )
            }
        }
    }
}

/** What a tap on an attachment in a message does, when it does anything. */
internal fun opensAttachment(view: AttachmentView): Boolean = when (view) {
    is AttachmentView.Image, is AttachmentView.Video, is AttachmentView.File, is AttachmentView.SentReview -> true
    // Output short enough to travel in the message opens in its card.
    is AttachmentView.Terminal -> view.v1.file != null
    is AttachmentView.Text, is AttachmentView.Page, AttachmentView.Empty -> false
}

/** How tall a picture set in a line of words is drawn, and how narrow and wide it may be. */
private val InlinePictureHeight = 64.dp
private val InlinePictureWidths = 40.dp..140.dp

@Composable
private fun MessageWords(
    items: List<WordsItem>,
    imageBytes: (BlobRef) -> ByteArray?,
    onOpenAttachment: (AttachmentView) -> Unit,
    onOpenLink: (OpenableLink) -> Unit,
) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val density = LocalDensity.current
    val onOpenFile = LocalOpenFile.current
    val metrics = rememberChipMetrics(typography.body.lineHeight)
    val thumbPx = rememberPx(metrics.glyph)
    val picturePx = rememberPx(InlinePictureWidths.endInclusive)

    // A video's shape is known once a frame of it is decoded; until then it
    // keeps a square's room.
    val pictures = items.filterIsInstance<WordsItem.Picture>().associate { item ->
        item.blob.hash to rememberDecodedImage(key = item.blob.hash, maxPx = picturePx, revision = imageBytes) {
            imageBytes(item.blob)
        }
    }
    val chipThumbs = items.filterIsInstance<WordsItem.Chip>().mapNotNull { it.view.pictured }.associate { blob ->
        blob.hash to rememberDecodedImage(key = blob.hash, maxPx = thumbPx, revision = imageBytes, crop = true) {
            imageBytes(blob).takeIf { drawsPicture(blob) }
        }.bitmapOrNull
    }

    val (text, inline) = remember(items, colors, metrics, pictures, chipThumbs, onOpenFile, onOpenLink) {
        val inline = mutableMapOf<String, InlineTextContent>()
        val text = buildAnnotatedString {
            items.forEachIndexed { index, item ->
                when (item) {
                    is WordsItem.Plain -> append(item.text)
                    is WordsItem.Runs -> append(
                        buildInlineAnnotatedString(item.runs, colors, onOpenFile = onOpenFile, onOpenLink = onOpenLink),
                    )
                    is WordsItem.Chip -> {
                        val id = "chip$index"
                        val view = item.view
                        val width = metrics.width(view, removable = false)
                        inline[id] = InlineTextContent(
                            Placeholder(
                                width = with(density) { width.toSp() },
                                height = with(density) { metrics.height.toSp() },
                                placeholderVerticalAlign = PlaceholderVerticalAlign.TextCenter,
                            ),
                        ) {
                            InlineChip(
                                view = view,
                                metrics = metrics,
                                removable = false,
                                thumbnail = view.pictured?.hash?.let(chipThumbs::get),
                                modifier = Modifier.testTag(ChatRowTags.ATTACHMENT_CHIP),
                            )
                        }
                        opening(id = id, said = ChatWords.chip(view), open = if (opensAttachment(view)) {
                            { onOpenAttachment(view) }
                        } else {
                            null
                        })
                    }
                    is WordsItem.Picture -> {
                        val id = "picture$index"
                        val blob = item.blob
                        val width = aspect(blob, pictures[blob.hash]?.bitmapOrNull)?.let {
                            (InlinePictureHeight * it)
                                .coerceIn(InlinePictureWidths.start, InlinePictureWidths.endInclusive)
                        } ?: InlinePictureHeight
                        inline[id] = InlineTextContent(
                            Placeholder(
                                width = with(density) { width.toSp() },
                                height = with(density) { InlinePictureHeight.toSp() },
                                placeholderVerticalAlign = PlaceholderVerticalAlign.TextCenter,
                            ),
                        ) {
                            PictureFace(
                                image = pictures[blob.hash],
                                video = blob.isVideo,
                                crop = true,
                                modifier = Modifier.fillMaxSize().padding(vertical = 2.dp),
                            )
                        }
                        opening(id = id, said = blob.name, open = { onOpenAttachment(blob.view) })
                    }
                }
            }
        }
        text to inline
    }

    // A set line height holds every line to it, and a picture taller than
    // a line would spill over the lines around it; a line holding one takes
    // its height from what it holds instead.
    val style = if (pictures.isEmpty()) typography.body else typography.body.copy(lineHeight = TextUnit.Unspecified)
    MessageSelectionContainer {
        FileMarkedText(
            text = text,
            style = style,
            color = colors.ink,
            inlineContent = inline,
        )
    }
}

/**
 * Sets [id]'s room in the line, said and copied as "[name]", and opens it
 * on a tap, as a link in the words does.
 */
private fun AnnotatedString.Builder.opening(id: String, said: String, open: (() -> Unit)?) {
    val start = length
    appendInlineContent(id, "[$said]")
    if (open != null) {
        addLink(
            LinkAnnotation.Clickable(
                tag = id,
                styles = TextLinkStyles(style = SpanStyle()),
                linkInteractionListener = { open() },
            ),
            start,
            length,
        )
    }
}

/** The attachment a drawn picture or video came as. */
private val BlobRef.view: AttachmentView
    get() = if (isVideo) AttachmentView.Video(this) else AttachmentView.Image(this)

/**
 * A picture's bytes drawn, or the picture's mark while they are on their
 * way. A [video] has its play button on either, and its length in the corner
 * once it is known and there is room to read it.
 */
@Composable
private fun PictureFace(image: DecodedImage?, video: Boolean, crop: Boolean, modifier: Modifier = Modifier) {
    val bitmap = image?.bitmapOrNull
    val colors = AmuxTheme.colors
    val metrics = AmuxTheme.metrics
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(metrics.controlRadius))
            .background(colors.sunken),
        contentAlignment = Alignment.Center,
    ) {
        if (bitmap != null) {
            Image(
                bitmap = bitmap,
                contentDescription = null,
                contentScale = if (crop) ContentScale.Crop else ContentScale.Fit,
                modifier = Modifier.fillMaxSize(),
            )
        } else if (!video) {
            Icon(
                icon = AmuxIcon.Image,
                contentDescription = null,
                tint = colors.inkFaint,
                modifier = Modifier.size(20.dp),
            )
        }
        if (video) VideoMark(length = (image as? DecodedImage.Ready)?.length)
    }
}

/** Dark enough to show the white on any frame. */
private val VideoShade = Color.Black.copy(alpha = 0.55f)

/** The play button in the middle of a video's picture, and its [length] in the corner. */
@Composable
private fun VideoMark(length: String?) {
    BoxWithConstraints(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        val side = (minOf(maxWidth, maxHeight) * 0.36f).coerceIn(18.dp, 52.dp)
        Canvas(modifier = Modifier.size(side)) {
            drawCircle(VideoShade)
            // Its corners are round by the line drawn about it, and it sits
            // a little right of the middle, where its weight looks centred.
            val (wide, tall) = size.width * 0.28f to size.height * 0.34f
            val left = center.x - wide * 0.40f
            val arrow = Path().apply {
                moveTo(left, center.y - tall / 2)
                lineTo(left + wide, center.y)
                lineTo(left, center.y + tall / 2)
                close()
            }
            drawPath(arrow, Color.White)
            drawPath(arrow, Color.White, style = Stroke(width = size.width * 0.07f, join = StrokeJoin.Round))
        }
        if (length != null && maxWidth >= 80.dp && maxHeight >= 80.dp) {
            Text(
                text = length,
                style = AmuxTheme.typography.caption.copy(fontFeatureSettings = "tnum"),
                color = Color.White,
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(6.dp)
                    .background(VideoShade, CircleShape)
                    .padding(horizontal = 6.dp, vertical = 2.dp),
            )
        }
    }
}

/** One picture alone fits this box at its own shape; several share a row at one cropped size. */
private val OnePicture = 240.dp to 200.dp
private val SeveralPictures = 120.dp to 88.dp

/** Pictures that end their line: one at its own shape, several side by side, each opening on a tap. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MessagePictures(
    blobs: List<BlobRef>,
    imageBytes: (BlobRef) -> ByteArray?,
    onOpenAttachment: (AttachmentView) -> Unit,
) {
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(Space.xs),
        verticalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        for (blob in blobs) {
            PictureTile(
                blob = blob,
                alone = blobs.size == 1,
                imageBytes = imageBytes,
                onOpen = { onOpenAttachment(blob.view) },
            )
        }
    }
}

/**
 * One picture, a tap opening it: [alone] it keeps its own shape within a
 * box, beside others it is cropped to theirs.
 */
@Composable
internal fun PictureTile(
    blob: BlobRef,
    alone: Boolean,
    imageBytes: (BlobRef) -> ByteArray?,
    onOpen: () -> Unit,
    largest: Pair<Dp, Dp> = OnePicture,
) {
    val (maxWidth, maxHeight) = if (alone) largest else SeveralPictures
    val image = rememberDecodedImage(
        key = blob.hash,
        maxPx = rememberPx(maxOf(maxWidth, maxHeight)),
        revision = imageBytes,
        crop = !alone,
    ) { imageBytes(blob) }
    val aspect = aspect(blob, image.bitmapOrNull)
    val (width, height) = when {
        !alone -> maxWidth to maxHeight
        aspect == null -> (maxHeight * 0.8f) to (maxHeight * 0.6f)
        else -> {
            val byHeight = maxHeight * aspect
            if (byHeight <= maxWidth) byHeight.coerceAtLeast(48.dp) to maxHeight else maxWidth to (maxWidth / aspect).coerceAtLeast(48.dp)
        }
    }
    val openDescription =
        stringResource(if (blob.isVideo) R.string.chat_row_video_play_named else R.string.chat_row_image_open_named, blob.name)
    PictureFace(
        image = image,
        video = blob.isVideo,
        crop = !alone,
        modifier = Modifier
            .size(width = width, height = height)
            .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
            .clickable(role = Role.Button, onClick = onOpen)
            .semantics { contentDescription = openDescription }
            .testTag(ChatRowTags.IMAGE_THUMBNAIL),
    )
}

/**
 * A long paste in a sent message: its first lines in the code face, set
 * into the bubble, and a way to the rest when anything was left out.
 */
@Composable
private fun PasteView(text: String, expanded: Boolean, onToggle: (() -> Unit)?) {
    val colors = AmuxTheme.colors
    val typography = AmuxTheme.typography
    val metrics = AmuxTheme.metrics
    val (start, whole) = remember(text) { PasteCut.cut(text) }
    val shown = if (expanded) text.removeSuffix("\n") else start
    Surface(
        shape = RoundedCornerShape(metrics.controlRadius),
        color = colors.ground,
        border = BorderStroke(metrics.hairline, colors.hairline),
        modifier = Modifier.testTag(ChatRowTags.PASTE),
    ) {
        Column(modifier = Modifier.padding(horizontal = Space.m, vertical = Space.s)) {
            val face = typography.monoSmall.copy(fontFeatureSettings = AmuxFonts.MonoFeatures)
            MessageSelectionContainer {
                if (expanded || whole) {
                    Text(text = shown, style = face, color = colors.inkMuted)
                } else {
                    // Cut short, each line stands on one, so a log's long
                    // lines leave its preview as tall as any other.
                    Column {
                        for (line in shown.split('\n')) {
                            Text(text = line, style = face, color = colors.inkMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
            if (!whole && onToggle != null) {
                val count = remember(text) { lines(text) }
                val label = when {
                    expanded -> stringResource(R.string.chat_row_paste_show_less)
                    count > PasteCut.LINES -> stringResource(R.string.chat_row_paste_show_all, count)
                    else -> stringResource(R.string.chat_row_paste_show_all_short)
                }
                Box(
                    modifier = Modifier
                        .thumbTarget()
                        .clickable(role = Role.Button, onClick = onToggle)
                        .testTag(ChatRowTags.PASTE_TOGGLE),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    Text(text = label, style = typography.caption, color = colors.ink)
                }
            }
        }
    }
}
