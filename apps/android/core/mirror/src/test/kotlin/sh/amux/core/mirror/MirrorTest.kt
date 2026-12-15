package sh.amux.core.mirror

import androidx.compose.runtime.snapshots.Snapshot
import java.io.File
import java.nio.ByteBuffer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appcore.ChatPart
import sh.amux.appcore.SharedMoved
import sh.amux.appphone.FfiConverterTypePhoneChanges
import sh.amux.appphone.PhoneChanges

/** The copy of the screen against the core that made it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MirrorTest {
    /** Whatever moved, in whatever order, the copy ends as the screen the core ends with. */
    @Test
    fun aCopyBroughtLevelStepByStepIsTheWholeScreen() {
        for (phone in PHONES) {
            val (changes, end) = visit(phone)
            assertTrue(phone, changes.size > 40)
            val copy = PhoneMirror(changes.first())
            var files = false
            for (change in changes.drop(1)) {
                assertNull(phone, change.opened)
                copy.apply(change)
                files = files || copy.shared.files.values.any { it.rows.isNotEmpty() }
            }
            assertTrue(phone, copy.shared.chats.values.any { it.rows.size > 20 })
            assertTrue(phone, files)
            assertLevel(phone, copy, PhoneMirror(end))
        }
    }

    /** A key typed draws the composer again and leaves the feed alone. */
    @Test
    fun onlyWhatReadAPartThatMovedIsDrawnAgain() {
        val copy = PhoneMirror(visit(PHONES.first()).second)
        val chat = copy.shared.chats.values.first { it.rows.isNotEmpty() }
        val feed = reads { chat.feed.value }
        val rows = reads { chat.rows.toList() }
        val composer = reads { chat.composer.value }
        val frame = reads { copy.frame.stack.value }

        val changed = mutableSetOf<Any>()
        val watching = Snapshot.registerApplyObserver { moved, _ -> changed.addAll(moved) }
        val written = chat.composer.value.let { it.copy(blank = !it.blank) }
        copy.shared.apply(listOf(SharedMoved.Chat(chat.id, ChatPart.Composer(written))))
        Snapshot.sendApplyNotifications()
        watching.dispose()

        assertTrue(composer.any(changed::contains))
        assertTrue(feed.none(changed::contains))
        assertTrue(rows.none(changed::contains))
        assertTrue(frame.none(changed::contains))
        assertEquals(written, chat.composer.value)
    }

    /** What a view that reads in `read` would be drawn again for. */
    private fun reads(read: () -> Unit): Set<Any> {
        val seen = mutableSetOf<Any>()
        val snapshot = Snapshot.takeSnapshot { seen.add(it) }
        try {
            snapshot.enter(read)
        } finally {
            snapshot.dispose()
        }
        return seen
    }

    internal companion object {
        val PHONES = listOf("steps-android", "steps-iphone")

        /** Everything one long visit handed over, in order, and the whole screen it ended at. */
        fun visit(phone: String): Pair<List<PhoneChanges>, PhoneChanges> {
            val screens = File(System.getenv("AMUX_PHONE_SCREENS"))
            val bytes = ByteBuffer.wrap(File(screens, phone).readBytes())
            val count = bytes.int
            val changes = List(count) { FfiConverterTypePhoneChanges.read(bytes) }
            return changes to FfiConverterTypePhoneChanges.read(bytes)
        }

        /** The copy is the whole screen, part by part. */
        fun assertLevel(phone: String, copy: PhoneMirror, whole: PhoneMirror) {
            assertEquals(phone, whole.frame.whole, copy.frame.whole)
            assertEquals(phone, whole.shared.pages.whole, copy.shared.pages.whole)
            assertEquals(phone, whole.shared.agents.toList(), copy.shared.agents.toList())
            assertEquals(phone, whole.shared.chats.keys.toSet(), copy.shared.chats.keys.toSet())
            for ((id, chat) in whole.shared.chats) {
                val mine = copy.shared.chats.getValue(id)
                assertEquals(phone, chat.parts, mine.parts)
                assertEquals(phone, chat.rows.toList(), mine.rows.toList())
                assertEquals(phone, chat.terminalLines.toList(), mine.terminalLines.toList())
                assertEquals(phone, chat.reviewRows.toList(), mine.reviewRows.toList())
            }
            assertEquals(phone, whole.shared.files.keys.toSet(), copy.shared.files.keys.toSet())
            for ((of, files) in whole.shared.files) {
                val mine = copy.shared.files.getValue(of)
                assertEquals(phone, files.parts, mine.parts)
                assertEquals(phone, files.rows.mapValues { it.value.toList() }, mine.rows.mapValues { it.value.toList() })
            }
        }
    }
}
