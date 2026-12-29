package sh.amux.drawn

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Canvas
import android.graphics.Rect
import android.os.Bundle
import android.text.format.DateFormat
import android.view.ActionMode
import android.view.Choreographer
import android.view.HapticFeedbackConstants
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.ViewTreeObserver
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import android.view.accessibility.AccessibilityNodeProvider
import android.provider.Settings
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.hypot
import kotlin.math.roundToInt
import kotlin.math.sin

/**
 * A page drawn by the core's own toolkit. [page] is the number the core gave
 * for it, good for as long as [holds] is there.
 *
 * A frame is asked for when the page wants one, for the moment it will be
 * seen, as the window is about to be drawn: all that moves the page that turn
 * (fingers, the keyboard, a view of the app's that grew) has then happened,
 * and what is in it moves with it. Nothing is drawn otherwise.
 */
class PageView(context: Context, private val page: Long, private val holds: Any) : ViewGroup(context) {
    /** Opens a menu for the page: [chosen] and then [menuClosed] say what came of it. */
    var openMenu: (PageMenu) -> Unit = {}

    /** Told as rows begin to go under the bar above the page, and as none do any more. */
    var scrolled: (Boolean) -> Unit = {}

    var dark = false
        set(value) = changed(field != value) { field = value }

    /** How large the person reads: 1 is the system's usual size. */
    var text = 1f
        set(value) = changed(field != value) { field = value }

    /**
     * How far the bar at the screen's foot and the keyboard reach over the
     * page. Asked as each frame is about to be made: whoever knows may only
     * lay itself out as the window is drawn, a frame behind the keyboard.
     */
    var foot: () -> Int = { 0 }
    var keyboard: () -> Int = { 0 }

    /** It is as tall as what is in it, where there is room for that, rather than as the room it has. */
    var hugs = false

    /** What a finger moves that pulls down where there is nothing more above: the sheet the page is in, say. */
    var over: Pulled? = null

    /**
     * What two fingers do that are so many times as far apart as they came
     * down, and whether they are done; nothing where a page has no use for it.
     */
    var pinched: ((scale: Float, lifted: Boolean) -> Unit)? = null

    interface Pulled {
        /** The finger moved this far down, or up where it is below zero. */
        fun by(down: Float)

        /** It let go, moving down so fast, in pixels a second. */
        fun ends(down: Float)
    }

    private val painter = Painter(page)
    private val views = HashMap<Long, Hosted>()
    private val breathing = ArrayList<Breathing>()

    /** Something of the page is to be looked at again before the window is next drawn. */
    private var due = false
    private var stale = true

    /** When the frame being made will be seen. */
    private var seen = 0L
    private val wants = LongArray(8)
    private val sizes = FloatArray(9)

    init {
        setWillNotDraw(false)
        Native.attach(page, this)
    }

    private inline fun changed(other: Boolean, set: () -> Unit) {
        if (!other) return
        set()
        stale = true
        refresh()
    }

    // The app's own views.

    private class Hosted(val view: View, val saysHowTall: Boolean, val giveKeys: (Boolean) -> Unit) {
        var tall = -1
        val shows = Rect()
    }

    /**
     * Has a view of the app's stand where the page has a place of this number,
     * for as long as it has one. [giveKeys] gives it the keyboard, or takes it.
     * One that is not to say how tall it wants to be ([saysHowTall]) takes what
     * the page has for it.
     */
    fun host(number: Long, view: View, saysHowTall: Boolean = true, giveKeys: (Boolean) -> Unit) {
        view.visibility = INVISIBLE
        views[number] = Hosted(view, saysHowTall, giveKeys)
        addView(view)
        stale = true
        refresh()
    }

    fun unhost(number: Long) {
        val view = views.remove(number)?.view ?: return
        // It says no more itself.
        if (wants[1] != 0L && wants[2] == number) Native.hasKeys(page, number, false)
        removeView(view)
    }

    /** A hosted view took the keyboard, or let it go. */
    fun hasKeys(number: Long, has: Boolean) {
        Native.hasKeys(page, number, has)
        follow()
    }

    fun chosen(number: Int) {
        Native.chosen(page, number)
        follow()
    }

    fun menuClosed() {
        Native.menuClosed(page)
        follow()
    }

    // Turns.

