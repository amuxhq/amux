package sh.amux.core.mirror

import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appcore.HostNews
import sh.amux.appphone.PhoneChanges
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.PhonePlace
import sh.amux.bridge.DrawnPage
import sh.amux.bridge.DrawnSheet
import sh.amux.bridge.FileRead
import sh.amux.bridge.PageHost
import sh.amux.appvalues.Found
import sh.amux.appvalues.Lifecycle
import sh.amux.bridge.PhoneAppInterface
import sh.amux.bridge.ReadFile
import sh.amux.bridge.Woken
import sh.amux.core.mirror.MirrorTest.Companion.assertLevel
import sh.amux.core.mirror.MirrorTest.Companion.visit
import sh.amux.wire.ByteKey

/** The core's own thread and the main thread, keeping one copy of the screen level. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PhoneCoreTest {
    /**
     * Whatever the devices said while the main thread was busy is taken in
     * one turn of it, and the copy ends as the screen the core ends with.
     */
    @Test
    fun whatMovedMeanwhileIsTakenInOneTurn() {
        val (changes, end) = visit("steps-android")
        val app = Recorded(changes.first(), changes.drop(1))
        val turns = LinkedBlockingQueue<() -> Unit>()
        val core = PhoneCore(app, post = { turns.put(it) }, run = {})
        assertTrue(app.said.await(10, TimeUnit.SECONDS))
        val turn = turns.poll(10, TimeUnit.SECONDS)!!
        assertTrue(turns.isEmpty())
        turn()
        assertLevel("steps-android", core.mirror, PhoneMirror(end))
        core.stop()
    }

    /**
     * A page drawn by the core answers a new screen at once, and what that
     * changes comes back while the call lasts: it has to find the copy level.
     */
    @Test
    fun drawnPagesTakeAScreenOnceTheCopyHasIt() {
        val (changes, end) = visit("steps-android")
        val app = Recorded(changes.first(), changes.drop(1))
        val turns = LinkedBlockingQueue<() -> Unit>()
        val core = PhoneCore(app, post = { turns.put(it) }, run = {})
        var levelled = 0
        app.levels = {
            levelled += 1
            assertLevel("steps-android", core.mirror, PhoneMirror(end))
        }
        assertTrue(app.said.await(10, TimeUnit.SECONDS))
        turns.poll(10, TimeUnit.SECONDS)!!()
        assertEquals(1, levelled)
        core.stop()
    }

    /** The core, as far as the thread sees it: a visit's changes, said one by one by the devices. */
    private class Recorded(private val first: PhoneChanges, later: List<PhoneChanges>) : PhoneAppInterface {
        private val coming = LinkedBlockingQueue(later)
        private val ready = mutableListOf<PhoneChanges>()
        private var opened = false
        private val stopped = CountDownLatch(1)

        var levels: () -> Unit = {}

        /** Everything the devices had to say has been stepped. */
        val said = CountDownLatch(1)

        override fun waitWake(timeoutMs: Int): Woken {
            if (coming.isEmpty()) {
                said.countDown()
                stopped.await()
                return Woken.STOPPED
            }
            return Woken.RUNG
        }

        override fun pump(): Boolean = synchronized(this) {
            coming.poll()?.let(ready::add)
            ready.isNotEmpty()
        }

        /** What moved since the last take, in order: the frame's parts and the chats' never speak of each other. */
        override fun take(): PhoneChanges = synchronized(this) {
            if (!opened) {
                opened = true
                return first
            }
            val taken = PhoneChanges(
                opened = null,
                frame = ready.flatMap { it.frame },
                shared = ready.flatMap { it.shared },
                effects = ready.flatMap { it.effects },
            )
            ready.clear()
            taken
        }

        override fun stop() = stopped.countDown()
        override fun levelPages() = levels()

        override fun send(intent: PhoneIntent): PhoneChanges = error("not sent here")
        override fun host(news: HostNews): PhoneChanges = error("not said here")
        override fun page(place: PhonePlace, host: PageHost): DrawnPage? = null
        override fun sheet(): DrawnSheet? = null
        override fun blob(hash: ByteKey): ByteArray? = null
        override fun file(content: ByteKey): ReadFile? = null
        override fun fileRead(source: ULong, read: FileRead) = Unit
        override fun kept(name: String, bytes: ByteArray?) = Unit
        override fun lifecycle(input: Lifecycle) = Unit
        override fun startsASandbox() = false
        override fun discovered(found: List<Found>) = Unit
        override fun warm(host: ByteKey, agent: ByteKey, inBackground: Boolean, timeoutMs: UInt): Boolean = false
    }
}
