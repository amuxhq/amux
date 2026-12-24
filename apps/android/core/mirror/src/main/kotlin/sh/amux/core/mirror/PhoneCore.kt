package sh.amux.core.mirror

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.util.concurrent.atomic.AtomicBoolean
import sh.amux.appcore.Effect
import sh.amux.appcore.HostNews
import sh.amux.appphone.PhoneChanges
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.PhonePlace
import sh.amux.bridge.DrawnPage
import sh.amux.bridge.DrawnSheet
import sh.amux.bridge.FileRead
import sh.amux.bridge.PageHost
import sh.amux.bridge.PhoneAppInterface
import sh.amux.bridge.ReadFile
import sh.amux.bridge.Woken
import sh.amux.wire.ByteKey

/**
 * Runs the phone's core and keeps its screen level.
 *
 * The main thread steps the core for what the person does, and shows what
 * that changed in the same turn. A thread of its own steps it for what the
 * devices say, then has the main thread take what changed, once however much
 * of it there is.
 *
 * [post] runs a block on the main thread; [run] does, on the main thread,
 * what only the platform can.
 */
class PhoneCore(
    private val app: PhoneAppInterface,
    private val post: (() -> Unit) -> Unit,
    private val run: (Effect) -> Unit,
    private val onShow: (PhoneMirror) -> Unit = {},
) {
    val mirror: PhoneMirror

    /** The sheet there is to be with a page of the toolkit's in it. */
    var sheet: DrawnSheet? by mutableStateOf(null)
        private set

    init {
        val first = app.take()
        mirror = PhoneMirror(first)
        onShow(mirror)
        first.effects.forEach(run)
        follow()
    }

    /** The person did something. */
    fun send(intent: PhoneIntent) = show(app.send(intent))

    /** The platform said something only it knows. */
    fun host(news: HostNews) = show(app.host(news))

    /** A page drawn by the core's own toolkit; none where the app has its own. */
    fun page(place: PhonePlace, host: PageHost): DrawnPage? = app.page(place, host)

    /** A picture's or an attachment's bytes, once they are here. */
    fun blob(hash: ByteKey): ByteArray? = app.blob(hash)

    /** What was read of a file a screen names. */
    fun file(content: ByteKey): ReadFile? = app.file(content)

    /** What became of a file the core had the platform read. Off the main thread: the bytes are hashed here. */
    fun fileRead(source: ULong, read: FileRead) = app.fileRead(source, read)

    /** What is kept under a name the core asked after, if anything is. From any thread. */
    fun kept(name: String, bytes: ByteArray?) = app.kept(name, bytes)

    /** Lets every call go and ends the thread. */
    fun stop() = app.stop()

    /** The screen first, so what the platform does finds it as the core has it. */
    private fun show(changes: PhoneChanges) {
        mirror.apply(changes)
        onShow(mirror)
        changes.effects.forEach(run)
        sheet = app.sheet()
        app.levelPages()
    }

    private fun follow() {
        // A turn of the main thread is already on its way to take it.
        val taking = AtomicBoolean(false)
        Thread({
            while (app.waitWake(-1) != Woken.STOPPED) {
                if (!app.pump() || taking.getAndSet(true)) continue
                post {
                    taking.set(false)
                    show(app.take())
                }
            }
        }, "amux-core").apply {
            isDaemon = true
            priority = Thread.MAX_PRIORITY
            start()
        }
    }
}
