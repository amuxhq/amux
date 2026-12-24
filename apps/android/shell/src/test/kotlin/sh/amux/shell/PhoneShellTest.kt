package sh.amux.shell

import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.PhoneOfferView
import sh.amux.design.AmuxTheme
import sh.amux.features.DrawnPages
import sh.amux.features.TestTags
import sh.amux.testsupport.PhoneVisit
import sh.amux.appphone.Tab as PhoneTab

/** The phone's shell around screens its core made, pressing only what the core offers. No page is drawn in it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PhoneShellTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun aTabPressesItsOwnOffer() {
        val sent = mutableListOf<PhoneIntent>()
        val mirror = PhoneVisit.of().at { it.frame.stack.value.isEmpty() && it.shared.agents.isNotEmpty() }
        compose.setContent {
            val context = LocalContext.current
            AmuxTheme {
                PhoneShell(
                    mirror = mirror,
                    send = { sent += it },
                    blob = { null },
                    report = {},
                    drawn = DrawnPages(context, { _, _ -> null }, {}, {}),
                    sheet = null,
                )
            }
        }
        val devices = mirror.frame.tabs.value.first { it.tab == PhoneTab.DEVICES }
        compose.onNodeWithTag(TestTags.TAB_HOSTS).performClick()
        assertEquals(listOf((devices.select as PhoneOfferView.Ready).v1), sent)
    }
}
