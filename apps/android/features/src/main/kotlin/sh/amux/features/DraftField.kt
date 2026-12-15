package sh.amux.features

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldBuffer
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.delete
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt
import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.DraftPart
import sh.amux.design.AmuxTheme
import sh.amux.wire.ByteKey
import sh.amux.words.ChatNotices
import sh.amux.words.ChatWords
import sh.amux.words.pictured
import sh.amux.uiformat.AttachmentView
import sh.amux.words.view

/**
 * The composer's message as its field holds it: the words as typed, and
 * each attachment as one character of its own where it was put among them.
 *
 * Each attachment's character is drawn as a chip the width the character
 * keeps clear, so the words around it flow on either side, and a deletion,
 * a cut or an undo moves it, takes it, or brings it back exactly as it
 * would a letter. The characters come from Unicode's private use area, which
 * no keyboard types. Icon fonts draw from that area too (the symbols a
 * terminal's prompt shows, pasted from it), so only a character this field
 * gave an attachment is a chip: any other is a character like the rest, and
 * a new chip is given one the text does not hold. A character is never
 * given to another attachment, so an undo long after a removal brings the
 * same attachment back.
 *
 * The field owns its text, so typing is drawn at once and never waits on the
 * chat model. Each change the field makes (typing, pasting, undoing,
 * removing a chip) goes to the model as a [Draft] and is counted. The model
 * answers with its draft and how many changes it has taken; an answer that
 * has not caught up with the field is ignored, the answer to its latest
 * change being on its way. One that has caught up is the truth: when it
 * differs, the model rewrote the draft (an attachment picked, a command
 * inserted, a sent message cleared, a kept draft or dictation come back),
 * and the field takes it, keeping the caret as far from the end as it was,
 * so a file picked at the caret leaves the caret after it.
 */
/**
 * A field whose text holds attachments, each as one character of its own
 * that [DraftTextField] draws as a chip.
 */
internal interface ChipField {
    val state: TextFieldState
    val typing: InputTransformation?

    /** Whether [c] stands for an attachment here, rather than for itself. */
    fun isMark(c: Char): Boolean

    /** What the attachment [c] stands for is, to draw. */
    fun viewAt(c: Char): AttachmentView?

    /** Takes out the attachment whose character is at [index], as a deletion would. */
    fun remove(index: Int)
}

