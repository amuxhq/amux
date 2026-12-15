package sh.amux.features

import androidx.compose.ui.unit.sp
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberScrollableState
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import kotlin.math.abs
import kotlin.math.floor
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import sh.amux.appvalues.TerminalHeader
import sh.amux.appvalues.TerminalLine
import sh.amux.appvalues.TerminalLink
import sh.amux.appvalues.TerminalMarkView
import sh.amux.appvalues.TerminalPoint
import sh.amux.appvalues.TerminalSelection
import sh.amux.design.AmuxTheme
import sh.amux.design.MonoTypefaces
import sh.amux.design.Space
import sh.amux.design.TerminalPalette

/** How the grid stands on the phone: what the person scrolled and selected, none of which the terminal knows. */
@Stable
internal class TerminalViewport(
    selection: TerminalSelection? = null,
) {
    /** The history row at the top of the view, while looking back; null keeps to the newest. */
    var top: Float? by mutableStateOf(null)

    var selection: TerminalSelection? by mutableStateOf(selection)
    var area: IntSize by mutableStateOf(IntSize.Zero)

    /** A pinch is changing the size of the type. */
    var pinching: Boolean by mutableStateOf(false)
}

/** Where a terminal's cells are on the screen. */
internal class TerminalPlace(
    val header: TerminalHeader,
    val cellWidth: Float,
    val cellHeight: Float,
    val area: IntSize,
    private val gutter: Float,
    val padding: Float,
    top: Float?,
) {
    private val scrollback = header.scrollback.toLong()
    private val rows = header.rows.toInt()
    private val room = area.height - 2 * padding

    /** The columns centred in the width, or from the gutter when there are more than fit. */
    val left: Float = ((area.width - header.cols.toInt() * cellWidth) / 2f).coerceAtLeast(gutter).roundToInt().toFloat()

    /**
     * The row at the top of the view when it keeps to the newest. A screen
     * taller than the room (the keyboard came up, or it has another
     * device's size) is drawn from where its cursor shows.
     */
    val newest: Float = run {
        val over = rows * cellHeight - room
        if (over <= 0f) return@run scrollback.toFloat()
        val cursor = header.cursor?.let { (it.line.toInt() + 1) * cellHeight } ?: (rows * cellHeight)
        scrollback + (cursor - room).coerceIn(0f, over) / cellHeight
    }

    val top: Float = top?.coerceIn(0f, newest) ?: newest

    /** Where history row [row] is drawn. */
    fun y(row: Long): Float = padding + ((row - this.top.toDouble()) * cellHeight).toFloat().roundToInt()

    fun x(column: Int): Float = left + column * cellWidth

    val first: Long get() = floor(top).toLong()
    val last: Long get() = minOf(floor(top + room / cellHeight + 1f).toLong(), scrollback + rows - 1)

    fun rowAt(y: Float): Long =
        floor(top + (y - padding) / cellHeight).toLong().coerceIn(0L, (scrollback + rows - 1).coerceAtLeast(0L))

    fun columnAt(x: Float): Int =
        floor((x - left) / cellWidth).toInt().coerceIn(0, (header.cols.toInt() - 1).coerceAtLeast(0))

    fun pointAt(at: Offset): TerminalPoint = TerminalPoint(row = rowAt(at.y).toULong(), column = columnAt(at.x).toUInt())
}

/** What a touch on the grid came to, for the page around it. */
internal class TerminalTouches(
    /** A tap on nothing in particular: the keyboard, and the cursor when [line] is being typed. */
    val onTap: (line: Int?, column: Int) -> Unit,
    val onLink: (TerminalLink) -> Unit,
    val onMark: (mark: TerminalMarkView, at: IntOffset) -> Unit,
    /** A hold on a blank, where there is nothing to select. */
    val onHoldBlank: (at: IntOffset) -> Unit,
    /** A hold on the grid, which the terminal answers with what is there. */
    val onHold: (TerminalPoint) -> Unit,
    val onWheel: (up: Boolean, line: Int, column: Int) -> Unit,
)

/**
 * A terminal's screen and, scrolled, what came before it.
 *
 * A drag scrolls back, or turns the wheel of a full-screen program that
 * takes the mouse; a hold selects a word and the drag on from it more; a
 * pinch sizes the type, and the terminal once it ends, since each size
 * reflows it. Only drawing reads the scroll, so neither moves the page.
 */
