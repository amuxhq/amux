package sh.amux.core.mirror

import androidx.compose.runtime.Stable
import sh.amux.appphone.PhoneChanges
import sh.amux.appphone.PhoneFrame
import sh.amux.appphone.PhonePart

/**
 * The phone app's screen as its views read it: a copy of the core's, kept
 * level by what the core hands over and changed by nothing else.
 */
@Stable
class PhoneMirror(first: PhoneChanges) {
    val frame: FrameMirror
    val shared: SharedMirror

    init {
        val opened = requireNotNull(first.opened) { "a screen starts whole" }
        frame = FrameMirror(opened.frame)
        shared = SharedMirror(opened.pages)
        apply(first)
    }

    /** Brings it level. What only the platform can do is left to whoever runs the core. */
    fun apply(changes: PhoneChanges) {
        changes.frame.forEach(frame::set)
        shared.apply(changes.shared)
    }
}

/** What of the phone's screen no other app has: its tabs, its stack of pages, its sheet. */
@Stable
class FrameMirror internal constructor(whole: PhoneFrame) {
    val tab = Part(whole.tab)
    val tabs = Part(whole.tabs)
    val stack = Part(whole.stack)
    val back = Part(whole.back)
    val sheet = Part(whole.sheet)
    val offers = Part(whole.offers)
    val waiting = Part(whole.waiting)
    val notMade = Part(whole.notMade)
    val gone = Part(whole.gone)
    val keys = Part(whole.keys)
    val offer = Part(whole.offer)

    /** All of it at once, for a test to compare. */
    val whole: PhoneFrame
        get() = PhoneFrame(
            tab = tab.value,
            tabs = tabs.value,
            stack = stack.value,
            back = back.value,
            sheet = sheet.value,
            offers = offers.value,
            waiting = waiting.value,
            notMade = notMade.value,
            gone = gone.value,
            keys = keys.value,
            offer = offer.value,
        )

    internal fun set(part: PhonePart) {
        when (part) {
            is PhonePart.Tab -> tab.set(part.v1)
            is PhonePart.Tabs -> tabs.set(part.v1)
            is PhonePart.Stack -> stack.set(part.v1)
            is PhonePart.Back -> back.set(part.v1)
            is PhonePart.Sheet -> sheet.set(part.v1)
            is PhonePart.Offers -> offers.set(part.v1)
            is PhonePart.Waiting -> waiting.set(part.v1)
            is PhonePart.NotMade -> notMade.set(part.v1)
            is PhonePart.Gone -> gone.set(part.v1)
            is PhonePart.Keys -> keys.set(part.v1)
            is PhonePart.AccountOffer -> offer.set(part.v1)
        }
    }
}