    private val choreographer = Choreographer.getInstance()
    private val vsync = Choreographer.VsyncCallback { frame ->
        seen = frame.preferredFrameTimeline.expectedPresentationTimeNanos
        // One asked for as the last was being made: the view was still to be
        // drawn then, and the system takes no second asking.
        if (due) invalidate()
    }
    private val later = Runnable(::refresh)
    private val beforeDraw = ViewTreeObserver.OnPreDrawListener {
        if (foot() != sizes[5].toInt() || keyboard() != sizes[7].toInt()) refresh()
        if (due) {
            due = false
            show()
        }
        true
    }

    /** Has the page looked at as the window is next drawn. */
    private fun refresh() {
        if (due || !isAttachedToWindow) return
        due = true
        choreographer.postVsyncCallback(vsync)
        invalidate()
    }

    /** Takes in what the page wants now. Called from Rust too, as it has news. */
    fun follow() {
        val (_, had, before, ticks) = wants
        val under = wants[5]
        val said = wants[7]
        Native.wants(page, wants)
        val (frame, has, view, ticked) = wants
        if (had != has || before != view) {
            if (had != 0L) views[before]?.giveKeys?.invoke(false)
            if (has != 0L) views[view]?.takeIf { it.view.visibility == VISIBLE }?.giveKeys?.invoke(true)
        }
        if (wants[5] != under) scrolled(wants[5] != 0L)
        if (ticks != ticked) performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        // A live region would have to be an element TalkBack also finds.
        if (wants[7] != said) @Suppress("DEPRECATION") announceForAccessibility(Native.announcement(page))
        overWords(wants[4] != 0L)
        grips(wants[6] != 0L)
        if (hugs && !stale && whole() != whole) requestLayout()
        removeCallbacks(later)
        if (stale) return refresh()
        if (frame < 0) return
        val wait = (frame - System.nanoTime()) / 1_000_000
        // Within a frame or so the next one is the one.
        if (wait < SOON) refresh() else postDelayed(later, wait - SOON / 2)
    }

    /** Makes the frame that is about to be drawn. */
    private fun show() {
        // Behind a callback that has not come yet it is this moment's.
        val now = maxOf(seen, System.nanoTime())
        stand(now)
        if (stale || wants[0] in 0..now) {
            stale = false
            var steps = Native.frame(page, now)
            if (steps != null) {
                take(steps)
                // A view that grew moves what is around it.
                if (measured()) {
                    follow()
                    steps = Native.frame(page, now)
                    if (steps != null) take(steps)
                }
                Native.accessShown(page, this)
            } else if (measured()) {
                Native.frame(page, now)?.let(::take)
            }
            place()
        }
        follow()
    }

    private fun take(steps: IntArray) {
        painter.take(steps, Native.places(page))
        breathe()
    }

    /** Tells the page how it stands, if that changed. */
    private fun stand(now: Long, wide: Int = width, tall: Int = height) {
        if (wide == 0 || tall == 0) return
        val resolver = context.contentResolver
        sizes[0] = wide.toFloat()
        sizes[1] = tall.toFloat()
        sizes[2] = resources.displayMetrics.density
        sizes[5] = foot().toFloat()
        sizes[7] = keyboard().toFloat()
        sizes[8] = text
        val still = Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
        val contrast = accessibility.isHighContrastTextEnabled()
        if (Native.stand(page, now, sizes, dark, contrast, still, !DateFormat.is24HourFormat(context))) stale = true
    }

    private val accessibility = context.getSystemService(AccessibilityManager::class.java)

    // Not in the SDK.
    private fun AccessibilityManager.isHighContrastTextEnabled() =
        Settings.Secure.getInt(context.contentResolver, "high_text_contrast_enabled", 0) == 1

