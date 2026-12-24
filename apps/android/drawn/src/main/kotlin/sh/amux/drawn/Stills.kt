package sh.amux.drawn

import android.graphics.Bitmap
import android.media.MediaDataSource
import android.media.MediaMetadataRetriever
import java.nio.ByteBuffer

/** Reads a frame of a video. Called from Rust, on a thread nobody waits for. */
internal object Stills {
    /**
     * Its first frame with no side longer than [longest], as rows of red,
     * green, blue and alpha; its width, its height and the video's length in
     * milliseconds go in [size].
     */
    @JvmStatic
    fun read(video: ByteArray, longest: Int, size: IntArray): ByteArray? {
        val read = MediaMetadataRetriever()
        try {
            read.setDataSource(Bytes(video))
            // As it is turned to be watched, and no larger than it was.
            val whole = read.getFrameAtTime(0) ?: return null
            val scale = minOf(1f, longest.toFloat() / maxOf(whole.width, whole.height))
            val frame = Bitmap.createScaledBitmap(
                whole,
                (whole.width * scale).toInt().coerceAtLeast(1),
                (whole.height * scale).toInt().coerceAtLeast(1),
                true,
            )
            val colours = when (frame.config) {
                Bitmap.Config.ARGB_8888 -> frame
                else -> frame.copy(Bitmap.Config.ARGB_8888, false)
            }
            size[0] = colours.width
            size[1] = colours.height
            size[2] = read.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toIntOrNull() ?: 0
            return ByteArray(colours.width * colours.height * 4).also { colours.copyPixelsToBuffer(ByteBuffer.wrap(it)) }
        } finally {
            read.release()
        }
    }

    private class Bytes(private val of: ByteArray) : MediaDataSource() {
        override fun getSize() = of.size.toLong()

        override fun readAt(position: Long, into: ByteArray, offset: Int, size: Int): Int {
            if (position >= of.size) return -1
            val count = minOf(size, of.size - position.toInt())
            of.copyInto(into, offset, position.toInt(), position.toInt() + count)
            return count
        }

        override fun close() = Unit
    }
}
