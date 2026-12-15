package sh.amux.shell

import androidx.compose.ui.test.assertIsDisplayed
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
import sh.amux.core.mirror.PhoneMirror
import sh.amux.design.AmuxTheme
import sh.amux.features.TestTags
import sh.amux.features.act
import sh.amux.testsupport.PhoneVisit
import sh.amux.appphone.Tab as PhoneTab

/** The phone's shell drawn from screens its core made, pressing only what the core offers. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PhoneShellTest {
    @get:Rule
    val compose = createComposeRule()

    private val sent = mutableListOf<PhoneIntent>()

    private fun draw(mirror: PhoneMirror): PhoneMirror {
        compose.setContent { AmuxTheme { PhoneShell(mirror = mirror, send = { sent += it }) } }
        return mirror
    }

    /** The agents tab at its foot, its list in. */
    private fun agentsFoot(): PhoneMirror = VISIT.at {
        it.frame.stack.value.isEmpty() && it.shared.agents.isNotEmpty()
    }

    @Test
    fun theAgentsTabListsTheCoresRowsAndOpensWhatARowOffers() {
        val mirror = draw(agentsFoot())
        val row = mirror.shared.agents.first()
        compose.onNodeWithTag(TestTags.homeRow(row.row.card.agent.agent)).assertIsDisplayed().performClick()
        assertEquals(listOf(PhoneIntent.Act(row.menu.open.act!!)), sent)
    }

    @Test
    fun aTabPressesItsOwnOffer() {
        val mirror = draw(agentsFoot())
        val devices = mirror.frame.tabs.value.first { it.tab == PhoneTab.DEVICES }
        compose.onNodeWithTag(TestTags.TAB_HOSTS).performClick()
        assertEquals(listOf((devices.select as PhoneOfferView.Ready).v1), sent)
    }

    private companion object {
        val VISIT = PhoneVisit.of()
    }
}
