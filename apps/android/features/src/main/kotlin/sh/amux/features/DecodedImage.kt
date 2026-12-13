package sh.amux.features

import android.graphics.BitmapFactory
import android.media.MediaDataSource
import android.media.MediaMetadataRetriever
import android.util.LruCache
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import sh.amux.design.LocalAmuxPhotographed

/** Where an image being drawn from bytes has got to. */
@Immutable
sealed interface DecodedImage {
    /** No bytes yet, or they are still being decoded. */
    data object Pending : DecodedImage

    /** The bytes arrived but are neither an image nor a video this phone can draw. */
    data object Unreadable : DecodedImage

    /** [length] is how long the video it was taken from plays, for one that was. */
    data class Ready(val bitmap: ImageBitmap, val length: String? = null) : DecodedImage

    val bitmapOrNull: ImageBitmap?
        get() = (this as? Ready)?.bitmap
}

/**
 * Draws [bytes] as an image no larger than [maxPx] on its longer side, or,
 * when [crop], on its shorter side.
 *
 * [key] names the image for the shared cache (a blob's hash); without one the
 * image is decoded again whenever [bytes] changes and is not kept.
 */
@Composable
fun rememberDecodedImage(
    bytes: ByteArray?,
    maxPx: Int,
    key: Any? = null,
    crop: Boolean = false,
): DecodedImage = rememberDecodedImage(key = key, maxPx = maxPx, revision = bytes, crop = crop) { bytes }

/**
 * Draws the image [load] returns, no larger than [maxPx] on its longer side;
 * a video is drawn by one of its frames.
 *
 * Decoding a full-size photo takes long enough to drop frames, and an
 * attachment can be many times the screen's size, so the bytes are first
 * read for their bounds, then decoded off the main thread at the largest
 * power-of-two reduction that still covers [maxPx]. Decoded images are kept
 * by [key] in a small cache shared across the app, so a row scrolled back
 * into view or a chip redrawn by the composer draws at once.
 *
 * [load] runs outside composition, on the main thread, whenever [key],
 * [maxPx] or [revision] changes; a caller whose bytes can land later passes
 * something that changes when they do as [revision].
 *
 * An image drawn [crop]ped fills its box and is cut to it, so it is
 * decoded with its shorter side covering [maxPx]; a wide panorama in a square
 * chip would otherwise be stretched up from a few pixels and blur.
 *
 * Under deterministic capture ([LocalAmuxPhotographed]) the image is decoded
 * in place, so a picture or a test sees it in its first frame.
 */
@Composable
fun rememberDecodedImage(
    key: Any?,
    maxPx: Int,
    revision: Any? = null,
    crop: Boolean = false,
    load: () -> ByteArray?,
): DecodedImage {
    val photographed = LocalAmuxPhotographed.current
    val currentLoad by rememberUpdatedState(load)
    val cacheKey = key?.let { DecodedImageKey(it, maxPx, crop) }
    val state = remember(cacheKey, maxPx, crop, revision) {
        val cached = cacheKey?.let(DecodedImages::get)
        mutableStateOf(
            when {
                cached != null -> cached
                photographed -> DecodedImages.decode(load(), maxPx, crop).also { decoded ->
                    if (cacheKey != null && decoded is DecodedImage.Ready) DecodedImages.put(cacheKey, decoded)
                }
                else -> DecodedImage.Pending
            },
        )
    }
    LaunchedEffect(state) {
        if (state.value != DecodedImage.Pending) return@LaunchedEffect
        val bytes = currentLoad() ?: return@LaunchedEffect
        val decoded = withContext(Dispatchers.Default) { DecodedImages.decode(bytes, maxPx, crop) }
        if (cacheKey != null && decoded is DecodedImage.Ready) DecodedImages.put(cacheKey, decoded)
        state.value = decoded
    }
    return state.value
}

/** The longer side of the screen in pixels, the most a full-screen image is drawn at. */
@Composable
fun rememberScreenMaxPx(): Int {
    val configuration = LocalConfiguration.current
    val density = LocalDensity.current
    return remember(configuration.screenWidthDp, configuration.screenHeightDp, density) {
        with(density) { maxOf(configuration.screenWidthDp, configuration.screenHeightDp).dp.roundToPx() }
    }
}

