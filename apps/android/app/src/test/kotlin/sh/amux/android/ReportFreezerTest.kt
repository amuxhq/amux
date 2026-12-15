package sh.amux.android

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Color
import android.view.PixelCopy
import android.view.View
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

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
}
