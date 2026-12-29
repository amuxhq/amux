package sh.amux.push

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

/**
 * What an agent wants of the person, in words. A notification says it and
 * so does the agent's row on the fleet, from this one place.
 */
object PushWords {
    private const val SHORT_RESET_WINDOW_MS = 20L * 3_600L * 1_000L

    /**
     * [provider] is the word for the agent's provider, which a row knows and
     * a push does not: a notice names none.
     */
    fun body(
        said: Said,
        provider: String? = null,
        now: Instant = Instant.now(),
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): String = when (said) {
        is Said.Ask -> {
            val words = wants(said.wants)
            if (said.more > 0) "$words · ${said.more} more" else words
        }
        Said.SignedOut ->
            provider?.let { "Signed out of $it" }
                ?: "Signed out of its provider · sign in on its device"
        is Said.UsageLimit -> {
            val resetsAtMs = said.resetsAtMs
            if (resetsAtMs == null) {
                "Usage limit reached"
            } else {
                val at = Instant.ofEpochMilli(resetsAtMs)
                if (!at.isAfter(now)) {
                    "Usage limit reached"
                } else {
                    "Usage limit reached · resets ${resets(at, now, zone, locale)}"
                }
            }
        }
        is Said.Failed -> firstLine(said.message).ifEmpty { "Its turn failed" }
        is Said.Died -> {
            val detail = firstLine(said.detail)
            if (detail.isEmpty()) "Stopped unexpectedly" else "Stopped unexpectedly: $detail"
        }
        is Said.TerminalFinished -> terminal(said.command, said.exitCode, said.durationMs)
        is Said.SetUpProposed ->
            if (said.changes) {
                "Wants to change ${said.repository}’s setup"
            } else {
                "Wants to set up sandboxes for ${said.repository}"
            }
        is Said.KeyWanted -> {
            val named = firstLine(said.command)
            when {
                said.new -> {
                    val vowel = said.key.firstOrNull()?.lowercaseChar() in "aeiou".toSet()
                    "Needs ${if (vowel) "an" else "a"} ${said.key}"
                }
                said.changes.isNotEmpty() -> "Wants to change something at ${said.changes}"
                named.isNotEmpty() -> "Wants to run $named with your ${said.key}"
                else -> "Wants to use your ${said.key}"
            }
        }
        is Said.SandboxStopped -> when (said.why) {
            SandboxStop.Key -> "${said.runsOn} needs you to reconnect it"
            SandboxStop.Plan -> "${said.runsOn} won’t start another sandbox"
            SandboxStop.Refused -> "${said.runsOn} won’t start this sandbox"
            SandboxStop.NeverAnswered -> "Its sandbox didn’t start"
            SandboxStop.Gone -> "${said.runsOn} no longer has its sandbox"
        }
    }

    /** A terminal's command that finished: "cargo test failed · exit 101 · 3m 12s". */
    fun terminal(command: String, exitCode: Int?, durationMs: Long): String {
        val named = firstLine(command)
        val took = duration(durationMs)
        val failed = exitCode != null && exitCode != 0
        return when {
            named.isEmpty() && failed -> "A command failed · exit $exitCode · $took"
            named.isEmpty() -> "A command finished · $took"
            failed -> "$named failed · exit $exitCode · $took"
            else -> "$named finished · $took"
        }
    }

    /** How long a command ran: "45s", "3m 12s", "1h 4m". */
    fun duration(ms: Long): String {
        val seconds = ms / 1000
        return when {
            seconds < 60 -> "${seconds}s"
            seconds < 3_600 -> "${seconds / 60}m ${seconds % 60}s"
            else -> "${seconds / 3_600}h ${seconds % 3_600 / 60}m"
        }
    }

    /**
     * The provider's reason for an ask, which a notification has room for
     * and a row does not.
     */
    fun reason(said: Said): String? {
        if (said !is Said.Ask) return null
        return firstLine(said.why).ifEmpty { null }
    }

    private fun wants(wants: Wants): String {
        val words = when (wants) {
            is Wants.Run -> "Wants to run ${firstLine(wants.command)}"
            is Wants.Change -> when {
                wants.files > 1 -> "Wants to edit ${wants.files} files"
                wants.created == true -> "Wants to create ${wants.path}"
                wants.created == false -> "Wants to edit ${wants.path}"
                else -> "Wants to write ${wants.path}"
            }
            is Wants.Use -> {
                val target = listOf(wants.server, wants.tool)
                    .filter { it.isNotEmpty() }
                    .joinToString(" ")
                "Wants to use $target"
            }
            is Wants.Question -> firstLine(wants.text)
            is Wants.Plan ->
                if (wants.title.isEmpty()) {
                    "Has a plan for you to decide"
                } else {
                    "Has a plan for you to decide: ${firstLine(wants.title)}"
                }
            is Wants.Access -> "Wants access: ${firstLine(wants.reason)}"
            is Wants.Other ->
                if (wants.server.isEmpty()) {
                    firstLine(wants.text)
                } else {
                    "${wants.server}: ${firstLine(wants.text)}"
                }
        }
        return words.ifEmpty { "Needs you" }
    }

    /**
     * When a limit resets: the time of day when it is within the day, else
     * the abbreviated weekday.
     */
    fun resets(
        at: Instant,
        now: Instant,
        zone: ZoneId = ZoneId.systemDefault(),
        locale: Locale = Locale.getDefault(),
    ): String {
        val zoned = at.atZone(zone)
        return if (at.toEpochMilli() - now.toEpochMilli() < SHORT_RESET_WINDOW_MS) {
            DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT)
                .withLocale(locale)
                .format(zoned)
        } else {
            DateTimeFormatter.ofPattern("EEE", locale).format(zoned)
        }
    }

    private fun firstLine(text: String): String {
        val newline = text.indexOf('\n')
        return if (newline < 0) text else text.substring(0, newline)
    }
}
