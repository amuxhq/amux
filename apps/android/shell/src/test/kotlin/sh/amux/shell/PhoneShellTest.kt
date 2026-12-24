package sh.amux.shell

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import sh.amux.appphone.SheetKind
import androidx.compose.ui.test.performClick
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appphone.PhoneChanges
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.PhonePage
import sh.amux.appphone.PhonePart
import sh.amux.appphone.StackPage
import sh.amux.appcore.Act
import sh.amux.appcore.CardAct
import sh.amux.appcore.FeedAct
import sh.amux.appcore.FeedMovedView
import sh.amux.appcore.Placement
import sh.amux.appcore.PlacedRow
import sh.amux.appcore.RowKind
import sh.amux.appcore.SharedMoved
import sh.amux.appcore.AskField
import sh.amux.appcore.AsksAct
import sh.amux.appcore.AskMode
import sh.amux.appcore.CardState
import sh.amux.appcore.SendOrStop
import sh.amux.core.mirror.ChatMirror
import sh.amux.features.AskReviewTags
import sh.amux.features.ChatScreenTags
import sh.amux.appcore.FilesAct
import sh.amux.appcore.FilesOf
import sh.amux.appcore.Listing
import sh.amux.appcore.Tool
import sh.amux.features.FilesTags
import sh.amux.features.NewAgentTags
import sh.amux.features.UsageTags
import sh.amux.features.BrowserTags
import sh.amux.features.TerminalTags
import sh.amux.appcore.TerminalsAct
import sh.amux.features.ReviewTags
import sh.amux.appcore.ReviewAct
import sh.amux.appcore.ReviewRowOf
import sh.amux.features.SettingsTags
import sh.amux.appcore.NewAgentAct
import sh.amux.uiformat.FileLink
import sh.amux.uiformat.AttachmentView
import sh.amux.uiformat.ProsePart
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey
import sh.amux.appcore.FolderRowOf
import sh.amux.appcore.ComposerAct
import sh.amux.appcore.MessageAct
import sh.amux.features.ChatComposerTags
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import sh.amux.appcore.ActivityRange
import sh.amux.appcore.PairingStage
import sh.amux.appcore.Picked
import sh.amux.appcore.ReportView
import sh.amux.appphone.PhoneOfferView
import sh.amux.core.mirror.PhoneMirror
import sh.amux.design.AmuxTheme
import sh.amux.features.AttachChoice
import sh.amux.features.ComposerPlatform
import sh.amux.features.HostPageTags
import sh.amux.features.ReportTags
import sh.amux.features.TestTags
import sh.amux.features.act
import sh.amux.testsupport.PhoneScreens
import sh.amux.testsupport.PhoneVisit
import sh.amux.appphone.Tab as PhoneTab

