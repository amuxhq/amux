package sh.amux.features

import sh.amux.wire.ByteKey

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.AnnotatedString
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import sh.amux.testsupport.DoorReading
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.push.Said
import sh.amux.push.Wants
import sh.amux.uistate.Activity
import sh.amux.uistate.ActivityKind
import sh.amux.uiview.ActivityLine
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Attention
import sh.amux.uistate.ExitCause
import sh.amux.wire.Filing
import sh.amux.uiview.FleetCard
import sh.amux.uiview.FleetFilter
import sh.amux.uiview.FleetOnly
import sh.amux.uiview.FleetRow
import sh.amux.uiview.FleetSection
import sh.amux.uiview.HostGroup
import sh.amux.appvalues.HostView
import sh.amux.wire.Kind
import sh.amux.wire.Platform
import sh.amux.uiview.Reach
import sh.amux.wire.RouteKind
import sh.amux.uiview.RowState
import sh.amux.uiview.SecondLine
import sh.amux.uiview.SectionKind

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class AgentsHomeTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val nowMs = 1_750_000_000_000L

    private fun host(index: Int, name: String, trusted: Boolean = true, candidate: Boolean = false, pairingOpen: Boolean = false): HostView =
        HostView(
            hostId = ByteKey(ByteArray(16) { index.toByte() }),
            link = 0uL,
            name = name,
            local = false,
            trusted = trusted,
            candidate = candidate,
            reach = Reach.Online(RouteKind.DIRECT),
            group = if (candidate) HostGroup.LOCAL else HostGroup.DIRECT,
            addrs = if (candidate) listOf("192.168.1.$index:4433") else emptyList(),
            relayOnly = false,
            pairingOpen = pairingOpen,
            current = true,
            providers = emptyList(),
            platform = Platform.MACOS,
        )

    private fun row(
        index: Int,
        name: String,
        host: HostView,
        attention: Attention,
        filing: Filing = Filing.OPEN,
        secondLine: SecondLine = SecondLine.Blank,
        children: Int = 0,
    ): FleetRow = FleetRow(
        card = FleetCard(
            agent = AgentKey(host = host.hostId, agent = ByteKey(ByteArray(16) { index.toByte() })),
            name = name,
            handle = name,
            kind = Kind.CLAUDE,
            provider = "claude",
            providerName = "Claude",
            attention = attention,
            state = when (attention) {
                Attention.NEEDS_YOU -> RowState.NeedsYou
                Attention.WORKING -> RowState.Working
                Attention.STARTING -> RowState.Starting
                Attention.IDLE -> RowState.Idle
                Attention.EXITED -> if (filing == Filing.CLOSED) RowState.Settled else RowState.Exited(ExitCause.Ended)
            },
            folder = "/Users/ada/source/amux",
            phaseSinceMs = nowMs - 120_000L,
            host = host.name,
            hostReach = host.reach,
            children = children.toUInt(),
            familyAttention = attention,
            members = (1 + children).toUInt(),
            descendants = children.toUInt(),
            backgroundJobs = 0u,
            closeHeld = false,
            filing = filing,
            topLevel = true,
            native = false,
        ),
        depth = 0u,
        expanded = false,
        secondLine = secondLine,
    )

    private fun sampleBusyState(): Triple<AgentsHomeState, FleetRow, FleetRow> {
        val desk = host(1, "desk")
        val studio = host(2, "studio")
        val askRow = row(
            index = 1,
            name = "release-notes",
            host = desk,
            attention = Attention.NEEDS_YOU,
            secondLine = SecondLine.Said(
                Said.Ask(
                    key = "",
                    wants = Wants.Run("cargo test"),
                    why = "",
                    more = 0,
                ),
            ),
        )
        val workingRow = row(
            index = 2,
            name = "migration",
            host = studio,
            attention = Attention.WORKING,
            children = 2,
            secondLine = SecondLine.Step(
                ActivityLine(
                    activity = Activity(
                        kind = ActivityKind.Running("t1"),
                        sinceMs = nowMs - 10_000L,
                        turnSinceMs = nowMs - 10_000L,
                    ),
                    step = "cargo test -p store",
                ),
            ),
        )
        val settledRow = row(
            index = 3,
            name = "old-spike",
            host = desk,
            attention = Attention.EXITED,
            filing = Filing.CLOSED,
        )

        val state = AgentsHomeState(
            loaded = true,
            rows = listOf(askRow, workingRow, settledRow),
            sections = listOf(
                FleetSection(SectionKind.NEEDS_YOU, families = 1u, foldedByDefault = false, rows = listOf(askRow)),
                FleetSection(SectionKind.LIVE, families = 1u, foldedByDefault = false, rows = listOf(workingRow)),
                FleetSection(SectionKind.CLOSED, families = 1u, foldedByDefault = true, rows = listOf(settledRow)),
            ),
            needYou = 1,
            working = 1,
            machines = listOf(desk, studio),
            orderedAtMs = nowMs,
            accounts = listOf(
                AccountUi("a1", "Ada", "ada@example.com", "2 devices", signedIn = true, selected = true),
            ),
            selectedAccount = AccountUi("a1", "Ada", "ada@example.com", "2 devices", signedIn = true, selected = true),
        )
        return Triple(state, askRow, workingRow)
    }

    @Test
    fun busyFleetShowsSectionsAndDispatchesTapAndFilter() {
        val (state, askRow, workingRow) = sampleBusyState()
        val actions = mutableListOf<HomeAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                AgentsHome(
                    state = state,
                    onAction = { actions += it },
                    searchExpanded = true,
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.HOME_NEW_AGENT).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.homeRow(askRow.card.agent.agent)).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.HOME_SETTLED).assertIsDisplayed()
        // The account disc reads as whose fleet it is, by name.
        val accounts = composeRule.onNodeWithTag(TestTags.HOME_ACCOUNTS).fetchSemanticsNode()
        assertEquals("Ada", DoorReading.value(accounts))

        // Tap a row to open conversation
        composeRule.onNodeWithTag(TestTags.homeRow(askRow.card.agent.agent)).performClick()
        assertEquals(HomeAction.Open(askRow.card.agent), actions.last())

        // The agent at work is left out until asked for, and the chip asks.
        composeRule.onNodeWithTag(TestTags.homeRow(workingRow.card.agent.agent)).assertDoesNotExist()
        composeRule.onNodeWithTag(TestTags.HOME_WORKING).performClick()
        assertEquals(HomeAction.ShowWorking(true), actions.last())

        // Tap filter chip
        composeRule.onNodeWithTag(TestTags.homeFilter("needs-you")).performClick()
        assertEquals(HomeAction.Filter(FleetFilter(words = "", only = FleetOnly.NeedsYou)), actions.last())
    }

    @Test
    fun rowLongPressAndTalkBackActionsDispatchPinAndRename() {
        val (state, askRow, _) = sampleBusyState()
        val actions = mutableListOf<HomeAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                AgentsHome(
                    state = state,
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.homeRow(askRow.card.agent.agent)).performTouchInput { longClick() }
        composeRule.onNodeWithTag(TestTags.HOME_ROW_ACTIONS_SHEET).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.HOME_ACTION_PIN).performClick()
        assertEquals(HomeAction.Pin(askRow.card.agent), actions.last())

        // TalkBack reaches the same actions on the row, with no sheet.
        val rename = composeRule.onNode(hasContentDescription("release-notes", substring = true) and hasClickAction())
            .fetchSemanticsNode().config[SemanticsActions.CustomActions]
            .single { it.label == "Rename" }
        composeRule.runOnUiThread { rename.action() }
        composeRule.onNodeWithTag(TestTags.HOME_RENAME_INPUT).performSemanticsAction(SemanticsActions.SetText) {
            it(AnnotatedString("release-notes-v2"))
        }
        composeRule.onNodeWithTag(TestTags.HOME_RENAME_CONFIRM).performClick()
        assertEquals(HomeAction.Rename(askRow.card.agent, "release-notes-v2"), actions.last())
    }

    @Test
    fun longPressWorkingRowPromptsBeforeSettling() {
        val (state, _, workingRow) = sampleBusyState()
        val actions = mutableListOf<HomeAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                AgentsHome(
                    state = state.copy(showsWorking = true),
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.homeFamily("migration")).performClick()
        assertEquals(HomeAction.ToggleFamily(workingRow.card.agent), actions.last())

        composeRule.onNodeWithTag(TestTags.homeRow(workingRow.card.agent.agent)).performTouchInput { longClick() }
        composeRule.onNodeWithTag(TestTags.HOME_ACTION_SETTLE).performClick()
        composeRule.onNodeWithTag(TestTags.HOME_SETTLE_CONFIRM).assertIsDisplayed().performClick()
        assertEquals(HomeAction.Settle(workingRow.card.agent), actions.last())
    }

    @Test
    fun firstRunHidesNewAgentFabAndOffersNearbyPair() {
        val laptop = host(4, "laptop", trusted = false, candidate = true, pairingOpen = true)
        val state = AgentsHomeState(
            loaded = true,
            machines = emptyList(),
            discoveredHosts = listOf(laptop),
            orderedAtMs = nowMs,
        )
        val actions = mutableListOf<HomeAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                AgentsHome(state = state, onAction = { actions += it })
            }
        }

        composeRule.onNodeWithTag(TestTags.HOME_EMPTY_FIRST_RUN).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.HOME_NEW_AGENT).assertDoesNotExist()
        composeRule.onNodeWithTag(TestTags.homePair(laptop.hostId)).assertIsDisplayed().performClick()
        assertEquals(HomeAction.Pair(laptop.hostId), actions.last())
    }

    @Test
    fun noAgentsYetShowsNewAgentPrimaryAction() {
        val desk = host(1, "desk")
        val state = AgentsHomeState(
            loaded = true,
            machines = listOf(desk),
            orderedAtMs = nowMs,
        )
        val actions = mutableListOf<HomeAction>()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                AgentsHome(state = state, onAction = { actions += it })
            }
        }

        composeRule.onNodeWithTag(TestTags.HOME_EMPTY_NO_AGENTS).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.HOME_NEW_AGENT).assertDoesNotExist()
        composeRule.onNodeWithTag(TestTags.HOME_EMPTY_NEW_AGENT).performClick()
        assertEquals(HomeAction.NewAgent, actions.last())
        composeRule.onNodeWithText("No agents yet").assertIsDisplayed()
    }
}
