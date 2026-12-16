package sh.amux.android

import android.net.TrafficStats
import android.os.Debug
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import android.system.Os
import android.system.OsConstants
import android.util.Printer
import android.view.Choreographer
import android.view.FrameMetrics
import android.view.Window
import androidx.compose.ui.node.RootForTest
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.put

/** What the benchmarks do to the app itself: go to the fleet, and open an agent's chat by its name. */
internal interface BenchApp {
    fun home()
    fun has(agent: String): Boolean
    fun open(agent: String)
}

/**
 * Debug-only chat benchmark verbs (`{"kind": "bench", "op": ...}`), which
 * `testnet journey android-bench` drives: open a conversation and time its
 * first frame of rows and its first showing words of its newest turn, page
 * back through it,
 * open a folded row, and watch a stretch while a turn streams in.
 *
 * Every number is the app's own. A probe watches the main thread through
 * its looper (each message it dispatches, timed: the longest is the longest
 * the thread was busy at a stretch, their sum how busy it was), the window's
 * frame metrics (frames whose own work, on the main and render threads,
 * took over the 8.3 ms a 120 Hz frame has; and frames over it in total,
 * which on an emulator counts its host's GPU too), the main
 * thread's CPU time, the process's proportional set size and the bytes the
 * app's uid received. Whether the screen shows a turn's words is read from
 * the Compose semantics tree once a frame, so a benchmark needs no
 * knowledge of how the conversation is built; that reading runs on the
 * main thread and is counted with the rest. Marks at work can be held
 * still, to tell what their breath costs from what the rest does.
 */
internal object BenchDoor {
    private var probe: Probe? = null

    private val _breathing = MutableStateFlow(true)
    val breathing: StateFlow<Boolean> = _breathing.asStateFlow()

    suspend fun handle(obj: JsonObject): String {
        val op = obj.string("op") ?: return error("bench requires 'op'")
        return when (op) {
            "start" -> {
                val window = DoorHost.benchActivity()?.window ?: return error("no activity on screen")
                probe?.stop()
                probe = Probe(window).also { it.start() }
                reply { put("started", true) }
            }
            "stop" -> {
                val running = probe ?: return error("no probe running")
                probe = null
                reply { running.stop(this) }
            }
            "open" -> open(obj)
            "home" -> {
                val app = DoorHost.benchApp() ?: return error("app has not started")
                app.home()
                awaitFrame()
                awaitFrame()
                reply { put("home", true) }
            }
            "shows" -> {
                val mark = obj.string("mark") ?: return error("shows requires 'mark'")
                reply { put("shows", shows(mark)) }
            }
            "newest" -> newest(obj)
            "scroll" -> scroll(obj.int("pages") ?: 30)
            "fold" -> fold(obj)
            "breathe" -> {
                _breathing.value = obj.boolean("on") ?: true
                awaitFrame()
                reply { put("breathing", _breathing.value) }
            }
            else -> error("no bench op $op")
        }
    }

    /**
     * Opens the conversation of the agent named `agent` with a probe
     * running, and answers once a frame draws the chat's rows: the time to
     * that frame and what the probe saw until then; then, within five more
     * seconds, the time to the first frame showing `mark` (words of the
     * newest turn), if one does. The probe keeps running for `stop`, so the
     * bytes the opening goes on to receive are counted too.
     */
    private suspend fun open(obj: JsonObject): String {
        val agentName = obj.string("agent") ?: return error("open requires 'agent'")
        val mark = obj.string("mark") ?: return error("open requires 'mark'")
        val seconds = obj.double("seconds") ?: 60.0
        val app = DoorHost.benchApp() ?: return error("app has not started")
        val window = DoorHost.benchActivity()?.window ?: return error("no activity on screen")
        if (!app.has(agentName)) return error("no agent named $agentName")
        probe?.stop()
        val opening = Probe(window).also { it.start() }
        probe = opening
        val before = signature()
        val began = SystemClock.elapsedRealtimeNanos()
        // A switch goes from the chat on screen back through the fleet to
        // the other, as a phone does.
        if (obj.boolean("switch") == true) app.home()
        app.open(agentName)
        val deadline = began + (seconds * 1e9).toLong()
        // Rows drawn are this chat's: a frame has passed since the push and
        // the feed draws something other than the chat it left.
        do {
            if (SystemClock.elapsedRealtimeNanos() > deadline) {
                return error("the conversation drew no rows within $seconds s")
            }
            awaitFrame()
            val now = signature()
        } while (now.size < ROWS_DRAWN || now == before)
        val drawn = SystemClock.elapsedRealtimeNanos()
        val stretch = opening.longestMs()
        val received = opening.received()
        val newestBy = drawn + 5_000_000_000L
        var newest: Long? = null
        while (SystemClock.elapsedRealtimeNanos() < newestBy) {
            if (shows(mark)) {
                newest = SystemClock.elapsedRealtimeNanos()
                break
            }
            awaitFrame()
        }
        return reply {
            put("drawn_ms", (drawn - began) / 1e6)
            put("newest_ms", newest?.let { (it - began) / 1e6 })
            put("stretch_ms", stretch)
            put("rx_bytes", received)
        }
    }