@Stable
internal class DraftField(
    initial: Draft,
    handedEdits: Int,
    private val pastesAsAttachment: (String) -> Boolean,
) : ChipField {
    private val held = mutableMapOf<Char, DraftAttachment>()
    private var next = FIRST_MARK

    override fun isMark(c: Char): Boolean = c in held

    override fun viewAt(c: Char): AttachmentView? = held[c]?.view

    /** The text last handed to the model or taken from it. */
    private var settled: String

    /** Changes handed to the model, counted from the model's own count. */
    private var handed: Int = handedEdits

    private var made: TextFieldState? = null

    override val state: TextFieldState
        get() = made!!

    init {
        settled = encode(initial)
        made = TextFieldState(initialText = settled, initialSelection = TextRange(settled.length))
    }

    /** What the field holds, read as a draft. */
    fun draft(text: CharSequence = state.text): Draft {
        val parts = mutableListOf<DraftPart>()
        val words = StringBuilder()
        for (c in text) {
            val attachment = held[c]
            if (attachment == null) {
                words.append(c)
                continue
            }
            if (words.isNotEmpty()) {
                parts += DraftPart.Text(words.toString())
                words.clear()
            }
            parts += DraftPart.Attachment(attachment)
        }
        if (words.isNotEmpty()) parts += DraftPart.Text(words.toString())
        return Draft(parts = parts)
    }

    /** [draft] as the field's text, each attachment keeping the character it has where it can. */
    fun encode(draft: Draft): String {
        // Words that hold a character given to an attachment, as a draft
        // kept from elsewhere can, have it as itself: it stops standing for
        // the attachment, which takes another.
        for (part in draft.parts) {
            if (part is DraftPart.Text) part.v1.forEach { held.remove(it) }
        }
        val words = draft.parts.joinToString("") { (it as? DraftPart.Text)?.v1.orEmpty() }
        val present = settledMarks()
        val used = mutableSetOf<Char>()
        return buildString {
            for (part in draft.parts) {
                when (part) {
                    is DraftPart.Text -> append(part.v1)
                    is DraftPart.Attachment -> {
                        val mark = present.firstOrNull { it !in used && held[it] == part.v1 }
                            ?: held.entries.firstOrNull { it.key !in used && it.value == part.v1 }?.key
                            ?: mark(part.v1, words)
                        used += mark
                        append(mark)
                    }
                }
            }
        }
    }

    private fun settledMarks(): List<Char> = made?.text?.filter(::isMark)?.toList().orEmpty()

    private fun mark(attachment: DraftAttachment, words: CharSequence = ""): Char {
        val text = made?.text ?: ""
        var mark = next
        while (mark in held || text.contains(mark) || words.contains(mark)) {
            mark = after(mark)
            check(mark != next) { "no private-use character is left for a chip" }
        }
        next = after(mark)
        held[mark] = attachment
        return mark
    }

    private fun after(mark: Char): Char = if (mark == LAST_MARK) FIRST_MARK else mark + 1

    /**
     * Each edit the person makes: a paste the shared layer takes as an
     * attachment becomes one, where it was pasted. Which characters an edit
     * put in is read from its change list, an API still marked experimental
     * and the only account of it.
     */
    @OptIn(ExperimentalFoundationApi::class)
    override val typing = InputTransformation {
        if (changes.changeCount == 1) {
            val range = changes.getRange(0)
            val pasted = asCharSequence().substring(range.min, range.max)
            if (pasted.length > 1 && pasted.none(::isMark) && pastesAsAttachment(pasted)) {
                // Kept as the agent reads text, each line ending in a line feed.
                val paste = DraftAttachment.Text(name = ChatNotices.PASTED_TEXT, text = pasted.replace("\r\n", "\n"))
                val mark = mark(paste, words = asCharSequence())
                replace(range.min, range.max, mark.toString())
                placeCursorAfterCharAt(range.min)
            }
        }
    }

    override fun remove(index: Int) {
        if (index !in 0 until state.text.length || !isMark(state.text[index])) return
        state.edit { delete(index, index + 1) }
    }

    /** Hands each change the field made to [onDraftChange], counting it. */
    suspend fun handChanges(onDraftChange: (Draft) -> Unit) {
        snapshotFlow { state.text.toString() }.collect { text ->
            if (text == settled) return@collect
            settled = text
            handed += 1
            onDraftChange(draft(text))
        }
    }

    /** Takes the model's [message] once it has caught up with every change handed to it. */
    fun answer(message: Draft, edits: Int) {
        if (edits < handed) return
        handed = edits
        val current = state.text.toString()
        // A change the field made since is still to be handed; the answer
        // to it settles the draft.
        if (current != settled) return
        val wanted = encode(message)
        if (wanted == current) return
        val fromEnd = current.length - state.selection.end
        settled = wanted
        state.edit {
            replace(0, length, wanted)
            selection = TextRange((wanted.length - fromEnd).coerceIn(0, wanted.length))
        }
    }

    companion object {
        /**
         * The characters chips are given, in Unicode's private use area: from
         * past its first page, which icon fonts fill first, to short of its
         * last character, which Apple's logo takes.
         */
        const val FIRST_MARK: Char = '\ue100'
        const val LAST_MARK: Char = '\uf8fe'

        /** Stands on either side of a chip's character as drawn, with no width and no ink. */
        const val JOINER: Char = '\u2060'
    }
}

/** The composer's field over [message], answering the model's [draftEdits]. */
@Composable
internal fun rememberDraftField(
    message: Draft,
    draftEdits: Int,
    pastesAsAttachment: (String) -> Boolean,
    onDraftChange: (Draft) -> Unit,
): DraftField {
    val pastes by rememberUpdatedState(pastesAsAttachment)
    val changed by rememberUpdatedState(onDraftChange)
    val field = remember { DraftField(message, draftEdits) { pastes(it) } }
    LaunchedEffect(field) { field.handChanges { changed(it) } }
    LaunchedEffect(message, draftEdits) { field.answer(message, draftEdits) }
    return field
}