@Composable
internal fun TerminalGrid(
    header: TerminalHeader,
    lines: List<TerminalLine>,
    history: Map<Long, TerminalLine>,
    held: TerminalHold?,
    viewport: TerminalViewport,
    focused: Boolean,
    touches: TerminalTouches,
    onLookBack: (first: Long, count: Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    val painter = rememberGridPainter(viewport, header)
    val density = LocalDensity.current
    val haptics = LocalHapticFeedback.current
    val accent = AmuxTheme.colors.accent
    val faint = AmuxTheme.colors.inkFaint
    val gutter = with(density) { Space.margin.toPx() }
    val padding = with(density) { Space.s.toPx() }

    val live by rememberUpdatedState(Held(header, lines, history, painter))
    val heard by rememberUpdatedState(touches)
    fun place(): TerminalPlace = live.run {
        TerminalPlace(this.header, this.painter.cellWidth, this.painter.cellHeight, viewport.area, gutter, padding, viewport.top)
    }

    LaunchedEffect(header.id) { viewport.top = null }

    // The terminal finds the word under a hold, and the selection is drawn
    // when its answer to this hold comes, lifted or still held: one hold
    // picks the word. A hold on the very point of the last one is answered
    // already.
    val holding = remember(header.id) { Holding() }
    val answer by rememberUpdatedState(held)
    fun heardBack() {
        val press = holding.press ?: return
        val found = answer?.takeIf { it.at == press.at } ?: return
        holding.press = null
        val word = found.word
        if (word == null) {
            heard.onHoldBlank(press.offset)
            return
        }
        holding.word = word
        viewport.selection = over(word, holding.finger ?: press.at)
        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
    }
    LaunchedEffect(held) { heardBack() }

    // The history in view, and a screen either side of it, a page at a time.
    LaunchedEffect(viewport) {
        snapshotFlow {
            val place = place()
            val back = place.first
            val scrollback = live.header.scrollback.toLong()
            if (viewport.area == IntSize.Zero || back >= scrollback) {
                0L..-1L
            } else {
                val screen = live.header.rows.toLong().coerceAtLeast(1L)
                val from = ((back - screen).coerceAtLeast(0L) / LOOK) * LOOK
                val to = minOf(((place.last + screen) / LOOK + 1) * LOOK, scrollback) - 1
                from..to
            }
        }.distinctUntilChanged().collect { range ->
            onLookBack(range.first.coerceAtLeast(0L), (range.last - range.first + 1).toInt())
        }
    }

    // The wheel turned and not yet a whole line.
    val turned = remember(header.id) { floatArrayOf(0f) }
    val scroll = rememberScrollableState { dragged ->
        val now = live
        if (now.header.altScreen) {
            if (!now.header.mouse) return@rememberScrollableState 0f
            turned[0] += dragged
            val step = now.painter.cellHeight * WHEEL_LINES
            while (abs(turned[0]) >= step) {
                val up = turned[0] > 0f
                heard.onWheel(up, now.header.rows.toInt() / 2, now.header.cols.toInt() / 2)
                turned[0] -= if (up) step else -step
            }
            return@rememberScrollableState dragged
        }
        val place = place()
        val to = (place.top - dragged / now.painter.cellHeight).coerceIn(0f, place.newest)
        viewport.top = if (to >= place.newest) null else to
        (place.top - to) * now.painter.cellHeight
    }

    val size = LocalCodeSize.current
    Canvas(
        modifier = modifier
            .clipToBounds()
            .onSizeChanged { viewport.area = it }
            .pointerInput(viewport, size) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    var pinched = false
                    var sp = size.sp
                    do {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        if (event.changes.count { it.pressed } > 1) {
                            pinched = true
                            viewport.pinching = true
                            sp = (sp * event.calculateZoom()).coerceIn(CodeSize.SMALLEST, CodeSize.LARGEST)
                            size.set(sp)
                        }
                        // A second finger's lift is no drag or tap of the first's.
                        if (pinched) event.changes.forEach { it.consume() }
                    } while (event.changes.any { it.pressed })
                    if (pinched) {
                        viewport.pinching = false
                        size.settle()
                    }
                }
            }
            .scrollable(state = scroll, orientation = Orientation.Vertical)
            .pointerInput(viewport) {
                // Started on the selection's first cell or its last, the
                // other end stays where it is.
                val reach = HANDLE_REACH.dp.toPx()
                awaitEachGesture {
                    val down = awaitFirstDown(pass = PointerEventPass.Initial)
                    val held = viewport.selection ?: return@awaitEachGesture
                    val place = place()
                    val start = place.handle(held.start, end = false)
                    val end = place.handle(held.end, end = true)
                    val toStart = (down.position - start).getDistance()
                    val toEnd = (down.position - end).getDistance()
                    if (minOf(toStart, toEnd) > reach) return@awaitEachGesture
                    val fixed = if (toStart < toEnd) held.end else held.start
                    // The finger holds the handle under the line, not the line.
                    val lift = Offset(0f, (if (toStart < toEnd) start else end).y - down.position.y - place.cellHeight / 2f)
                    down.consume()
                    while (true) {
                        val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                        change.consume()
                        if (!change.pressed) break
                        viewport.selection = between(fixed, place().pointAt(change.position + lift))
                    }
                }
            }
            // Before the hold, which then takes a held finger's lift from it.
            .pointerInput(viewport) {
                detectTapGestures { at -> tapped(at, viewport, place(), live, heard) }
            }
            .pointerInput(viewport) {
                detectDragGesturesAfterLongPress(
                    onDragStart = { at ->
                        val point = place().pointAt(at)
                        holding.press = Press(point, IntOffset(at.x.roundToInt(), at.y.roundToInt()))
                        holding.word = null
                        holding.finger = null
                        heard.onHold(point)
                        heardBack()
                    },
                    onDrag = { change, _ ->
                        change.consume()
                        val finger = place().pointAt(change.position)
                        holding.finger = finger
                        holding.word?.let { viewport.selection = over(it, finger) }
                    },
                )
            },
    ) {
        if (viewport.area == IntSize.Zero) return@Canvas
        val place = place()
        drawIntoCanvas { canvas ->
            drawRows(canvas.nativeCanvas, place, live, viewport.selection, focused)
        }
        viewport.selection?.let { held ->
            for (end in listOf(false, true)) {
                val at = place.handle(if (end) held.end else held.start, end)
                val radius = HANDLE_RADIUS.dp.toPx()
                drawRect(accent, Offset(at.x - 1.dp.toPx(), at.y - place.cellHeight), Size(2.dp.toPx(), place.cellHeight))
                drawCircle(accent, radius, at + Offset(0f, radius))
            }
        }
        if (scroll.isScrollInProgress && !header.altScreen) scrollbar(place, faint)
    }
}