    /**
     * Goes to the open chat's newest row, as its jump-to-newest control
     * does, and answers once a frame shows `mark`.
     */
    private suspend fun newest(obj: JsonObject): String {
        val mark = obj.string("mark") ?: return error("newest requires 'mark'")
        val deadline = SystemClock.elapsedRealtimeNanos() + 30_000_000_000L
        while (!shows(mark)) {
            if (SystemClock.elapsedRealtimeNanos() > deadline) {
                return error("the chat never showed \"$mark\"")
            }
            val jump = roots().firstNotNullOfOrNull { root ->
                find(root) { it.config.getOrNull(SemanticsProperties.TestTag) == TO_NEWEST }
            }?.config?.getOrNull(SemanticsActions.OnClick)?.action
            if (jump != null) {
                jump.invoke()
            } else {
                feed()?.config?.getOrNull(SemanticsActions.ScrollBy)?.action?.invoke(0f, 100_000f)
            }
            awaitFrame()
            awaitFrame()
        }
        return reply { put("newest", true) }
    }

    /**
     * Pages back through the open conversation, a screen at a time: each
     * page timed from the scroll to the first frame that moved, until the
     * top or `pages` pages. A page that only moves once older rows arrive
     * waits for them, five seconds at most.
     */
    private suspend fun scroll(pages: Int): String {
        val window = DoorHost.benchActivity()?.window ?: return error("no activity on screen")
        val feed = feed() ?: return error("no conversation feed on screen")
        val scrollBy = feed.config.getOrNull(SemanticsActions.ScrollBy)?.action
            ?: return error("the feed does not scroll")
        val height = feed.boundsInRoot.height * 0.9f
        val running = Probe(window).also { it.start() }
        val times = mutableListOf<Double>()
        for (page in 0 until pages) {
            val before = signature()
            val began = SystemClock.elapsedRealtimeNanos()
            scrollBy.invoke(0f, -height)
            val deadline = began + 5_000_000_000L
            var moved = false
            while (SystemClock.elapsedRealtimeNanos() < deadline) {
                awaitFrame()
                if (signature() != before) {
                    moved = true
                    break
                }
            }
            if (!moved) break
            times.add((SystemClock.elapsedRealtimeNanos() - began) / 1e6)
        }
        return reply {
            put("pages", times.size)
            put("page_ms", JsonArray(times.map { JsonPrimitive(it) }))
            running.stop(this)
        }
    }

