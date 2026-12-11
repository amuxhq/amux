package sh.amux.store

import java.io.File

const val MAX_BLOBS = 1024
val defaultRoot = File("/tmp")
private var opened = 0

typealias Blobs = Map<String, ByteArray>

/** A store of blobs, by name. */
@Suppress("unused")
class Store(private val root: File) : Backend {
    private val blobs = mutableMapOf<String, ByteArray>()

    init {
        root.mkdirs()
    }

    constructor(path: String) : this(File(path))

    // Reads one blob.
    override fun read(name: String): ByteArray? = blobs[name]

    fun put(name: String, blob: ByteArray) {
        fun fits(): Boolean = blobs.size < MAX_BLOBS
        val listener = object : Listener {
            override fun changed() {
                println(name)
            }
        }
        blobs.computeIfAbsent(name) {
            blob
        }
        opened = 1
    }

    companion object {
        const val LIMIT = 3

        fun open(): Store = Store("/tmp")
    }
}

interface Backend {
    fun read(name: String): ByteArray?
}

fun interface Listener {
    fun changed()
}

enum class Kind {
    SMALL,
    LARGE;

    fun isLarge(): Boolean = this == LARGE
}

sealed interface Outcome {
    data object Done : Outcome

    data class Failed(val why: String) : Outcome
}

object Registry {
    fun find(name: String): Store? = null
}

val Kind.label: String
    get() = when (this) {
        Kind.SMALL -> "small"
        Kind.LARGE -> "large"
    }

fun <T> List<T>.second(): T = this[1]

suspend fun openStore(root: File): Store {
    return Store(root)
}