/** A hold waiting for the terminal to say what is under it. */
private class Press(val at: TerminalPoint, val offset: IntOffset)

/** The hold in hand: the press not yet answered, its word once it is, and where the finger has dragged to. */
private class Holding {
    var press: Press? = null
    var word: TerminalSelection? = null
    var finger: TerminalPoint? = null
}

/** The lines and what draws them, as one value the gestures read at each touch. */
private class Held(
    val header: TerminalHeader,
    val lines: List<TerminalLine>,
    val history: Map<Long, TerminalLine>,
    val painter: TerminalPainter,
) {
    fun line(row: Long): TerminalLine? {
        val scrollback = header.scrollback.toLong()
        return if (row < scrollback) history[row] else lines.getOrNull((row - scrollback).toInt())
    }
}

/** What draws a terminal's cells in type of [sp]. */
@Composable
internal fun rememberTerminalPainter(sp: Float): TerminalPainter {
    val context = LocalContext.current
    val density = LocalDensity.current
    val colors = AmuxTheme.colors
    val appearance = AmuxTheme.appearance
    val faces = remember(context) { MonoTypefaces(context) }
    return remember(faces, density, colors, appearance, sp) {
        TerminalPainter(
            faces = faces,
            fontPx = with(density) { sp.sp.toPx() },
            palette = TerminalPalette.of(appearance),
            failed = colors.removed.toArgb(),
            ran = colors.hairline.toArgb(),
        )
    }
}

/**
 * What draws [header]'s grid: the type at the size the person left it, or
 * smaller when the terminal has a wider device's size, so its lines are seen
 * whole until this phone takes it.
 */
@Composable
internal fun rememberGridPainter(viewport: TerminalViewport, header: TerminalHeader): TerminalPainter {
    val size = LocalCodeSize.current.sp
    val normal = rememberTerminalPainter(size)
    val room = viewport.area.width - 2 * with(LocalDensity.current) { Space.margin.toPx() }
    val columns = header.cols.toInt()
    if (header.sizedHere || room <= 0f || columns * normal.cellWidth <= room) return normal
    val cell = floor(room / columns).coerceAtLeast(1f)
    return rememberTerminalPainter(size * cell / normal.cellWidth)
}

/** The columns and rows a terminal of this type has in [area]. */
internal fun TerminalPainter.fit(area: IntSize, density: Density): IntSize = with(density) {
    IntSize(
        width = ((area.width - 2 * Space.margin.toPx()) / cellWidth).toInt().coerceAtLeast(MIN_COLUMNS),
        height = ((area.height - 2 * Space.s.toPx()) / cellHeight).toInt().coerceAtLeast(MIN_ROWS),
    )
}

/**
 * Says the size the view has in cells: at once the first time, and then once
 * it has held still, so the keyboard sliding in or a pinch is one reflow.
 */
