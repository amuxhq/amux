package sh.amux.words

import java.time.Instant
import sh.amux.appvalues.OutsideChat

/** How "Continue a chat…" names a chat a person had outside amux. */
object OutsideChatWords {
    /** The chat's title, else its session id, which is all it has. */
    fun title(chat: OutsideChat): String = chat.title.trim().ifEmpty { chat.session }

    /** "Codex · ~/src/harbor · 2h ago": its agent, its folder, how long since it was last active. */
    fun detail(chat: OutsideChat, agent: String, now: Instant): String =
        listOf(agent, PlaceNames.path(chat.folder), ago(chat.lastActiveMs.toLong(), now))
            .filter { it.isNotEmpty() }
            .joinToString(" · ")

    /** "just now", "4m ago", "2h ago", "3d ago". */
    fun ago(ms: Long, now: Instant): String {
        if (ms <= 0) return ""
        val seconds = maxOf(0L, now.epochSecond - ms / 1000)
        return when {
            seconds < 60 -> "just now"
            seconds < 3600 -> "${seconds / 60}m ago"
            seconds < 86_400 -> "${seconds / 3600}h ago"
            else -> "${seconds / 86_400}d ago"
        }
    }
}
