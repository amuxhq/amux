package sh.amux.words

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import sh.amux.appcore.DeviceRow
import sh.amux.appvalues.HostView
import sh.amux.appcore.DeviceLine
import sh.amux.appcore.DevicePlace
import sh.amux.appcore.Reach
import sh.amux.wire.Platform

/** This device itself. */
val HostView.local: Boolean
    get() = place == DevicePlace.THIS_DEVICE

/** Nobody paired it: ready to pair, or ignored. */
val HostView.unpaired: Boolean
    get() = place == DevicePlace.READY || place == DevicePlace.IGNORED

/** A link stands to it now. */
val HostView.online: Boolean
    get() = reach is Reach.Online

/** What a driver reads a device's line as. */
val DeviceLine.driverName: String
    get() = when (this) {
        DeviceLine.ThisDevice -> "this-device"
        DeviceLine.Local -> "local"
        DeviceLine.Direct -> "direct"
        DeviceLine.Ssh -> "ssh"
        DeviceLine.Relayed -> "relayed"
        DeviceLine.Online -> "online"
        DeviceLine.Connecting -> "connecting"
        DeviceLine.Away -> "away"
        DeviceLine.NotYet -> "not-yet"
        DeviceLine.SignedOut -> "signed-out"
        DeviceLine.Unpaired -> "unpaired"
        DeviceLine.Offline -> "offline"
        DeviceLine.OnAccount -> "on-account"
        DeviceLine.Nearby -> "nearby"
        is DeviceLine.Through -> "through"
        DeviceLine.NeedsPro -> "needs-pro"
        DeviceLine.NotAround -> "not-around"
    }

/**
 * The system's name for itself, as a person reads it; null when the device
 * never said.
 */
val Platform.label: String?
    get() = when (this) {
        Platform.MACOS -> "macOS"
        Platform.LINUX -> "Linux"
        Platform.WINDOWS -> "Windows"
        Platform.IOS -> "iOS"
        Platform.ANDROID -> "Android"
        Platform.UNSPECIFIED -> null
    }

/**
 * How a device list says how a device stands with this phone, in the words
 * the iPhone and the Mac use.
 */
object DeviceWords {
    /** A device's own page in full: "Connected · Local", "Offline · seen yesterday". */
    fun status(host: HostView, nowMs: Long): String {
        if (host.isNew) return line(host, nowMs)
        return when (host.line) {
            DeviceLine.Local, DeviceLine.Direct, DeviceLine.Ssh, DeviceLine.Relayed -> "Connected · ${short(host, nowMs)}"
            DeviceLine.Offline -> seen(host, nowMs)?.let { "Offline · $it" } ?: "Offline"
            else -> short(host, nowMs)
        }
    }

    /**
     * A row's second line, where what the device runs is said first, so the
     * route stands for being connected and the day for being gone: "macOS ·
     * Local", "Windows · seen yesterday". Until somebody has looked, a device
     * another one brought along says which: nobody paired it here.
     */
    fun line(host: HostView, nowMs: Long): String = line(
        line = host.line,
        lastSeenMs = host.lastSeenMs,
        broughtBy = host.introducedBy.takeIf { host.isNew },
        platform = host.platform.takeUnless { host.unpaired },
        nowMs = nowMs,
    )

    /** The same, for a row of the core's device list. */
    fun line(row: DeviceRow, nowMs: Long): String = line(
        line = row.line,
        lastSeenMs = row.lastSeenMs,
        broughtBy = row.introducedBy.takeIf { row.new },
        platform = row.platform.takeIf { row.place == DevicePlace.PAIRED || row.place == DevicePlace.THIS_DEVICE },
        nowMs = nowMs,
    )

    private fun line(line: DeviceLine, lastSeenMs: Long?, broughtBy: String?, platform: Platform?, nowMs: Long): String {
        val words = short(line, lastSeenMs, nowMs)
        if (broughtBy != null) return "Added by ${PlaceNames.host(broughtBy)} · $words"
        val label = platform?.label
        return if (label == null) words else "$label · $words"
    }

    private val HostView.isNew: Boolean
        get() = fresh && introducedBy != null

    private fun short(host: HostView, nowMs: Long): String = short(host.line, host.lastSeenMs, nowMs)

    private fun short(line: DeviceLine, lastSeenMs: Long?, nowMs: Long): String = when (line) {
        DeviceLine.ThisDevice -> "This phone"
        DeviceLine.Local -> "Local"
        DeviceLine.Direct -> "Direct"
        DeviceLine.Ssh -> "over SSH"
        DeviceLine.Relayed -> "Relayed"
        DeviceLine.Online -> "Connected"
        DeviceLine.Connecting -> "Connecting"
        DeviceLine.Away -> "Online, needs Pro"
        DeviceLine.NotYet -> "Hasn’t connected yet"
        DeviceLine.SignedOut -> "Offline · sign in to reach it"
        DeviceLine.Unpaired -> "Unpaired this phone"
        DeviceLine.Offline -> seen(lastSeenMs, nowMs) ?: "Offline"
        DeviceLine.OnAccount -> "On your account"
        DeviceLine.Nearby -> "Nearby"
        is DeviceLine.Through -> "Through ${PlaceNames.host(line.name)}"
        DeviceLine.NeedsPro -> "Needs Pro"
        DeviceLine.NotAround -> "Not around"
    }