/** [size] in pixels, for an image drawn into a box that size. */
@Composable
fun rememberPx(size: Dp): Int {
    val density = LocalDensity.current
    return remember(size, density) { with(density) { size.roundToPx() } }
}

internal data class DecodedImageKey(val key: Any, val maxPx: Int, val crop: Boolean)

internal object DecodedImages {
    /** Enough for a screenful of thumbnails and a preview or two. */
    private const val MAX_KILOBYTES: Int = 24 * 1024

    private val cache = object : LruCache<DecodedImageKey, DecodedImage.Ready>(MAX_KILOBYTES) {
        override fun sizeOf(key: DecodedImageKey, value: DecodedImage.Ready): Int =
            (value.bitmap.asAndroidBitmap().allocationByteCount / 1024).coerceAtLeast(1)
    }

    fun get(key: DecodedImageKey): DecodedImage.Ready? = cache.get(key)

    fun put(key: DecodedImageKey, image: DecodedImage.Ready) {
        cache.put(key, image)
    }

    internal fun clear() = cache.evictAll()

    fun decode(bytes: ByteArray?, maxPx: Int, crop: Boolean = false): DecodedImage {
        if (bytes == null) return DecodedImage.Pending
        if (bytes.isEmpty()) return DecodedImage.Unreadable
        val bitmap = runCatching {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            val options = BitmapFactory.Options().apply {
                inSampleSize = sampleSize(bounds.outWidth, bounds.outHeight, maxPx, crop)
            }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap()
        }.getOrNull()
        return bitmap?.let { DecodedImage.Ready(it) } ?: frame(bytes, maxPx, crop) ?: DecodedImage.Unreadable
    }

    /** A video as one of its frames, or null for bytes that are not a video. */
    private fun frame(bytes: ByteArray, maxPx: Int, crop: Boolean): DecodedImage.Ready? = runCatching {
        MediaMetadataRetriever().use { video ->
            video.setDataSource(BytesSource(bytes))
            fun number(key: Int) = video.extractMetadata(key)?.toIntOrNull() ?: 0
            val millis = number(MediaMetadataRetriever.METADATA_KEY_DURATION).toLong()
            val width = number(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)
            val height = number(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)
            val side = maxOf(width, height)
            // The frame is fitted inside a square, so a cropped one asks for
            // a square its shorter side still fills.
            val within = if (crop) maxPx * side / minOf(width, height) else maxPx
            // Past a first frame that is often black, and then from the
            // middle: a recording can start with a stretch that has no
            // picture at all.
            listOf(minOf(1_000L, millis / 10), millis / 2).firstNotNullOfOrNull { at ->
                video.getScaledFrameAtTime(
                    at * 1_000, MediaMetadataRetriever.OPTION_CLOSEST_SYNC, minOf(within, side), minOf(within, side),
                )
            }?.let { DecodedImage.Ready(it.asImageBitmap(), length = clock(millis)) }
        }
    }.getOrNull()

    /** A length as a player says it: `0:04`, `1:02:30`. */
    internal fun clock(millis: Long): String {
        val whole = (millis + 500) / 1_000
        val (minutes, seconds) = whole / 60 % 60 to whole % 60
        return if (whole >= 3_600) "%d:%02d:%02d".format(whole / 3_600, minutes, seconds) else "%d:%02d".format(minutes, seconds)
    }

    private class BytesSource(private val bytes: ByteArray) : MediaDataSource() {
        override fun getSize(): Long = bytes.size.toLong()

        override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
            if (position >= bytes.size) return -1
            val count = minOf(size, bytes.size - position.toInt())
            bytes.copyInto(buffer, offset, position.toInt(), position.toInt() + count)
            return count
        }

        override fun close() = Unit
    }

    /**
     * The largest power of two that keeps the longer side at or above
     * [maxPx], or the shorter side when the image is drawn [crop]ped.
     */
    fun sampleSize(width: Int, height: Int, maxPx: Int, crop: Boolean = false): Int {
        val side = if (crop) minOf(width, height) else maxOf(width, height)
        if (side <= 0 || maxPx <= 0) return 1
        var sample = 1
        while (side / (sample * 2) >= maxPx) {
            sample *= 2
        }
        return sample
    }
}
