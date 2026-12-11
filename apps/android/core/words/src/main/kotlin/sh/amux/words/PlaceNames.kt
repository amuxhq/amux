package sh.amux.words

import java.util.Locale

/**
 * How a host's name and a directory are written, so an agent is placed the
 * same way wherever it is named.
 */
object PlaceNames {
    private const val LOCAL_SUFFIX = ".local"

    /**
     * The host's name without the `.local` a computer appends to it on its own
     * network.
     */
    fun host(name: String): String {
        if (name.length <= LOCAL_SUFFIX.length) return name
        if (!name.lowercase(Locale.ROOT).endsWith(LOCAL_SUFFIX)) return name
        return name.dropLast(LOCAL_SUFFIX.length)
    }

    /**
     * The directory with only its home written as `~` —
     * `/Users/ada/source/amux` is `~/source/amux` — for where a path is read
     * whole, as when choosing one.
     */
    fun path(path: String): String {
        val (root, parts) = homed(path) ?: return path
        return if (parts.isEmpty()) "~" else root + parts.joinToString("/")
    }

    private fun homed(path: String): Pair<String, List<String>>? {
        val parts = path.split('/').filter { it.isNotEmpty() }.toMutableList()
        if (parts.isEmpty()) return null
        var root = if (path.startsWith("/")) "/" else ""
        if (path.startsWith("/") &&
            parts.size >= 2 &&
            (parts[0] == "Users" || parts[0] == "home") &&
            !(parts[0] == "Users" && parts[1] == "Shared")
        ) {
            parts.removeAt(0)
            parts.removeAt(0)
            root = "~/"
        } else if (path.startsWith("/") && parts.first() == "root") {
            parts.removeAt(0)
            root = "~/"
        } else if (parts.first() == "~") {
            parts.removeAt(0)
            root = "~/"
        }
        return root to parts
    }
}
