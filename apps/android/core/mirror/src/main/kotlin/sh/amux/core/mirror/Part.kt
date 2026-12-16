package sh.amux.core.mirror

import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.neverEqualPolicy
import androidx.compose.runtime.snapshots.SnapshotStateList

/**
 * One part of a whole the core hands over one part at a time, such as a
 * chat's composer. A view that reads it is drawn again when it moves, and
 * for nothing else: typing moves the composer and leaves the feed alone.
 *
 * The core hands over only what moved, so every hand-over is a change and
 * none is compared again here.
 */
@Stable
class Part<T> internal constructor(first: T) {
    private val state = mutableStateOf(first, neverEqualPolicy())

    val value: T get() = state.value

    internal fun set(now: T) {
        state.value = now
    }
}

/**
 * Rows that went, rows that came, then rows that changed where they are,
 * each place counted as the list stands at that moment.
 */
internal fun <T> SnapshotStateList<T>.move(
    removed: List<UInt>,
    inserted: List<Pair<UInt, T>>,
    changed: List<Pair<UInt, T>>,
) {
    for (at in removed) removeAt(at.toInt())
    if (inserted.size > 1 && isContiguousInsert(inserted)) {
        addAll(inserted.first().first.toInt(), inserted.map { it.second })
    } else {
        for ((at, row) in inserted) add(at.toInt(), row)
    }
    for ((at, row) in changed) set(at.toInt(), row)
}

private fun <T> isContiguousInsert(inserted: List<Pair<UInt, T>>): Boolean {
    var expected = inserted.first().first
    for ((at, _) in inserted) {
        if (at != expected) return false
        expected += 1u
    }
    return true
}

internal fun <T> rows(): SnapshotStateList<T> = mutableStateListOf()
