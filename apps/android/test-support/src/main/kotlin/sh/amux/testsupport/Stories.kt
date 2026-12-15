package sh.amux.testsupport

import sh.amux.words.ChatCard
import sh.amux.appcore.JobRow
import sh.amux.design.AmuxGround
import androidx.compose.foundation.layout.width
import sh.amux.wire.ByteKey

import sh.amux.design.Backdrop
import sh.amux.design.ProvideAmuxBackdrop
import android.graphics.Bitmap
import sh.amux.appvalues.Draft
import sh.amux.appvalues.PairOthers
import sh.amux.words.draftOf
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import java.io.ByteArrayOutputStream
import sh.amux.design.AmuxScrim
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.features.NetworkSight
import sh.amux.features.AgentsHome
import sh.amux.features.AgentsHomeState
import sh.amux.features.AskReviewTags
import sh.amux.features.ElapsedClock
import sh.amux.features.OverviewCard
import sh.amux.features.OverviewState
import sh.amux.appvalues.PreviewProblemKind
import sh.amux.features.BrowserNotice
import sh.amux.features.BrowserScreen
import sh.amux.features.BrowserScreenState
import sh.amux.features.ChatScreen
import sh.amux.features.ChatScreenState
import sh.amux.features.ChatSettingsSheetContent
import sh.amux.features.ChatSettingsState
import sh.amux.features.ChatSubject
import sh.amux.features.ChatPlaceholderScreen
import sh.amux.features.DeleteAgentCard
import sh.amux.features.DeleteAccountPhaseUi
import sh.amux.features.DeleteAccountSheetContent
import sh.amux.features.DeleteAccountSheetState
import sh.amux.features.HostPage
import sh.amux.features.HostPageState
import sh.amux.features.HomeScope
import sh.amux.features.HostsTab
import sh.amux.features.HostsTabState
import sh.amux.features.NewAgentListingUi
import sh.amux.features.NewAgentOfferUi
import sh.amux.features.NewAgentScreen
import sh.amux.features.NewAgentScreenState
import sh.amux.features.PairingPhaseUi
import sh.amux.features.PairingSheetContent
import sh.amux.features.PairingSheetState
import sh.amux.features.PaywallPhaseUi
import sh.amux.features.PaywallPlanPeriod
import sh.amux.features.PaywallPlanUi
import sh.amux.features.PaywallScreen
import sh.amux.features.PaywallScreenState
import sh.amux.features.ChatScreenCallbacks
import sh.amux.appcore.LiveRow
import sh.amux.appcore.AskDraft
import sh.amux.appcore.AskMode
import sh.amux.appcore.QuestionDraftItem
import sh.amux.features.RedeemCard
import sh.amux.features.RenameAgentCard
import sh.amux.features.ReportDeliveryUi
import sh.amux.features.ReportMarkUi
import sh.amux.features.ReportOverlayContent
import sh.amux.features.ReportUiState
import sh.amux.features.SettingsAccountItem
import sh.amux.features.SettingsAppearance
import sh.amux.features.SettingsEntitlementBadge
import sh.amux.features.SettingsNotificationStatus
import sh.amux.features.SettingsScreen
import sh.amux.features.SettingsScreenState
import sh.amux.features.StaticChatRowSource
import sh.amux.features.StoreFailureScreen
import sh.amux.features.UsageScreen
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.offset
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import sh.amux.features.AmuxAttentionDot
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import sh.amux.features.TestTags
import sh.amux.uistate.ActivityKind
import sh.amux.appcore.ActivityRange
import sh.amux.appcore.PairEnd
import sh.amux.appcore.AskBody
import sh.amux.appcore.AskCard
import sh.amux.appcore.CardState
import sh.amux.appvalues.ChatFrame
import sh.amux.appcore.Choice
import sh.amux.appcore.ChoiceOutcome
import sh.amux.uistate.Composer
import sh.amux.uistate.ExitCause
import sh.amux.appcore.FamilyHeader
import sh.amux.appcore.GroupState
import sh.amux.uistate.JobStop
import sh.amux.wire.Kind
import sh.amux.appcore.OpenedAgent
import sh.amux.uistate.PhaseView
import sh.amux.appcore.DevicePlace
import sh.amux.appcore.Reach
import sh.amux.uiformat.ProsePart
import sh.amux.appcore.Row
import sh.amux.appcore.RowKind
import sh.amux.appcore.Scope
import sh.amux.appcore.SettingsView
import sh.amux.uistate.Waiting
import sh.amux.features.FileScreen
import sh.amux.features.FileScreenState
import sh.amux.features.FileTags
import sh.amux.features.FilesSearchScreen
import sh.amux.features.FilesSearchState
import sh.amux.features.FolderScreen
import sh.amux.features.FolderScreenState
import sh.amux.features.ReviewTags
import sh.amux.uiformat.FileLink
import sh.amux.appcore.FilesProblem
import sh.amux.appcore.FolderRowOf
import sh.amux.appcore.ReviewFound
import sh.amux.features.TerminalCallbacks
import sh.amux.features.TerminalListContent
import sh.amux.features.TerminalScreen
import sh.amux.features.TerminalScreenState
import sh.amux.appvalues.TerminalSelection
import sh.amux.appcore.ReviewJump
import sh.amux.features.ReviewScreen
import sh.amux.features.ReviewScreenState
import sh.amux.features.ReviewCommentSheetContent
import sh.amux.features.ReviewRoundContent
import sh.amux.features.ReviewPlaceholderScreen
import sh.amux.appcore.ReviewBanner
import sh.amux.appcore.ReviewChip
import sh.amux.appcore.ReviewPage
import sh.amux.appcore.ReviewRowOf
import sh.amux.words.ChatWords
import sh.amux.words.EMPTY_GROUP_STATE

/**
 * One named storybook screen fixture rendered by both headless Roborazzi
 * captures (`just android storybook`) and the debug-only `StorybookActivity`.
 *
 * [taps] are test tags tapped in order once the story is drawn and before it
 * is pictured, for a state only a person's taps reach, such as a denial's
 * note being written, and [typed] is words then put in a field, by its tag;
 * the interactive storybook leaves them to the person.
 *
 * A story with a [height] is a screen whose whole content is the point, such
 * as a feed of everything prose can hold: it is drawn that tall, past the
 * phone's own screen, so its picture shows all of it.
 */
data class Story(
    val id: String,
    val area: String,
    val title: String,
    val description: String,
    val fontScale: Float = 1.0f,
    val taps: List<String> = emptyList(),
    val typed: Pair<String, String>? = null,
    val height: Dp? = null,
    val content: @Composable () -> Unit,
)

/**
 * Central registry of Android storybook stories.
 *
 * Every phone story in `tests/stories.json` is here under its name. The
 * others are the iOS catalogue's examples under the iOS ids (an ask card in
 * each of its states, say), so each Android picture has an iOS picture of the
 * same name to be compared with. Both draw the iOS catalogue's own data:
 * [CatalogFixtures] and [StoryFleet]. The Shell stories are Android's own:
 * a tab's screen in the app's frame, so the gallery shows the tab bar.
 */
object Stories {
    private const val NOW_MS: Long = CatalogFixtures.NOW_MS

    /** Every chat story is drawn at the catalogue's one moment. */
    private val STORY_CLOCK = ElapsedClock { NOW_MS }

    /**
     * Android's largest text size. Large-text stories draw at it, as iOS's
     * draw at an accessibility size.
     */
    const val LARGEST_FONT_SCALE: Float = 2.0f

    /** How tall the markdown gallery's chat is drawn: the whole feed, prompt to last reply. */
    private val MARKDOWN_HEIGHT: Dp = 4600.dp

    /**
     * Stories listed under `"clients": [..., "phone", ...]` in `tests/stories.json`
     * that Android does not draw yet, along with why.
     */
    val IOS_ONLY_STORIES: Map<String, String> = mapOf(
        "hosts.network-refused" to "Android asks no permission to look on the network; a phone that cannot look says so on the first run (fleet.first-run-refused).",
    )

    private val F = CatalogFixtures
    private val T = TerminalStory

