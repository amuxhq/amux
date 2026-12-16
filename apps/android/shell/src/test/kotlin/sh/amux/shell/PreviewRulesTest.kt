package sh.amux.shell

import android.content.ClipData
import android.content.Intent
import android.net.Uri
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PreviewRulesTest {
    private val workspaceId = "7c2e0a4e-0000-4000-8000-000000000001"

    @Test
    fun theProxyCarriesOnlyNamesUnderLocalhostAndLeavesTheLiteralNamesOnThePhone() {
        val rules = PreviewProxyRules.rules(port = 41000, also = emptyList(), reverseSupported = true)
        val config = PreviewProxyRules.config(rules)

        assertEquals(listOf("socks5://127.0.0.1:41000"), config.proxyRules.map { it.url })
        assertEquals(listOf("*.localhost"), config.bypassRules)
        assertTrue("the bypass list is the list of what is proxied", config.isReverseBypassEnabled)
        for (literal in PreviewProxyRules.LITERAL_LOOPBACK) {
            assertFalse("$literal must not be proxied", literal in config.bypassRules)
        }
    }

    @Test
    fun aLinkOpenedAsAPreviewAddsItsHostToWhatTheProxyCarries() {
        val config = PreviewProxyRules.config(
            PreviewProxyRules.rules(port = 41000, also = listOf("myapp.test"), reverseSupported = true),
        )
        assertEquals(listOf("*.localhost", "myapp.test"), config.bypassRules)
    }

    @Test
    fun withoutReverseBypassTheImplicitRulesGoBeforeTheLiteralNames() {
        val config = PreviewProxyRules.config(
            PreviewProxyRules.rules(port = 41000, also = listOf("myapp.test"), reverseSupported = false),
        )
        assertEquals(listOf("socks5://127.0.0.1:41000"), config.proxyRules.map { it.url })
        assertEquals(listOf("<-loopback>", "localhost", "127.0.0.1", "[::1]"), config.bypassRules)
        assertFalse(config.isReverseBypassEnabled)
    }

    @Test
    fun aPagesFileFieldIsAnsweredOnceWhetherOrNotAFileWasPicked() {
        val files = PageFilePick()
        val said = mutableListOf<List<Uri>?>()
        val photo = Uri.parse("content://documents/photo")
        val note = Uri.parse("content://documents/note")

        files.asked { said += it?.toList() }
        files.picked(Intent().setData(photo))
        files.picked(Intent().setData(photo))
        assertEquals(listOf(listOf(photo)), said)

        val several = ClipData.newRawUri(null, photo).apply { addItem(ClipData.Item(note)) }
        files.asked { said += it?.toList() }
        files.picked(Intent().apply { clipData = several })
        assertEquals(listOf(listOf(photo), listOf(photo, note)), said)

        said.clear()
        files.asked { said += it?.toList() }
        files.picked(null)
        assertEquals("left without a file", listOf(null), said)

        files.asked { said += it?.toList() }
        files.asked { said += it?.toList() }
        assertEquals("the one asked before is let go", listOf(null, null), said)
    }

    private class Recorded : PreviewProfiles.Record {
        val names = mutableMapOf<String, MutableSet<String>>()
        override fun recorded(account: String): Set<String> = names[account].orEmpty().toSet()
        override fun record(account: String, name: String) {
            names.getOrPut(account) { mutableSetOf() } += name
        }
        override fun forget(account: String, names: Set<String>) {
            this.names[account]?.removeAll(names)
        }
    }

    @Test
    fun oneWorkspaceUnderTwoAccountsKeepsTwoProfiles() {
        val ada = PreviewProfiles.name("ada", workspaceId)
        val bob = PreviewProfiles.name("bob", workspaceId)

        assertFalse(ada == bob)
        assertEquals("the same account and workspace name one profile", ada, PreviewProfiles.name("ada", workspaceId))
        assertFalse(ada == PreviewProfiles.name("ada", "another-workspace"))
        assertEquals("a UUID, valid as a profile's name", ada, java.util.UUID.fromString(ada).toString())
    }

    @Test
    fun anAccountsPruneRemovesOnlyItsOwnGoneWorkspaces() {
        val record = Recorded()
        val profiles = mutableSetOf("Default", "made-by-no-account")
        fun open(account: String, workspace: String) {
            val name = PreviewProfiles.name(account, workspace)
            record.record(account, name)
            profiles += name
        }
        open("ada", "kept")
        open("ada", "gone")
        open("bob", "gone")
        open("bob", "bobs")

        PreviewProfiles.prune(account = "ada", workspaces = setOf("kept"), inUse = null, record = record) {
            profiles.remove(it)
            true
        }

        assertEquals(
            setOf(
                "Default",
                "made-by-no-account",
                PreviewProfiles.name("ada", "kept"),
                PreviewProfiles.name("bob", "gone"),
                PreviewProfiles.name("bob", "bobs"),
            ),
            profiles,
        )
        assertEquals(setOf(PreviewProfiles.name("ada", "kept")), record.recorded("ada"))
        assertEquals(2, record.recorded("bob").size)
    }

    @Test
    fun aProfileInUseOrThatWillNotGoStaysRecorded() {
        val record = Recorded()
        val inUse = PreviewProfiles.name("ada", "open")
        val held = PreviewProfiles.name("ada", "held")
        record.record("ada", inUse)
        record.record("ada", held)

        PreviewProfiles.prune(account = "ada", workspaces = emptySet(), inUse = inUse, record = record) { false }

        assertEquals(setOf(inUse, held), record.recorded("ada"))
    }

    @Test
    fun thePreferencesKeepEachAccountsNamesApart() {
        val prefs = PreviewProfiles.Preferences(org.robolectric.RuntimeEnvironment.getApplication())
        prefs.record("ada", "one")
        prefs.record("ada", "two")
        prefs.record("bob", "one")
        prefs.forget("ada", setOf("one"))

        assertEquals(setOf("two"), prefs.recorded("ada"))
        assertEquals(setOf("one"), prefs.recorded("bob"))
    }
}
