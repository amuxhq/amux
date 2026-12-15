package sh.amux.testsupport

import java.io.File
import java.nio.ByteBuffer
import sh.amux.appphone.FfiConverterTypePhoneChanges
import sh.amux.appphone.PhoneChanges
import sh.amux.core.mirror.PhoneMirror

/**
 * One long visit the phone's core made in front of devices that live in
 * memory (crates/phone-stories): every hand-over in order, and the whole
 * screen it ended at. A test of the phone's pages draws the screen as it
 * stood at some point of it, so each page is drawn from what the core made.
 */
class PhoneVisit private constructor(val changes: List<PhoneChanges>, val end: PhoneChanges) {
    /** The screen at the first point of the visit where [where] holds. */
    fun at(where: (PhoneMirror) -> Boolean): PhoneMirror {
        val mirror = PhoneMirror(changes.first())
        if (where(mirror)) return mirror
        for (change in changes.drop(1)) {
            mirror.apply(change)
            if (where(mirror)) return mirror
        }
        error("nowhere in the visit")
    }

    companion object {
        /** The visit on an Android phone, or on an iPhone. */
        fun of(phone: String = "android"): PhoneVisit {
            val screens = File(System.getenv("AMUX_PHONE_SCREENS"))
            val bytes = ByteBuffer.wrap(File(screens, "steps-$phone").readBytes())
            val changes = List(bytes.int) { FfiConverterTypePhoneChanges.read(bytes) }
            return PhoneVisit(changes, FfiConverterTypePhoneChanges.read(bytes))
        }
    }
}