    val all: List<Story> = listOf(
        // --- Fleet ---------------------------------------------------------
        Story(
            id = "fleet.busy",
            area = "Fleet",
            title = "Busy fleet",
            description = "A day's agents across machines, one away: pinned, needs you, working, idle, a family, and settled.",
        ) {
            AgentsHome(state = StoryFleet.busy(away = true), onAction = {})
        },
        Story(
            id = "fleet.notifications-offer",
            area = "Fleet",
            title = "Busy fleet offering notifications",
            description = "The busy list with the offer to turn on notifications above it.",
        ) {
            AgentsHome(state = StoryFleet.busy().copy(offerNotifications = true), onAction = {})
        },
        Story(
            id = "fleet.subagents",
            area = "Fleet",
            title = "Expanded subagent family",
            description = "A family opened to its Claude subagents, listed under their parent by the titles Claude gave them, one waiting on you.",
        ) {
            AgentsHome(state = StoryFleet.busy(subagents = true), onAction = {})
        },
        Story(
            id = "fleet.signed-out",
            area = "Fleet",
            title = "Busy fleet (signed out)",
            description = "Busy agent list on a phone with no account signed in.",
        ) {
            AgentsHome(state = StoryFleet.busy(accounts = 0), onAction = {})
        },
        Story(
            id = "fleet.settled",
            area = "Fleet",
            title = "Settled agents",
            description = "The busy fleet's settled agents on a page of their own, with the way back.",
        ) {
            AgentsHome(state = StoryFleet.busy().copy(scope = HomeScope.Closed), onAction = {})
        },
        Story(
            id = "fleet.no-agents",
            area = "Fleet",
            title = "No agents yet",
            description = "Paired with a device that has no agents running yet.",
        ) {
            AgentsHome(state = StoryFleet.noAgents(), onAction = {})
        },
        Story(
            id = "fleet.first-run",
            area = "Fleet",
            title = "First run (device found)",
            description = "No devices paired yet, with one nearby device discovered on the network.",
        ) {
            AgentsHome(state = StoryFleet.firstRun(), onAction = {})
        },
        Story(
            id = "fleet.first-run-two-found",
            area = "Fleet",
            title = "First run (two found)",
            description = "No devices paired yet, with two devices discovered on this network.",
        ) {
            AgentsHome(state = StoryFleet.firstRun(found = listOf(StoryFleet.laptop, StoryFleet.studioFound)), onAction = {})
        },
        Story(
            id = "fleet.first-run-looking",
            area = "Fleet",
            title = "First run (looking)",
            description = "Nothing paired and nothing found after a few seconds: still looking, and how to pair by scanning a code instead.",
        ) {
            AgentsHome(state = StoryFleet.firstRun(found = emptyList()), onAction = {})
        },
        Story(
            id = "fleet.first-run-refused",
            area = "Fleet",
            title = "First run (can't see this network)",
            description = "Nothing paired on a phone with no Wi-Fi: it says it cannot look, and how to put that right.",
        ) {
            AgentsHome(
                state = StoryFleet.firstRun(found = emptyList()).copy(networkSight = NetworkSight.NoLocalNetwork),
                onAction = {},
            )
        },
        Story(
            id = "fleet.first-run-signed-out",
            area = "Fleet",
            title = "First run (signed out)",
            description = "Nothing paired on a phone with no account, offering Sign In below pairing.",
        ) {
            AgentsHome(state = StoryFleet.firstRun(found = emptyList(), accounts = 0), onAction = {})
        },
        Story(
            id = "fleet.first-run-signed-out-found",
            area = "Fleet",
            title = "First run (signed out, device found)",
            description = "Nothing paired on a phone with no account, with one nearby device discovered.",
        ) {
            AgentsHome(state = StoryFleet.firstRun(accounts = 0), onAction = {})
        },
        Story(
            id = "fleet.first-run-on-the-account-free",
            area = "Fleet",
            title = "First run (relayed device on free plan)",
            description = "Nothing paired on the free plan, with a device on the account reachable only through the relay.",
        ) {
            AgentsHome(state = StoryFleet.firstRun(found = listOf(StoryFleet.onTheAccount), pro = false), onAction = {})
        },
        Story(
            id = "fleet.filter",
            area = "Fleet",
            title = "Filtered fleet",
            description = "Search bar expanded and list narrowed to the agents whose step runs the tests.",
        ) {
            AgentsHome(state = filteredFleet(), searchExpanded = true, onAction = {})
        },
        Story(
            id = "fleet.no-matches",
            area = "Fleet",
            title = "No matching agents",
            description = "Search narrowed to zero matches with Clear action.",
        ) {
            val base = StoryFleet.busy()
            AgentsHome(
                state = base.copy(
                    rows = emptyList(),
                    sections = emptyList(),
                    filter = sh.amux.appcore.FleetFilter(words = "kubernetes", only = null),
                ),
                searchExpanded = true,
                onAction = {},
            )
        },
        Story(
            id = "fleet.large-text",
            area = "Fleet",
            title = "Busy fleet (large text)",
            description = "Busy agent list at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE,
        ) {
            AgentsHome(state = StoryFleet.busy(), onAction = {})
        },
        Story(
            id = "fleet.two-accounts",
            area = "Fleet",
            title = "Two accounts",
            description = "Busy fleet on a phone signed into two accounts.",
        ) {
            AgentsHome(state = StoryFleet.busy(accounts = 2), onAction = {})
        },

        // --- New Agent -----------------------------------------------------
        Story(
            id = "new-agent.claude",
            area = "New Agent",
            title = "New Claude agent",
            description = "Starting a Claude agent: device, folder, name, model, effort, and permission.",
        ) {
            NewAgentScreen(state = newAgentState(), onAction = {})
        },
        Story(
            id = "new-agent.acp",
            area = "New Agent",
            title = "New OpenCode agent",
            description = "Starting an agent that speaks ACP, named and marked as its host names it.",
        ) {
            NewAgentScreen(state = newAgentState().copy(provider = "opencode", settings = null), onAction = {})
        },
        Story(
            id = "new-agent.acp-antigravity",
            area = "New Agent",
            title = "New Antigravity agent",
            description = "Starting an Antigravity agent, its mark in its own colours.",
        ) {
            NewAgentScreen(state = newAgentState().copy(provider = "antigravity", settings = null), onAction = {})
        },
        folderStory("browsing", "New Agent folder", "Choosing the folder a new agent starts in: repositories kept, where agents started lately, and the rest of the device.") {
            copy(choices = FS.used)
        },
        folderStory("folder-inside", "New Agent folder, inside one", "One folder walked to: repositories to take or look in, folders to look in, and itself to use.") {
            copy(choices = FS.walked)
        },
        folderStory("folder-typed", "New Agent folder by its path", "A path being typed, with the folders it can become.") {
            copy(folderWords = FS.typed.words, choices = FS.typed)
        },
        folderStory("folder-missing", "New Agent folder that is not there", "A path typed that leads nowhere on the device.") {
            copy(folderWords = FS.missing.words, choices = FS.missing)
        },
        folderStory("folder-no-matches", "New Agent folder with no matches", "Words that match no folder used before.") {
            copy(folderWords = FS.noMatches.words, choices = FS.noMatches)
        },
        folderStory("folder-loading", "New Agent folder on its way", "The page before the device has said which folders it has.") { this },
        folderStory("folder-ask", "New Agent folder behind a permission", "A Mac asking its own person before amux may read a folder.") {
            copy(choices = FS.refused(FilesProblem.Ask))
        },
        folderStory("folder-large-text", "New Agent folder (large text)", "Choosing the folder at Android's largest text size.", fontScale = LARGEST_FONT_SCALE) {
            copy(choices = FS.walked)
        },
        Story(
            id = "new-agent.outside-repository",
            area = "New Agent",
            title = "New agent outside a repository",
            description = "A folder in no repository, so there is no new workspace to offer.",
        ) {
            NewAgentScreen(state = newAgentState().copy(directory = "~/notes", inRepository = false), onAction = {})
        },
        Story(
            id = "new-agent.large-text",
            area = "New Agent",
            title = "New Agent (large text)",
            description = "New Agent form at Android's largest text size with stacked values and sticky Start bar.",
            fontScale = LARGEST_FONT_SCALE,
        ) {
            NewAgentScreen(state = newAgentState(), onAction = {})
        },
        Story(
            id = "new-agent.message",
            area = "New Agent",
            title = "New agent with a first message",
            description = "A first message with a picture among its words, waiting to go to the agent's chat once it runs.",
        ) {
            val images = remember { StoryPictures.bytes() }
            NewAgentScreen(
                state = newAgentState().copy(message = StoryPictures.firstMessage(), files = images),
                onAction = {},
            )
        },


        // --- Chat ----------------------------------------------------------
        Story(
            id = "chat.conversation",
            area = "Chat",
            title = "Conversation",
            description = "A finished turn: prompt, one run of steps (a failed check fixed, a lint left failing, a refused command) and the answer.",
        ) {
            StoryChatScreen(conversationChat())
        },
        Story(
            id = "chat.markdown",
            area = "Chat",
            title = "Every form of markdown",
            description = "Replies holding every form of markdown the shared gallery lists: inline styles, lines, headings, lists, quotes, tables, code and a hard-wrapped file.",
            height = MARKDOWN_HEIGHT,
        ) {
            StoryChatScreen(
                chat(rows = markdownRows(), frame = ScriptedChat.frame(phase = PhaseView.Idle), strip = opus),
            )
        },
        Story(
            id = "chat.turn-endings",
            area = "Chat",
            title = "How turns ended",
            description = "Finished turns folded to their lines: worked, stopped, failed with the provider's words under it, and ended when Claude exited.",
        ) {
            StoryChatScreen(
                chat(rows = F.endings, frame = ScriptedChat.frame(phase = PhaseView.Idle), strip = opus),
            )
        },
        Story(
            id = "chat.turn-open",
            area = "Chat",
            title = "Turn opened",
            description = "The finished turn opened: its work between its line and its answer, the run of steps opened to every step.",
        ) {
            StoryChatScreen(
                chat(
                    rows = F.conversation,
                    frame = ScriptedChat.frame(phase = PhaseView.Idle),
                    strip = opus,
                    openTurns = setOf(1L),
                    openRuns = setOf("c14"),
                ),
            )
        },
        Story(
            id = "chat.working",
            area = "Chat",
            title = "Working turn",
            description = "The finished turn, then a second one five steps in with its newest step running.",
        ) {
            StoryChatScreen(workingChat())
        },
        Story(
            id = "chat.working-large-text",
            area = "Chat",
            title = "Working turn (large text)",
            description = "The working turn at Android's largest text size: the running step's dot on its first line's lowercase.",
            fontScale = LARGEST_FONT_SCALE,
        ) {
            StoryChatScreen(workingChat())
        },
        Story(
            id = "chat.message-attachments",
            area = "Chat",
            title = "Messages with attachments",
            description = "Sent messages with their attachments where they were put: pictures and a file in the line, and a picture of its own.",
        ) {
            val images = remember { StoryPictures.bytes() }
            StoryChatScreen(
                chat(
                    rows = StoryPictures.messages(),
                    frame = ScriptedChat.frame(phase = PhaseView.Idle),
                    strip = opus,
                    images = images,
                ),
            )
        },
        Story(
            id = "chat.message-paste",
            area = "Chat",
            title = "Long paste",
            description = "A sent message's long paste where it was pasted, its first lines shown and a way to the rest.",
        ) {
            StoryChatScreen(chat(rows = StoryPictures.paste(), frame = ScriptedChat.frame(phase = PhaseView.Idle), strip = opus))
        },
        Story(
            id = "chat.message-paste-open",
            area = "Chat",
            title = "Long paste opened",
            description = "A sent message's long paste opened to all its lines.",
        ) {
            val images = remember { StoryPictures.bytes() }
            StoryChatScreen(
                chat(
                    rows = StoryPictures.paste(),
                    frame = ScriptedChat.frame(phase = PhaseView.Idle),
                    strip = opus,
                    images = images,
                    expanded = setOf(StoryPictures.PASTE_ROW),
                ),
            )
        },
        Story(
            id = "composer.inline-attachments",
            area = "Chat",
            title = "Attachments in the draft",
            description = "A draft with a picture and a file among its words, grown past the field's height so it scrolls.",
        ) {
            val images = remember { StoryPictures.bytes() }
            StoryChatScreen(
                chat(
                    rows = F.conversation,
                    frame = ScriptedChat.frame(phase = PhaseView.Idle),
                    strip = opus,
                    message = StoryPictures.draft(),
                    images = images,
                    canSend = true,
                ),
            )
        },
        Story(
            id = "chat.asking",
            area = "Chat",
            title = "Agent asking",
            description = "The conversation with its newest command asking to run, and the ask docked in the composer's place.",
        ) {
            StoryChatScreen(
                chat(
                    rows = F.conversation + F.askedCommand,
                    frame = ScriptedChat.frame(phase = PhaseView.NeedsYou),
                    card = F.card(Kind.CLAUDE, F.specSuite, F.claudePermissionChoices),
                ),
            )
        },
        Story(
            id = "chat.subagents",
            area = "Chat",
            title = "Subagents group",
            description = "A turn that started four subagents at once: one row saying 2 running · 1 waiting on you · 1 done.",
        ) {
            StoryChatScreen(delegatingChat(open = false))
        },
        Story(
            id = "chat.subagents-open",
            area = "Chat",
            title = "Subagents group (open)",
            description = "The subagents group opened to its four calls, side by side at one level.",
        ) {
            StoryChatScreen(delegatingChat(open = true))
        },
        Story(
            id = "chat.subagent",
            area = "Chat",
            title = "Provider subagent",
            description = "A Claude subagent's own chat: its task, its steps and answer so far, and a read-only composer with Stop.",
        ) {
            StoryChatScreen(
                chat(
                    rows = F.subagentWork,
                    frame = F.nativeFrame(JobStop.Offered("toolu_02")),
                    subject = F.nativeSubject,
                    family = F.nativeFamily,
                ),
            )
        },
        Story(
            id = "chat.plan",
            area = "Chat",
            title = "Plan approval",
            description = "A Codex plan read whole in the transcript and waiting for approval in place of the composer.",
        ) {
            StoryChatScreen(
                chat(
                    rows = F.planned,
                    frame = ScriptedChat.frame(kind = Kind.CODEX, phase = PhaseView.NeedsYou),
                    card = F.card(Kind.CODEX, F.plan, F.codexPlanChoices),
                ),
            )
        },
        Story(
            id = "chat.exited",
            area = "Chat",
            title = "Exited agent",
            description = "The first agent's chat after it exited while amux was stopped, ready to resume.",
        ) {
            StoryChatScreen(exitedChat())
        },
        Story(
            id = "chat.away",
            area = "Chat",
            title = "Device away with kept draft",
            description = "Away device showing out-of-reach notice, kept draft text, and disabled Send.",
        ) {
            StoryChatScreen(
                chat(
                    rows = emptyList(),
                    frame = ScriptedChat.frame(mode = Composer.Waiting(Waiting.DETACHED), caughtUp = false),
                    subject = F.awaySubject,
                    draft = "Now run the Windows check.",
                ),
            )
        },
        Story(
            id = "chat.overview",
            area = "Chat",
            title = "Overview",
            description = "The overview's card: the branch and its changes, a task list under way, two background jobs and a tool server to sign in to.",
        ) {
            StoryOverview(overviewChat(strip = F.surroundings.let { it.copy(overview = it.overview.copy(tasks = F.pairingTasks)) }))
        },
        Story(
            id = "chat.overview-family",
            area = "Chat",
            title = "Overview with subagents",
            description = "The overview with the agents this one started: one waiting on the person, one at work, one finished.",
        ) {
            StoryOverview(
                overviewChat(
                    strip = ScriptedChat.strip(tasks = F.pairingTasks, totals = F.changes),
                    family = F.family.copy(children = F.family.children + F.docsSweep),
                ),
            )
        },
        Story(
            id = "chat.overview-stop",
            area = "Chat",
            title = "Stop a background job",
            description = "Stopping a background job asks first, under its row, and says the agent keeps running.",
        ) {
            StoryOverview(overviewChat(), confirming = F.surroundings.overview.jobs.first())
        },
        Story(
            id = "chat.overview-quiet",
            area = "Chat",
            title = "Overview with nothing under way",
            description = "The overview of a chat with no changes and nothing running: where its agent works.",
        ) {
            StoryOverview(overviewChat(strip = ScriptedChat.strip()))
        },
        Story(
            id = "chat.settings",
            area = "Chat",
            title = "Chat settings sheet",
            description = "Claude's settings over its chat: a model, effort, permission and mode each picked from its list.",
        ) {
            val chat = chat(
                rows = F.conversation,
                frame = ScriptedChat.frame(kind = Kind.CLAUDE),
                strip = ScriptedChat.strip(model = "claude-opus-5-5", effort = "low", mode = "plan"),
                settings = F.claudeSettings(),
            )
            SheetStoryFrame(background = { StoryChatScreen(chat) }) {
                ChatSettingsSheetContent(
                    state = ChatSettingsState(
                        settings = F.claudeSettings(),
                        provider = chat.state.frame?.provider?.name,
                    ),
                    onChange = {},
                    onDismiss = {},
                    onSelectCommand = {},
                )
            }
        },
        Story(
            id = "chat.loading",
            area = "Chat",
            title = "Loading conversation",
            description = "Opening conversation before initial transcript rows have arrived.",
        ) {
            StoryChatScreen(
                chat(
                    rows = emptyList(),
                    frame = ScriptedChat.frame(mode = Composer.Waiting(Waiting.CATCHING_UP), caughtUp = false),
                    loadingHint = true,
                ),
            )
        },
        Story(
            id = "chat.not-opened",
            area = "Chat",
            title = "Chat could not be opened",
            description = "Unavailable conversation screen explaining why the chat could not be opened.",
        ) {
            ChatPlaceholderScreen(title = F.subject.name, failure = "desk did not answer", onBack = {})
        },
        Story(
            id = "chat.opening",
            area = "Chat",
            title = "Opening a chat",
            description = "The chat's page while its conversation is still opening.",
        ) {
            ChatPlaceholderScreen(title = F.subject.name, failure = null, onBack = {})
        },
        Story(
            id = "chat.queued",
            area = "Chat",
            title = "Queued prompts",
            description = "Working turn with a withdrawable prompt, a steering one, and one from another agent queued above the composer.",
        ) {
            StoryChatScreen(workingChat(queue = true))
        },
        Story(
            id = "chat.dock",
            area = "Chat",
            title = "Dock above the composer",
            description = "A working parent with jobs in the background and subagents: a queued prompt in the dock, and the overview's tab at the chat's edge, in the accent for the one that needs the person.",
        ) {
            StoryChatScreen(dockChat())
        },
        Story(
            id = "chat.signed-out",
            area = "Chat",
            title = "Provider signed out",
            description = "The conversation with the provider's refused sign-in in the composer's place.",
        ) {
            StoryChatScreen(
                chat(
                    rows = F.conversation,
                    frame = ScriptedChat.frame(phase = PhaseView.Idle),
                    strip = ScriptedChat.strip(signIn = F.failedSignIn),
                ),
            )
        },
        Story(
            id = "chat.delete",
            area = "Chat",
            title = "Delete agent confirmation",
            description = "Confirming deletion of a settled agent from its chat.",
        ) {
            val chat = chat(
                rows = F.conversation,
                frame = ScriptedChat.frame(phase = PhaseView.Exited(ExitCause.Ended), mode = Composer.Resume),
                subject = F.closedSubject,
                canResume = true,
            )
            DialogStoryFrame(background = { StoryChatScreen(chat) }) {
                DeleteAgentCard(
                    agentName = F.closedSubject.name,
                    descendants = 0,
                    warning = null,
                    onDismiss = {},
                    onConfirm = {},
                )
            }
        },
        Story(
            id = "chat.rename",
            area = "Chat",
            title = "Rename agent dialog",
            description = "Renaming an agent from its chat with live handle editing.",
        ) {
            val chat = chat(rows = F.conversation, frame = ScriptedChat.frame())
            DialogStoryFrame(background = { StoryChatScreen(chat) }) {
                RenameAgentCard(currentName = F.subject.name, onDismiss = {}, onConfirm = {})
            }
        },
        Story(
            id = "chat.large-text",
            area = "Chat",
            title = "Active conversation (large text)",
            description = "The conversation at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE,
        ) {
            StoryChatScreen(conversationChat())
        },

        // --- Asks ----------------------------------------------------------
        // The iOS catalogue's ask examples, by its ids. iOS draws each card on
        // its own; here each is docked over a chat, where the app draws it.
        askStory("permission-command", "Command permission", F.card(Kind.CLAUDE, F.specSuite, F.claudePermissionChoices)),
        askStory(
            "permission-deny-note",
            "Denying with a note",
            F.card(
                Kind.CLAUDE,
                AskBody.Command(command = "rm -rf target", cwd = "~/src/amux", reason = "", description = "Clean the build"),
                F.claudePermissionChoices,
            ),
            taps = listOf(AskReviewTags.ASK_DENY),
        ),
        askStory(
            "permission-edit",
            "Edit permission",
            F.card(
                Kind.CLAUDE,
                AskBody.Edit(
                    path = "crates/amux-ui/src/pairing.rs",
                    files = 1u,
                    added = 1u,
                    removed = 2u,
                    patch = F.diff,
                    reason = "",
                    created = false,
                    line = 13u,
                ),
                listOf(
                    Choice(ChoiceOutcome.AllowOnce, primary = true, takesNote = false, refuses = false),
                    Choice(ChoiceOutcome.AllowAlways(emptyList(), emptyList(), "acceptEdits", "Accept edits", Scope.Session), primary = false, takesNote = false, refuses = false),
                    Choice(ChoiceOutcome.Deny, primary = false, takesNote = true, refuses = true),
                ),
            ),
        ),
        askStory(
            "permission-create",
            "New file permission",
            F.card(
                Kind.CLAUDE,
                AskBody.Edit(
                    path = "crates/amux-ui/src/pairing/refusals/every_reason_a_pairing_is_refused.rs",
                    files = 1u,
                    added = 2u,
                    removed = 0u,
                    patch = F.created,
                    reason = "",
                    created = true,
                    line = 1u,
                ),
                F.allowOrDeny,
            ),
        ),
        askStory(
            "permission-tool",
            "Tool permission",
            F.card(
                Kind.CLAUDE,
                AskBody.Tool(
                    server = "github",
                    tool = "create_issue",
                    arguments = "{\n  \"repo\": \"jlw/amux\",\n  \"title\": \"Pairing copy\"\n}",
                ),
                F.allowOrDeny,
            ),
        ),
        askStory("codex-command", "Codex command permission", F.card(Kind.CODEX, F.curlHealth, F.codexCommandChoices, count = 2L)),
        askStory("question-single", "Question", F.card(Kind.CLAUDE, AskBody.Question(listOf(F.redactionQuestion)), emptyList())),
        askStory(
            "question-multi",
            "Multi-select question",
            F.card(Kind.CLAUDE, AskBody.Question(listOf(F.platformQuestion)), emptyList()),
            draft = questionDraft(1, highlighted = listOf(0)),
        ),
        askStory("questions-step", "Stepped questions", F.card(Kind.CODEX, AskBody.Question(F.threeQuestions), emptyList())),
        askStory(
            "questions-review",
            "Reviewing answers",
            F.card(Kind.CODEX, AskBody.Question(F.threeQuestions), emptyList()),
            draft = questionDraft(
                3,
                picks = listOf(setOf(0, 1), setOf(1), emptySet()),
                others = listOf(null, null, "Only failures, with the host id"),
                reviewing = true,
            ),
        ),
        askStory(
            "questions-skipped",
            "Reviewing with a question skipped",
            F.card(Kind.CODEX, AskBody.Question(F.threeQuestions), emptyList()),
            draft = questionDraft(
                3,
                picks = listOf(setOf(0, 1), emptySet(), emptySet()),
                others = listOf(null, null, "Only failures, with the host id"),
                skipped = listOf(false, true, false),
                reviewing = true,
            ),
        ),
        askStory(
            "question-note",
            "Question with a note",
            F.card(Kind.CLAUDE, AskBody.Question(listOf(F.redactionQuestion)), emptyList()),
            draft = questionDraft(1, notes = listOf("Keep the old strings for one release"), noting = listOf(true)),
        ),
        askStory(
            "question-reply",
            "Replying instead",
            F.card(Kind.CODEX, AskBody.Question(F.threeQuestions), emptyList()),
            draft = questionDraft(3, replying = true, replyText = "Hold off; I want to read the diff first."),
        ),
        askStory(
            "question-previews",
            "Question with previews",
            F.card(Kind.CLAUDE, AskBody.Question(listOf(F.previewQuestion)), emptyList()),
            draft = questionDraft(1, highlighted = listOf(0)),
        ),
        askStory(
            "question-other",
            "Something else typed",
            F.card(Kind.CLAUDE, AskBody.Question(listOf(F.redactionQuestion)), emptyList()),
            draft = questionDraft(1, others = listOf("Put it in amux-wire next to the codes")),
        ),
        askStory(
            "question-secret",
            "Secret answer",
            F.card(Kind.CODEX, AskBody.Question(listOf(F.secretQuestion)), emptyList()),
            draft = questionDraft(1, others = listOf("hunter2")),
        ),
        askStory("question-code", "Question naming code", F.card(Kind.CODEX, AskBody.Question(listOf(F.codeQuestion)), emptyList())),
        askStory(
            "plan",
            "Plan approval",
            F.card(Kind.CLAUDE, F.plan, F.claudePlanChoices),
            taps = listOf(AskReviewTags.ASK_PLAN_SWITCH),
        ),
        askStory("plan-codex", "Codex plan approval", F.card(Kind.CODEX, F.plan, F.codexPlanChoices)),
        askStory(
            "form",
            "Tool-server form",
            F.card(
                Kind.CLAUDE,
                AskBody.Form(server = "github", message = "Create the issue in which repository?", fields = F.formFields),
                listOf(
                    Choice(ChoiceOutcome.Submit, primary = true, takesNote = false, refuses = false),
                    Choice(ChoiceOutcome.Decline, primary = false, takesNote = false, refuses = true),
                ),
            ),
        ),
        askStory(
            "link",
            "Sign-in link",
            F.card(
                Kind.CODEX,
                AskBody.Link(server = "linear", message = "Sign in to Linear to continue.", url = "https://linear.app/login", localPage = false),
                listOf(
                    Choice(ChoiceOutcome.OpenLink, primary = true, takesNote = false, refuses = false),
                    Choice(ChoiceOutcome.Decline, primary = false, takesNote = false, refuses = true),
                ),
            ),
        ),
        askStory(
            "access",
            "Access beyond the sandbox",
            F.card(
                Kind.CODEX,
                AskBody.Access(
                    reason = "To run the integration tests against a local server.",
                    read = emptyList(),
                    write = listOf("~/src/amux/target"),
                    network = true,
                    hosts = emptyList(),
                ),
                listOf(
                    Choice(ChoiceOutcome.GrantForTurn, primary = true, takesNote = false, refuses = false),
                    Choice(ChoiceOutcome.GrantForSession, primary = false, takesNote = false, refuses = false),
                    Choice(ChoiceOutcome.Decline, primary = false, takesNote = false, refuses = true),
                ),
            ),
        ),
        askStory(
            "sending",
            "Answer sending",
            F.card(Kind.CLAUDE, AskBody.Command(command = "cargo test", cwd = "", reason = "", description = ""), emptyList(), state = CardState.Sending),
        ),
        askStory(
            "rejected",
            "Answer refused",
            F.card(Kind.CLAUDE, F.specSuite.copy(description = ""), F.claudePermissionChoices, state = F.closedAsk),
        ),
        askStory("not-confirmed", "Answer not confirmed", F.card(Kind.CLAUDE, F.bareSpecSuite, F.claudePermissionChoices, state = CardState.NotConfirmed)),
        askStory("dismissed", "Ask dismissed", F.card(Kind.CLAUDE, F.bareSpecSuite, F.claudePermissionChoices, state = CardState.Dismissed)),
        askStory("unknown", "Ask this build can't read", F.card(Kind.CLAUDE, AskBody.Unknown, emptyList())),
        askStory(
            "permission-command-large-text",
            "Command permission (large text)",
            F.card(Kind.CLAUDE, F.specSuite, F.claudePermissionChoices),
            fontScale = LARGEST_FONT_SCALE,
        ),
        askStory(
            "codex-command-large-text",
            "Codex command permission (large text)",
            F.card(Kind.CODEX, F.curlHealth, F.codexCommandLargeTextChoices),
            fontScale = LARGEST_FONT_SCALE,
        ),
        askStory(
            "question-large-text",
            "Question (large text)",
            F.card(Kind.CLAUDE, AskBody.Question(listOf(F.redactionQuestion)), emptyList()),
            fontScale = LARGEST_FONT_SCALE,
            description = "A question at Android's largest text size: the question, every option and Something else clear of each other.",
        ),
        askStory(
            "plan-large-text",
            "Plan approval (large text)",
            F.card(Kind.CLAUDE, F.plan, F.claudePlanChoices),
            fontScale = LARGEST_FONT_SCALE,
        ),
        askStory(
            "not-confirmed-large-text",
            "Answer not confirmed (large text)",
            F.card(Kind.CLAUDE, F.bareSpecSuite, F.claudePermissionChoices, state = CardState.NotConfirmed),
            fontScale = LARGEST_FONT_SCALE,
        ),

        // --- Hosts ---------------------------------------------------------
        Story(
            id = "hosts.list",
            area = "Hosts",
            title = "Paired devices",
            description = "Every paired device by how it is reached (direct, relayed, needs Pro, offline, unpaired this phone), with one ready to pair and one ignored.",
        ) {
            HostsTab(state = hostsTabState(F.machines), onAction = {})
        },
        Story(
            id = "hosts.ignored",
            area = "Hosts",
            title = "Ignored devices",
            description = "The ignored devices unfolded at the foot of the list, each with Restore.",
        ) {
            HostsTab(state = hostsTabState(listOf(F.deskHost) + F.ignoredDevices), onAction = {}, showsIgnored = true)
        },
        Story(
            id = "hosts.unpaired",
            area = "Hosts",
            title = "Not connected yet",
            description = "A device another one brought along, marked new, and one that has not heard about this phone yet.",
        ) {
            HostsTab(state = hostsTabState(F.unpairedDevices), onAction = {})
        },
        Story(
            id = "hosts.empty",
            area = "Hosts",
            title = "No devices yet",
            description = "Devices tab when nothing is paired or discovered yet.",
        ) {
            HostsTab(state = HostsTabState(nowMs = NOW_MS), onAction = {})
        },
        Story(
            id = "hosts.on-the-account-free",
            area = "Hosts",
            title = "Devices (relayed device on free plan)",
            description = "Devices tab on the free plan showing a device on the account reachable only through the relay.",
        ) {
            HostsTab(state = hostsTabState(F.machines + F.accountServer, pro = false), onAction = {})
        },
        Story(
            id = "hosts.large-text",
            area = "Hosts",
            title = "Paired devices (large text)",
            description = "Devices list at Android's largest text size, on the free plan so the away device's card offers Subscribe beside its words.",
            fontScale = LARGEST_FONT_SCALE,
        ) {
            HostsTab(state = hostsTabState(F.machines, pro = false), onAction = {})
        },
        // --- App frame -----------------------------------------------------
        Story(
            id = "shell.agents",
            area = "Shell",
            title = "Agents tab in the app frame",
            description = "The busy fleet as the app draws it: in the app's frame, with the tab bar that moves between Agents and Devices, and the dots that say an agent needs you and a device is new.",
        ) {
            StoryShellFrame(agentsSelected = true, needsYou = true, newDevices = true) {
                AgentsHome(state = StoryFleet.busy(away = true), onAction = {})
            }
        },
        Story(
            id = "shell.devices",
            area = "Shell",
            title = "Devices tab in the app frame",
            description = "The paired devices as the app draws them: in the app's frame, with Devices selected in the tab bar.",
        ) {
            StoryShellFrame(agentsSelected = false) {
                HostsTab(state = hostsTabState(F.machines), onAction = {})
            }
        },
        Story(
            id = "host.page",
            area = "Hosts",
            title = "Device details",
            description = "One device's page: reach, platform, version, providers, copyable addresses, and key fingerprint.",
        ) {
            HostPage(
                state = HostPageState(
                    host = F.deskHost,
                    fingerprint = F.fingerprint(1),
                    nowMs = NOW_MS,
                ),
                onAction = {},
            )
        },

        Story(
            id = "host.ready",
            area = "Hosts",
            title = "Device ready to pair",
            description = "A device nobody paired, opened from its row: what it is, what pairing gives, Pair and Ignore.",
        ) {
            HostPage(state = HostPageState(host = F.nearbyLaptop, nowMs = NOW_MS), onAction = {})
        },
        Story(
            id = "host.revoked",
            area = "Hosts",
            title = "Device that unpaired this phone",
            description = "The page of a device that no longer trusts this phone: Pair Again, or remove it from the list.",
        ) {
            HostPage(state = HostPageState(host = F.oldLaptop, nowMs = NOW_MS), onAction = {})
        },

        // --- Pairing -------------------------------------------------------
        pairingStory(
            "pair.connecting",
            "Asking a device to pair",
            "Pair was pressed on a device found on this network, and the number is on its way.",
            PairingSheetState(name = "laptop", platform = F.nearbyLaptop.platform),
        ),
        pairingStory(
            "pair.compare",
            "Comparing the number",
            "The number both devices show, waiting for the person to say it matches.",
            PairingSheetState(phase = PairingPhaseUi.Comparing("482 913", pairOthers), name = "laptop", platform = F.nearbyLaptop.platform),
        ),
        pairingStory(
            "pair.waiting",
            "Waiting for the other device",
            "This person said they match; the device has not been answered yet.",
            PairingSheetState(phase = PairingPhaseUi.Waiting("482 913"), name = "laptop", platform = F.nearbyLaptop.platform),
        ),
        pairingStory(
            "pair.paired",
            "Paired",
            "The two devices trust each other, and the line names who pairs with it next.",
            PairingSheetState(phase = PairingPhaseUi.Paired(pairOthers.names), name = "laptop", platform = F.nearbyLaptop.platform),
        ),
        pairingStory(
            "pair.nobody",
            "Nobody answered",
            "The number came and went with nobody at the device.",
            PairingSheetState(phase = PairingPhaseUi.Ended(PairEnd.Unanswered), name = "laptop", platform = F.nearbyLaptop.platform),
        ),
        pairingStory(
            "pair.unreachable",
            "Device not answering",
            "The device did not answer at all, and its code is the way round.",
            PairingSheetState(phase = PairingPhaseUi.Ended(PairEnd.Unreachable), name = "laptop", platform = F.nearbyLaptop.platform),
        ),
        pairingStory(
            "pair.already-paired",
            "Paired under another identity",
            "The device still holds this phone from before it was reset.",
            PairingSheetState(phase = PairingPhaseUi.Ended(PairEnd.AlreadyPaired("Already paired with laptop. Unpair it first.")), name = "laptop", platform = F.nearbyLaptop.platform),
        ),
        pairingStory(
            "pair.needs-pro",
            "Pairing needs Pro",
            "A device only a relayed connection reaches, on the free plan.",
            PairingSheetState(phase = PairingPhaseUi.Ended(PairEnd.NeedsPro), name = "laptop", platform = F.relayLaptop.platform),
        ),
        pairingStory(
            "pair.scanned",
            "Scanned a code",
            "The code already proved the device, so there is no number to compare.",
            PairingSheetState(phase = PairingPhaseUi.Comparing(null, pairOthers), name = "Ada’s MacBook Pro", scanned = true),
        ),
        pairingStory(
            "pair.scanned-unreachable",
            "Scanned device not answering",
            "A scanned code whose addresses did not answer: the likely causes, and pairing through the account.",
            PairingSheetState(phase = PairingPhaseUi.Ended(PairEnd.Unreachable), name = "Ada’s MacBook Pro", scanned = true),
        ),
        pairingStory(
            "pair.scanned-used",
            "Scanned a used code",
            "The code was used, or closed, before this phone reached the device.",
            PairingSheetState(phase = PairingPhaseUi.Ended(PairEnd.CodeUsed), name = "Ada’s MacBook Pro", scanned = true),
        ),
        pairingStory(
            "pair.needs-account",
            "Pairing needs sign-in",
            "A code for a device only a relayed connection reaches, on a phone with no account.",
            PairingSheetState(phase = PairingPhaseUi.NeedsAccount()),
        ),

        // --- Usage ---------------------------------------------------------
        Story(
            id = "usage.overview",
            area = "Usage",
            title = "Usage",
            description = "Codex nearly out, an API key with no limits, a week of activity, and a device that did not answer.",
            height = 1_760.dp,
        ) {
            UsageScreen(page = UsageFixtures.page(UsageFixtures.nearlyOut, missing = listOf("garage-pi")), onAction = {})
        },
        Story(
            id = "usage.account",
            area = "Usage",
            title = "One account's usage",
            description = "Codex's windows with their pace, its resets to redeem, and the agents that used it, one deleted.",
            height = 1_480.dp,
        ) {
            UsageScreen(
                page = UsageFixtures.page(UsageFixtures.nearlyOut, ActivityRange.MONTH),
                account = UsageFixtures.CODEX,
                onAction = {},
            )
        },
        Story(
            id = "usage.redeem",
            area = "Usage",
            title = "Redeeming a reset",
            description = "The question asked before a reset is redeemed, which cannot be undone.",
        ) {
            val page = UsageFixtures.page(UsageFixtures.nearlyOut, ActivityRange.MONTH)
            DialogStoryFrame(
                background = { UsageScreen(page = page, account = UsageFixtures.CODEX, onAction = {}) },
            ) {
                RedeemCard(account = page.account(UsageFixtures.CODEX)!!, onConfirm = {}, onDismiss = {})
            }
        },
        Story(
            id = "usage.today",
            area = "Usage",
            title = "Today, by the hour",
            description = "Activity by hour, with the hours to come empty.",
            height = 1_500.dp,
        ) {
            UsageScreen(page = UsageFixtures.page(UsageFixtures.fine, ActivityRange.TODAY), onAction = {})
        },
        Story(
            id = "usage.no-limits",
            area = "Usage",
            title = "Usage without a subscription",
            description = "Accounts paid by use: no level to show, and what they used all the same.",
            height = 1_300.dp,
        ) {
            UsageScreen(page = UsageFixtures.page(UsageFixtures.noLimits), onAction = {})
        },
        Story(
            id = "usage.blocked",
            area = "Usage",
            title = "Usage with a limit reached",
            description = "Claude's five hours used up, and when they start again.",
        ) {
            UsageScreen(page = UsageFixtures.page(UsageFixtures.blocked), onAction = {})
        },
        Story(
            id = "usage.large-text",
            area = "Usage",
            title = "Usage at the largest text",
            description = "The same page with nothing cut off at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE,
            height = 2_600.dp,
        ) {
            UsageScreen(page = UsageFixtures.page(UsageFixtures.nearlyOut), onAction = {})
        },
        // --- Settings ------------------------------------------------------
        Story(
            id = "settings.signed-in",
            area = "Settings",
            title = "Settings (signed in)",
            description = "Settings with signed-in account, appearance, notifications, privacy, diagnostics, and phone identity.",
        ) {
            SettingsScreen(state = signedInSettings(), onAction = {})
        },
        Story(
            id = "settings.signed-out",
            area = "Settings",
            title = "Settings (signed out)",
            description = "Settings on a phone with no account signed in.",
        ) {
            SettingsScreen(
                state = signedInSettings().copy(
                    accounts = emptyList(),
                    notificationStatus = SettingsNotificationStatus.NotAsked,
                ),
                onAction = {},
            )
        },
        Story(
            id = "settings.paywall",
            area = "Settings",
            title = "Pro subscription",
            description = "Subscribing as this build offers it: Google Play has no plans to sell yet, so the page points to amux.sh.",
        ) {
            PaywallScreen(
                state = PaywallScreenState(
                    phase = PaywallPhaseUi.StoreUnavailable(),
                    accountEmail = "ada@example.com",
                ),
                onAction = {},
            )
        },
        Story(
            id = "settings.paywall-plans",
            area = "Settings",
            title = "Pro subscription (plans)",
            description = "The plans page once Google Play sells them: monthly and yearly plans, the yearly chosen, and restoring a purchase.",
        ) {
            PaywallScreen(
                state = PaywallScreenState(
                    plans = listOf(
                        PaywallPlanUi(id = "pro.monthly", period = PaywallPlanPeriod.Monthly, price = "$4.99"),
                        PaywallPlanUi(id = "pro.yearly", period = PaywallPlanPeriod.Yearly, price = "$49.99", saving = "Save 17%"),
                    ),
                    chosen = PaywallPlanPeriod.Yearly,
                    phase = PaywallPhaseUi.Ready,
                    accountEmail = "ada@example.com",
                ),
                onAction = {},
            )
        },
        Story(
            id = "settings.delete",
            area = "Settings",
            title = "Delete account confirmation",
            description = "Asking before an account is permanently deleted, with the address typed to confirm, over Settings.",
        ) {
            SheetStoryFrame(background = { SettingsScreen(state = signedInSettings(), onAction = {}) }) {
                DeleteAccountSheetContent(
                    state = DeleteAccountSheetState(
                        accountId = "ada",
                        email = "ada@example.com",
                        typedEmail = "ada@example.com",
                        billingWarning = null,
                        phase = DeleteAccountPhaseUi.Asking,
                    ),
                    onAction = {},
                )
            }
        },
        Story(
            id = "settings.large-text",
            area = "Settings",
            title = "Settings (large text)",
            description = "Settings at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE,
        ) {
            SettingsScreen(state = signedInSettings(), onAction = {})
        },

        // --- Report --------------------------------------------------------
        Story(
            id = "report.ready",
            area = "Report",
            title = "Report a problem (ready)",
            description = "Reporting a problem over a frozen copy of the screen before writing a note.",
        ) {
            val frameBytes = remember { sampleReportPngBytes() }
            ReportOverlayContent(
                state = ReportUiState(
                    imageBytes = frameBytes,
                    note = "",
                    marks = emptyList(),
                    dumpReady = true,
                    delivery = ReportDeliveryUi.Ready,
                ),
                onAction = {},
            )
        },
        Story(
            id = "report.sent",
            area = "Report",
            title = "Report sent",
            description = "A sent problem report showing the reference ID to quote.",
        ) {
            val frameBytes = remember { sampleReportPngBytes() }
            ReportOverlayContent(
                state = ReportUiState(
                    imageBytes = frameBytes,
                    note = "Scroll jumped past the last prompt after reconnect.",
                    marks = listOf(
                        ReportMarkUi(
                            left = 0.12f,
                            top = 0.24f,
                            right = 0.88f,
                            bottom = 0.44f,
                            note = "Jump happened here",
                        ),
                    ),
                    dumpReady = true,
                    delivery = ReportDeliveryUi.Sent(referenceId = "rep_4KX2M9"),
                ),
                onAction = {},
            )
        },

        // --- Review --------------------------------------------------------
        // The iOS catalogue's review examples, by its ids, drawn from the
        // pages the shared runtime would hand over for one invented review.
        reviewStory("page", "Review page", "All changes on a first look: three files, the lock file folded, two drafts.") {
            ReviewStoryScreen(R.page())
        },
        reviewStory("selection", "Lines selected", "Two lines of a file selected, with the comment they take at the foot.") {
            ReviewStoryScreen(R.page(), selectTwoLines = true)
        },
        reviewStory("comment", "Writing a comment", "The comment sheet raised over the lines it is about.") {
            val page = R.page()
            SheetStoryFrame(background = { ReviewStoryScreen(page, selectTwoLines = true) }) {
                ReviewCommentSheetContent(
                    title = ChatWords.commentOn(3),
                    note = TextFieldValue(),
                    onNoteChange = {},
                    editing = false,
                    onDismiss = {},
                    onAct = {},
                    focusOnOpen = false,
                )
            }
        },
        reviewStory("editing", "Editing a comment", "A draft opened to be reworded or deleted.") {
            val page = R.page()
            val comment = R.firstComment(page)
            SheetStoryFrame(background = { ReviewStoryScreen(page) }) {
                ReviewCommentSheetContent(
                    title = comment?.let { ChatWords.reviewCommentState(it.state) }.orEmpty(),
                    note = comment?.text.orEmpty().let { TextFieldValue(it, selection = TextRange(it.length)) },
                    onNoteChange = {},
                    editing = true,
                    onDismiss = {},
                    onAct = {},
                    focusOnOpen = false,
                )
            }
        },
        reviewStory("folded", "Files folded", "Every file folded to its head.") {
            ReviewStoryScreen(R.page(folded = true))
        },
        reviewStory(
            "since-last",
            "Since your last review",
            "The next look: the two views, comments sent and outdated or near changed code, and a draft on a new line.",
        ) {
            ReviewStoryScreen(R.sinceLast())
        },
        reviewStory("drafts-stale", "Drafts on an older snapshot", "The page held on its drafts' snapshot after the agent changed code, offering to refresh.") {
            ReviewStoryScreen(R.page(banners = listOf(ReviewBanner.ChangedSinceYouStarted)))
        },
        reviewStory("moved-drafts", "Drafts moved", "A refresh moved two drafts onto the new snapshot.") {
            ReviewStoryScreen(R.page(banners = listOf(ReviewBanner.MovedDrafts(count = 2u))))
        },
        reviewStory("empty", "Nothing to review", "The review page with nothing left to review.") {
            ReviewStoryScreen(R.empty())
        },
        reviewStory("nothing-since", "Nothing since the last round", "Nothing changed since the last round, which still lists the comment sent in it.") {
            ReviewStoryScreen(R.nothingSince())
        },
        reviewStory("spread", "A change over many files", "A file read, one added, one renamed, one deleted and one with no lines to show.") {
            ReviewStoryScreen(R.spread())
        },
        reviewStory("read-on", "Further into a file", "The file's head stays at the top and names the function being read.") {
            val page = R.page()
            val row = page.rows.first { row ->
                (row.of as? ReviewRowOf.Line)?.v1?.let { it.path == R.OPEN && (it.newLine?.toInt() ?: 0) >= 109 } == true
            }
            ReviewStoryScreen(page, jump = ReviewJump(1uL, row.key, 0))
        },
        reviewStory("map", "The files of a review", "Every file by its folder, with the functions changed in the one being read.", taps = listOf(ReviewTags.FILES)) {
            ReviewStoryScreen(R.spread())
        },
        reviewStory(
            "map-search", "A review searched", "A word searched for: the files, functions and changed lines it is in.",
            taps = listOf(ReviewTags.FILES), typed = ReviewTags.MAP_FIELD to "open",
        ) {
            ReviewStoryScreen(R.spread(), find = { R.found })
        },
        reviewStory(
            "map-nothing", "A review searched for what is not there", "Words nothing in the review has.",
            taps = listOf(ReviewTags.FILES), typed = ReviewTags.MAP_FIELD to "zebra",
        ) {
            ReviewStoryScreen(R.spread(), find = { ReviewFound(emptyList(), emptyList(), emptyList(), 0u) })
        },
        reviewStory(
            "map-large-text", "The files of a review (large text)", "The map at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE, taps = listOf(ReviewTags.FILES),
        ) {
            ReviewStoryScreen(R.spread())
        },
        reviewStory("opening", "Review opening", "The page before the review's summary arrives.") {
            ReviewStoryScreen(
                ReviewPage(
                    banners = emptyList(),
                    rows = emptyList(),
                    toFetch = emptyList(),
                    opening = true,
                    empty = null,
                    header = null,
                ),
            )
        },
        reviewStory("large-text", "Review page (large text)", "The review page at Android's largest text size.", fontScale = LARGEST_FONT_SCALE) {
            ReviewStoryScreen(R.page())
        },
        reviewStory("round", "A sent round", "What a sent review opens: the round it closed, its whole diff with each comment on its lines.") {
            SheetStoryFrame(background = { StoryChatScreen(conversationChat()) }) {
                ReviewRoundContent(sent = R.sent, text = R.sentText, asked = true, round = R.round(), onOpenReview = {}, onClose = {})
            }
        },
        reviewStory("round-text", "A sent round no longer held", "A round the computer no longer holds: the text the agent read.") {
            SheetStoryFrame(background = { StoryChatScreen(conversationChat()) }) {
                ReviewRoundContent(sent = R.sent, text = R.sentText, asked = true, round = null, onOpenReview = {}, onClose = {})
            }
        },
        reviewStory("reading", "Reading the changes", "The review page while its chat is still opening.") {
            ReviewPlaceholderScreen(failure = null, onBack = {})
        },

        // --- File ----------------------------------------------------------
        fileStory("code", "A file", "Code opened on the lines the agent named, its long lines wrapped, what the agent changed marked beside their numbers.") {
            FileScreenState(link = FileStory.link, device = DEVICE, page = FileStory.code, marks = FileStory.marks)
        },
        fileStory(
            "picked", "Lines picked in a file", "Two lines picked by their numbers, to name in the next message.",
            taps = listOf(FileTags.number(5), FileTags.number(8)),
        ) {
            FileScreenState(link = FileLink(FileStory.link.path), device = DEVICE, page = FileStory.code.copy(line = null, lastLine = null), marks = FileStory.marks)
        },
        fileStory("prose", "A prose file", "Markdown drawn as a reply is, with a file it links to.") {
            FileScreenState(link = FileLink(FileStory.prose.place), device = DEVICE, page = FileStory.prose)
        },
        fileStory(
            "source", "A prose file's source", "Markdown as it is written, on the line the agent named.",
            taps = listOf(FileTags.SOURCE),
        ) {
            FileScreenState(link = FileLink(FileStory.prose.place, line = 3u), device = DEVICE, page = FileStory.prose.copy(line = 3u))
        },
        fileStory("cut", "A file too long to read whole", "The start of a long file, and that it could not be read again.") {
            FileScreenState(
                link = FileStory.link,
                device = DEVICE,
                page = FileStory.code.copy(size = 31_457_280uL, cut = true, line = null, lastLine = null),
                problem = FilesProblem.Offline,
            )
        },
        fileStory("picture", "A picture", "An image off the agent's computer.") {
            FileScreenState(link = FileStory.link, device = DEVICE, page = FileStory.picture(checkNotNull(sampleReportPngBytes())))
        },
        fileStory("no-preview", "A file with no preview", "An archive, which the app does not draw.") {
            FileScreenState(link = FileStory.link, device = DEVICE, page = FileStory.archive)
        },
        fileStory("reading", "Reading a file", "The page before the file arrives.") {
            FileScreenState(link = FileStory.link, device = DEVICE)
        },
        fileStory("gone", "A file that is gone", "A file the agent named that is no longer there.") {
            FileScreenState(link = FileStory.link, device = DEVICE, problem = FilesProblem.Gone)
        },
        fileStory("offline", "A file on a device away", "The device cannot be reached.") {
            FileScreenState(link = FileStory.link, device = DEVICE, problem = FilesProblem.Offline)
        },
        fileStory("large-text", "A file (large text)", "Code at Android's largest text size.", fontScale = LARGEST_FONT_SCALE) {
            FileScreenState(link = FileStory.link, device = DEVICE, page = FileStory.code, marks = FileStory.marks)
        },

        // --- Files ---------------------------------------------------------
        filesStory("folder", "An agent's files", "The top of the agent's repository, with what it changed marked.") {
            FolderScreen(state = FolderScreenState(device = DEVICE, page = FS.repository, branch = "ada/large-pictures"), onAction = {})
        },
        filesStory("long-names", "A folder further in", "The way back to every folder above, and names longer than the phone is wide.") {
            FolderScreen(state = FolderScreenState(device = DEVICE, page = FS.deep), onAction = {})
        },
        filesStory("device", "A device's files", "A device's home folder, opened from its page, with a repository in it.") {
            FolderScreen(state = FolderScreenState(device = "build-box", page = FS.home, startsAgents = true), onAction = {})
        },
        filesStory("large-text", "Files (large text)", "A folder at Android's largest text size.", fontScale = LARGEST_FONT_SCALE) {
            FolderScreen(state = FolderScreenState(device = DEVICE, page = FS.repository, branch = "ada/large-pictures"), onAction = {})
        },
        filesStory("loading", "A folder on its way", "The page before the device has listed the folder.") {
            FolderScreen(state = FolderScreenState(device = DEVICE, page = FS.holding(FolderRowOf.Loading)), onAction = {})
        },
        filesStory("empty", "An empty folder", "A folder with nothing in it.") {
            FolderScreen(state = FolderScreenState(device = DEVICE, page = FS.holding(FolderRowOf.Empty)), onAction = {})
        },
        filesStory("offline", "Files on a device away", "The device cannot be reached, said where the files would be.") {
            FolderScreen(state = FolderScreenState(device = DEVICE, problem = FilesProblem.Offline), onAction = {})
        },
        filesStory("not-allowed", "A folder amux can't read", "The device does not let amux read the folder.") {
            FolderScreen(state = FolderScreenState(device = DEVICE, page = FS.holding(FolderRowOf.Problem(FilesProblem.NotAllowed))), onAction = {})
        },
        filesStory("ask", "A folder a Mac asks about", "macOS is asking its own person whether amux may read the folder.") {
            FolderScreen(state = FolderScreenState(device = DEVICE, page = FS.holding(FolderRowOf.Problem(FilesProblem.Ask))), onAction = {})
        },
        filesStory("lately", "Search, before typing", "What the agent changed and what was opened lately.") {
            FilesSearchScreen(state = FilesSearchState(device = DEVICE, words = "", repository = true, found = FS.lately), onAction = {})
        },
        filesStory("found", "Files and text found", "Files by their names, and the lines a word is on.") {
            FilesSearchScreen(state = FilesSearchState(device = DEVICE, words = "lease", repository = true, found = FS.matches), onAction = {})
        },
        filesStory("searching", "A search under way", "The search before anything is found.") {
            FilesSearchScreen(state = FilesSearchState(device = DEVICE, words = "lease", repository = true, found = FS.searching), onAction = {})
        },
        filesStory("nothing", "Nothing found", "Words nothing in the repository has.") {
            FilesSearchScreen(state = FilesSearchState(device = DEVICE, words = "zebra", repository = true, found = FS.nothing), onAction = {})
        },
        filesStory("found-large-text", "Files and text found (large text)", "A search at Android's largest text size.", fontScale = LARGEST_FONT_SCALE) {
            FilesSearchScreen(state = FilesSearchState(device = DEVICE, words = "lease", repository = true, found = FS.matches), onAction = {})
        },

        // --- Browser -------------------------------------------------------
        browserStory("loading", "A preview loading", "The workspace's page on its way from the desk: its address read as localhost, the workspace beside it, and how far it has loaded.") {
            BrowserStory.state.copy(progress = 0.35f) to false
        },
        browserStory("loaded", "A preview", "A page the desk serves on its own localhost, through the preview's tunnel.") {
            BrowserStory.state.copy(canGoBack = true) to true
        },
        browserStory("nothing-listening", "A preview with nothing running", "Nothing on the desk listens on the port: why, in the proxy's words, and another try.") {
            BrowserStory.problem(PreviewProblemKind.NOTHING_LISTENING) to false
        },
        browserStory("unreachable", "A preview of a device away", "The desk cannot be reached now.") {
            BrowserStory.problem(PreviewProblemKind.UNREACHABLE) to false
        },
        browserStory("plan-lapsed", "A preview past a lapsed plan", "Only the relay reaches the desk, and the plan lapsed.") {
            BrowserStory.problem(PreviewProblemKind.PLAN_LAPSED) to false
        },
        browserStory("tunnels-off", "A preview with tunnels off", "The desk does not carry previews: its Tunnels experiment is off.") {
            BrowserStory.problem(PreviewProblemKind.TUNNELS_OFF) to false
        },
        browserStory("not-the-device", "A preview of an address off the desk", "The address names somewhere other than the desk, which a preview does not reach.") {
            BrowserStory.problem(PreviewProblemKind.NOT_THE_DEVICE) to false
        },
        browserStory("failed", "A preview that failed", "The desk reset the connection: the address that didn't load, in the proxy's words.") {
            BrowserStory.problem(PreviewProblemKind.FAILED) to false
        },
        browserStory("reloaded", "A preview loaded again on return", "amux was away long enough for the desk's connections to close, so the page loaded again on its return, saying so above the page.") {
            BrowserStory.state.copy(reloadedFrom = "desk") to true
        },
        browserStory("notice", "A page calling localhost", "The page called localhost:3000 itself, which on the phone is the phone: the notice under the bar.") {
            BrowserStory.state.copy(notice = BrowserNotice(address = "localhost:3000", device = "desk")) to true
        },

        // --- Terminal ------------------------------------------------------
        terminalStory("idle", "A terminal", "A prompt waiting after two commands, a line between each, with the shell's suggestion for the next in grey.") {
            T.idle
        },
        terminalStory("running", "A command running", "A build under way, the cursor at the end of what it printed.") {
            T.running
        },
        terminalStory("failed", "A failed command", "The command that failed marked in the margin, and a fresh prompt under it.") {
            T.failed
        },
        terminalStory("exited", "A shell that ended", "The last screen, with a new terminal a tap away where the keys were.") {
            T.exited
        },
        terminalStory("sized-elsewhere", "Sized for another device", "A terminal at the size of the Mac that opened it last, its lines whole, and the button that takes it back.") {
            T.sizedElsewhere
        },
        terminalStory("reconnecting", "Out of reach", "A terminal whose device cannot be reached: its last screen stays, dimmed.") {
            T.reconnecting
        },
        terminalStory("full-screen", "A full-screen program", "A program drawing the whole screen in box-drawing characters, its lines joined, with a program's keys.") {
            T.fullScreen
        },
        terminalStory("pager", "A pager", "A log in a pager, with q, Space and the arrows on the key row.") {
            T.pager
        },
        terminalStory("palette", "Every cell", "The sixteen named colours, the cube and the greys, each style and underline, wide characters, and the box-drawing and block characters.") {
            T.everything
        },
        terminalStory("control-armed", "Control armed", "The Control key on for the next key.") {
            T.controlArmed
        },
        terminalStory("control-locked", "Control locked", "The Control key locked on, a bar under it.") {
            T.controlLocked
        },
        terminalStory("keyboard-up", "With the keyboard up", "The key row as it is over the keyboard, which its last key puts away.", keyboardShown = true) {
            T.idle
        },
        terminalStory("selection", "Lines selected", "Part of an error held between its handles, with Copy and Send to Chat over it.", selection = T.selection) {
            T.failed
        },
        terminalStory("notice", "Nothing captured", "Why output did not reach the chat, over the terminal.") {
            T.failed.copy(notice = "The output could not be read.")
        },
        terminalStory("opening", "Opening a terminal", "The page before the terminal's first screen.") {
            TerminalScreenState()
        },
        terminalStory("unavailable", "A terminal that did not open", "Why, in the device's words, and another try.") {
            TerminalScreenState(failure = "The shell /bin/fish could not be started: no such file")
        },
        terminalStory("gone", "A terminal that is gone", "One that ended while the phone was away, with a new one to open.") {
            T.failed.copy(gone = true)
        },
        terminalStory("off", "Terminals off", "An agent whose device offers no terminals.") {
            TerminalScreenState(notOffered = true)
        },
        terminalStory("large-text", "A terminal (large text)", "A terminal at Android's largest text size.", fontScale = LARGEST_FONT_SCALE) {
            T.failed
        },
        Story(
            id = "terminal.list",
            area = "Terminal",
            title = "The workspace's terminals",
            description = "The terminals of a workspace, the one used last first: one whose last command failed, one running, one waiting and one ended.",
        ) {
            SheetStoryFrame(background = { TerminalScreen(state = T.failed, callbacks = TerminalCallbacks(), keyboardShown = false) }) {
                TerminalListContent(terminals = T.terminals, open = "a1", onOpen = {}, onNew = {}, onClose = {})
            }
        },
        Story(
            id = "chat.message-terminal",
            area = "Chat",
            title = "Terminal output in a message",
            description = "A failed command's output sent to the agent as a card in its own colours, and two rows of a screen.",
        ) {
            StoryChatScreen(chat(rows = T.messages(), frame = ScriptedChat.frame(phase = PhaseView.Idle), strip = opus))
        },
        Story(
            id = "chat.message-terminal-open",
            area = "Chat",
            title = "Terminal output opened",
            description = "The sent output opened to all of it.",
        ) {
            StoryChatScreen(
                chat(
                    rows = T.messages(),
                    frame = ScriptedChat.frame(phase = PhaseView.Idle),
                    strip = opus,
                    expanded = setOf(T.CARD_ROW),
                ),
            )
        },
        Story(
            id = "composer.terminal",
            area = "Chat",
            title = "Terminal output in the draft",
            description = "A command's output among a draft's words, as a chip.",
        ) {
            StoryChatScreen(
                chat(
                    rows = F.conversation,
                    frame = ScriptedChat.frame(phase = PhaseView.Idle),
                    strip = opus,
                    message = T.draft(),
                    canSend = true,
                ),
            )
        },

        // --- Draft ---------------------------------------------------------
        Story(
            id = "composer.reply",
            area = "Chat",
            title = "A reply under a quote",
            description = "A reply under a quote, its markdown shown as it will read: the quote muted with its marks receding, bold, code and italic.",
        ) {
            StoryChatScreen(
                chat(
                    rows = F.conversation,
                    frame = ScriptedChat.frame(phase = PhaseView.Idle),
                    strip = opus,
                    draft = "> The pairing errors all come from one table in the\n> wire crate, so they can share one string.\n\n" +
                        "Yes, but keep **each code** distinct, and rename `PairError` to *match*.",
                    canSend = true,
                ),
            )
        },
        Story(
            id = "composer.review-chip",
            area = "Review",
            title = "Review chip in the composer",
            description = "The review's drafts as a chip after the draft's words, which the next send carries.",
        ) {
            StoryChatScreen(
                chat(
                    rows = F.conversation,
                    frame = ScriptedChat.frame(phase = PhaseView.Idle, reviewChip = ReviewChip(comments = 3u, moved = false)),
                    strip = opus,
                    draft = "These three, then run the suite.",
                    canSend = true,
                ),
            )
        },
        Story(
            id = "composer.review-chip-working",
            area = "Review",
            title = "Review chip while the agent works",
            description = "The chip alone while the agent works, after the code moved: the round button still sends.",
        ) {
            StoryChatScreen(
                chat(
                    rows = F.working,
                    frame = ScriptedChat.frame(
                        phase = PhaseView.Working,
                        activity = F.workingActivity,
                        reviewChip = ReviewChip(comments = 1u, moved = true),
                    ),
                    strip = opus,
                    canSend = true,
                ),
            )
        },

        // --- System --------------------------------------------------------
        Story(
            id = "store.failure",
            area = "System",
            title = "Store unavailable",
            description = "Full-screen recovery view when the installation store fails to open.",
        ) {
            StoreFailureScreen(
                message = "sqlite error 11: database disk image is malformed (profile default)",
                onRelaunch = {},
            )
        },
    )