/**
 * Where each chip of the field is drawn, in the field's text box, and the
 * part of each that takes it out.
 */
private class ChipPlaces {
    var crosses: List<Pair<Rect, Int>> = emptyList()
    var box: LayoutCoordinates? = null
    var outer: LayoutCoordinates? = null
    var layout: (() -> TextLayoutResult?)? = null
}

/**
 * The composer's text field: the draft's words with its attachments as chips
 * among them, growing to [maxLines] lines and scrolling past them, the caret
 * kept in view. A chip's cross takes it out, as does the field's TalkBack
 * action named for it.
 */
@Composable
internal fun DraftTextField(
    field: ChipField,
    images: (ByteKey) -> ByteArray?,
    placeholder: String,
    style: TextStyle,
    outputTransformation: OutputTransformation?,
    modifier: Modifier = Modifier,
    maxLines: Int = 8,
    minLines: Int = 1,
    scrollState: ScrollState = rememberScrollState(),
) {
    val colors = AmuxTheme.colors
    val metrics = rememberChipMetrics(style.lineHeight)
    val density = LocalDensity.current
    val places = remember { ChipPlaces() }
    val removeLabel = stringResource(R.string.chat_row_attachment_remove_named)

    // Each chip's character keeps the chip's width clear in its line, drawn
    // in no ink; its own glyph is set tiny so the room is the chip's alone.
    // The room is letter spacing, and from Android 15 a line's first and last
    // characters lose the half of theirs that faces its edge, so a joiner of
    // no width stands on either side of a chip to be at the edge instead. The
    // joiners keep the words' size, which is what gives a line holding only
    // chips its height.
    val marks = field.state.text.filter(field::isMark)
    val widths: Map<Char, TextUnit> = remember(marks.toString(), metrics) {
        marks.associateWith { mark ->
            val view = field.viewAt(mark) ?: return@associateWith 0.sp
            with(density) { (metrics.width(view, removable = true) + ChipGap).toSp() }
        }
    }
    val chipsKept = remember(widths, outputTransformation) {
        OutputTransformation {
            outputTransformation?.let { with(it) { transformOutput() } }
            for (index in length - 1 downTo 0) {
                val mark = charAt(index)
                if (mark in widths) replace(index, index + 1, "${DraftField.JOINER}$mark${DraftField.JOINER}")
            }
            for (index in 0 until length) {
                val width = widths[charAt(index)] ?: continue
                addStyle(SpanStyle(color = Color.Transparent, fontSize = 1.sp, letterSpacing = width), index, index + 1)
            }
        }
    }
    BasicTextField(
        state = field.state,
        inputTransformation = field.typing,
        outputTransformation = chipsKept,
        textStyle = style,
        cursorBrush = SolidColor(colors.accent),
        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = minLines, maxHeightInLines = maxLines),
        scrollState = scrollState,
        onTextLayout = { result -> places.layout = result },
        modifier = modifier
            .onPlaced { places.outer = it }
            .pointerInput(field) {
                // A tap on a chip's cross takes the chip out; the field never
                // sees it, so the caret does not move there first.
                awaitEachGesture {
                    val down = awaitFirstDown(pass = PointerEventPass.Initial)
                    val box = places.box ?: return@awaitEachGesture
                    val outer = places.outer ?: return@awaitEachGesture
                    val at = box.localPositionOf(outer, down.position)
                    val hit = places.crosses.firstOrNull { (rect, _) -> rect.contains(at) } ?: return@awaitEachGesture
                    down.consume()
                    val up = waitForUpOrCancellation(pass = PointerEventPass.Initial) ?: return@awaitEachGesture
                    up.consume()
                    field.remove(hit.second)
                }
            }
            .semantics {
                customActions = marks.mapNotNull { mark ->
                    val view = field.viewAt(mark) ?: return@mapNotNull null
                    CustomAccessibilityAction(removeLabel.format(ChatWords.chipParts(view).name)) {
                        val index = field.state.text.indexOf(mark)
                        if (index < 0) return@CustomAccessibilityAction false
                        field.remove(index)
                        true
                    }
                }
            },
        decorator = { innerTextField ->
            // The text keeps to the bottom of the field's touch area, which
            // grows up from it.
            Box(modifier = Modifier.fillMaxWidth(), contentAlignment = Alignment.BottomStart) {
                if (field.state.text.isEmpty()) {
                    Text(
                        text = placeholder,
                        style = style,
                        color = colors.inkFaint,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Box(modifier = Modifier.onPlaced { places.box = it }) {
                    innerTextField()
                    DraftChips(
                        field = field,
                        marks = marks.toString(),
                        images = images,
                        metrics = metrics,
                        places = places,
                        scrollState = scrollState,
                        modifier = Modifier.matchParentSize().clipToBounds(),
                    )
                }
            }
        },
    )
}

/** Room left between a chip and the words on either side of it. */
private val ChipGap = 4.dp

/** The cross's target reaches this far around it, a fingertip's width. */
private val CrossReach = 22.dp

/**
 * The chips, each over the room its character keeps in the laid-out text,
 * moved with the field's scrolling. Placed, not composed, from the layout,
 * so typing moves them without composing them again.
 */
@Composable
private fun DraftChips(
    field: ChipField,
    marks: String,
    images: (ByteKey) -> ByteArray?,
    metrics: ChipMetrics,
    places: ChipPlaces,
    scrollState: ScrollState,
    modifier: Modifier = Modifier,
) {
    val thumbPx = rememberPx(metrics.glyph)
    Layout(
        modifier = modifier,
        content = {
            for (mark in marks) {
                val view = field.viewAt(mark) ?: continue
                val blob = view.pictured
                val thumbnail = rememberDecodedImage(
                    bytes = blob?.let { images(it.hash) },
                    maxPx = thumbPx,
                    key = blob?.hash,
                    crop = true,
                ).bitmapOrNull
                InlineChip(
                    view = view,
                    metrics = metrics,
                    removable = true,
                    thumbnail = thumbnail,
                    spoken = ChatWords.chip(view),
                )
            }
        },
    ) { measurables, constraints ->
        val chips = measurables.map { it.measure(Constraints()) }
        // Laid over the text, the chips add nothing to the field's size, even
        // asked what it would be without bounds.
        val width = if (constraints.hasBoundedWidth) constraints.maxWidth else 0
        val height = if (constraints.hasBoundedHeight) constraints.maxHeight else 0
        layout(width, height) {
            val result = places.layout?.invoke()
            // The text as laid out, whose joiners set its offsets apart from the
            // field's: the chips are in both in the same order.
            val text = result?.layoutInput?.text?.text.orEmpty()
            val indices = field.state.text.indices.filter { field.isMark(field.state.text[it]) }
            val scroll = scrollState.value
            val crosses = mutableListOf<Pair<Rect, Int>>()
            if (result != null) {
                var chip = 0
                for (index in text.indices) {
                    if (!field.isMark(text[index])) continue
                    val own = indices.getOrNull(chip) ?: break
                    val placeable = chips.getOrNull(chip++) ?: break
                    val line = result.getLineForOffset(index)
                    // From joiner to joiner: the edge between a joiner and the
                    // character beside it is not where the room begins or ends.
                    val before = (index - 1).coerceAtLeast(0)
                    val after = (index + 2).coerceAtMost(text.length)
                    val left = result.getHorizontalPosition(before, usePrimaryDirection = true)
                    val right = result.getHorizontalPosition(after, usePrimaryDirection = true)
                        .takeIf { result.getLineForOffset(after) == line } ?: (left + placeable.width + ChipGap.toPx())
                    val top = result.getLineTop(line)
                    val bottom = result.getLineBottom(line)
                    val x = (minOf(left, right) + (kotlin.math.abs(right - left) - placeable.width) / 2f).roundToInt()
                    val y = (top + (bottom - top - placeable.height) / 2f - scroll).roundToInt()
                    placeable.place(x, y)
                    val reach = CrossReach.toPx()
                    val crossCenter = Offset(
                        x + placeable.width - ChipMetrics.Pad.toPx() - metrics.cross.toPx() / 2f,
                        y + placeable.height / 2f,
                    )
                    crosses += Rect(center = crossCenter, radius = reach) to own
                }
            }
            places.crosses = crosses
        }
    }
}
