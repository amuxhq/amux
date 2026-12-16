package sh.amux.android

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.view.PixelCopy
import android.view.View
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.appcore.Area

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ReportFreezerTest {
    private fun setupSizedActivity(): Activity {
        val controller = Robolectric.buildActivity(Activity::class.java).setup()
        val activity = controller.get()
        val decor = activity.window.decorView
        decor.measure(
            View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(200, View.MeasureSpec.EXACTLY),
        )
        decor.layout(0, 0, 120, 200)
        return activity
    }

    @Test
    fun pixelCopyTimeoutUsesFreshFallbackBitmapAndLateCallbackRecyclesSafely() {
        val activity = setupSizedActivity()
        var pixelCopyBitmap: Bitmap? = null
        var lateListener: PixelCopy.OnPixelCopyFinishedListener? = null

        val captured = ReportFreezer.captureWindowBitmap(
            activity = activity,
            pixelCopyRequester = { _, dest, listener, _ ->
                pixelCopyBitmap = dest
                lateListener = listener
            },
            timeoutMs = 10L,
            drawFallback = { _, canvas -> canvas.drawColor(Color.LTGRAY) },
        )

        assertNotNull(captured.bitmap)
        val fallback = captured.bitmap!!
        assertNotNull(pixelCopyBitmap)
        val copyBmp = pixelCopyBitmap!!
        assertNotSame("fallback must allocate its own bitmap instead of reusing PixelCopy bitmap", copyBmp, fallback)
        assertFalse("PixelCopy bitmap must stay unrecycled until its callback finishes", copyBmp.isRecycled)

        lateListener!!.onPixelCopyFinished(PixelCopy.SUCCESS)
        assertTrue("late callback must recycle abandoned PixelCopy bitmap", copyBmp.isRecycled)
        assertFalse("fallback bitmap must remain valid for background PNG encoding", fallback.isRecycled)

        val png = ReportFreezer.encodeAndRecycleBitmap(fallback)
        assertTrue("fallback bitmap should encode to non-empty PNG", png.isNotEmpty())
        assertTrue("encoder must recycle bitmap when done", fallback.isRecycled)
    }

    @Test
    fun failedPixelCopyAndFailingDrawFallbackReturnNullBitmapInsteadOfBlankPng() {
        val activity = setupSizedActivity()
        var pixelCopyBitmap: Bitmap? = null

        val captured = ReportFreezer.captureWindowBitmap(
            activity = activity,
            pixelCopyRequester = { _, dest, listener, _ ->
                pixelCopyBitmap = dest
                listener.onPixelCopyFinished(PixelCopy.ERROR_SOURCE_NO_DATA)
            },
            timeoutMs = 50L,
            drawFallback = { _, _ -> throw IllegalStateException("surface destroyed") },
        )

        assertNull("both capture paths failed -> bitmap must be null so report records frame absent", captured.bitmap)
        assertTrue("failed PixelCopy bitmap must be recycled", pixelCopyBitmap!!.isRecycled)
    }

    @Test
    fun screenshotRedactionPaintsHiddenAreasBlackAndLeavesRestUntouched() {
        val source = Bitmap.createBitmap(100, 80, Bitmap.Config.ARGB_8888).apply {
            eraseColor(Color.WHITE)
        }
        val png = ReportFreezer.encodeAndRecycleBitmap(source)

        // No hidden areas returns the original bytes without re-encoding.
        assertSame(png, PhonePlatform.blackedOut(png, emptyList()))

        val redactedBytes = PhonePlatform.blackedOut(
            png = png,
            hidden = listOf(
                Area(x = 10.0, y = 20.0, width = 30.0, height = 25.0),
                Area(x = 60.0, y = 5.0, width = 15.0, height = 10.0),
            ),
        )
        val redacted = BitmapFactory.decodeByteArray(redactedBytes, 0, redactedBytes.size)
        assertNotNull("redacted bytes must decode as a valid PNG", redacted)
        try {
            assertEquals(100, redacted!!.width)
            assertEquals(80, redacted.height)

            // Inside first hidden area [10..39, 20..44]
            assertEquals(Color.BLACK, redacted.getPixel(10, 20))
            assertEquals(Color.BLACK, redacted.getPixel(25, 32))
            assertEquals(Color.BLACK, redacted.getPixel(39, 44))

            // Inside second hidden area [60..74, 5..14]
            assertEquals(Color.BLACK, redacted.getPixel(60, 5))
            assertEquals(Color.BLACK, redacted.getPixel(74, 14))

            // Outside hidden areas remains untouched
            assertEquals(Color.WHITE, redacted.getPixel(0, 0))
            assertEquals(Color.WHITE, redacted.getPixel(9, 20))
            assertEquals(Color.WHITE, redacted.getPixel(40, 20))
            assertEquals(Color.WHITE, redacted.getPixel(10, 19))
            assertEquals(Color.WHITE, redacted.getPixel(10, 45))
            assertEquals(Color.WHITE, redacted.getPixel(59, 5))
            assertEquals(Color.WHITE, redacted.getPixel(75, 14))
            assertEquals(Color.WHITE, redacted.getPixel(99, 79))
        } finally {
            redacted?.recycle()
        }
    }
}