    fun matching(filter: String?): List<Story> {
        val raw = filter?.trim().orEmpty()
        if (raw.isEmpty()) return all
        val tokens = raw.split(',').map { it.trim() }.filter { it.isNotEmpty() }
        return all.filter { story ->
            tokens.any { token ->
                story.id.equals(token, ignoreCase = true) ||
                    story.id.startsWith(token, ignoreCase = true) ||
                    story.area.equals(token, ignoreCase = true)
            }
        }
    }

    // --- Frames ---------------------------------------------------------------

    @Composable
    private fun DialogStoryFrame(
        background: @Composable () -> Unit,
        content: @Composable () -> Unit,
    ) {
        Box(modifier = Modifier.fillMaxSize()) {
            // The real dialog is a window of its own that hides the screen
            // behind it from TalkBack; the sweep should see what TalkBack does.
            Box(modifier = Modifier.fillMaxSize().clearAndSetSemantics {}) {
                background()
            }
            AmuxScrim()
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(horizontal = Space.xl),
                contentAlignment = Alignment.Center,
            ) {
                content()
            }
        }
    }

    /**
     * A sheet raised over the screen it was raised from, drawn with the chrome
     * the app's `ModalBottomSheet`s draw: Material's expanded shape, scrim and
     * drag handle, and the raised container `AmuxSheet` gives every one of
 * them, with the raised backdrop its content reads.
     *
     * The real sheet is a window of its own, which a single-root capture and
     * the accessibility sweep cannot see; this draws the same pieces in one.
     * The screen behind is hidden from semantics, as the sheet's own window
     * hides it from TalkBack.
     */
    @OptIn(ExperimentalMaterial3Api::class)
    @Composable
    private fun SheetStoryFrame(
        background: @Composable () -> Unit,
        content: @Composable () -> Unit,
    ) {
        val colors = AmuxTheme.colors
        Box(modifier = Modifier.fillMaxSize()) {
            Box(modifier = Modifier.fillMaxSize().clearAndSetSemantics {}) {
                background()
            }
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(BottomSheetDefaults.ScrimColor),
            )
            Surface(
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .widthIn(max = BottomSheetDefaults.SheetMaxWidth)
                    .fillMaxWidth(),
                shape = BottomSheetDefaults.ExpandedShape,
                color = colors.raised,
                contentColor = colors.ink,
                tonalElevation = 0.dp,
            ) {
                ProvideAmuxBackdrop(Backdrop.Raised) {
                    Column(modifier = Modifier.fillMaxWidth()) {
                        BottomSheetDefaults.DragHandle(modifier = Modifier.align(Alignment.CenterHorizontally))
                        content()
                    }
                }
            }
        }
    }

    private val pairOthers: PairOthers
        get() = PairOthers(names = listOf("winvm"), on = true)

    private fun pairingStory(id: String, title: String, description: String, state: PairingSheetState): Story =
        Story(id = id, area = "Pairing", title = title, description = description) {
            SheetStoryFrame(background = { HostsTab(state = hostsTabState(F.machines), onAction = {}) }) {
                PairingSheetContent(state = state, onAction = {})
            }
        }

    // --- Review ---------------------------------------------------------------

    private val R = ReviewStory

    private fun reviewStory(
        id: String,
        title: String,
        description: String,
        fontScale: Float = 1.0f,
        taps: List<String> = emptyList(),
        typed: Pair<String, String>? = null,
        content: @Composable () -> Unit,
    ): Story = Story(
        id = "review.$id",
        area = "Review",
        title = title,
        description = description,
        fontScale = fontScale,
        taps = taps,
        typed = typed,
        content = content,
    )

    /** The review page as the app draws it for [page], with the store's two lines selected when asked. */
    @Composable
    private fun ReviewStoryScreen(
        page: ReviewPage,
        selectTwoLines: Boolean = false,
        jump: ReviewJump? = null,
        find: suspend (String) -> ReviewFound? = { null },
    ) {
        val (from, to) = R.twoLines(page)
        val state = ReviewScreenState(
            page = page,
            selected = if (selectTwoLines) minOf(from, to)..maxOf(from, to) else null,
            anchor = if (selectTwoLines) R.anchor else null,
            jump = jump,
        )
        ReviewScreen(state = state, onAction = {}, find = find)
    }

    // --- Files ----------------------------------------------------------------

    private val FS = FilesStory
    private const val DEVICE = "desk"

    private fun filesStory(
        id: String,
        title: String,
        description: String,
        fontScale: Float = 1.0f,
        content: @Composable () -> Unit,
    ): Story = Story(id = "files.$id", area = "Files", title = title, description = description, fontScale = fontScale, content = content)

    /** The page that chooses a new agent's folder, over the form it was opened from. */
    private fun folderStory(
        id: String,
        title: String,
        description: String,
        fontScale: Float = 1.0f,
        state: NewAgentScreenState.() -> NewAgentScreenState,
    ): Story = Story(id = "new-agent.$id", area = "New Agent", title = title, description = description, fontScale = fontScale) {
        NewAgentScreen(state = newAgentState().copy(browsing = true).state(), onAction = {})
    }

    private fun fileStory(
        id: String,
        title: String,
        description: String,
        fontScale: Float = 1.0f,
        taps: List<String> = emptyList(),
        state: () -> FileScreenState,
    ): Story = Story(
        id = "file.$id",
        area = "File",
        title = title,
        description = description,
        fontScale = fontScale,
        taps = taps,
    ) {
        FileScreen(state = remember { state() }, onAction = {})
    }

    // --- Browser --------------------------------------------------------------

    /** A preview's browser in the state [state] makes, over a stand-in for the desk's page when it shows one. */
    private fun browserStory(
        id: String,
        title: String,
        description: String,
        state: () -> Pair<BrowserScreenState, Boolean>,
    ): Story = Story(
        id = "browser.$id",
        area = "Browser",
        title = title,
        description = description,
    ) {
        val (screen, page) = remember { state() }
        BrowserScreen(state = screen, onAction = {}) {
            if (page) BrowserStory.Page() else BrowserStory.Blank()
        }
    }

    // --- Terminal -------------------------------------------------------------

    private fun terminalStory(
        id: String,
        title: String,
        description: String,
        fontScale: Float = 1.0f,
        selection: TerminalSelection? = null,
        keyboardShown: Boolean = false,
        state: () -> TerminalScreenState,
    ): Story = Story(
        id = "terminal.$id",
        area = "Terminal",
        title = title,
        description = description,
        fontScale = fontScale,
    ) {
        TerminalScreen(
            state = remember { state() },
            callbacks = TerminalCallbacks(),
            selection = selection,
            keyboardShown = keyboardShown,
        )
    }

    // --- Chats ----------------------------------------------------------------

    private class StoryChat(val state: ChatScreenState, val source: StaticChatRowSource)

    @Composable
    private fun StoryChatScreen(chat: StoryChat) {
        ChatScreen(
            state = chat.state,
            rowSource = chat.source,
            callbacks = ChatScreenCallbacks(askReducer = TestAskReducer),
            clock = STORY_CLOCK,
        )
    }

    @Composable
    private fun StoryShellFrame(
        agentsSelected: Boolean,
        needsYou: Boolean = false,
        newDevices: Boolean = false,
        content: @Composable () -> Unit,
    ) {
        val colors = AmuxTheme.colors
        AmuxGround(modifier = Modifier.testTag(TestTags.SHELL)) {
            Scaffold(
                containerColor = Color.Transparent,
                contentColor = colors.ink,
                contentWindowInsets = WindowInsets(0, 0, 0, 0),
                bottomBar = {
                    Column {
                        AmuxHairline(color = colors.hairline.copy(alpha = 0.7f))
                        NavigationBar(containerColor = colors.raised, contentColor = colors.ink) {
                            val itemColors = NavigationBarItemDefaults.colors(
                                selectedIconColor = colors.ink,
                                selectedTextColor = colors.ink,
                                unselectedIconColor = colors.inkMuted,
                                unselectedTextColor = colors.inkMuted,
                                indicatorColor = colors.sunken,
                            )
                            NavigationBarItem(
                                selected = agentsSelected,
                                onClick = {},
                                icon = {
                                    Box {
                                        Icon(icon = AmuxIcon.Home, solid = agentsSelected, contentDescription = null)
                                        if (needsYou) AmuxAttentionDot(Modifier.align(Alignment.TopEnd).offset(x = 6.dp, y = (-2).dp))
                                    }
                                },
                                label = { Text("Agents", style = AmuxTheme.typography.caption) },
                                colors = itemColors,
                                modifier = Modifier.testTag(TestTags.TAB_AGENTS),
                            )
                            NavigationBarItem(
                                selected = !agentsSelected,
                                onClick = {},
                                icon = {
                                    Box {
                                        Icon(icon = AmuxIcon.Devices, solid = !agentsSelected, contentDescription = null)
                                        if (newDevices) AmuxAttentionDot(Modifier.align(Alignment.TopEnd).offset(x = 6.dp, y = (-2).dp))
                                    }
                                },
                                label = { Text("Devices", style = AmuxTheme.typography.caption) },
                                colors = itemColors,
                                modifier = Modifier.testTag(TestTags.TAB_HOSTS),
                            )
                        }
                    }
                },
            ) { innerPadding ->
                Box(modifier = Modifier.fillMaxSize().padding(innerPadding).consumeWindowInsets(innerPadding)) {
                    content()
                }
            }
        }
    }

    /**
     * A chat as the app's chat state would show [rows] under [frame]: runs
     * and groups folded as the shared view folds them, the surroundings
     * applied to the frame. Dictation is on, as it is on a phone
     * that offers it, so the composer draws its microphone.
     */
    private fun chat(
        rows: List<Row>,
        frame: ChatFrame,
        strip: ScriptedChat.Surroundings = ScriptedChat.strip(),
        subject: ChatSubject = F.subject,
        card: AskCard? = null,
        family: FamilyHeader? = null,
        settings: SettingsView? = null,
        openGroups: Set<String> = emptySet(),
        openRuns: Set<String> = emptySet(),
        openTurns: Set<Long> = emptySet(),
        groupStates: Map<String, GroupState> = emptyMap(),
        openedAgents: Map<ByteKey, OpenedAgent> = emptyMap(),
        liveSubagents: GroupState = EMPTY_GROUP_STATE,
        draft: String = "",
        message: Draft = draftOf(draft),
        images: Map<ByteKey, ByteArray> = emptyMap(),
        expanded: Set<String> = emptySet(),
        askDraft: AskDraft? = null,
        canResume: Boolean = false,
        canSend: Boolean = false,
        loadingHint: Boolean = false,
        live: LiveRow? = null,
    ): StoryChat {
        val folded = ScriptedChat.feed(rows, runs = openRuns, groups = openGroups, turns = openTurns)
        val shown = strip.appliedTo(frame)
        val running = (shown.composer.activity?.kind as? ActivityKind.Running)?.key
        val state = ChatScreenState(
            subject = subject,
            family = family,
            keys = folded.map { it.id },
            frame = shown,
            ask = card,
            overview = strip.overview,
            settings = settings,
            openedAgents = openedAgents,
            liveSubagents = liveSubagents,
            // A call in flight carries the mark itself; any other row that
            // carries it is named by its story, as the runtime would.
            live = live ?: running?.let { LiveRow(row = it, timed = true) },
            groupStates = groupStates,
            loadingHint = loadingHint,
            message = message,
            draftImages = images,
            expanded = expanded,
            canResume = canResume,
            canSend = canSend,
            changes = shown.changes,
            activitySubject = running?.let { key -> rows.firstOrNull { it.id == key } }?.let(ChatWords::subject),
            keptAskDraft = askDraft,
            dictationEnabled = true,
            reviewChip = shown.reviewChip,
        )
        val source = StaticChatRowSource(
            rows = folded,
            openedAgents = openedAgents,
            groupStates = groupStates,
            images = images,
        )
        return StoryChat(state, source)
    }

    private val opus = ScriptedChat.strip(model = "opus 4.6")

    /** A prompt asking for markdown, then each form the gallery holds as one reply, in its order. */
    private fun markdownRows(): List<Row> =
        listOf(ScriptedChat.row("m0", 0, RowKind.Prompt(text = listOf(ProsePart.Text(plainMarkdown("Show me every form of markdown."))), steered = false))) +
            MarkdownFixtures.gallery.mapIndexed { index, (_, markdown) ->
                ScriptedChat.row(
                    "m${index + 1}",
                    (index + 1).toLong(),
                    RowKind.Prose(text = listOf(ProsePart.Text(markdown)), streaming = false, workingNote = false),
                )
            }

    private fun conversationChat(): StoryChat =
        chat(rows = F.conversation, frame = ScriptedChat.frame(phase = PhaseView.Idle), strip = opus)

    private fun workingChat(queue: Boolean = false): StoryChat = chat(
        rows = F.working,
        frame = ScriptedChat.frame(
            phase = PhaseView.Working,
            activity = F.workingActivity,
            queue = if (queue) F.queue else emptyList(),
        ),
        strip = opus,
    )

    private fun dockChat(): StoryChat {
        val chat = chat(
            rows = F.working,
            frame = ScriptedChat.frame(
                phase = PhaseView.Working,
                activity = F.workingActivity,
                queue = F.queue.take(1),
            ),
            strip = ScriptedChat.strip(
                tasks = F.pairingTasks,
                model = "opus 4.6",
                effort = "high",
                background = 2,
            ),
            family = F.family.copy(children = F.family.children + F.docsSweep),
        )
        return chat
    }

    private fun delegatingChat(open: Boolean): StoryChat = chat(
        rows = F.delegating,
        frame = ScriptedChat.frame(phase = PhaseView.Working, activity = F.delegatingActivity),
        strip = opus,
        openGroups = if (open) setOf(F.DELEGATED_GROUP) else emptySet(),
        groupStates = mapOf(F.DELEGATED_GROUP to F.delegatedState),
        openedAgents = F.delegatedAgents,
        liveSubagents = F.delegatedLive,
    )

    /**
     * The whole app's first agent opened after it exited, as iOS's story of
     * the app draws it: the busy fleet's pinned nightly-triage on desk.
     */
    private fun exitedChat(): StoryChat {
        val first = StoryFleet.busy().sections.first().rows.first().card
        return chat(
            rows = F.conversation,
            frame = ScriptedChat.frame(
                name = first.name,
                phase = PhaseView.Exited(ExitCause.Failed("ended while amux was stopped")),
                mode = Composer.Resume,
            ),
            strip = ScriptedChat.strip(model = "opus 4.6", totals = F.changes),
            subject = ChatSubject(
                name = first.name,
                host = first.host,
                directory = first.folder,
                reach = first.hostReach,
                filing = first.filing,
                key = first.agent,
            ),
            canResume = true,
        )
    }

    private fun overviewChat(strip: ScriptedChat.Surroundings = F.surroundings, family: FamilyHeader? = null): StoryChat =
        chat(
            rows = F.conversation,
            frame = ScriptedChat.frame(phase = PhaseView.Working, git = F.git),
            strip = strip,
            family = family,
        )

    /** The overview's card as it stands over [chat], at the screen's foot. */
    @Composable
    private fun StoryOverview(chat: StoryChat, confirming: JobRow? = null) {
        val state = chat.state
        AmuxGround(modifier = Modifier.fillMaxSize()) {
            OverviewCard(
                state = OverviewState(
                    card = ChatCard.of(
                        git = state.frame?.git,
                        folder = state.subject.directory,
                        native = false,
                        changes = state.changes,
                        overview = state.overview,
                        family = state.family,
                        terminals = emptyList(),
                    ),
                    name = state.subject.name,
                    place = state.subject.place,
                    device = state.subject.host,
                ),
                onAction = {},
                clock = { NOW_MS },
                confirming = confirming,
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(end = Space.m, bottom = Space.xl)
                    .width(346.dp),
            )
        }
    }

    /** An ask docked over a chat that has only just been asked something. */
    private fun askStory(
        id: String,
        title: String,
        card: AskCard,
        draft: AskDraft? = null,
        taps: List<String> = emptyList(),
        fontScale: Float = 1.0f,
        description: String = "The iOS catalogue's ask.$id, docked in place of the composer.",
    ): Story = Story(
        id = "ask.$id",
        area = "Asks",
        title = title,
        description = description,
        fontScale = fontScale,
        taps = taps,
    ) {
        StoryChatScreen(
            chat(
                rows = F.conversation.take(1),
                frame = ScriptedChat.frame(kind = card.kind, phase = PhaseView.NeedsYou),
                card = card,
                askDraft = draft?.copy(askKey = card.key),
            ),
        )
    }

    /** A question ask's progress, as a person who answered this far left it. */
    private fun questionDraft(
        count: Int,
        picks: List<Set<Int>> = List(count) { emptySet() },
        others: List<String?> = List(count) { null },
        highlighted: List<Int?> = List(count) { null },
        skipped: List<Boolean> = List(count) { false },
        notes: List<String> = List(count) { "" },
        noting: List<Boolean> = List(count) { false },
        reviewing: Boolean = false,
        replying: Boolean = false,
        replyText: String = "",
    ): AskDraft = AskDraft(
        askKey = "",
        mode = if (replying) AskMode.REPLY_INSTEAD else AskMode.NORMAL,
        note = "",
        reply = replyText,
        planAutoAccept = false,
        grantForSession = false,
        linkOpened = false,
        step = (if (reviewing) count - 1 else 0).toUInt(),
        reviewing = reviewing,
        questions = List(count) { index ->
            QuestionDraftItem(
                picked = picks.getOrElse(index) { emptySet() }.sorted().map { it.toUInt() },
                skipped = skipped.getOrElse(index) { false },
                confirmedEmpty = false,
                note = notes.getOrElse(index) { "" },
                noteOpen = noting.getOrElse(index) { false },
                highlighted = highlighted.getOrNull(index)?.toUInt(),
                other = others.getOrNull(index),
            )
        },
        formValues = emptyList(),
        formTouched = emptyList(),
        formSubmitAttempted = false,
    )

    // --- Other screens --------------------------------------------------------

    /** The busy list as the runtime filters it: the two whose step runs the tests. */
    private fun filteredFleet(): AgentsHomeState {
        val base = StoryFleet.busy()
        val matching = setOf("auth-refactor", "flaky-e2e")
        val sections = base.sections.mapNotNull { section ->
            val kept = section.rows.filter { it.card.name in matching }
            if (kept.isEmpty()) null else section.copy(rows = kept, families = kept.size.toUInt())
        }
        return base.copy(
            rows = sections.flatMap { it.rows },
            sections = sections,
            filter = sh.amux.appcore.FleetFilter(words = "test", only = null),
        )
    }

    /** The Devices tab over [machines], each in the place it says it is in. */
    private fun hostsTabState(machines: List<sh.amux.appvalues.HostView>, pro: Boolean? = null): HostsTabState {
        val paired = machines.filter { it.place == DevicePlace.PAIRED }
        return HostsTabState(
            hosts = paired,
            ready = machines.filter { it.place == DevicePlace.READY },
            ignored = machines.filter { it.place == DevicePlace.IGNORED },
            accountPro = pro,
            awayHostName = paired.firstOrNull { it.reach == Reach.Away }?.name,
            nowMs = NOW_MS,
        )
    }

    private fun newAgentState(): NewAgentScreenState = NewAgentScreenState(
        hosts = F.newAgentHosts,
        nowMs = NOW_MS,
        selectedHostId = F.newAgentHosts.first().hostId,
        provider = "claude",
        availableProviders = F.newAgentHosts.first().providers,
        offer = NewAgentOfferUi.Offered,
        settings = F.claudeCatalogue,
        listing = NewAgentListingUi.Ready,
        repositories = F.repositoryDirectories,
        recent = F.recentDirectories,
        directory = F.repositoryDirectories.first().path,
        inRepository = true,
        newWorktree = true,
    )

    private fun signedInSettings(): SettingsScreenState = SettingsScreenState(
        accounts = listOf(
            SettingsAccountItem(
                id = "ada",
                name = "Ada",
                email = "ada@example.com",
                line = "3 devices",
                signedIn = true,
                selected = true,
                entitlementBadge = SettingsEntitlementBadge.Free,
            ),
        ),
        appearance = SettingsAppearance.System,
        notificationStatus = SettingsNotificationStatus.Off,
        pushDeliveryComingSoon = false,
        shareUsage = true,
        autoReports = false,
        deviceName = "Pixel 9",
        deviceFingerprint = F.fingerprint(9),
        fingerprintCopied = false,
        appVersion = "0.11.0",
        showContactSupport = true,
    )

    private fun sampleReportPngBytes(): ByteArray? = runCatching {
        val width = 180
        val height = 390
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val bgPaint = Paint().apply { color = 0xFFF6F6F5.toInt() }
        val cardPaint = Paint().apply { color = 0xFFFFFFFF.toInt() }
        val linePaint = Paint().apply { color = 0xFFDCDCD9.toInt() }
        val inkPaint = Paint().apply { color = 0xFF161615.toInt() }
        val mutedPaint = Paint().apply { color = 0xFF8C8C87.toInt() }
        val accentPaint = Paint().apply { color = 0xFFD95D39.toInt() }

        canvas.drawRect(0f, 0f, width.toFloat(), height.toFloat(), bgPaint)
        canvas.drawRect(0f, 0f, width.toFloat(), 48f, cardPaint)
        canvas.drawRect(0f, 47f, width.toFloat(), 48f, linePaint)
        canvas.drawRoundRect(RectF(14f, 16f, 96f, 30f), 6f, 6f, inkPaint)

        for (row in 0..3) {
            val top = 64f + row * 68f
            canvas.drawRoundRect(RectF(14f, top, width - 14f, top + 56f), 10f, 10f, cardPaint)
            canvas.drawRoundRect(
                RectF(24f, top + 12f, 24f + if (row == 0) 86f else 104f, top + 22f),
                4f,
                4f,
                if (row == 0) accentPaint else inkPaint,
            )
            canvas.drawRoundRect(RectF(24f, top + 30f, width - 32f, top + 38f), 4f, 4f, mutedPaint)
        }

        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
        bitmap.recycle()
        out.toByteArray()
    }.getOrNull()
}