    /** Asks each of the app's views how tall it wants to be at the width it has. Whether one changed. */
    private fun measured(): Boolean {
        var changed = false
        for (place in painter.hosted) {
            val hosted = views[place.number]?.takeIf { it.saysHowTall } ?: continue
            hosted.view.measure(exactly(place.at.width()), MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED))
            val tall = hosted.view.measuredHeight
            if (tall == hosted.tall) continue
            hosted.tall = tall
            Native.tall(page, place.number, tall.toFloat())
            changed = true
        }
        return changed
    }

    private fun place() {
        for (place in painter.hosted) {
            val hosted = views[place.number] ?: continue
            val (view, at) = hosted.view to place.at
            view.measure(exactly(at.width()), exactly(at.height()))
            view.layout(at.left.roundToInt(), at.top.roundToInt(), at.right.roundToInt(), at.bottom.roundToInt())
            place.clip.round(hosted.shows)
            if (view.visibility == VISIBLE) continue
            view.visibility = VISIBLE
            // What cannot be seen takes no keyboard: the page may have given
            // it to this one before it stood anywhere.
            if (wants[1] != 0L && wants[2] == place.number) post { hosted.giveKeys(true) }
        }
        for ((number, hosted) in views) {
            if (painter.hosted.none { it.number == number }) hosted.view.visibility = INVISIBLE
        }
    }

    private fun exactly(size: Float) = MeasureSpec.makeMeasureSpec(size.roundToInt(), MeasureSpec.EXACTLY)

    /** How tall what is in it was, as it was last laid out to be as tall. */
    private var whole = 0

    private fun whole() = ceil(Native.whole(page)).toInt()

    override fun onMeasure(widthSpec: Int, heightSpec: Int) {
        val wide = MeasureSpec.getSize(widthSpec)
        var tall = MeasureSpec.getSize(heightSpec)
        if (hugs) {
            stand(System.nanoTime(), wide, if (height > 0) height else tall)
            whole = whole()
            tall = minOf(tall, whole)
        }
        setMeasuredDimension(wide, tall)
    }

    /** Its size changed, or one of the app's views wants to be of another. */
    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        stale = true
        refresh()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        viewTreeObserver.addOnPreDrawListener(beforeDraw)
        stale = true
        refresh()
    }

    override fun onDetachedFromWindow() {
        viewTreeObserver.removeOnPreDrawListener(beforeDraw)
        choreographer.removeVsyncCallback(vsync)
        removeCallbacks(later)
        removeCallbacks(breath)
        due = false
        super.onDetachedFromWindow()
    }

    // Drawing.

    override fun dispatchDraw(canvas: Canvas) {
        if (painter.ground == 0) return
        // Compose clips no view, and the page's ground is all there is room for.
        canvas.clipRect(0, 0, width, height)
        painter.draw(
            canvas,
            view = { place ->
                views[place.number]?.let {
                    canvas.clipRect(it.shows)
                    drawChild(canvas, it.view, drawingTime)
                }
            },
            breath = { drawChild(canvas, breathing[it], drawingTime) },
        )
    }

    // What breathes is a view of its own, that the system only draws fainter
    // or stronger: neither the page nor what is behind it is drawn again.

    private inner class Breathing : View(context) {
        var breath: Painter.Breath? = null

        override fun onDraw(canvas: Canvas) {
            breath?.let { painter.draw(canvas, it) }
        }
    }

    private fun breathe() {
        val breaths = painter.breaths
        while (breathing.size > breaths.size) removeView(breathing.removeLast())
        while (breathing.size < breaths.size) breathing += Breathing().also(::addView)
        for ((view, breath) in breathing.zip(breaths)) {
            view.breath = breath
            view.layout(
                breath.at.left.roundToInt(), breath.at.top.roundToInt(),
                breath.at.right.roundToInt(), breath.at.bottom.roundToInt(),
            )
            view.invalidate()
        }
        removeCallbacks(breath)
        if (breathing.isNotEmpty()) breath.run()
    }

    /** A dozen steps a second are enough for the eye, and an agent may be at work for hours. */
    private val breath = object : Runnable {
        override fun run() {
            for (view in breathing) {
                val over = view.breath?.over ?: continue
                val part = (System.nanoTime() / 1_000_000 % over).toFloat() / over
                view.alpha = FAINTEST + (1 - FAINTEST) * abs(sin(part * PI.toFloat()))
            }
            if (isShown && windowVisibility == VISIBLE) postDelayed(this, 66)
        }
    }

    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        removeCallbacks(breath)
        if (visibility == VISIBLE && breathing.isNotEmpty()) post(breath)
    }

    // Fingers.

    /** The finger that is the page's, of those on the screen. */
    private var finger = MotionEvent.INVALID_POINTER_ID
    private var cameDown = 0f to 0f
    private var held: PageMenu? = null
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private val hold = Runnable {
        val menu = held ?: return@Runnable
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        finger = MotionEvent.INVALID_POINTER_ID
        Native.touch(page, cameDown.first, cameDown.second, System.nanoTime(), TAKEN)
        follow()
        menu.finger = cameDown.first
        openMenu(menu)
    }

    override fun onInterceptTouchEvent(event: MotionEvent): Boolean =
        event.actionMasked == MotionEvent.ACTION_DOWN && !Native.isView(page, event.x, event.y)

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (pinches(event)) return true
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                finger = event.getPointerId(0)
                cameDown = event.x to event.y
                pulled = null
                touch(event, 0, DOWN)
                held = Native.held(page, event.x, event.y)
                if (held != null) postDelayed(hold, ViewConfiguration.getLongPressTimeout().toLong())
            }
            MotionEvent.ACTION_MOVE -> {
                val at = event.findPointerIndex(finger)
                if (at < 0) return true
                if (pulls(event, at)) return true
                // The screen feels a finger more often than it shows a frame,
                // and each time counts towards how fast it goes.
                for (past in 0 until event.historySize) {
                    val x = event.getHistoricalX(at, past)
                    val y = event.getHistoricalY(at, past)
                    Native.touch(page, x, y, event.getHistoricalEventTimeNanos(past), MOVED)
                }
                touch(event, at, MOVED)
                if (hypot(event.getX(at) - cameDown.first, event.getY(at) - cameDown.second) > slop) letGoOfHold()
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val at = event.actionIndex
                if (event.getPointerId(at) == finger) ends(event, at, UP)
            }
            MotionEvent.ACTION_CANCEL -> event.findPointerIndex(finger).let { if (it >= 0) ends(event, it, TAKEN) }
        }
        follow()
        return true
    }

    /** Where a finger that moves what is over the page last was on the screen, and how fast it goes. */
    private var pulled: Float? = null
    private val speed = VelocityTracker.obtain()

    /** Whether the finger moves what is over the page, rather than anything on it. */
    private fun pulls(event: MotionEvent, at: Int): Boolean {
        val over = over ?: return false
        val y = event.getRawY(at)
        val last = pulled
        if (last == null) {
            val (across, down) = event.getX(at) - cameDown.first to event.getY(at) - cameDown.second
            if (wants[5] != 0L || down < slop || down < abs(across)) return false
            letGoOfHold()
            touch(event, at, TAKEN)
            speed.clear()
            follow()
        } else {
            over.by(y - last)
        }
        pulled = y
        // Where it is on the screen: the page goes with it.
        val there = MotionEvent.obtain(event).apply { setLocation(event.rawX, event.rawY) }
        speed.addMovement(there)
        there.recycle()
        return true
    }

    /** How far apart the two fingers of a pinch came down, and how much further they are now. */
    private var spread = 0f
    private var scale = 1f

    /** Whether it is of a pinch, which is no other gesture from its second finger until its first has gone. */
    private fun pinches(event: MotionEvent): Boolean {
        val pinched = pinched ?: return false
        fun apart() = hypot(event.getX(0) - event.getX(1), event.getY(0) - event.getY(1))
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> spread = 0f
            MotionEvent.ACTION_POINTER_DOWN -> if (event.pointerCount == 2 && apart() > 0f) {
                event.findPointerIndex(finger).let { if (it >= 0) ends(event, it, TAKEN) }
                follow()
                spread = apart()
                scale = 1f
            }
            MotionEvent.ACTION_MOVE -> if (spread > 0f && event.pointerCount >= 2) {
                scale = apart() / spread
                pinched(scale, false)
            }
            MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> if (spread > 0f) {
                spread = 0f
                pinched(scale, true)
                return true
            }
        }
        return spread > 0f
    }

    private fun ends(event: MotionEvent, at: Int, how: Int) {
        letGoOfHold()
        finger = MotionEvent.INVALID_POINTER_ID
        if (pulled != null) {
            pulled = null
            speed.computeCurrentVelocity(1000)
            over?.ends(speed.yVelocity)
            return
        }
        touch(event, at, how)
    }

    private fun letGoOfHold() {
        removeCallbacks(hold)
        held = null
    }

    private fun touch(event: MotionEvent, at: Int, how: Int) =
        Native.touch(page, event.getX(at), event.getY(at), event.eventTimeNanos, how)

    /**
     * Back does not begin where a finger comes down to drag an end of selected
     * words, or to draw. The system asks as the finger lands, so it has to be
     * told of the places before; it heeds 200 dp of each edge at the most.
     */
    private fun grips(some: Boolean) {
        val sides = if (some) Native.grips(page).asList() else emptyList()
        val places = sides.chunked(4) { (left, top, right, bottom) -> Rect(left, top, right, bottom) }
        if (places != systemGestureExclusionRects) systemGestureExclusionRects = places
    }

    // Selected words.

    private var overWords: ActionMode? = null
    private val wordsAt = Rect()

    private fun overWords(there: Boolean) {
        val menu = if (there) Native.overWords(page) else null
        if (menu == null) {
            val was = overWords
            overWords = null
            was?.finish()
            return
        }
        words.menu = menu
        when (val mode = overWords) {
            null -> overWords = startActionMode(words, ActionMode.TYPE_FLOATING)
            else -> if (words.moved()) mode.invalidateContentRect()
        }
    }

    private val words = object : ActionMode.Callback2() {
        var menu: PageMenu? = null

        /** Whether the words are elsewhere than the system was last told. */
        fun moved(): Boolean {
            val was = Rect(wordsAt)
            menu?.of?.round(wordsAt)
            return was != wordsAt
        }

        override fun onCreateActionMode(mode: ActionMode, into: Menu): Boolean {
            for (item in menu?.entries.orEmpty()) {
                if (item is PageMenu.Item) into.add(Menu.NONE, item.number, Menu.NONE, item.name).isEnabled = !item.off
            }
            return into.size() > 0
        }

        override fun onPrepareActionMode(mode: ActionMode, into: Menu) = false

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
            chosen(item.itemId)
            return true
        }

        override fun onDestroyActionMode(mode: ActionMode) {
            // Otherwise the page put it away itself.
            if (overWords !== mode) return
            overWords = null
            menuClosed()
        }

        override fun onGetContentRect(mode: ActionMode, view: View, into: Rect) {
            menu?.of?.round(into)
        }
    }

    // What Rust asks for.

    fun copy(text: String) {
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        clipboard.setPrimaryClip(ClipData.newPlainText(null, text))
    }

    /** The words on the clipboard, if there are any. */
    fun pasted(): String? {
        val clip = context.getSystemService(ClipboardManager::class.java).primaryClip ?: return null
        return clip.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString()
    }

    /** Whether there are words on the clipboard, found without reading them: Android tells the person of that. */
    fun canPaste(): Boolean {
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        return clipboard.primaryClipDescription?.hasMimeType("text/*") == true
    }

    fun opens(menu: PageMenu) = openMenu(menu)

    /** The app's view in the page's place of this number, for TalkBack. */
    fun hosted(number: Long): View? = views[number]?.view

    // TalkBack.

    private var hoversView = false

    /** AccessKit takes every hover as its own, so one over a hosted view is kept from it. */
    override fun dispatchHoverEvent(event: MotionEvent): Boolean {
        val gone = event.actionMasked == MotionEvent.ACTION_HOVER_EXIT
        val over = !gone && Native.isView(page, event.x, event.y)
        val left = hoversView && !over
        hoversView = over
        // Each is told when the finger leaves it for the other.
        val does = if (over) MotionEvent.ACTION_HOVER_EXIT else event.actionMasked
        val drawn = Native.accessHover(page, this, does, event.x, event.y)
        return if (over || left) super.dispatchHoverEvent(event) || drawn else drawn
    }

    override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider = nodes

    private val nodes = object : AccessibilityNodeProvider() {
        override fun createAccessibilityNodeInfo(id: Int): AccessibilityNodeInfo? =
            Native.accessNode(page, this@PageView, id)

        override fun findFocus(of: Int) = Native.accessFocus(page, this@PageView, of)

        override fun performAction(id: Int, action: Int, with: Bundle?) =
            Native.accessDoes(page, this@PageView, id, action, with).also { follow() }
    }

    private companion object {
        /** In milliseconds. */
        const val SOON = 20
        const val FAINTEST = 0.35f

        const val DOWN = 0
        const val MOVED = 1
        const val UP = 2
        const val TAKEN = 3
    }
}

private fun android.graphics.RectF.round(into: Rect) =
    into.set(left.roundToInt(), top.roundToInt(), right.roundToInt(), bottom.roundToInt())
