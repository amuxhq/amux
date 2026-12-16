package sh.amux.android

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import java.io.FileNotFoundException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong
import sh.amux.appcore.Picked

/**
 * Files the person picked and the picture of the frozen screen, under the
 * numbers the core knows them by until it asks for their bytes.
 */
class PickedFiles(private val context: Context) {
    private sealed interface Held {
        class Content(val uri: Uri) : Held
        class Bytes(val bytes: ByteArray) : Held
    }

    private val last = AtomicLong(0)
    private val held = ConcurrentHashMap<Long, Held>()

    /** A file the system's picker handed over, not read yet. */
    fun content(uri: Uri): Picked {
        val resolver = context.contentResolver
        var name = uri.lastPathSegment ?: "file"
        var size = 0L
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { row ->
            if (row.moveToFirst()) {
                row.getString(0)?.let { name = it }
                if (!row.isNull(1)) size = row.getLong(1)
            }
        }
        val mime = resolver.getType(uri) ?: "application/octet-stream"
        return Picked(source = hold(Held.Content(uri)), name = name, mime = mime, size = size.toULong())
    }

    /**
     * The screen as it froze, in place of the one before. A report may read
     * it again (sent once more after it did not go), so it stays until the
     * screen freezes again.
     */
    fun picture(png: ByteArray): ULong {
        held.entries.removeIf { it.value is Held.Bytes }
        return hold(Held.Bytes(png))
    }

    /** A picture of the screen held as [source], to draw a report over. */
    fun picture(source: ULong): ByteArray? = (held[source.toLong()] as? Held.Bytes)?.bytes

    /** Reads one the core asked for: a picked file once, a picture of the screen as often as asked. Off the main thread. */
    fun read(source: ULong): Result<ByteArray> = runCatching {
        when (val one = held[source.toLong()]) {
            is Held.Content -> {
                held.remove(source.toLong())
                context.contentResolver.openInputStream(one.uri)?.use { it.readBytes() }
                    ?: throw FileNotFoundException(one.uri.toString())
            }
            is Held.Bytes -> one.bytes
            null -> throw FileNotFoundException("nothing is held as $source")
        }
    }

    private fun hold(what: Held): ULong {
        val source = last.incrementAndGet()
        held[source] = what
        return source.toULong()
    }
}