@Composable
internal fun TerminalSizing(viewport: TerminalViewport, onSize: (cols: Int, rows: Int) -> Unit) {
    val painter = rememberTerminalPainter(LocalCodeSize.current.settled)
    val density = LocalDensity.current
    val area = viewport.area
    val said = remember { mutableStateOf<IntSize?>(null) }
    val say by rememberUpdatedState(onSize)
    LaunchedEffect(area, painter) {
        if (area == IntSize.Zero) return@LaunchedEffect
        val size = painter.fit(area, density)
        if (size == said.value) return@LaunchedEffect
        if (said.value != null) delay(SETTLE_MS)
        said.value = size
        say(size.width, size.height)
    }
}

private fun tapped(at: Offset, viewport: TerminalViewport, place: TerminalPlace, held: Held, touches: TerminalTouches) {
    if (viewport.selection != null) {
        viewport.selection = null
        return
    }
    val row = place.rowAt(at.y)
    if (at.x < place.x(MARK_COLUMNS)) {
        // The mark is thin and its line short: a near miss is meant for it.
        val near = listOf(row, if (at.y - place.y(row) < place.cellHeight / 2f) row - 1 else row + 1)
        near.firstNotNullOfOrNull { held.line(it)?.mark }?.let { mark ->
            touches.onMark(mark, IntOffset(at.x.roundToInt(), (place.y(mark.row.toLong()) + place.cellHeight).roundToInt()))
            return
        }
    }
    val column = place.columnAt(at.x)
    held.line(row)?.links?.firstOrNull { column in it.column.toInt() until (it.column + it.cells).toInt() }?.let { link ->
        touches.onLink(link)
        return
    }
    val line = row - held.header.scrollback.toLong()
    touches.onTap(line.toInt().takeIf { line >= 0 }, column)
}

private fun drawRows(
    canvas: android.graphics.Canvas,
    place: TerminalPlace,
    held: Held,
    selection: TerminalSelection?,
    focused: Boolean,
) {
    val scrollback = held.header.scrollback.toLong()
    val margin = place.left - held.painter.cellWidth * 0.5f
    val columns = held.header.cols.toInt()
    for (row in place.first..place.last) {
        val line = held.line(row) ?: continue
        val y = place.y(row)
        val cursor = held.header.cursor?.takeIf { it.line.toLong() + scrollback == row }
        val selected = selection?.let { within(it, row, columns) }
        held.painter.line(canvas, line, place.left, y, selected, cursor, focused)
        line.mark?.takeIf { it.command.isNotEmpty() }?.let { mark ->
            val failed = mark.exitCode?.let { it != 0 } == true
            held.painter.mark(canvas, failed, margin, y)
        }
    }
}

/** Where a selection's handle hangs: under its first cell's left edge, or its last's right. */
private fun TerminalPlace.handle(point: TerminalPoint, end: Boolean): Offset =
    Offset(x(point.column.toInt() + if (end) 1 else 0), y(point.row.toLong()) + cellHeight)

private fun DrawScope.scrollbar(place: TerminalPlace, color: Color) {
    val whole = place.newest + place.area.height / place.cellHeight
    val height = (size.height * (place.area.height / place.cellHeight) / whole).coerceAtLeast(32.dp.toPx())
    if (place.newest <= 0f) return
    val y = (size.height - height) * (place.top / place.newest)
    val width = 3.dp.toPx()
    drawRoundRect(color, Offset(size.width - width * 2f, y), Size(width, height), CornerRadius(width))
}

/** The columns of [row] that [selection] covers, null when it does not reach it. */
internal fun within(selection: TerminalSelection, row: Long, columns: Int): IntRange? {
    val first = selection.start.row.toLong()
    val last = selection.end.row.toLong()
    if (row !in first..last) return null
    return (if (row == first) selection.start.column.toInt() else 0)..(if (row == last) selection.end.column.toInt() else columns - 1)
}

private val inOrder = compareBy<TerminalPoint>({ it.row }, { it.column })

/** The stretch from one point to another, whichever comes first. */
internal fun between(a: TerminalPoint, b: TerminalPoint): TerminalSelection =
    if (inOrder.compare(a, b) <= 0) TerminalSelection(a, b) else TerminalSelection(b, a)

/** [word] stretched to reach [point]; never less than the word. */
internal fun over(word: TerminalSelection, point: TerminalPoint): TerminalSelection =
    TerminalSelection(start = minOf(word.start, point, inOrder), end = maxOf(word.end, point, inOrder))

/** History is asked for by this many rows. */
private const val LOOK = 64L
private const val WHEEL_LINES = 2
private const val MIN_COLUMNS = 10
private const val MIN_ROWS = 3
private const val SETTLE_MS = 180L

/** The margin and this many cells of a command's line open its menu. */
private const val MARK_COLUMNS = 2
private const val HANDLE_RADIUS = 7
private const val HANDLE_REACH = 28
