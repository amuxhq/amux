package sh.amux.android

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Handler
import android.os.HandlerThread
import android.view.PixelCopy
import android.view.View
import android.view.Window
import android.view.inspector.WindowInspector
import java.io.ByteArrayOutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * Captures the active [Activity] window into a [Bitmap] (using API 34+
 * [PixelCopy] with race-free bitmap ownership, a fresh [View.draw] fallback,
 * and off-main-thread PNG compression) for problem reports.
 */
internal object ReportFreezer {
    internal fun interface PixelCopyRequester {
        fun request(
            window: Window,
            dest: Bitmap,
            listener: PixelCopy.OnPixelCopyFinishedListener,
            handler: Handler,
        )
    }

    internal data class CapturedBitmap(
        val bitmap: Bitmap?,
        val widthDp: Double,
        val heightDp: Double,
        val scale: Double,
    )

    private const val PIXEL_COPY_TIMEOUT_MS: Long = 500L

    private val PlatformPixelCopyRequester = PixelCopyRequester { window, dest, listener, handler ->
        PixelCopy.request(window, dest, listener, handler)
    }

    private val pixelCopyHandler: Handler by lazy {
        val thread = HandlerThread("amux-pixel-copy").apply {
            isDaemon = true
            start()
        }
        Handler(thread.looper)
    }

    internal fun captureWindowBitmap(
        activity: Activity,
        pixelCopyRequester: PixelCopyRequester = PlatformPixelCopyRequester,
        timeoutMs: Long = PIXEL_COPY_TIMEOUT_MS,
        drawFallback: (View, Canvas) -> Unit = { view, canvas -> view.draw(canvas) },
    ): CapturedBitmap {
        val metrics = activity.resources.displayMetrics
        val density = metrics.density.takeIf { it > 0f } ?: 1f
        val window = activity.window
        val decor = window?.decorView
        val widthPx = decor?.width?.takeIf { it > 0 } ?: metrics.widthPixels.coerceAtLeast(1)
        val heightPx = decor?.height?.takeIf { it > 0 } ?: metrics.heightPixels.coerceAtLeast(1)
        val widthDp = widthPx.toDouble() / density.toDouble()
        val heightDp = heightPx.toDouble() / density.toDouble()

        if (decor == null || decor.width <= 0 || decor.height <= 0) {
            return CapturedBitmap(
                bitmap = null,
                widthDp = widthDp,
                heightDp = heightDp,
                scale = density.toDouble(),
            )
        }

        val captured = try {
            captureWithPixelCopy(window, decor, widthPx, heightPx, pixelCopyRequester, timeoutMs)
        } catch (_: Throwable) {
            null
        } ?: try {
            captureWithViewDraw(decor, widthPx, heightPx, drawFallback)
        } catch (_: Throwable) {
            null
        }

        if (captured != null) {
            compositeOverlays(decor, captured)
        }

        return CapturedBitmap(
            bitmap = captured,
            widthDp = widthDp,
            heightDp = heightDp,
            scale = density.toDouble(),
        )
    }

    private fun captureWithPixelCopy(
        window: Window,
        decor: View,
        widthPx: Int,
        heightPx: Int,
        pixelCopyRequester: PixelCopyRequester,
        timeoutMs: Long,
    ): Bitmap? {
        val bitmap = Bitmap.createBitmap(widthPx, heightPx, Bitmap.Config.ARGB_8888)
        val latch = CountDownLatch(1)
        val copyStatus = AtomicInteger(PixelCopy.ERROR_UNKNOWN)
        val abandoned = AtomicBoolean(false)
        try {
            pixelCopyRequester.request(
                window,
                bitmap,
                { status ->
                    if (abandoned.get()) {
                        bitmap.recycle()
                    } else {
                        copyStatus.set(status)
                        latch.countDown()
                    }
                },
                pixelCopyHandler,
            )
        } catch (_: Throwable) {
            bitmap.recycle()
            return null
        }

        val completed = try {
            latch.await(timeoutMs, TimeUnit.MILLISECONDS)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
            false
        }
        if (!completed) {
            abandoned.set(true)
            return null
        }
        return if (copyStatus.get() == PixelCopy.SUCCESS) {
            bitmap
        } else {
            bitmap.recycle()
            null
        }
    }

    private fun captureWithViewDraw(
        decor: View,
        widthPx: Int,
        heightPx: Int,
        drawFallback: (View, Canvas) -> Unit,
    ): Bitmap {
        val bitmap = Bitmap.createBitmap(widthPx, heightPx, Bitmap.Config.ARGB_8888)
        return try {
            drawFallback(decor, Canvas(bitmap))
            bitmap
        } catch (err: Throwable) {
            bitmap.recycle()
            throw err
        }
    }

    private fun compositeOverlays(decor: View, dest: Bitmap) {
        val overlays = runCatching { WindowInspector.getGlobalWindowViews() }
            .getOrDefault(emptyList())
            .filter { it !== decor && it.visibility == View.VISIBLE && it.width > 0 && it.height > 0 }
        if (overlays.isEmpty()) return

        val mainLoc = IntArray(2)
        decor.getLocationOnScreen(mainLoc)
        val overlayLoc = IntArray(2)
        val canvas = Canvas(dest)
        for (overlay in overlays) {
            runCatching {
                overlay.getLocationOnScreen(overlayLoc)
                canvas.save()
                canvas.translate(
                    (overlayLoc[0] - mainLoc[0]).toFloat(),
                    (overlayLoc[1] - mainLoc[1]).toFloat(),
                )
                overlay.draw(canvas)
                canvas.restore()
            }
        }
    }

    internal fun encodeAndRecycleBitmap(bitmap: Bitmap): ByteArray = try {
        ByteArrayOutputStream().use { out ->
            bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
            out.toByteArray()
        }
    } finally {
        bitmap.recycle()
    }
}
