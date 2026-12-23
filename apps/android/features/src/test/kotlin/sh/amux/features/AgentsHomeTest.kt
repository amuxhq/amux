package sh.amux.features

import sh.amux.wire.ByteKey

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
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
import sh.amux.appcore.LastStep
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Attention
import sh.amux.uistate.ExitCause
import sh.amux.wire.Filing
import sh.amux.appcore.FleetCard
import sh.amux.appcore.FleetFilter
import sh.amux.appcore.FleetOnly
import sh.amux.appcore.FleetRow
import sh.amux.appcore.FleetSection
import sh.amux.fixtures.deviceFixture
import sh.amux.appcore.DevicePlace
import sh.amux.appvalues.HostView
import sh.amux.wire.Kind
import sh.amux.wire.Platform
import sh.amux.appcore.Reach
import sh.amux.wire.RouteKind
import sh.amux.appcore.RowState
import sh.amux.appcore.SecondLine
import sh.amux.appcore.SectionKind

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class AgentsHomeTest {
    @get:Rule
    val composeRule = createComposeRule()

    private val nowMs = 1_750_000_000_000L

    private fun host(index: Int, name: String, place: DevicePlace = DevicePlace.PAIRED): HostView = deviceFixture(
        hostId = ByteKey(ByteArray(16) { index.toByte() }),
        name = name,
        place = place,
        addrs = if (place == DevicePlace.READY) listOf("192.168.1.$index:4433") else emptyList(),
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
            place = "amux",
            placeAndDevice = "amux · ${host.name}",
            familyAttention = attention,
            members = (1 + children).toUInt(),
            descendants = children.toUInt(),
            backgroundJobs = 0u,
            unseen = false,
            done = false,
            closeHeld = false,
            draft = false,
            filing = filing,
            topLevel = true,
            native = false,
        ),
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
            secondLine = SecondLine.Step(LastStep(words = "cargo test -p store", code = true)),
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
                FleetSection(SectionKind.WORKING, families = 1u, foldedByDefault = false, rows = listOf(workingRow)),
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

        // The agent at work is at the list's end, under its heading.
        composeRule.onNodeWithTag(TestTags.HOME_WORKING).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.homeRow(workingRow.card.agent.agent)).performClick()
        assertEquals(HomeAction.Open(workingRow.card.agent), actions.last())

        // Tap filter chip
        composeRule.onNodeWithTag(TestTags.homeFilter("needs-you")).performClick()
        assertEquals(HomeAction.Filter(FleetFilter(words = "", only = FleetOnly.NeedsYou)), actions.last())
    }

    @Test
    fun signingInIsOfferedOnlyOnceADeviceHasStoodOutOfReach() {
        // More agents than fit, so a card added above them could be out of view.
        val desk = host(1, "desk")
        val asking = (1..20).map { row(index = it, name = "agent-$it", host = desk, attention = Attention.NEEDS_YOU) }
        val signedOut = AgentsHomeState(
            loaded = true,
            rows = asking,
            sections = listOf(
                FleetSection(SectionKind.NEEDS_YOU, families = 20u, foldedByDefault = false, rows = asking),
            ),
            needYou = 20,
            machines = listOf(desk),
            orderedAtMs = nowMs,
        )
        var state by mutableStateOf(signedOut.copy(unreachableHost = "studio"))
        composeRule.mainClock.autoAdvance = false
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light) {
                AgentsHome(state = state, onAction = {})
            }
        }

        // Reached while the phone was still dialling it: never offered.
        composeRule.mainClock.advanceTimeBy(4_000L)
        composeRule.onNodeWithTag(TestTags.HOME_CALLOUT_SIGN_IN).assertDoesNotExist()
        composeRule.runOnUiThread { state = signedOut }
        composeRule.waitForIdle()
        composeRule.mainClock.advanceTimeBy(10_000L)
        composeRule.onNodeWithTag(TestTags.HOME_CALLOUT_SIGN_IN).assertDoesNotExist()

        // Out of reach for longer than dialling takes.
        composeRule.runOnUiThread { state = signedOut.copy(unreachableHost = "studio") }
        composeRule.waitForIdle()
        composeRule.mainClock.advanceTimeBy(6_000L)
        composeRule.onNodeWithTag(TestTags.HOME_CALLOUT_SIGN_IN).assertIsDisplayed()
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
                    state = state,
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.homeRow(workingRow.card.agent.agent)).performTouchInput { longClick() }
        composeRule.onNodeWithTag(TestTags.HOME_ACTION_SETTLE).performClick()
        composeRule.onNodeWithTag(TestTags.HOME_SETTLE_CONFIRM).assertIsDisplayed().performClick()
        assertEquals(HomeAction.Settle(workingRow.card.agent), actions.last())
    }

    @Test
    fun firstRunHidesNewAgentFabAndOffersTheReadyDevice() {
        val laptop = host(4, "laptop", DevicePlace.READY)
        val state = AgentsHomeState(
            loaded = true,
            machines = emptyList(),
            readyHosts = listOf(laptop),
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