/** The phone's shell drawn from screens its core made, pressing only what the core offers. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PhoneShellTest {
    @get:Rule
    val compose = createComposeRule()

    private val sent = mutableListOf<PhoneIntent>()

    private fun draw(
        mirror: PhoneMirror,
        picture: (ULong) -> ByteArray? = { null },
        composer: ComposerPlatform = ComposerPlatform(),
    ): PhoneMirror {
        compose.setContent {
            AmuxTheme {
                PhoneShell(
                    mirror = mirror,
                    send = { sent += it },
                    blob = { null },
                    file = { null },
                    composer = composer,
                    picture = picture,
                )
            }
        }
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

    @Test
    fun aChatOnTopDrawsItsRowsAndSendsWhatIsTyped() {
        val mirror = draw(VISIT.at { m ->
            val top = m.frame.stack.value.lastOrNull()?.page as? PhonePage.Chat
            top != null && (m.shared.chats[top.v1]?.rows?.size ?: 0) > 20
        })
        val chat = mirror.shared.chats.getValue((mirror.frame.stack.value.last().page as PhonePage.Chat).v1)
        compose.onNodeWithTag(TestTags.SCREEN_CHAT).assertIsDisplayed()
        compose.onNodeWithTag(ChatComposerTags.INPUT_FIELD).performTextInput("hello")
        val typed = sent.filterIsInstance<PhoneIntent.Act>().map { it.v1 }.filterIsInstance<Act.Composer>()
        assertEquals(chat.id, typed.last().v1)
        val write = typed.last().v2 as ComposerAct.Write
        assertEquals("hello", (write.v1 as MessageAct.Typed).v1.words.text)
    }

    @Test
    fun aPictureOnScreenAsksForItsBytes() {
        val mirror = chatOnTop { it.rows.size > 20 }
        val chat = mirror.shared.chats.getValue((mirror.frame.stack.value.last().page as PhonePage.Chat).v1)
        val picture = BlobRef(hash = ByteKey.of(1, 2, 3), name = "shot.png", mime = "image/png", size = 3uL, width = 600u, height = 400u)
        val row = chat.rows.last().copy(
            id = "a-picture",
            kind = RowKind.Prompt(listOf(ProsePart.Attachment(AttachmentView.Image(picture))), steered = false),
            placement = Placement.Own,
        )
        val placed = FeedMovedView(
            removed = emptyList(),
            inserted = listOf(PlacedRow(chat.rows.size.toUInt(), row)),
            changed = emptyList(),
        )
        mirror.apply(
            PhoneChanges(
                opened = null,
                frame = emptyList(),
                shared = listOf(SharedMoved.Rows(chat.id, placed)),
                effects = emptyList(),
            ),
        )
        draw(mirror)
        compose.waitForIdle()
        val fetch = PhoneIntent.Act(Act.Feed(chat.id, FeedAct.Fetch(picture.hash)))
        assertEquals(1, sent.count { it == fetch })
    }

    /** The chat on top, with what [also] holds of its mirror. */
    private fun chatOnTop(also: (ChatMirror) -> Boolean): PhoneMirror = VISIT.at { m ->
        val top = m.frame.stack.value.lastOrNull()?.page as? PhonePage.Chat
        top != null && m.shared.chats[top.v1]?.let(also) == true
    }

    private fun PhoneMirror.chatOnTop(): ChatMirror = shared.chats.getValue((frame.stack.value.last().page as PhonePage.Chat).v1)

    @Test
    fun theCardTheCoreOpensSaysWhereTheAgentWorks() {
        draw(chatOnTop { it.card.value?.open == true })
        compose.onNodeWithTag(AskReviewTags.OVERVIEW).assertIsDisplayed()
        compose.onNodeWithTag(AskReviewTags.OVERVIEW_BRANCH).assertIsDisplayed()
    }

    @Test
    fun theComposersButtonPressesTheCoresSend() {
        val chat = draw(chatOnTop { it.composer.value.field?.words?.text?.isNotEmpty() == true }).chatOnTop()
        val send = chat.composer.value.button as SendOrStop.Send
        compose.onNodeWithTag(ChatComposerTags.SEND_BUTTON).performClick()
        assertEquals(PhoneIntent.Act(send.v1.act!!), sent.last())
    }

    @Test
    fun theAskStandsInTheComposersPlaceAndAnswersAsTheCoreOffers() {
        val chat = draw(chatOnTop { it.asks.value?.mode == AskMode.NORMAL && it.asks.value?.card?.state == CardState.Open }).chatOnTop()
        val asks = chat.asks.value!!
        compose.onNodeWithTag(AskReviewTags.ASK_CARD).assertIsDisplayed()
        compose.onNodeWithTag(ChatComposerTags.INPUT_FIELD).assertDoesNotExist()
        val main = asks.main!!
        val at = asks.card.choices.indexOfFirst { it.outcome == main.outcome }
        compose.onNodeWithTag(AskReviewTags.askChoice(at)).performClick()
        assertEquals(PhoneIntent.Act(main.press.act!!), sent.last())
        // A Claude permission is turned down in more than one way: one
        // button opens them all.
        compose.onNodeWithTag(AskReviewTags.ASK_DENY).performClick()
        assertEquals(PhoneIntent.Act(asks.refuse.act!!), sent.last())
    }

    @Test
    fun aNoteOnARefusalIsTheCoresToKeep() {
        val chat = draw(chatOnTop { it.asks.value?.note?.field != null }).chatOnTop()
        val asks = chat.asks.value!!
        compose.onNodeWithTag(AskReviewTags.ASK_NOTE).performTextInput("Not now")
        val typed = sent.filterIsInstance<PhoneIntent.Act>().map { it.v1 }.filterIsInstance<Act.Asks>().last()
        assertEquals(chat.id, typed.v1)
        val words = typed.v2 as AsksAct.Typed
        assertEquals(asks.card.key, words.ask)
        assertEquals(AskField.Note, words.field)
        assertTrue(words.edit.words.text.endsWith("Not now"))
        compose.onNodeWithTag(AskReviewTags.ASK_NOTE_BACK).performClick()
        assertEquals(PhoneIntent.Act(asks.back.act!!), sent.last())
    }

    @Test
    fun theChatsMenuPressesTheAgentsOffersAndItsTitleOpensTheCard() {
        val chat = draw(chatOnTop { it.agent.value.menu?.rename?.act != null && it.card.value != null }).chatOnTop()
        compose.onNodeWithTag(ChatScreenTags.MORE).performClick()
        compose.onNodeWithTag(ChatScreenTags.MENU_RENAME).performClick()
        assertEquals(PhoneIntent.Act(chat.agent.value.menu!!.rename.act!!), sent.last())
        compose.onNodeWithTag(ChatScreenTags.TITLE).performClick()
        assertEquals(PhoneIntent.Act(chat.card.value!!.turn.act!!), sent.last())
    }

    @Test
    fun theSettingsTheCoreOpensAreClosedThroughTheCore() {
        val chat = draw(chatOnTop { it.card.value?.picking != null }).chatOnTop()
        compose.onNodeWithTag(AskReviewTags.CHAT_SETTINGS_SHEET).assertIsDisplayed()
        compose.onNodeWithTag(AskReviewTags.CHAT_SETTINGS_CLOSE).performClick()
        assertEquals(PhoneIntent.Act(Act.Card(chat.id, CardAct.StopPicking)), sent.last())
    }

    @Test
    fun aFolderOnTopListsItsRowsAndOpensAFilePressed() {
        val mirror = draw(VISIT.at { m ->
            val top = m.frame.stack.value.lastOrNull()?.page as? PhonePage.Tool
            val folder = top?.v2 as? Tool.Folder
            folder != null && m.shared.files[FilesOf.Agent(top.v1)]?.rows?.get(Listing.Folder(folder.v1)) != null
        })
        val top = mirror.frame.stack.value.last().page as PhonePage.Tool
        val of = FilesOf.Agent(top.v1)
        val rows = mirror.shared.files.getValue(of).rows.getValue(Listing.Folder((top.v2 as Tool.Folder).v1))
        val file = rows.first { it.of is FolderRowOf.File }
        compose.onNodeWithTag(FilesTags.FOLDER).assertIsDisplayed()
        compose.onNodeWithTag(FilesTags.row(file.name)).performClick()
        val open = FilesAct.Open(FileLink(file.path, null, null), aside = false)
        assertEquals(listOf(PhoneIntent.Act(Act.Files(of, open))), sent)
    }

    @Test
    fun filesToolOnTopDrawsTheRootFolder() {
        val mirror = VISIT.at { m ->
            val top = m.frame.stack.value.lastOrNull()?.page as? PhonePage.Tool
            top != null && m.shared.files[FilesOf.Agent(top.v1)] != null
        }
        val top = mirror.frame.stack.value.last()
        val id = (top.page as PhonePage.Tool).v1
        mirror.apply(
            PhoneChanges(
                opened = null,
                frame = listOf(PhonePart.Stack(mirror.frame.stack.value.dropLast(1) + StackPage(top.id, PhonePage.Tool(id, Tool.Folder(""))))),
                shared = emptyList(),
                effects = emptyList(),
            ),
        )
        draw(mirror)
        compose.onNodeWithTag(FilesTags.FOLDER).assertIsDisplayed()
        compose.onNodeWithTag(FilesTags.BACK).performClick()
        assertEquals(listOf(mirror.frame.back.value.intent), sent)
    }

    @Test
    fun theReviewDrawsTheCoresRowsAndPicksALineTapped() {
        val mirror = draw(VISIT.at { m ->
            val top = m.frame.stack.value.lastOrNull()?.page as? PhonePage.Tool
            top?.v2 == Tool.Review && m.shared.chats[top.v1]?.reviewRows?.any { it.of is ReviewRowOf.Line } == true
        })
        val top = mirror.frame.stack.value.last().page as PhonePage.Tool
        val line = mirror.shared.chats.getValue(top.v1).reviewRows.first {
            (it.of as? ReviewRowOf.Line)?.v1?.text == "fn sign_out() {}"
        }
        compose.onNodeWithTag(ReviewTags.SCREEN).assertIsDisplayed()
        compose.onNodeWithTag(ReviewTags.line(line.key)).performClick()
        assertEquals(listOf(PhoneIntent.Act(Act.Review(top.v1, ReviewAct.Select(line.key)))), sent)
    }

    @Test
    fun aTerminalOnTopDrawsTheCoresScreenAndSaysItsSize() {
        val mirror = draw(VISIT.at { m ->
            val top = m.frame.stack.value.lastOrNull()?.page as? PhonePage.Tool
            val lines = top?.let { m.shared.chats[it.v1]?.terminalLines }.orEmpty()
            top?.v2 is Tool.Terminal && lines.any { line -> line.spans.any { "cargo test" in it.text } }
        })
        val top = mirror.frame.stack.value.last().page as PhonePage.Tool
        val view = (top.v2 as Tool.Terminal).v1
        compose.onNodeWithTag(TerminalTags.GRID).assertIsDisplayed()
        val acts = sent.mapNotNull { ((it as? PhoneIntent.Act)?.v1 as? Act.Terminals)?.v2 }
        assertTrue(acts.any { it is TerminalsAct.Sized && it.view == view })
    }

    @Test
    fun aPageOnTopDrawsTheCoresAddressAndClosesThroughTheCore() {
        val mirror = draw(VISIT.at { m ->
            val top = m.frame.stack.value.lastOrNull()?.page as? PhonePage.Tool
            top?.v2 is Tool.Page && m.shared.chats[top.v1]?.previews?.value?.pages?.isNotEmpty() == true
        })
        val top = mirror.frame.stack.value.last().page as PhonePage.Tool
        val page = mirror.shared.chats.getValue(top.v1).previews.value!!.pages.single()
        compose.onNodeWithTag(BrowserTags.SCREEN).assertIsDisplayed()
        compose.onNodeWithTag(BrowserTags.ADDRESS).assertTextContains(page.address)
        compose.onNodeWithTag(BrowserTags.BACK).performClick()
        assertTrue(sent.last() == mirror.frame.back.value.intent)
    }

    @Test
    fun theDevicesTabListsTheCoresDevices() {
        val mirror = draw(VISIT.at { m ->
            m.frame.tab.value == PhoneTab.DEVICES && m.frame.stack.value.isEmpty() && m.shared.pages.devices.value != null
        })
        compose.onNodeWithTag(TestTags.HOSTS_SCREEN).assertIsDisplayed()
        val listed = mirror.shared.pages.devices.value!!.rows.filter { it.place != sh.amux.appcore.DevicePlace.THIS_DEVICE }
        for (row in listed) {
            compose.onNodeWithTag(TestTags.hostsRow(row.host)).assertExists()
        }
        val first = listed.first { it.open.act != null }
        compose.onNodeWithTag(TestTags.hostsRow(first.host)).performClick()
        assertEquals(listOf(PhoneIntent.Act(first.open.act!!)), sent)
        assertTrue((sent.last() as PhoneIntent.Act).v1 is Act.Devices)
    }

    @Test
    fun theNewAgentPageSendsTheFirstMessageAsItIsTyped() {
        draw(VISIT.at { m ->
            m.frame.stack.value.lastOrNull()?.page == PhonePage.NewAgent && m.shared.pages.newAgent.value != null
        })
        compose.onNodeWithTag(NewAgentTags.SCREEN).assertIsDisplayed()
        compose.onNodeWithTag(NewAgentTags.MESSAGE_FIELD).performTextInput("hi")
        val written = sent.filterIsInstance<PhoneIntent.Act>().map { it.v1 }.filterIsInstance<Act.NewAgent>().last().v2
        assertEquals("hi", ((written as NewAgentAct.Write).v1 as MessageAct.Typed).v1.words.text)
    }

    @Test
    fun theNewAgentPageAttachesPickedFilesAtTheCaret() {
        val picked = Picked(source = 7uL, name = "spec.pdf", mime = "application/pdf", size = 42uL)
        var pickedChoice: AttachChoice? = null
        val mirror = draw(
            VISIT.at { m ->
                m.frame.stack.value.lastOrNull()?.page == PhonePage.NewAgent && m.shared.pages.newAgent.value != null
            },
            composer = ComposerPlatform(
                pick = { choice, then ->
                    pickedChoice = choice
                    then(listOf(picked))
                },
            ),
        )
        compose.onNodeWithTag(NewAgentTags.MESSAGE_ATTACH).performClick()
        compose.onNodeWithTag(NewAgentTags.MESSAGE_ATTACH_FILE).performClick()
        assertEquals(AttachChoice.File, pickedChoice)
        val written = sent.filterIsInstance<PhoneIntent.Act>().map { it.v1 }.filterIsInstance<Act.NewAgent>().last().v2
        val attach = (written as NewAgentAct.Write).v1 as MessageAct.Attach
        assertEquals(listOf(picked), attach.files)
        assertEquals(mirror.shared.pages.newAgent.value!!.field.words.text.length.toUInt(), attach.at)
    }

    @Test
    fun theAccountsSheetAddsAnAccountAsTheCoreOffers() {
        val mirror = draw(VISIT.at { m -> m.frame.sheet.value?.kind == SheetKind.ACCOUNTS && m.shared.pages.accounts.value != null })
        val accounts = mirror.shared.pages.accounts.value!!
        val tag = if (accounts.accounts.any { it.standing != sh.amux.appcore.Standing.NO_ACCOUNT }) {
            TestTags.ACCOUNTS_ADD
        } else {
            TestTags.ACCOUNTS_SIGN_IN
        }
        compose.onNodeWithTag(tag).performClick()
        assertEquals(listOf(PhoneIntent.Act(accounts.add.act!!)), sent)
    }

    @Test
    fun settingsDrawFromTheCore() {
        val mirror = draw(VISIT.at { m -> m.frame.stack.value.lastOrNull()?.page == PhonePage.Settings && m.shared.pages.settings.value != null })
        val switches = mirror.shared.pages.settings.value!!.settings!!
        compose.onNodeWithTag(SettingsTags.SCREEN).assertIsDisplayed()
        compose.onNodeWithTag(SettingsTags.SHARE_USAGE_ROW).performScrollTo().performClick()
        assertEquals(listOf(PhoneIntent.Act(switches.telemetry.flip.act!!)), sent)
        assertTrue((sent.last() as PhoneIntent.Act).v1 is Act.Settings)
    }

    @Test
    fun usageDrawsFromTheCore() {
        val mirror = draw(PhoneScreens.phone("usage.overview"))
        val usage = mirror.shared.pages.usage.value!!
        val today = usage.ranges.first { it.range == ActivityRange.TODAY }
        val codex = usage.accounts.first { it.account.provider == "codex" }
        compose.onNodeWithTag(UsageTags.SCREEN).assertIsDisplayed()
        compose.onNodeWithTag(UsageTags.range(ActivityRange.TODAY)).performScrollTo().performClick()
        compose.onNodeWithTag(UsageTags.account("codex")).performScrollTo().performClick()
        assertEquals(
            listOf(
                PhoneIntent.Act(today.pick.act!!),
                PhoneIntent.Act(codex.open.act!!),
            ),
            sent,
        )
        assertTrue(sent.all { (it as PhoneIntent.Act).v1 is Act.Usage })
    }

    @Test
    fun backFromAUsageAccountLeavesItsPageOnly() {
        val mirror = draw(PhoneScreens.phone("usage.account"))
        val stack = mirror.frame.stack.value
        assertEquals(listOf(PhonePage.Usage, PhonePage.UsageAccount), stack.map { it.page })
        compose.onNodeWithTag(UsageTags.BACK).performClick()
        assertEquals(listOf<PhoneIntent>(PhoneIntent.Leave(stack.last().id)), sent)
    }

    @Test
    fun thePairingSheetSendsConfirmAndCancelThroughTheCore() {
        val mirror = draw(PhoneScreens.phone("pair.compare"))
        val compare = mirror.shared.pages.devices.value!!.pairing!!.stage as PairingStage.Compare
        compose.onNodeWithTag(TestTags.PAIR_SHEET).assertIsDisplayed()
        compose.onNodeWithTag(TestTags.PAIR_MATCH).performClick()
        assertEquals(PhoneIntent.Act(compare.yes.act!!), sent.last())
        assertTrue((sent.last() as PhoneIntent.Act).v1 is Act.Devices)
        compose.onNodeWithTag(TestTags.PAIRING_CLOSE).performClick()
        assertEquals(PhoneIntent.Act(compare.no.act!!), sent.last())
        assertTrue((sent.last() as PhoneIntent.Act).v1 is Act.Devices)
    }

    @Test
    fun theHostPageSendsFilesNewAgentAndUnpairThroughTheCore() {
        val mirror = draw(PhoneScreens.phone("host.page"))
        val devices = mirror.shared.pages.devices.value!!
        val row = devices.rows.first { it.host == devices.open }
        compose.onNodeWithTag(HostPageTags.SCREEN).assertIsDisplayed()
        compose.onNodeWithTag(HostPageTags.BROWSE).performClick()
        compose.onNodeWithTag(HostPageTags.NEW_AGENT).performClick()
        compose.onNodeWithTag(HostPageTags.REVOKE).performScrollTo().performClick()
        assertEquals(
            listOf(
                PhoneIntent.Act(row.files.act!!),
                PhoneIntent.Act(row.newAgent.act!!),
                PhoneIntent.Act(row.unpair.act!!),
            ),
            sent,
        )
    }

    @Test
    fun theReportOverlaySendsAndCancelsThroughTheCore() {
        val mirror = draw(PhoneScreens.phone("report.ready"), picture = { byteArrayOf(0) })
        val open = (mirror.shared.pages.report.value as ReportView.Open).v1
        compose.onNodeWithTag(ReportTags.OVERLAY).assertIsDisplayed()
        compose.onNodeWithTag(ReportTags.SEND).performClick()
        assertEquals(PhoneIntent.Act(open.send.act!!), sent.last())
        assertTrue((sent.last() as PhoneIntent.Act).v1 is Act.Reports)
        compose.onNodeWithTag(ReportTags.CLOSE).performClick()
        assertEquals(PhoneIntent.Act(open.close.act!!), sent.last())
        assertTrue((sent.last() as PhoneIntent.Act).v1 is Act.Reports)
    }

    private companion object {
        val VISIT = PhoneVisit.of()
    }
}
