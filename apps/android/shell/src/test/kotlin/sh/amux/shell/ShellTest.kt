package sh.amux.shell

import sh.amux.wire.ByteKey

import androidx.compose.runtime.Recomposer
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.text.AnnotatedString
import java.util.UUID
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import androidx.compose.ui.test.click
import androidx.compose.ui.test.performFirstLinkClick
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.core.runtime.AccountId
import sh.amux.core.runtime.AccountRegistry
import sh.amux.core.runtime.ChatBridge
import sh.amux.core.runtime.DeletionStore
import sh.amux.core.runtime.Entitlement
import sh.amux.core.runtime.EntitlementSource
import sh.amux.core.runtime.FleetEvent
import sh.amux.core.runtime.FrozenFrame
import sh.amux.core.runtime.Grant
import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.NewAgentBridge
import sh.amux.core.runtime.NewAgentSource
import sh.amux.core.runtime.OpenChat
import sh.amux.core.runtime.PairingInvitation
import sh.amux.core.runtime.PaywallStore
import sh.amux.core.runtime.Plan
import sh.amux.core.runtime.RemovalStore
import sh.amux.core.runtime.ReportCapture
import sh.amux.core.runtime.ReportReceipt
import sh.amux.core.runtime.ReportSending
import sh.amux.core.runtime.ReportState
import sh.amux.core.runtime.ReportStore
import sh.amux.core.runtime.RuntimeFailure
import sh.amux.core.runtime.SignInIntent
import sh.amux.core.runtime.SignInStore
import sh.amux.core.runtime.SignedInAccount
import sh.amux.core.runtime.StoreBundle
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.design.AppearanceMode
import sh.amux.features.AccountSheetTags
import sh.amux.features.AskReviewTags
import sh.amux.features.ChatRowTags
import sh.amux.features.FileTags
import sh.amux.testsupport.ScriptedChat
import sh.amux.uiview.CallPhase
import sh.amux.uiview.ExploreVerb
import sh.amux.uiview.FileBody
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.InlineRun
import sh.amux.uiview.Markdown
import sh.amux.uiview.ProseBlock
import sh.amux.features.ReviewTags
import sh.amux.features.ChatComposerTags
import sh.amux.features.ChatScreenTags
import sh.amux.features.HostPageTags
import sh.amux.features.NewAgentTags
import sh.amux.features.PaywallTags
import sh.amux.features.ReportTags
import sh.amux.features.SettingsTags
import sh.amux.features.TestTags
import sh.amux.uiview.Offline
import sh.amux.appvalues.AccountBinding
import sh.amux.appvalues.AccountView
import sh.amux.appvalues.ActOutcome
import sh.amux.appvalues.AgentAct
import sh.amux.uistate.AgentKey
import sh.amux.wire.AgentNameProblem
import sh.amux.uiview.AskBody
import sh.amux.uiview.AskCard
import sh.amux.appvalues.AskMoved
import sh.amux.uistate.Attention
import sh.amux.wire.BlobRef
import sh.amux.wire.Catalogue
import sh.amux.wire.ChangeTotals
import sh.amux.uiview.Changeability
import sh.amux.uiview.ChatAgents
import sh.amux.appvalues.ChatDelta
import sh.amux.appvalues.ChatFrame
import sh.amux.uiview.Choice
import sh.amux.uiview.ChoiceOutcome
import sh.amux.uiview.CommandMatch
import sh.amux.uiview.CommandView
import sh.amux.uistate.Composer
import sh.amux.uiview.ComposerView
import sh.amux.uistate.Connection
import sh.amux.uiview.ControlsSummary
import sh.amux.appvalues.Directories
import sh.amux.appvalues.Directory
import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.wire.Filing
import sh.amux.uiview.FleetCard
import sh.amux.uiview.FleetRow
import sh.amux.uiview.FleetSection
import sh.amux.uiview.FleetView
import sh.amux.uiview.FormField
import sh.amux.uiview.FormProblem
import sh.amux.uiview.FormValue
import sh.amux.uiview.HostGroup
import sh.amux.appvalues.HostView
import sh.amux.appvalues.Identity
import sh.amux.uistate.InputState
import sh.amux.appvalues.KeysMoved
import sh.amux.wire.Kind
import sh.amux.uiview.ModelChoice
import sh.amux.appvalues.NewAgent
import sh.amux.uiview.NewAgentChoices
import sh.amux.uiview.NewAgentPick
import sh.amux.uiview.Overview
import sh.amux.appvalues.PageOutcome
import sh.amux.appvalues.PairedPeer
import sh.amux.uistate.PhaseView
import sh.amux.uiview.Placement
import sh.amux.wire.Platform
import sh.amux.appvalues.ProfileView
import sh.amux.uiview.QuestionResponse
import sh.amux.uiview.Reach
import sh.amux.appvalues.RelayLink
import sh.amux.appvalues.Roster
import sh.amux.wire.RouteKind
import sh.amux.uiview.Row
import sh.amux.uiview.RowKind
import sh.amux.uiview.RowState
import sh.amux.uiview.SecondLine
import sh.amux.uiview.SectionKind
import sh.amux.uiview.Segment
import sh.amux.appvalues.SendOutcome
import sh.amux.uiview.SettingChange
import sh.amux.uiview.SettingsView
import sh.amux.appvalues.SignInOfferOutcome
import sh.amux.appvalues.SignInOfferView
import sh.amux.appvalues.ReviewOutcome
import sh.amux.words.EMPTY_GROUP_STATE
import sh.amux.words.words
import sh.amux.uiview.ProsePart
import sh.amux.testsupport.plainMarkdown
import sh.amux.testsupport.FixtureProviders
import sh.amux.appvalues.StartOutcome

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShellTest {
    @get:Rule
    val composeRule = createComposeRule()

    // Stores live on the main thread, as the app's do.
    private val shellScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    @Test
    fun switchesTabsPushesSettingsHidingBottomBarAndPopsBack() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val stores = StoreBundle(account = AccountId("signed-out"), scope = shellScope)
        stores.fleet.show(FleetView(sections = emptyList(), needYou = 0u, working = 0u), hosts = emptyList())

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                )
            }
        }

        // Starts on Agents with bottom bar visible
        composeRule.onNodeWithTag(TestTags.HOME_SCREEN).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.TAB_AGENTS).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.TAB_HOSTS).assertIsDisplayed()

        // Switch to Devices tab
        composeRule.onNodeWithTag(TestTags.TAB_HOSTS).performClick()
        composeRule.onNodeWithTag(TestTags.HOSTS_SCREEN).assertIsDisplayed()

        // Back to Agents, open account switcher, push Settings
        composeRule.onNodeWithTag(TestTags.TAB_AGENTS).performClick()
        composeRule.onNodeWithTag(TestTags.HOME_ACCOUNTS).performClick()
        composeRule.onNodeWithTag(TestTags.ACCOUNTS_SHEET).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.ACCOUNTS_SETTINGS).performClick()

        // Settings is full-screen and hides bottom bar
        composeRule.onNodeWithTag(TestTags.SCREEN_SETTINGS).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.TAB_AGENTS).assertDoesNotExist()

        // Back button returns to Agents and restores bottom bar
        composeRule.onNodeWithTag(TestTags.NAV_BACK).performClick()
        composeRule.onNodeWithTag(TestTags.HOME_SCREEN).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.TAB_AGENTS).assertIsDisplayed()
    }

    @Test
    fun autoRaisesPairingForOpenWindowAndDeclinesOnDismiss() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val stores = StoreBundle(account = AccountId("signed-out"), scope = shellScope)
        val laptopId = HostId(UUID.fromString("44444444-4444-4444-4444-444444444444"))
        val laptop = HostView(
            hostId = laptopId.bytes,
            link = 0uL,
            name = "laptop",
            local = false,
            trusted = false,
            candidate = true,
            reach = Reach.Online(RouteKind.DIRECT),
            group = HostGroup.LOCAL,
            addrs = listOf("192.168.1.4:4433"),
            relayOnly = false,
            pairingOpen = true,
            current = true,
            providers = emptyList(),
            platform = Platform.MACOS,
        )
        stores.hosts.show(listOf(laptop))
        stores.fleet.show(FleetView(sections = emptyList(), needYou = 0u, working = 0u), hosts = listOf(laptop))

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                )
            }
        }

        composeRule.waitForIdle()
        assertEquals(PairingModal.Code(laptopId), router.snapshot.pairing)
        composeRule.onNodeWithTag(TestTags.PIN_SHEET).assertIsDisplayed()

        // Closing the pairing sheet records declineWindow so it does not re-raise
        composeRule.onNodeWithTag(TestTags.PAIRING_CLOSE).performClick()
        composeRule.waitForIdle()
        assertNull(router.snapshot.pairing)
        assertTrue(laptopId in stores.hosts.snapshot.declinedWindows)
    }

    @Test
    fun addresslessQrInvitationUsesDiscoveredLanHostWithoutAccount() {
        val hostId = HostId(UUID.fromString("55555555-5555-5555-5555-555555555555"))
        val invitation = sh.amux.core.runtime.PairingInvitation(
            host = hostId,
            addrs = emptyList(),
            link = "https://amux.sh/p#placeholder",
        )
        val modal = PairingModal.Link(invitation)
        val pairing = sh.amux.core.runtime.PairingState()

        // Without discovery, an addressless QR invitation requires signing in.
        val beforeDiscovery = HostsMappers.toPairingSheetState(
            pairing = pairing,
            modal = modal,
            signedIn = false,
            signingIn = false,
            nowMs = 0L,
            discovered = emptyList(),
        )
        assertTrue(beforeDiscovery.phase is sh.amux.features.PairingPhaseUi.NeedsAccount)

        // Once local discovery finds that host (e.g. IPv6-only LAN), no account is needed.
        val discoveredHost = HostView(
            hostId = hostId.bytes,
            link = 0uL,
            name = "ipv6-desk",
            local = false,
            trusted = false,
            candidate = true,
            reach = Reach.Online(RouteKind.DIRECT),
            group = HostGroup.LOCAL,
            addrs = listOf("[2001:db8::1]:4433"),
            relayOnly = false,
            pairingOpen = true,
            current = true,
            providers = emptyList(),
            platform = Platform.LINUX,
        )
        val afterDiscovery = HostsMappers.toPairingSheetState(
            pairing = pairing,
            modal = modal,
            signedIn = false,
            signingIn = false,
            nowMs = 0L,
            discovered = listOf(discoveredHost),
        )
        assertTrue(afterDiscovery.phase is sh.amux.features.PairingPhaseUi.Checking)
    }

    @Test
    fun aScannedCodeNoAddressAnswersNamesTheDeviceFromTheCode() {
        val hostId = HostId(UUID.fromString("66666666-6666-6666-6666-666666666666"))
        val invitation = sh.amux.core.runtime.PairingInvitation(
            host = hostId,
            addrs = listOf("192.0.2.4:9000"),
            link = "https://amux.sh/p#placeholder",
            name = "Ada's Mac",
        )
        val pairing = sh.amux.core.runtime.PairingState(
            phase = sh.amux.core.runtime.PairingStore.Phase.Unreachable,
            throughAccount = true,
        )
        val sheet = HostsMappers.toPairingSheetState(
            pairing = pairing,
            modal = PairingModal.Link(invitation),
            signedIn = true,
            signingIn = false,
            nowMs = 0L,
        )
        assertEquals(
            sh.amux.features.PairingPhaseUi.Unreachable(
                device = "Ada's Mac",
                throughAccount = true,
                signedIn = true,
                signingIn = false,
            ),
            sheet.phase,
        )
    }

    @Test
    fun closingConfirmingPairingSheetAbandonsPendingPair() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val abandoned = java.util.concurrent.CopyOnWriteArrayList<sh.amux.appvalues.PendingPair>()
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            abandonPairOp = { pending ->
                abandoned += pending
                Result.success(Unit)
            },
        )
        stores.fleet.show(FleetView(sections = emptyList(), needYou = 0u, working = 0u), hosts = emptyList())

        val hostId = HostId(UUID.fromString("66666666-6666-6666-6666-666666666666"))
        val desk = HostView(
            hostId = hostId.bytes,
            link = 0uL,
            name = "desk",
            local = false,
            trusted = false,
            candidate = true,
            reach = Reach.Online(RouteKind.DIRECT),
            group = HostGroup.LOCAL,
            addrs = listOf("192.168.1.9:4433"),
            relayOnly = false,
            pairingOpen = true,
            current = true,
            providers = emptyList(),
            platform = Platform.MACOS,
        )
        val pending = sh.amux.appvalues.PendingPair(
            token = ByteKey.of(1, 2, 3, 4),
            hostId = hostId.bytes,
            name = "desk",
            fingerprint = "abcd 1234",
            expiresAtMs = 999_999L,
            via = RouteKind.DIRECT,
        )
        stores.pairing.open(machine = desk)
        val attempt = stores.pairing.checking()
        stores.pairing.reached(Result.success(pending), attempt = attempt)
        router.presentPairing(PairingModal.Code(hostId))

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.PAIR_CONFIRM_TRUST).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.PAIRING_CLOSE).performClick()
        composeRule.waitForIdle()
        composeRule.waitUntil(timeoutMillis = 2_000L) { abandoned.isNotEmpty() }

        assertNull(router.snapshot.pairing)
        assertEquals(listOf(pending), abandoned.toList())
    }

    @Test
    fun opensConversationSendsPromptAnswersAskOpensSheetsAndReviewsDiff() {
        val hostId = HostId(UUID.fromString("77777777-7777-7777-7777-777777777777"))
        val agentKey = AgentKey(host = hostId.bytes, agent = ByteKey(ByteArray(16) { 9 }))
        val desk = HostView(
            hostId = hostId.bytes,
            link = 0uL,
            name = "desk",
            local = false,
            trusted = true,
            candidate = false,
            reach = Reach.Online(RouteKind.DIRECT),
            group = HostGroup.DIRECT,
            addrs = listOf("192.168.1.9:4433"),
            relayOnly = false,
            pairingOpen = false,
            current = true,
            providers = emptyList(),
            platform = Platform.MACOS,
        )
        val agentRow = FleetRow(
            card = FleetCard(
                agent = agentKey,
                name = "desk-work",
                handle = "desk-work",
                kind = Kind.CLAUDE,
                provider = "claude",
                providerName = "Claude",
                attention = Attention.IDLE,
                state = RowState.Idle,
                folder = "/Users/ada/source/amux",
                phaseSinceMs = 1_000L,
                host = "desk",
                hostReach = Reach.Online(RouteKind.DIRECT),
                place = "amux",
                placeAndDevice = "amux",
                familyAttention = Attention.IDLE,
                members = 1u,
                descendants = 0u,
                backgroundJobs = 0u,
                closeHeld = false,
                filing = Filing.OPEN,
                topLevel = true,
                native = false,
            ),
            secondLine = SecondLine.LastSaid("Ready for the next step."),
        )

        val fakeChat = FakeShellChat(agent = agentKey)
        val fakeBridge = FakeShellChatBridge()
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            chatBridge = fakeBridge,
            opener = { fakeChat },
        )
        stores.hosts.show(listOf(desk))
        stores.fleet.show(
            FleetView(
                sections = listOf(
                    FleetSection(
                        kind = SectionKind.LIVE,
                        families = 1u,
                        foldedByDefault = false,
                        rows = listOf(agentRow),
                    ),
                ),
                needYou = 0u,
                working = 0u,
            ),
            hosts = listOf(desk),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                )
            }
        }

        // Open conversation from AgentsHome
        composeRule.onNodeWithTag(TestTags.homeRow(agentRow.card.agent.agent)).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(TestTags.SCREEN_CHAT).assertIsDisplayed()
        composeRule.onNodeWithText("Ready for the next step.").assertIsDisplayed()

        // Type and send a prompt
        composeRule.onNodeWithTag(ChatComposerTags.INPUT_FIELD).performSemanticsAction(SemanticsActions.SetText) {
            it(AnnotatedString("Run the tests"))
        }
        composeRule.onNodeWithTag(ChatComposerTags.SEND_BUTTON).performClick()
        composeRule.waitForIdle()
        assertEquals(1, fakeChat.sent.size)

        // Open Overview sheet from header title, then close
        composeRule.onNodeWithTag(ChatScreenTags.TITLE).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_SHEET).assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.OVERVIEW_CLOSE).performClick()
        composeRule.waitForIdle()

        // Open Settings sheet from overflow menu, then close
        composeRule.onNodeWithTag(ChatScreenTags.MORE).performClick()
        composeRule.onNodeWithTag(ChatScreenTags.MENU_SETTINGS).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(AskReviewTags.CHAT_SETTINGS_SHEET).assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.CHAT_SETTINGS_CLOSE).performClick()
        composeRule.waitForIdle()

        // Deliver an AskCard via runtime event stream and answer it
        val ask = AskCard(
            kind = Kind.CLAUDE,
            key = "ask-shell-1",
            itemKey = "item-1",
            position = 1u,
            count = 1u,
            body = AskBody.Command("cargo test", "", "Verify build", ""),
            choices = listOf(
                Choice(ChoiceOutcome.AllowOnce, primary = true, takesNote = false, refuses = false),
                Choice(ChoiceOutcome.Deny, primary = false, takesNote = false, refuses = true),
            ),
            replyInstead = false,
            stopsTurn = true,
            defaultToNo = false,
            state = sh.amux.uiview.CardState.Open,
        )
        composeRule.runOnIdle {
            stores.moved(
                FleetEvent.Chat(
                    ChatDelta(
                        chat = fakeChat.id,
                        rows = emptyList(),
                        ask = AskMoved(card = ask),
                    ),
                ),
            )
        }
        composeRule.onNodeWithTag(AskReviewTags.ASK_CARD).assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.askChoice(0)).performClick()
        composeRule.waitForIdle()
        assertEquals(listOf("ask-shell-1" to 0), fakeChat.answeredChoices)

        // Back returns cleanly to AgentsHome and releases viewer lease
        composeRule.onNodeWithTag(TestTags.NAV_BACK).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(TestTags.HOME_SCREEN).assertIsDisplayed()
    }

    private fun sampleDeskHost(uuid: String): Pair<HostId, HostView> {
        val hostId = HostId(UUID.fromString(uuid))
        val desk = HostView(
            hostId = hostId.bytes,
            link = 0uL,
            name = "desk",
            local = false,
            trusted = true,
            candidate = false,
            reach = Reach.Online(RouteKind.DIRECT),
            group = HostGroup.DIRECT,
            addrs = listOf("192.168.1.9:4433"),
            relayOnly = false,
            pairingOpen = false,
            current = true,
            providers = listOf(FixtureProviders.claude(true), FixtureProviders.codex(true)),
            platform = Platform.MACOS,
        )
        return hostId to desk
    }

    private fun sampleFleetRow(agentKey: AgentKey, name: String): FleetRow = FleetRow(
        card = FleetCard(
            agent = agentKey,
            name = name,
            handle = name,
            kind = Kind.CLAUDE,
            provider = "claude",
            providerName = "Claude",
            attention = Attention.IDLE,
            state = RowState.Idle,
            folder = "/Users/ada/source/amux",
            phaseSinceMs = 1_000L,
            host = "desk",
            hostReach = Reach.Online(RouteKind.DIRECT),
            place = "amux",
            placeAndDevice = "amux",
            familyAttention = Attention.IDLE,
            members = 1u,
            descendants = 0u,
            backgroundJobs = 0u,
            closeHeld = false,
            filing = Filing.OPEN,
            topLevel = true,
            native = false,
        ),
        secondLine = SecondLine.LastSaid("Ready for the next step."),
    )

    /**
     * The review is pushed over its chat, whose route then leaves the screen:
     * the review holds the chat open, past the time a chat no route shows is
     * kept, so the chat's deltas keep carrying the page.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun theChatStaysOpenUnderItsReviewPastRetention() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val (hostId, desk) = sampleDeskHost("88888888-8888-8888-8888-888888888888")
        val agentKey = AgentKey(host = hostId.bytes, agent = ByteKey(ByteArray(16) { 8 }))
        val agentRow = sampleFleetRow(agentKey, "desk-review")

        var nowMs = 1_000L
        var openCount = 0
        val testScope = TestScope(StandardTestDispatcher())
        val fakeChat = FakeShellChat(agentKey)
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = testScope,
            clock = { nowMs },
            sessionRetentionMs = 5_000L,
            chatBridge = FakeShellChatBridge(),
            opener = {
                openCount += 1
                fakeChat
            },
        )
        stores.hosts.show(listOf(desk))
        stores.fleet.show(
            FleetView(
                sections = listOf(
                    FleetSection(kind = SectionKind.LIVE, families = 1u, foldedByDefault = false, rows = listOf(agentRow)),
                ),
                needYou = 0u,
                working = 0u,
            ),
            hosts = listOf(desk),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(router = router, accounts = accounts, stores = stores, deviceName = "Pixel 9")
            }
        }

        composeRule.onNodeWithTag(TestTags.homeRow(agentRow.card.agent.agent)).performClick()
        composeRule.waitForIdle()
        testScope.runCurrent()
        composeRule.waitForIdle()
        assertEquals(1, openCount)

        // The chat's changes capsule pushes its review, which opens at the host.
        composeRule.onNodeWithTag(ChatScreenTags.CHANGES).performClick()
        composeRule.waitForIdle()
        testScope.runCurrent()
        composeRule.onNodeWithTag(ReviewTags.SCREEN).assertIsDisplayed()
        assertEquals(1, fakeChat.reviewOpens)
        nowMs += 10_000L
        testScope.advanceTimeBy(10_000L)
        testScope.runCurrent()
        assertFalse("the chat must not close while its review is shown", fakeChat.closed)
        assertEquals(1, openCount)

        // Back to the chat: the review page closes, the chat stays.
        composeRule.runOnIdle { router.pop() }
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(TestTags.SCREEN_CHAT).assertIsDisplayed()
        assertEquals(1, fakeChat.reviewCloses)
        nowMs += 10_000L
        testScope.advanceTimeBy(10_000L)
        testScope.runCurrent()
        assertFalse("the chat must not close after returning to it", fakeChat.closed)
        assertEquals(1, openCount)

        // Leaving the chat lets it go once the retention passes.
        composeRule.onNodeWithTag(TestTags.NAV_BACK).performClick()
        composeRule.waitForIdle()
        nowMs += 6_000L
        testScope.advanceTimeBy(6_000L)
        testScope.runCurrent()
        assertTrue("the chat closes after retention once no route shows it", fakeChat.closed)
        assertNull("an evicted chat is not held", stores.leaseCached(agentKey))
    }

    @Test
    fun conversationReopensAutomaticallyWhenProfileVersionAdvances() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val (hostId, _) = sampleDeskHost("99999999-9999-9999-9999-999999999999")
        val agentKey = AgentKey(host = hostId.bytes, agent = ByteKey(ByteArray(16) { 9 }))
        var ready = false
        val fakeChat = FakeShellChat(agentKey)
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            chatBridge = FakeShellChatBridge(),
            opener = {
                if (!ready) {
                    throw RuntimeFailure("nothing is running for this account")
                }
                fakeChat
            },
        )
        router.push(Route.Conversation(agentKey))

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                )
            }
        }

        composeRule.onNodeWithText("nothing is running for this account").assertIsDisplayed()

        // Once the profile attaches/updates, ConversationRouteContent re-acquires automatically
        composeRule.runOnIdle {
            ready = true
            stores.attach(null)
        }
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(TestTags.SCREEN_CHAT).assertIsDisplayed()
        composeRule.onNodeWithText("Ready for the next step.").assertIsDisplayed()
    }

    @Test
    fun agentsListKeepsItsScrollAcrossOpeningAChatAndComingBack() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val (hostId, desk) = sampleDeskHost("bbbbbbbb-1111-2222-3333-444444444444")
        val rows = List(40) { index ->
            sampleFleetRow(AgentKey(hostId.bytes, ByteKey(ByteArray(16) { index.toByte() })), "agent-%02d".format(index))
        }
        val fakeChat = FakeShellChat(rows[30].card.agent)
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            chatBridge = FakeShellChatBridge(),
            opener = { fakeChat },
        )
        stores.hosts.show(listOf(desk))
        stores.fleet.show(
            FleetView(
                sections = listOf(FleetSection(SectionKind.LIVE, rows.size.toUInt(), false, rows)),
                needYou = 0u,
                working = 0u,
            ),
            hosts = listOf(desk),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(router = router, accounts = accounts, stores = stores, deviceName = "Pixel 9")
            }
        }

        composeRule.onNodeWithTag(TestTags.HOME_LIST).performScrollToNode(hasTestTag(TestTags.homeRow(rows[30].card.agent.agent)))
        composeRule.onNodeWithTag(TestTags.homeRow(rows[30].card.agent.agent)).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(TestTags.SCREEN_CHAT).assertIsDisplayed()

        composeRule.onNodeWithTag(TestTags.NAV_BACK).performClick()
        composeRule.waitForIdle()

        // Back on the list, the row that was opened is still in view and the
        // top of the list is still scrolled away.
        composeRule.onNodeWithTag(TestTags.homeRow(rows[30].card.agent.agent)).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.homeRow(rows[0].card.agent.agent)).assertDoesNotExist()
    }

    @Test
    fun aFileOpensOverItsChatAndBackFindsTheChatWhereItWasLeft() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val (hostId, desk) = sampleDeskHost("cccccccc-1111-2222-3333-444444444444")
        val agentKey = AgentKey(host = hostId.bytes, agent = ByteKey(ByteArray(16) { 9 }))
        val chat = ScriptedChat(
            rows = List(60) { index ->
                val kind = if (index == 20) {
                    RowKind.Explore(ExploreVerb.READ, "docs/README.md", CallPhase.SUCCEEDED, "")
                } else {
                    RowKind.Prose(listOf(ProsePart.Text(plainMarkdown("Message $index"))), streaming = false, workingNote = false)
                }
                ScriptedChat.row("m$index", index.toLong(), kind)
            },
            frame = ScriptedChat.frame(),
        )
        val wire = InlineRun(
            text = "wire", strong = false, emphasis = false, strikethrough = false, code = false,
            file = FileLink(path = "/app/docs/WIRE.md"),
        )
        chat.filePages = mapOf(
            "docs/README.md" to FilePage(
                path = "/app/docs/README.md", name = "README.md", size = 4uL, cut = false,
                body = FileBody.Prose(Markdown(source = "[wire](WIRE.md)", blocks = listOf(ProseBlock.Paragraph(listOf(wire))))),
            ),
            "/app/docs/WIRE.md" to FilePage(
                path = "/app/docs/WIRE.md", name = "WIRE.md", size = 4uL, cut = false, body = FileBody.Text("The wire"),
            ),
        )
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            chatBridge = FakeShellChatBridge(),
            opener = { chat },
        )
        stores.hosts.show(listOf(desk))
        router.push(Route.Conversation(agentKey))
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(router = router, accounts = accounts, stores = stores, deviceName = "Pixel 9")
            }
        }
        composeRule.waitForIdle()

        // Read back to the step, and open the file it names.
        val step = hasTestTag(ChatRowTags.OPEN_FILE)
        composeRule.onNodeWithTag(ChatScreenTags.FEED).performScrollToIndex(18)
        composeRule.onNode(step, useUnmergedTree = true).assertIsDisplayed()
        val before = composeRule.onNode(step, useUnmergedTree = true).getUnclippedBoundsInRoot().top
        composeRule.onNode(step, useUnmergedTree = true).performTouchInput { click() }
        composeRule.waitForIdle()
        composeRule.onNodeWithText("/app/docs/README.md").assertIsDisplayed()

        // A file it links to opens over it.
        composeRule.onNodeWithText("wire").performFirstLinkClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithText("The wire", useUnmergedTree = true).assertIsDisplayed()
        assertEquals(listOf("docs/README.md", "/app/docs/WIRE.md"), chat.filesRead.map { it.path })

        composeRule.onNodeWithTag(FileTags.BACK).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithText("/app/docs/README.md").assertIsDisplayed()
        composeRule.onNodeWithTag(FileTags.BACK).performClick()
        composeRule.waitForIdle()
        assertEquals(before, composeRule.onNode(step, useUnmergedTree = true).getUnclippedBoundsInRoot().top)
        assertFalse(chat.closed)
    }

    @Test
    fun aFleetChangeForAnotherAgentLeavesTheOpenChatAlone() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val (hostId, desk) = sampleDeskHost("cccccccc-1111-2222-3333-444444444444")
        val openKey = AgentKey(hostId.bytes, ByteKey(ByteArray(16) { 51 }))
        val otherKey = AgentKey(hostId.bytes, ByteKey(ByteArray(16) { 52 }))
        val openRow = sampleFleetRow(openKey, "open-agent")
        val otherRow = sampleFleetRow(otherKey, "other-agent")
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            chatBridge = FakeShellChatBridge(),
            opener = { FakeShellChat(openKey) },
        )
        fun showFleet(open: FleetRow, other: FleetRow) = stores.fleet.show(
            FleetView(
                sections = listOf(FleetSection(SectionKind.LIVE, 2u, false, listOf(open, other))),
                needYou = 0u,
                working = 0u,
            ),
            hosts = listOf(desk),
        )
        stores.hosts.show(listOf(desk))
        showFleet(openRow, otherRow)
        router.push(Route.Conversation(openKey))

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(router = router, accounts = accounts, stores = stores, deviceName = "Pixel 9")
            }
        }
        composeRule.onNodeWithTag(TestTags.SCREEN_CHAT).assertIsDisplayed()
        composeRule.waitForIdle()

        val before = composeRule.runOnIdle { recompositions() }
        composeRule.runOnIdle {
            showFleet(openRow, otherRow.copy(secondLine = SecondLine.LastSaid("Something new elsewhere.")))
        }
        composeRule.waitForIdle()
        assertEquals("another agent's turn recomposed the open chat", before, composeRule.runOnIdle { recompositions() })

        // The open agent's own row moving does reach the chat, so the count
        // above is one that would have moved.
        composeRule.runOnIdle {
            showFleet(openRow.copy(card = openRow.card.copy(name = "renamed-agent")), otherRow)
        }
        composeRule.waitForIdle()
        assertTrue(composeRule.runOnIdle { recompositions() } > before)
    }

    /** How many times any composition in the test has recomposed and applied changes. */
    private fun recompositions(): Long = Recomposer.runningRecomposers.value.sumOf { it.changeCount }

    @Test
    fun askActionsBindToRenderedAskKey() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val (hostId, _) = sampleDeskHost("aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
        val agentKey = AgentKey(host = hostId.bytes, agent = ByteKey(ByteArray(16) { 10 }))
        val fakeChat = FakeShellChat(agentKey)
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            chatBridge = FakeShellChatBridge(),
            opener = { fakeChat },
        )
        router.push(Route.Conversation(agentKey))

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                )
            }
        }

        val askOne = AskCard(
            kind = Kind.CLAUDE,
            key = "ask-one",
            itemKey = "item-1",
            position = 1u,
            count = 1u,
            body = AskBody.Command("echo first", "", "First ask", ""),
            choices = listOf(Choice(ChoiceOutcome.AllowOnce, primary = true, takesNote = false, refuses = false)),
            replyInstead = false,
            stopsTurn = true,
            defaultToNo = false,
            state = sh.amux.uiview.CardState.Open,
        )
        val askTwo = askOne.copy(
            key = "ask-two",
            itemKey = "item-2",
            body = AskBody.Command("echo second", "", "Second ask", ""),
        )

        composeRule.runOnIdle {
            stores.moved(FleetEvent.Chat(ChatDelta(chat = fakeChat.id, rows = emptyList(), ask = AskMoved(card = askOne))))
        }
        composeRule.onNodeWithText("echo first").assertIsDisplayed()

        // Replace with ask-two before clicking
        composeRule.runOnIdle {
            stores.moved(FleetEvent.Chat(ChatDelta(chat = fakeChat.id, rows = emptyList(), ask = AskMoved(card = askTwo))))
        }
        composeRule.onNodeWithText("echo second").assertIsDisplayed()
        composeRule.onNodeWithTag(AskReviewTags.askChoice(0)).performClick()
        composeRule.waitForIdle()
        assertEquals(listOf("ask-two" to 0), fakeChat.answeredChoices)
    }

    @Test
    fun newAgentRouteOpensTheChatAtThePressAndComesBackWithWhyIfTheHostRefuses() {
        val answer = CompletableDeferred<Result<StartOutcome>>()
        val (hostId, desk) = sampleDeskHost("cccccccc-cccc-cccc-cccc-cccccccccccc")
        val createdKey = AgentKey(host = hostId.bytes, agent = ByteKey(ByteArray(16) { 21 }))
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val createdRequests = mutableListOf<NewAgent>()
        val fakeChat = FakeShellChat(createdKey)
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            chatBridge = FakeShellChatBridge(),
            opener = { fakeChat },
        )
        stores.hosts.show(listOf(desk))
        stores.fleet.show(
            FleetView(
                sections = listOf(
                    FleetSection(
                        kind = SectionKind.LIVE,
                        families = 1u,
                        foldedByDefault = false,
                        rows = listOf(sampleFleetRow(AgentKey(hostId.bytes, ByteKey(ByteArray(16) { 3 })), "existing")),
                    ),
                ),
                needYou = 0u,
                working = 0u,
            ),
            hosts = listOf(desk),
        )
        val fakeNewAgentSource = object : NewAgentSource {
            override suspend fun hostCatalogue(host: HostId, provider: String): Result<Catalogue> =
                Result.success(Catalogue(emptyList(), emptyList(), emptyList(), emptyList(), emptyList(), null))

            override suspend fun directories(host: HostId, query: String, limit: Int): Result<Directories> =
                Result.success(
                    Directories(
                        repositories = listOf(Directory("/Users/ada/source/amux", "amux", null)),
                        recent = emptyList(),
                        history = emptyList(),
                    ),
                )

            override suspend fun pinFolder(host: HostId, path: String, pinned: Boolean): Result<Unit> =
                Result.success(Unit)

            override suspend fun removeFolder(host: HostId, path: String): Result<Unit> = Result.success(Unit)

            override fun startAgent(agent: NewAgent): Result<AgentKey> {
                createdRequests += agent
                return Result.success(createdKey)
            }

            override suspend fun startAnswer(agent: AgentKey): Result<StartOutcome> = answer.await()
        }
        val fakeNewAgentBridge = object : NewAgentBridge {
            override fun newAgentSettings(catalogue: Catalogue, chosen: NewAgentChoices): SettingsView? = null
            override fun newAgentPick(catalogue: Catalogue, chosen: NewAgentChoices, pick: NewAgentPick): NewAgentChoices? = chosen
            override fun agentNameProblem(name: String): AgentNameProblem? = null
        }

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                    newAgentSourceProvider = { fakeNewAgentSource },
                    newAgentBridge = fakeNewAgentBridge,
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.HOME_NEW_AGENT).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(NewAgentTags.SCREEN).assertIsDisplayed()

        // A message begun and left is there the next time.
        composeRule.onNodeWithTag(NewAgentTags.MESSAGE_FIELD).performTextInput("Fix the relay")
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(NewAgentTags.BACK).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(TestTags.HOME_NEW_AGENT).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithText("Fix the relay").assertExists()

        composeRule.onNodeWithTag(NewAgentTags.START_BUTTON).performClick()
        composeRule.waitForIdle()

        assertEquals("Fix the relay", createdRequests.single().first?.words)
        assertEquals(1, createdRequests.size)
        assertEquals("/Users/ada/source/amux", createdRequests.single().folder)
        assertEquals(Route.Conversation(createdKey), router.snapshot.topRoute)
        assertFalse(Route.NewAgent in router.snapshot.currentStack)
        composeRule.onNodeWithTag(TestTags.SCREEN_CHAT).assertIsDisplayed()

        composeRule.runOnIdle {
            answer.complete(Result.success(StartOutcome.Refused(createdKey, "desk is full", createdRequests.single())))
        }
        composeRule.waitForIdle()
        assertEquals(listOf<Route>(Route.NewAgent), router.snapshot.currentStack)
        assertNull("the refused agent's chat is gone", stores.leaseCached(createdKey))
        composeRule.onNodeWithTag(NewAgentTags.SCREEN).assertIsDisplayed()
        composeRule.onNodeWithText("desk is full", substring = true).assertExists()
    }

    @Test
    fun hostPageShowsRosterFingerprintPairsAgainAndRevokes() {
        val (hostId, paired) = sampleDeskHost("dddddddd-dddd-dddd-dddd-dddddddddddd")
        // Unpaired from its side: the page then offers to pair again.
        val desk = paired.copy(reach = Reach.Offline(Offline.REVOKED))
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val stores = StoreBundle(account = AccountId("signed-out"), scope = shellScope)
        stores.hosts.show(listOf(desk))
        stores.hosts.showRoster(
            Roster(
                identity = Identity(ByteKey(ByteArray(16) { 1 }), "Pixel 9", "1111222233334444"),
                peers = listOf(PairedPeer(hostId.bytes, "desk", "abcdef1234567890")),
            ),
        )
        stores.fleet.show(FleetView(emptyList(), 0u, 0u), hosts = listOf(desk))
        router.selectTab(Tab.Hosts)
        router.push(Route.Host(hostId))

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                )
            }
        }

        composeRule.onNodeWithTag(HostPageTags.SCREEN).assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.FINGERPRINT_ROW).performScrollTo().assertIsDisplayed()

        // Pair Again raises the pairing sheet
        composeRule.onNodeWithTag(HostPageTags.PAIR_AGAIN).performScrollTo().performClick()
        composeRule.waitForIdle()
        assertEquals(PairingModal.Code(hostId), router.snapshot.pairing)
        composeRule.onNodeWithTag(TestTags.PAIRING_CLOSE).performClick()
        composeRule.waitForIdle()

        // Revoke requires confirmation dialog and pops back to HostsTab
        composeRule.onNodeWithTag(HostPageTags.REVOKE).performScrollTo().performClick()
        composeRule.onNodeWithTag(HostPageTags.REVOKE_DIALOG).assertIsDisplayed()
        composeRule.onNodeWithTag(HostPageTags.REVOKE_CONFIRM).performClick()
        composeRule.waitForIdle()
        assertNull(router.snapshot.topRoute)
        composeRule.onNodeWithTag(TestTags.HOSTS_SCREEN).assertIsDisplayed()
    }

    @Test
    fun settledRouteUnsettlesAndOpensSettledAgents() {
        val (hostId, desk) = sampleDeskHost("eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee")
        val settledKey = AgentKey(hostId.bytes, ByteKey(ByteArray(16) { 33 }))
        val settledRow = sampleFleetRow(settledKey, "old-migration").copy(
            card = sampleFleetRow(settledKey, "old-migration").card.copy(filing = Filing.CLOSED),
        )
        val liveRow = sampleFleetRow(AgentKey(hostId.bytes, ByteKey(ByteArray(16) { 34 })), "active-job")
        val acts = mutableListOf<Pair<AgentAct, AgentKey>>()
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            acting = { act, key ->
                acts += act to key
                Result.success(Unit)
            },
        )
        stores.hosts.show(listOf(desk))
        stores.fleet.show(
            FleetView(
                sections = listOf(
                    FleetSection(SectionKind.LIVE, 1u, false, listOf(liveRow)),
                    FleetSection(SectionKind.CLOSED, 1u, true, listOf(settledRow)),
                ),
                needYou = 0u,
                working = 0u,
            ),
            hosts = listOf(desk),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                )
            }
        }

        composeRule.onNodeWithTag(TestTags.HOME_SETTLED).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(TestTags.SCREEN_SETTLED).assertIsDisplayed()
        composeRule.onNodeWithTag(TestTags.homeRow(settledKey.agent)).assertIsDisplayed()

        composeRule.onNodeWithTag(TestTags.homeRow(settledKey.agent)).performTouchInput { longClick() }
        composeRule.onNodeWithTag(TestTags.HOME_ACTION_UNSETTLE).performClick()
        composeRule.waitForIdle()
        assertEquals(listOf(AgentAct.Unfile to settledKey), acts)
    }

    @Test
    fun settingsPaywallAccountSheetsAndReportOverlayEmitActionsAndOverlayRoutes() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        accounts.show(
            listOf(
                ProfileView(
                    id = "prof-1",
                    label = "Ada",
                    subject = "sub-ada",
                    account = AccountView(
                        binding = AccountBinding.SIGNED_IN,
                        email = "ada@example.com",
                        name = "Ada",
                        picture = "",
                        pro = false,
                        relay = RelayLink.CONNECTED,
                    ),
                ),
            ),
        )
        val stores = StoreBundle(account = AccountId("sub-ada"), scope = shellScope)
        stores.fleet.show(FleetView(emptyList(), 0u, 0u), hosts = emptyList())
        stores.hosts.showRoster(
            Roster(
                identity = Identity(ByteKey(ByteArray(16) { 1 }), "Pixel 9", "deadbeefcafebabe"),
                peers = emptyList(),
            ),
        )

        val paywall = PaywallStore(
            plans = listOf(
                Plan(Plan.MONTHLY_ID, Plan.Period.Monthly, "$12"),
                Plan(Plan.YEARLY_ID, Plan.Period.Yearly, "$96", "Save 33%"),
            ),
        )
        val deletion = DeletionStore(
            asking = AccountId("sub-ada"),
            typed = "ada@example.com",
            phase = DeletionStore.Phase.Blocked(
                source = EntitlementSource.Web,
                manageUrl = "https://billing.example.com/portal",
            ),
        )
        val report = ReportStore(redactor = { frame, _ -> frame.png })
        val actions = mutableListOf<ShellAction>()

        router.push(Route.Settings)

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                    appVersion = "0.10.0",
                    appearanceMode = AppearanceMode.System,
                    paywall = paywall,
                    deletion = deletion,
                    report = report,
                    onAction = { actions += it },
                )
            }
        }

        // Delete account 409 blocked sheet renders and handles Try Again
        composeRule.onNodeWithTag(AccountSheetTags.DELETE_BLOCKED).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(AccountSheetTags.DELETE_TRY_AGAIN).performScrollTo().performClick()
        assertTrue(ShellAction.RetryDeleteAccount in actions)
        composeRule.runOnIdle { deletion.dismiss() }
        composeRule.waitForIdle()

        // Settings screen emits appearance, privacy, export, and report actions
        composeRule.onNodeWithTag(SettingsTags.SCREEN).assertIsDisplayed()
        composeRule.onNodeWithTag(SettingsTags.APPEARANCE_DARK).performScrollTo().performClick()
        assertTrue(ShellAction.SetAppearance(AppearanceMode.Dark) in actions)

        composeRule.onNodeWithTag(SettingsTags.EXPORT_DIAGNOSTICS).performScrollTo().performClick()
        assertTrue(ShellAction.ExportDiagnostics in actions)

        // Screenshot offer banner opens ReportOverlay above Settings and sends report
        composeRule.runOnIdle {
            report.offer {
                ReportCapture(
                    frame = FrozenFrame(byteArrayOf(1, 2, 3), 412.0, 915.0, 2.0),
                    dump = CompletableDeferred(Result.failure(RuntimeFailure("none"))),
                    route = "settings",
                )
            }
        }
        composeRule.onNodeWithTag(ReportTags.OFFER_BANNER).assertIsDisplayed()
        composeRule.onNodeWithTag(ReportTags.OFFER_OPEN).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(ReportTags.OVERLAY).assertIsDisplayed()
        composeRule.onNodeWithTag(ReportTags.SEND).performClick()
        assertTrue(ShellAction.SendReport in actions)
        composeRule.onNodeWithTag(ReportTags.CLOSE).performClick()
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(ReportTags.OVERLAY).assertDoesNotExist()

        // Paywall route renders plans and emits subscribe action
        composeRule.runOnIdle { router.push(Route.Paywall(Tab.Agents)) }
        composeRule.waitForIdle()
        composeRule.onNodeWithTag(PaywallTags.SCREEN).assertIsDisplayed()
        composeRule.onNodeWithTag(PaywallTags.SUBSCRIBE_BUTTON).performClick()
        assertTrue(ShellAction.PurchasePaywallPlan in actions)
    }

    @Test
    fun signInOfferSheetRendersIncomingOfferAndEmitsAcceptAndDecline() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val answered = mutableListOf<Pair<String, Boolean>>()
        val stores = StoreBundle(
            account = AccountId("signed-out"),
            scope = shellScope,
            answerSignInOfferOp = { offer, accept ->
                answered += offer.email to accept
                Result.success(SignInOfferOutcome.Declined)
            },
        )
        stores.fleet.show(FleetView(emptyList(), 0u, 0u), hosts = emptyList())
        stores.moved(
            FleetEvent.SignInOffers(
                listOf(
                    SignInOfferView(
                        hostId = ByteKey(ByteArray(16) { 5 }),
                        hostName = "studio",
                        email = "ada@example.com",
                        accountName = "Ada",
                    ),
                ),
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                )
            }
        }

        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_OFFER_SHEET).assertIsDisplayed()
        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_OFFER_ACCEPT).performClick()
        composeRule.waitForIdle()
        assertEquals(listOf("ada@example.com" to true), answered)

        // Present a second offer and verify Decline.
        composeRule.runOnIdle {
            stores.moved(
                FleetEvent.SignInOffers(
                    listOf(
                        SignInOfferView(
                            hostId = ByteKey(ByteArray(16) { 6 }),
                            hostName = "desk",
                            email = "grace@example.com",
                            accountName = "Grace",
                        ),
                    ),
                ),
            )
        }
        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_OFFER_DECLINE).performClick()
        composeRule.waitForIdle()
        assertEquals(listOf("ada@example.com" to true, "grace@example.com" to false), answered)
    }

    @Test
    fun signInResultDialogRendersMismatchAndEmitsKeep() {
        val router = Router()
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        val stores = StoreBundle(account = AccountId("signed-out"), scope = shellScope)
        stores.fleet.show(FleetView(emptyList(), 0u, 0u), hosts = emptyList())
        val signIn = SignInStore(
            initialPhase = SignInStore.Phase.Mismatched(
                wanted = SignedInAccount(AccountId("sub-1"), "ada@example.com"),
                got = SignedInAccount(AccountId("sub-2"), "other@example.com"),
            ),
            initialIntent = SignInIntent.Returning(SignedInAccount(AccountId("sub-1"), "ada@example.com")),
        )
        val actions = mutableListOf<ShellAction>()

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                    signIn = signIn,
                    onAction = { actions += it },
                )
            }
        }

        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_RESULT_DIALOG).assertIsDisplayed()
        composeRule.onNodeWithTag(AccountSheetTags.SIGN_IN_RESULT_KEEP).performClick()
        assertTrue(ShellAction.KeepMismatchedSignIn in actions)
    }

    @Test
    fun deleteAccountStateIncludesBillingRenewalWarningWhenSubscriptionRenews() {
        val accounts = AccountRegistry(makeStores = { StoreBundle(account = it, scope = shellScope) })
        accounts.show(
            listOf(
                ProfileView(
                    id = "prof-1",
                    label = "Ada",
                    subject = "sub-ada",
                    account = AccountView(
                        binding = AccountBinding.SIGNED_IN,
                        email = "ada@example.com",
                        name = "Ada",
                        picture = "",
                        pro = true,
                        relay = RelayLink.CONNECTED,
                    ),
                ),
            ),
        )
        accounts.entitlement(
            Entitlement.Active(
                grant = Grant.Purchased(EntitlementSource.Web),
                renewsAtMs = 1_800_000_000_000L,
            ),
            forAccount = AccountId("sub-ada"),
        )
        val deletion = DeletionStore(asking = AccountId("sub-ada"))
        val ui = AccountMappers.toDeleteAccountSheetState(
            deletion = deletion.snapshot,
            registry = accounts.snapshot,
            formatRenewing = { date, place -> "Renews on $date through $place" },
        )
        assertNotNull(ui)
        assertTrue("expected non-null billing warning", !ui!!.billingWarning.isNullOrBlank())
        assertTrue(ui.billingWarning!!.startsWith("Renews on "))
        assertTrue(ui.billingWarning!!.endsWith("through amux.sh"))
    }

    @Test
    fun signedOutSelectedAccountGatesRelayPairingAndReportSendEvenWhenAnotherAccountIsSignedIn() {
        val scope = TestScope(StandardTestDispatcher())
        var pairCalls = 0
        val accounts = AccountRegistry(
            makeStores = { id ->
                StoreBundle(
                    account = id,
                    scope = scope,
                    beginPairOp = {
                        pairCalls += 1
                        Result.failure(RuntimeFailure("should not pair when selected profile is signed out"))
                    },
                )
            },
        )
        accounts.show(
            listOf(
                ProfileView(
                    id = "prof-out",
                    label = "Ada",
                    subject = "sub-out",
                    account = AccountView(
                        binding = AccountBinding.SIGNED_OUT,
                        email = "ada@example.com",
                        name = "Ada",
                        picture = "",
                        pro = false,
                        relay = RelayLink.OFF,
                    ),
                ),
                ProfileView(
                    id = "prof-in",
                    label = "Grace",
                    subject = "sub-in",
                    account = AccountView(
                        binding = AccountBinding.SIGNED_IN,
                        email = "grace@example.com",
                        name = "Grace",
                        picture = "",
                        pro = true,
                        relay = RelayLink.CONNECTED,
                    ),
                ),
            ),
        )
        accounts.select(AccountId("sub-out"))
        val stores = accounts.stores!!

        val router = Router()
        val relayHost = HostId(UUID.fromString("33333333-4444-5555-6666-777777777777"))
        router.presentPairing(
            PairingModal.Link(
                PairingInvitation(
                    host = relayHost,
                    addrs = emptyList(),
                    link = "https://amux.sh/p#relay-only-test",
                ),
            ),
        )

        val report = ReportStore(redactor = { frame, _ -> frame.png })
        val actions = mutableListOf<ShellAction>()

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                Shell(
                    router = router,
                    accounts = accounts,
                    stores = stores,
                    deviceName = "Pixel 9",
                    report = report,
                    onAction = { actions += it },
                )
            }
        }

        // Relay-only invitation must show the sign-in prompt and must NOT start pairing.
        composeRule.onNodeWithTag(TestTags.PAIR_NEEDS_ACCOUNT_SIGN_IN).assertIsDisplayed()
        assertEquals(0, pairCalls)
        composeRule.onNodeWithTag(TestTags.PAIR_NEEDS_ACCOUNT_SIGN_IN).performClick()
        assertTrue(ShellAction.SignIn in actions)

        // Report overlay on the signed-out selected profile must show the signed-out notice and not send.
        val capture = ReportCapture(
            frame = FrozenFrame(byteArrayOf(1, 2, 3), 400.0, 800.0, 2.0),
            dump = CompletableDeferred(Result.failure(RuntimeException("no dump"))),
            route = "agents",
            account = AccountId("sub-out"),
        )
        report.begin { capture }
        composeRule.waitForIdle()

        composeRule.onNodeWithTag(ReportTags.OVERLAY).assertIsDisplayed()
        composeRule.onNodeWithTag(ReportTags.SIGNED_OUT).assertIsDisplayed()
        composeRule.onNodeWithTag(ReportTags.SEND).assertIsNotEnabled()
    }

    private class FakeShellChatBridge : ChatBridge {
        override fun commandMatches(commands: List<CommandView>, draft: String): List<CommandMatch> = emptyList()
        override fun pastesAsAttachment(text: String): Boolean = false
        override fun formProblems(fields: List<FormField>, values: List<FormValue>): List<FormProblem> = emptyList()
    }

    private class FakeShellChat(private val agent: AgentKey) : OpenChat {
        override val id: ULong = 42uL
        var closed: Boolean = false
        val sent = mutableListOf<Draft>()
        val answeredChoices = mutableListOf<Pair<String, Int>>()
        var reviewOpens = 0
        var reviewCloses = 0

        override suspend fun openReview(baseBranch: String?, refresh: Boolean): ReviewOutcome? {
            reviewOpens += 1
            return ReviewOutcome.Done
        }

        override fun closeReview() {
            reviewCloses += 1
        }

        private val initialRows = listOf(
            Row(
                id = "m1",
                order = 1uL,
                atMs = 1_000L,
                kind = RowKind.Prose(
                    text = listOf(ProsePart.Text(plainMarkdown("Ready for the next step."))),
                    streaming = false,
                    workingNote = false,
                ),
                placement = Placement.Own,
                attention = false,
            ),
        )

        private val changes = ChangeTotals(files = 1u, added = 1u, removed = 1u)
        private val initialFrame = ChatFrame(
            agent = agent,
            name = "desk-work",
            provider = FixtureProviders.of(Kind.CLAUDE).first,
            capabilities = FixtureProviders.of(Kind.CLAUDE).second,
            phase = PhaseView.Idle,
            composer = ComposerView(mode = Composer.Send, activity = null),
            controls = ControlsSummary(effort = null, mode = null, model = "Opus 4.6", permission = null),
            connection = Connection.LIVE,
            caughtUp = true,
            hasOlder = false,
            arrivalsHeld = false,
            queue = emptyList(),
            underway = emptyList(),
            refused = emptyList(),
            askInput = null,
            git = null,
            ended = null,
            changes = changes,
            signIn = null,
        )

        private val initialSettings = SettingsView(
            models = listOf(
                ModelChoice("opus", "Opus 4.6", "Deep reasoning", emptyList(), current = true, unlisted = false),
            ),
            efforts = emptyList(),
            permissions = emptyList(),
            modes = emptyList(),
            changeable = Changeability(
                model = true,
                effort = false,
                permission = false,
                mode = false,
            ),
            commands = emptyList(),
        )

        override fun close() {
            closed = true
        }
        override fun opening(): ChatDelta = ChatDelta(
            chat = id,
            rows = emptyList(),
            agents = ChatAgents(emptyList(), emptyList(), EMPTY_GROUP_STATE),
            ask = AskMoved(card = null),
            frame = initialFrame,
            keys = KeysMoved.Reload(initialRows.map { it.id }),
            overview = Overview(jobs = emptyList(), failedServers = emptyList(), changes = null, tasks = null, limitReached = null),
            settings = initialSettings,
        )
        override fun follow(following: Boolean) {}
        override fun rowsFor(keys: List<String>): List<Row> = initialRows.filter { it.id in keys }
        override suspend fun send(draft: Draft): Result<SendOutcome> {
            sent += draft
            return Result.success(SendOutcome(ByteKey.of(sent.size), InputState.Sent))
        }
        override suspend fun answer(ask: String, choice: Int, note: String?): ActOutcome {
            answeredChoices += ask to choice
            return ActOutcome.Done
        }
        override suspend fun answerQuestions(ask: String, responses: List<QuestionResponse>): ActOutcome = ActOutcome.Done
        override suspend fun replyInstead(ask: String, text: String, soFar: List<QuestionResponse>): ActOutcome = ActOutcome.Done
        override suspend fun answerForm(ask: String, values: List<FormValue>): ActOutcome = ActOutcome.Done
        override fun toggleRun(member: String) {}
        override fun toggleGroup(member: String) {}
        override fun toggleTurn(turn: ULong) {}
        override suspend fun withdraw(inputId: ByteKey): ActOutcome = ActOutcome.Done
        override fun draftOf(inputId: ByteKey): Draft? = null
        override suspend fun sendNow(inputId: ByteKey): ActOutcome = ActOutcome.Done
        override suspend fun resend(inputId: ByteKey): SendOutcome? = null
        override fun discard(inputId: ByteKey) {}
        override suspend fun interrupt(): ActOutcome = ActOutcome.Done
        override suspend fun stopJob(key: String): ActOutcome = ActOutcome.Done
        override suspend fun changeSetting(setting: SettingChange): ActOutcome = ActOutcome.Done
        override suspend fun resume(draft: Draft): ActOutcome = ActOutcome.Done
        override suspend fun pageOlder(): PageOutcome = PageOutcome.Arrived(0u)
        override suspend fun putBlob(data: ByteArray, name: String, mime: String): Result<BlobRef> =
            Result.success(BlobRef(ByteKey.of(1), name, mime, data.size.toULong()))
        override fun blob(hash: ByteKey): ByteArray? = null
        override suspend fun readFile(link: FileLink): Result<FilePage> =
            Result.failure(RuntimeFailure("no files"))
        override suspend fun openOverview(): Result<Overview> =
            Result.success(Overview(jobs = emptyList(), failedServers = emptyList(), changes = null, tasks = null, limitReached = null))
    }
}
