package sh.amux.words

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import sh.amux.push.Said
import sh.amux.push.Wants
import sh.amux.appcore.LastStep
import sh.amux.uistate.ExitCause
import sh.amux.wire.Kind
import sh.amux.appcore.SecondLine
import java.time.Instant
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale

class FleetWordsTest {
    private val now: Instant = Instant.ofEpochSecond(1_790_000_000L)
    private val nowMs: Long = now.toEpochMilli()
    private val zone = ZoneOffset.UTC
    private val locale = Locale.US

    private fun said(line: SecondLine, provider: String = "Claude"): String? =
        FleetWords.secondLine(line, provider = provider, now = now, zone = zone, locale = locale)

    private fun asks(wants: Wants, more: Int = 0): SecondLine =
        SecondLine.Said(Said.Ask(key = "k", wants = wants, why = "", more = more))

    @Test
    fun anAskSaysWhatItAsksAndHowManyMoreWait() {
        assertEquals("Wants to run cargo test", said(asks(Wants.Run("cargo test\n--all"))))
        assertEquals(
            "Wants to create src/a.rs · 2 more",
            said(asks(Wants.Change("src/a.rs", files = 1, created = true), more = 2)),
        )
        assertEquals(
            "Wants to write src/a.rs",
            said(asks(Wants.Change("src/a.rs", files = 1, created = null))),
        )
        assertEquals("Has a plan for you to decide", said(asks(Wants.Plan(""))))
        assertEquals("Which base?", said(asks(Wants.Question("Which base?"))))
        assertEquals("linear: Sign in", said(asks(Wants.Other("linear", "Sign in\nnow"))))
    }

    @Test
    fun aWorkingAgentNamesItsStep() {
        assertEquals("npm test", said(SecondLine.Step(LastStep(words = "npm test\nmore", code = true))))
    }

    @Test
    fun aStuckAgentWarnsAndSaysWhenItCanGoOn() {
        assertEquals("Signed out of Codex", said(SecondLine.Said(Said.SignedOut), provider = "Codex"))
        assertEquals("Signed out of Claude", said(SecondLine.Said(Said.SignedOut)))
        assertEquals("Signed out of OpenCode", said(SecondLine.Said(Said.SignedOut), provider = "OpenCode"))
        assertEquals("Usage limit reached", said(SecondLine.Said(Said.UsageLimit(null))))
        assertEquals("Usage limit reached", said(SecondLine.Said(Said.UsageLimit(nowMs - 1L))))
        assertTrue(said(SecondLine.Said(Said.UsageLimit(nowMs + 3_600_000L)))!!.startsWith("Usage limit reached · resets "))
        assertEquals("Connection refused", said(SecondLine.Said(Said.Failed("Connection refused\nretry")), provider = "Codex"))
        assertEquals("Unpaired by its device · pair again to reach it", said(SecondLine.HostRevoked))
    }

    @Test
    fun whatTheStateWordAlreadySaysIsNotSaidAgain() {
        assertNull(said(SecondLine.Exited(ExitCause.Finished)))
        assertNull(said(SecondLine.Exited(ExitCause.Ended)))
        assertNull(said(SecondLine.Blank))
        assertNull(said(SecondLine.LastSaid("")))
        assertEquals("Codex exited: code 1", said(SecondLine.Exited(ExitCause.Failed("Codex exited: code 1")), provider = "Codex"))
        assertEquals("Done: the tests pass.", said(SecondLine.LastSaid("Done: the tests pass.")))
    }

    @Test
    fun theOverviewWordsChanges() {
        assertEquals("1 file changed", ChatWords.filesChanged(1))
        assertEquals("5 files changed", ChatWords.filesChanged(5))
        assertEquals("+25 \u22128", ChatWords.counts(added = 25, removed = 8))
        assertEquals("\u221212", ChatWords.counts(added = 0, removed = 12))
        assertEquals("14m", ChatWords.ran(sinceMs = nowMs - 14L * 60_000L, now = now))
    }

    @Test
    fun theOverviewSaysWhereAnAgentWorks() {
        assertEquals("from main · amux on Studio", ChatWords.workplace("main", "amux", "Studio.local"))
        assertEquals("amux on Studio", ChatWords.workplace(null, "amux", "Studio"))
        assertEquals("On Studio", ChatWords.workplace("", "", "Studio"))
        assertEquals("from main", ChatWords.workplace("main", "", ""))
    }
}
