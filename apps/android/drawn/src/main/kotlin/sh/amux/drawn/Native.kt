package sh.amux.drawn

import android.os.Bundle
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import java.nio.ByteBuffer

/**
 * What `crates/gui-android/src/view.rs` answers, each about the page whose
 * number comes first. Times are in nanoseconds of [System.nanoTime], places
 * in pixels of the view.
 */
internal object Native {
    init {
        System.loadLibrary("amux_app")
    }

    @JvmStatic external fun attach(page: Long, host: PageView)

    @JvmStatic external fun stand(
        page: Long,
        now: Long,
        sizes: FloatArray,
        dark: Boolean,
        contrast: Boolean,
        still: Boolean,
        halves: Boolean,
    ): Boolean

    @JvmStatic external fun touch(page: Long, x: Float, y: Float, at: Long, how: Int)
    @JvmStatic external fun chosen(page: Long, number: Int)
    @JvmStatic external fun menuClosed(page: Long)
    @JvmStatic external fun tall(page: Long, view: Long, height: Float)
    @JvmStatic external fun hasKeys(page: Long, view: Long, has: Boolean)
    @JvmStatic external fun wants(page: Long, into: LongArray)
    @JvmStatic external fun announcement(page: Long): String
    @JvmStatic external fun grips(page: Long): IntArray
    @JvmStatic external fun whole(page: Long): Float
    @JvmStatic external fun overWords(page: Long): PageMenu?
    @JvmStatic external fun held(page: Long, x: Float, y: Float): PageMenu?
    @JvmStatic external fun isView(page: Long, x: Float, y: Float): Boolean

    @JvmStatic external fun frame(page: Long, now: Long): IntArray?
    @JvmStatic external fun places(page: Long): FloatArray
    @JvmStatic external fun fontPath(page: Long, font: Long): String?
    @JvmStatic external fun fontBytes(page: Long, font: Long): ByteBuffer
    @JvmStatic external fun fontWays(page: Long, font: Long): String
    @JvmStatic external fun pixelsSize(page: Long, pixels: Long, into: IntArray)
    @JvmStatic external fun pixels(page: Long, pixels: Long): ByteBuffer

    @JvmStatic external fun accessShown(page: Long, host: View)
    @JvmStatic external fun accessNode(page: Long, host: View, id: Int): AccessibilityNodeInfo?
    @JvmStatic external fun accessFocus(page: Long, host: View, of: Int): AccessibilityNodeInfo?
    @JvmStatic external fun accessDoes(page: Long, host: View, id: Int, action: Int, with: Bundle?): Boolean
    @JvmStatic external fun accessHover(page: Long, host: View, action: Int, x: Float, y: Float): Boolean
}