    private fun seen(lastSeenMs: Long?, nowMs: Long): String? = lastSeenMs?.let { "seen ${day(it, nowMs)}" }

    private fun seen(host: HostView, nowMs: Long): String? = seen(host.lastSeenMs, nowMs)

    /**
     * When the two were last connected, for a device's own page; null when
     * they have been and nobody kept the time.
     */
    fun lastSeen(host: HostView, nowMs: Long): String? = when {
        host.online -> "Now"
        host.line == DeviceLine.NotYet -> "Not yet"
        else -> host.lastSeenMs?.let { sentence(day(it, nowMs)) }
    }

    /** When this phone paired with it, for its own page. */
    fun paired(host: HostView, nowMs: Long): String? = host.pairedAtMs?.let { sentence(day(it, nowMs)) }

    /**
     * The day a time fell on: "today", "yesterday", else the date, with its
     * year when that is not this one.
     */
    internal fun day(atMs: Long, nowMs: Long, zone: ZoneId = ZoneId.systemDefault()): String {
        val at = Instant.ofEpochMilli(atMs).atZone(zone).toLocalDate()
        val today = Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate()
        return when {
            !at.isBefore(today) -> "today"
            at == today.minusDays(1) -> "yesterday"
            else -> written(at, today)
        }
    }

    private fun written(at: LocalDate, today: LocalDate): String =
        DateTimeFormatter.ofPattern(if (at.year == today.year) "d MMM" else "d MMM yyyy", Locale.ENGLISH).format(at)

    private fun sentence(words: String): String = words.replaceFirstChar { it.uppercase(Locale.ENGLISH) }

    /**
     * What being out of reach means for its agents, or for the two: null
     * when the status has said it all.
     */
    fun meaning(host: HostView): String? = when (host.line) {
        DeviceLine.Away ->
            "It’s online, but only a relayed connection reaches it, and relayed connections need Pro."
        DeviceLine.NotYet -> "It hears about this the next time both are on. Nothing to do here."
        DeviceLine.Unpaired ->
            "${PlaceNames.host(host.name)} no longer trusts this phone. Pair again to reach it, or remove it from your list."
        DeviceLine.Offline, DeviceLine.SignedOut ->
            if (host.runsAgents) "Its agents’ status updates when it’s back online." else null
        else -> null
    }

    /**
     * What stands before unpairing: what it takes away from the other device
     * first, since a lost phone is why most people are here.
     */
    fun unpairing(host: HostView, nowMs: Long): String {
        val name = PlaceNames.host(host.name)
        val facts = listOfNotNull(
            host.pairedAtMs?.let { "Paired ${day(it, nowMs)}" },
            if (host.online) "connected now" else seen(host, nowMs),
        ).joinToString(", ")
        return listOfNotNull(
            facts.takeIf { it.isNotEmpty() }?.let { sentence(it) + "." },
            if (host.runsAgents) {
                "$name can no longer reach this phone, and its agents leave your list."
            } else {
                "$name can no longer reach this phone."
            },
            "To undo this, pair again.",
        ).joinToString(" ")
    }

    /** Agents run on computers, never on a phone. */
    private val HostView.runsAgents: Boolean
        get() = platform != Platform.IOS && platform != Platform.ANDROID

    // The same words, for a device on the core's list.

    /** Its own page's status line. */
    fun status(row: DeviceRow, nowMs: Long): String {
        if (row.new && row.introducedBy != null) return line(row, nowMs)
        val short = short(row.line, row.lastSeenMs, nowMs)
        return when (row.line) {
            DeviceLine.Local, DeviceLine.Direct, DeviceLine.Ssh, DeviceLine.Relayed -> "Connected · $short"
            DeviceLine.Offline -> seen(row.lastSeenMs, nowMs)?.let { "Offline · $it" } ?: "Offline"
            else -> short
        }
    }

    fun lastSeen(row: DeviceRow, nowMs: Long): String? = when {
        row.reach is Reach.Online -> "Now"
        row.line == DeviceLine.NotYet -> "Not yet"
        else -> row.lastSeenMs?.let { sentence(day(it, nowMs)) }
    }

    fun paired(row: DeviceRow, nowMs: Long): String? = row.pairedAtMs?.let { sentence(day(it, nowMs)) }

    fun meaning(row: DeviceRow): String? = when (row.line) {
        DeviceLine.Away ->
            "It’s online, but only a relayed connection reaches it, and relayed connections need Pro."
        DeviceLine.NotYet -> "It hears about this the next time both are on. Nothing to do here."
        DeviceLine.Unpaired ->
            "${PlaceNames.host(row.name)} no longer trusts this phone. Pair again to reach it, or remove it from your list."
        DeviceLine.Offline, DeviceLine.SignedOut ->
            if (row.platform != Platform.IOS && row.platform != Platform.ANDROID) {
                "Its agents’ status updates when it’s back online."
            } else {
                null
            }
        else -> null
    }
}