    /**
     * Opens the lowest folded row on screen that opens on a tap and whose
     * tag starts with one of `tags` (a folded run today; a folded turn's
     * line once turns fold),
     * paging back up to five screens to find one, and answers the time
     * from the tap to the first frame that draws it open. A row that does
     * not read as open within five seconds of the tap is not found: a tap
     * that did nothing must not pass for a sample.
     */
    private suspend fun fold(obj: JsonObject): String {
        val activity = DoorHost.benchActivity() ?: return error("no activity on screen")
        val window = activity.window
        val tags = (obj["tags"] as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
            ?: listOf("chat.row.run")
        // A row that opens in place says whether it is open, in the chat's
        // own words, looked up by name: the features module's resources are
        // merged into the app's, whose debug code does not see their class.
        val word = { name: String ->
            activity.getString(activity.resources.getIdentifier(name, "string", activity.packageName))
        }
        val folded = word("state_collapsed")
        val open = word("state_expanded")
        for (attempt in 0..5) {
            val target = lowestTagged(tags) { it.config.getOrNull(SemanticsProperties.StateDescription) == folded }
            val opener = target?.let(::clickable)
            val click = opener?.config?.getOrNull(SemanticsActions.OnClick)?.action
            if (target != null && opener != null && click != null) {
                val before = signature()
                val running = Probe(window).also { it.start() }
                val began = SystemClock.elapsedRealtimeNanos()
                click.invoke()
                val deadline = began + 5_000_000_000L
                var opened = false
                while (SystemClock.elapsedRealtimeNanos() < deadline) {
                    awaitFrame()
                    if (stateOf(opener.id) == open && signature() != before) {
                        opened = true
                        break
                    }
                }
                val drawn = SystemClock.elapsedRealtimeNanos()
                if (!opened) {
                    running.stop()
                    return reply {
                        put("found", false)
                        put("tag", target.config.getOrNull(SemanticsProperties.TestTag) ?: "")
                        put("reason", "the row did not draw open within five seconds of the tap")
                    }
                }
                return reply {
                    put("found", true)
                    put("tag", target.config.getOrNull(SemanticsProperties.TestTag) ?: "")
                    put("drawn_ms", (drawn - began) / 1e6)
                    running.stop(this)
                }
            }
            val feed = feed() ?: break
            val scrollBy = feed.config.getOrNull(SemanticsActions.ScrollBy)?.action ?: break
            scrollBy.invoke(0f, -feed.boundsInRoot.height * 0.9f)
            awaitFrame()
            awaitFrame()
        }
        return reply { put("found", false) }
    }

    // --- reading the screen ---------------------------------------------------

    private fun roots(): List<SemanticsNode> =
        DoorHost.benchRoots().map { (_, root: RootForTest) -> root.semanticsOwner.rootSemanticsNode }

    private fun shows(mark: String): Boolean = roots().any { root -> find(root) { node -> textOf(node).contains(mark) } != null }

    /** The open-or-folded word of the node `id` names, as it is drawn now. */
    private fun stateOf(id: Int): String? = roots().firstNotNullOfOrNull { root ->
        find(root) { it.id == id }
    }?.config?.getOrNull(SemanticsProperties.StateDescription)

    private fun feed(): SemanticsNode? = roots().asReversed().firstNotNullOfOrNull { root ->
        find(root) { it.config.getOrNull(SemanticsProperties.TestTag) == FEED }
    }

    /** What the feed draws, as the texts and places of its rows: a page moved when this did. */
    private fun signature(): List<Pair<String, Float>> {
        val feed = feed() ?: return emptyList()
        val out = mutableListOf<Pair<String, Float>>()
        fun walk(node: SemanticsNode) {
            val text = textOf(node)
            if (text.isNotEmpty()) out.add(text to node.boundsInRoot.top)
            node.children.forEach(::walk)
        }
        walk(feed)
        return out
    }

    /**
     * The lowest row on screen tagged with one of `tags` whose tap target
     * `accepts` says may be tapped.
     */
    private fun lowestTagged(tags: List<String>, accepts: (SemanticsNode) -> Boolean): SemanticsNode? {
        val feed = feed() ?: return null
        val visible = feed.boundsInRoot
        var lowest: SemanticsNode? = null
        fun walk(node: SemanticsNode) {
            val tag = node.config.getOrNull(SemanticsProperties.TestTag)
            val bounds = node.boundsInRoot
            if (tag != null && tags.any { tag.startsWith(it) } && clickable(node)?.let(accepts) == true &&
                bounds.top >= visible.top && bounds.bottom <= visible.bottom &&
                (lowest == null || bounds.top > lowest!!.boundsInRoot.top)
            ) {
                lowest = node
            }
            node.children.forEach(::walk)
        }
        walk(feed)
        return lowest
    }

    /** What a tap on `node` reaches: itself, a descendant or an ancestor that opens on a click. */
    private fun clickable(node: SemanticsNode): SemanticsNode? {
        fun opens(candidate: SemanticsNode) = candidate.config.getOrNull(SemanticsActions.OnClick) != null
        find(node, ::opens)?.let { return it }
        var parent = node.parent
        while (parent != null) {
            if (opens(parent)) return parent
            parent = parent.parent
        }
        return null
    }

    private fun textOf(node: SemanticsNode): String {
        val texts = node.config.getOrNull(SemanticsProperties.Text) ?: return ""
        return texts.joinToString("\n") { it.text }
    }

    private fun find(node: SemanticsNode, predicate: (SemanticsNode) -> Boolean): SemanticsNode? {
        if (predicate(node)) return node
        for (child in node.children) {
            find(child, predicate)?.let { return it }
        }
        return null
    }

    private suspend fun awaitFrame() {
        val next = CompletableDeferred<Unit>()
        Choreographer.getInstance().postFrameCallback { next.complete(Unit) }
        next.await()
    }

    private fun reply(build: JsonObjectBuilder.() -> Unit): String =
        buildJsonObject {
            put("kind", "bench")
            build()
        }.toString()

    private fun error(message: String): String =
        buildJsonObject {
            put("kind", "error")
            put("message", message)
        }.toString()

    private fun JsonObject.string(key: String): String? =
        (this[key] as? JsonPrimitive)?.takeUnless { it is JsonNull }?.contentOrNull

    private fun JsonObject.int(key: String): Int? = (this[key] as? JsonPrimitive)?.intOrNull

    private fun JsonObject.boolean(key: String): Boolean? = (this[key] as? JsonPrimitive)?.booleanOrNull

    private fun JsonObject.double(key: String): Double? = (this[key] as? JsonPrimitive)?.doubleOrNull

    private const val FEED = "chat.feed"
    private const val TO_NEWEST = "chat.toNewest"

    /** Texts the feed draws once a chat's rows are on screen, not a notice. */
    private const val ROWS_DRAWN = 3

    private val MEMORY_PARTS = listOf(
        "java_heap_kb" to "summary.java-heap",
        "native_heap_kb" to "summary.native-heap",
        "code_kb" to "summary.code",
        "graphics_kb" to "summary.graphics",
        "stack_kb" to "summary.stack",
        "other_kb" to "summary.private-other",
        "system_kb" to "summary.system",
    )

    /** An object's address in a looper's line, which would part one handler's messages from another's. */
    private val ADDRESS = Regex("@[0-9a-f]+|\\{[0-9a-f]+\\}")

    /** The handler a frame's message goes to, in a looper's line. */
    private const val FRAME_HANDLER = "Choreographer\$FrameHandler"

    /** The frame of a 120 Hz screen. */
    private const val FRAME_BUDGET_NS = 8_300_000L

    /** What the app does over a stretch, as the app itself measures it. */
    private class Probe(private val window: Window) {
        private val started = SystemClock.elapsedRealtimeNanos()
        private var dispatching = 0L
        private var busyNs = 0L
        private var longestNs = 0L
        /** Busy time by what the message went to, its handler and callback without their addresses. */
        private val byTarget = mutableMapOf<String, Long>()

        /** Busy time outside the frames. */
        private var otherNs = 0L
        private var target = ""
        private val printer = Printer { line ->
            // The looper writes ">>>>> Dispatching to <handler> <callback>: <what>"
            // before a message and "<<<<< Finished ..." after it.
            val now = SystemClock.elapsedRealtimeNanos()
            if (line.startsWith(">")) {
                dispatching = now
                target = line.removePrefix(">>>>> Dispatching to ").replace(ADDRESS, "")
            } else if (line.startsWith("<") && dispatching != 0L) {
                val took = now - dispatching
                busyNs += took
                if (took > longestNs) longestNs = took
                byTarget[target] = (byTarget[target] ?: 0L) + took
                if (!target.contains(FRAME_HANDLER)) otherNs += took
                dispatching = 0L
            }
        }
        /** Each frame's total duration and the app's own CPU share of it. */
        private val frames = mutableListOf<Pair<Long, Long>>()

        /** The frames' time in compose and layout, recording the draw, the sync with the render thread, and its GPU work. */
        private val stages = LongArray(4)
        private val thread = HandlerThread("bench-frames").also { it.start() }
        private val listener = Window.OnFrameMetricsAvailableListener { _, metrics, _ ->
            val total = metrics.getMetric(FrameMetrics.TOTAL_DURATION)
            // What the app's threads did for the frame; the rest is waiting
            // on the display and the GPU, which an emulator's host stands in for.
            val work = listOf(
                FrameMetrics.INPUT_HANDLING_DURATION,
                FrameMetrics.ANIMATION_DURATION,
                FrameMetrics.LAYOUT_MEASURE_DURATION,
                FrameMetrics.DRAW_DURATION,
                FrameMetrics.SYNC_DURATION,
                FrameMetrics.COMMAND_ISSUE_DURATION,
            ).sumOf { metrics.getMetric(it) }
            synchronized(frames) {
                frames.add(total to work)
                stages[0] += metrics.getMetric(FrameMetrics.INPUT_HANDLING_DURATION) +
                    metrics.getMetric(FrameMetrics.ANIMATION_DURATION) +
                    metrics.getMetric(FrameMetrics.LAYOUT_MEASURE_DURATION)
                stages[1] += metrics.getMetric(FrameMetrics.DRAW_DURATION)
                stages[2] += metrics.getMetric(FrameMetrics.SYNC_DURATION)
                stages[3] += metrics.getMetric(FrameMetrics.COMMAND_ISSUE_DURATION) +
                    metrics.getMetric(FrameMetrics.SWAP_BUFFERS_DURATION)
            }
        }
        private val cpuStart = mainThreadCpuMs()
        private val pssStart = Debug.getPss()
        private val rxStart = TrafficStats.getUidRxBytes(Process.myUid())

        fun start() {
            Looper.getMainLooper().setMessageLogging(printer)
            window.addOnFrameMetricsAvailableListener(listener, Handler(thread.looper))
        }

        fun longestMs(): Double = longestNs / 1e6

        fun received(): Long {
            val now = TrafficStats.getUidRxBytes(Process.myUid())
            return if (now < 0 || rxStart < 0) -1 else now - rxStart
        }

        fun stop(into: JsonObjectBuilder? = null) {
            Looper.getMainLooper().setMessageLogging(null)
            runCatching { window.removeOnFrameMetricsAvailableListener(listener) }
            thread.quitSafely()
            val elapsed = (SystemClock.elapsedRealtimeNanos() - started) / 1e6
            val counted = synchronized(frames) { frames.toList() }
            into?.apply {
                put("elapsed_ms", elapsed)
                put("main_busy_ms", busyNs / 1e6)
                // The main thread's own work: every message but the frames,
                // and of each frame what it did before handing it to the
                // render thread. A frame's message also waits for the render
                // thread to take it, which on an emulator is its host's GPU.
                put("main_work_ms", (otherNs + synchronized(frames) { stages[0] + stages[1] + stages[2] }) / 1e6)
                put(
                    "busiest",
                    JsonArray(
                        byTarget.entries.sortedByDescending { it.value }.take(4).map { (target, ns) ->
                            JsonPrimitive("%.0f ms %s".format(ns / 1e6, target))
                        },
                    ),
                )
                put("longest_stretch_ms", longestNs / 1e6)
                put("frames", counted.size)
                synchronized(frames) {
                    put(
                        "frame_stages",
                        "%.0f ms composing, %.0f drawing, %.0f syncing, %.0f issuing".format(
                            stages[0] / 1e6, stages[1] / 1e6, stages[2] / 1e6, stages[3] / 1e6,
                        ),
                    )
                }
                put("frames_over_budget", counted.count { it.second > FRAME_BUDGET_NS })
                put("frames_over_budget_total", counted.count { it.first > FRAME_BUDGET_NS })
                put("longest_frame_ms", (counted.maxOfOrNull { it.second } ?: 0L) / 1e6)
                val pssNow = Debug.getPss()
                put("main_cpu_ms", mainThreadCpuMs() - cpuStart)
                put("pss_kb", pssNow)
                put("pss_growth_kb", pssNow - pssStart)
                // The parts of the footprint as `dumpsys meminfo` sums them.
                val memory = Debug.MemoryInfo().also(Debug::getMemoryInfo)
                for ((key, stat) in MEMORY_PARTS) put(key, memory.getMemoryStat(stat)?.toLongOrNull() ?: -1L)
                put("rx_bytes", received())
            }
        }

        /** The main thread's user and system time so far, from its stat. */
        private fun mainThreadCpuMs(): Double {
            val stat = runCatching {
                File("/proc/self/task/${Process.myPid()}/stat").readText()
            }.getOrNull() ?: return -1.0
            // Fields after the parenthesised name: state is the 3rd field,
            // utime the 14th and stime the 15th.
            val fields = stat.substringAfterLast(')').trim().split(' ')
            val ticks = (fields.getOrNull(11)?.toLongOrNull() ?: 0L) +
                (fields.getOrNull(12)?.toLongOrNull() ?: 0L)
            val perSecond = Os.sysconf(OsConstants._SC_CLK_TCK).coerceAtLeast(1L)
            return ticks * 1000.0 / perSecond
        }
    }
}
