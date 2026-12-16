package sh.amux.features

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertTextEquals
import sh.amux.appcore.FileCrumb
import sh.amux.appcore.FilesProblem
import sh.amux.appcore.FolderChoice
import sh.amux.appcore.FolderChoices
import sh.amux.uiformat.FoundRun
import sh.amux.fixtures.deviceFixture
import sh.amux.wire.ByteKey

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.unit.Density
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.wire.AgentNameProblem
import sh.amux.appcore.Changeability
import sh.amux.appvalues.Directory
import sh.amux.appcore.EffortChoice
import sh.amux.appvalues.HostView
import sh.amux.appcore.ModeChoice
import sh.amux.appcore.ModelChoice
import sh.amux.appcore.NewAgentPick
import sh.amux.appcore.Offline
import sh.amux.appcore.PermissionChoice
import sh.amux.wire.Platform
import sh.amux.appcore.Reach
import sh.amux.wire.RouteKind
import sh.amux.appcore.SettingsView
import sh.amux.appvalues.Capabilities
import sh.amux.appvalues.HostProvider

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class NewAgentScreenTest {
    @get:Rule
    val composeRule = createComposeRule()

    private fun host(
        index: Int,
        name: String,
        reach: Reach = Reach.Online(RouteKind.DIRECT),
        providers: List<HostProvider> = listOf(
            hostProvider("claude", "Claude", "Run claude and sign in with /login.", signedIn = true),
            hostProvider("codex", "Codex", "Run codex login.", signedIn = true),
        ),
    ): HostView = deviceFixture(
        hostId = ByteKey(ByteArray(16) { index.toByte() }),
        name = name,
        reach = reach,
        providers = providers,
    )

    private fun hostProvider(id: String, name: String, hint: String, signedIn: Boolean?): HostProvider = HostProvider(
        provider = id,
        name = name,
        signInHint = hint,
        version = "",
        capabilities = Capabilities(stopsJob = true, resumable = true, sendsNow = true, images = true, passesUnknownCommands = true),
        signedIn = signedIn,
    )

    private val sampleSettings = SettingsView(
        models = listOf(
            ModelChoice(
                value = "gpt-6-astra",
                displayName = "GPT-6-Astra",
                description = "Fast reasoning",
                efforts = listOf("low", "high"),
                current = true,
                unlisted = false,
                defaultEffort = "low",
            ),
            ModelChoice(
                value = "gpt-6-sol",
                displayName = "GPT-6-Sol",
                description = "Compact model",
                efforts = listOf("low"),
                current = false,
                unlisted = false,
                defaultEffort = "low",
            ),
        ),
        efforts = listOf(
            EffortChoice(value = "low", current = true, default = true, unlisted = false),
            EffortChoice(value = "high", current = false, default = false, unlisted = false),
        ),
        permissions = listOf(
            PermissionChoice(
                value = "default",
                displayName = "Default",
                custom = false,
                current = true,
                unlisted = false,
                normal = true,
                neverAsks = false,
                settable = true,
            ),
            PermissionChoice(
                value = "auto",
                displayName = "Auto",
                custom = false,
                current = false,
                unlisted = false,
                normal = false,
                neverAsks = true,
                settable = true,
            ),
        ),
        modes = listOf(
            ModeChoice(value = "default", displayName = "Default", current = true, unlisted = false, normal = true),
            ModeChoice(value = "plan", displayName = "Plan", current = false, unlisted = false, normal = false),
        ),
        changeable = Changeability(
            model = true,
            effort = true,
            permission = true,
            mode = true,
        ),
        commands = emptyList(),
    )

    @Test
    fun rendersNoHostsStateWithDisabledStartButton() {
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                NewAgentScreen(
                    state = NewAgentScreenState(hosts = emptyList()),
                    onAction = {},
                )
            }
        }

        composeRule.onNodeWithTag(NewAgentTags.NO_HOSTS).assertIsDisplayed()
        composeRule.onNodeWithTag(NewAgentTags.START_BUTTON).assertIsNotEnabled()
    }

    @Test
    fun switchesHostProviderAndPickersAndSubmitsWhenReady() {
        val desk = host(1, "desk")
        val studio = host(2, "studio")
        val offline = host(3, "mini", reach = Reach.Offline(Offline.PLAIN))
        val actions = mutableListOf<NewAgentAction>()

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                NewAgentScreen(
                    state = NewAgentScreenState(
                        hosts = listOf(desk, studio, offline),
                        selectedHostId = desk.hostId,
                        provider = "codex",
                        availableProviders = desk.providers,
                        offer = NewAgentOfferUi.Offered,
                        settings = sampleSettings,
                        listing = NewAgentListingUi.Ready,
                        repositories = listOf(Directory("/Users/ada/source/amux", "amux")),
                        recent = listOf(Directory("/Users/ada/source/web", "web")),
                        directory = "/Users/ada/source/amux",
                        inRepository = true,
                    ),
                    onAction = { actions += it },
                )
            }
        }

        // Start button is enabled and names the selected host.
        composeRule.onNodeWithTag(NewAgentTags.START_BUTTON).assertIsEnabled()
        composeRule.onNodeWithText("Start on desk").assertIsDisplayed()
        composeRule.onNodeWithTag(NewAgentTags.START_BUTTON).performClick()
        assertEquals(NewAgentAction.Start, actions.last())

        // Switch host via host picker bottom sheet; offline host is disabled.
        composeRule.onNodeWithTag(NewAgentTags.HOST_ROW).performClick()
        composeRule.onNodeWithTag(NewAgentTags.HOST_SHEET).assertIsDisplayed()
        composeRule.onNodeWithTag(NewAgentTags.hostOption("mini")).assertIsNotEnabled()
        composeRule.onNodeWithTag(NewAgentTags.hostOption("studio")).performClick()
        assertEquals(NewAgentAction.SelectHost(studio.hostId), actions.last())

        // Switch provider from the Agent list.
        composeRule.onNodeWithTag(NewAgentTags.PROVIDER_ROW).performScrollTo().performClick()
        composeRule.onNodeWithTag(NewAgentTags.providerChip("claude")).performClick()
        assertEquals(NewAgentAction.SelectProvider("claude"), actions.last())

        // Pick model via M3 bottom sheet picker.
        composeRule.onNodeWithTag(NewAgentTags.MODEL_ROW).performScrollTo().performClick()
        composeRule.onNodeWithTag(NewAgentTags.PICKER_SHEET).assertIsDisplayed()
        composeRule.onNodeWithTag(NewAgentTags.pickerOption("gpt-6-sol")).performClick()
        assertEquals(NewAgentAction.PickSetting(NewAgentPick.Model("gpt-6-sol")), actions.last())

        // Pick effort.
        composeRule.onNodeWithTag(NewAgentTags.EFFORT_ROW).performScrollTo().performClick()
        composeRule.onNodeWithTag(NewAgentTags.pickerOption("high")).performClick()
        assertEquals(NewAgentAction.PickSetting(NewAgentPick.Effort("high")), actions.last())

        // Pick permission.
        composeRule.onNodeWithTag(NewAgentTags.PERMISSION_ROW).performScrollTo().performClick()
        composeRule.onNodeWithTag(NewAgentTags.pickerOption("auto")).performClick()
        assertEquals(NewAgentAction.PickSetting(NewAgentPick.Permission("auto")), actions.last())

        // Pick mode.
        composeRule.onNodeWithTag(NewAgentTags.MODE_ROW).performScrollTo().performClick()
        composeRule.onNodeWithTag(NewAgentTags.pickerOption("plan")).performClick()
        assertEquals(NewAgentAction.PickSetting(NewAgentPick.Mode("plan")), actions.last())

        // Toggle worktree.
        composeRule.onNodeWithTag(NewAgentTags.WORKTREE_ROW).performScrollTo().performClick()
        assertEquals(NewAgentAction.SetNewWorktree(true), actions.last())
    }

    private val home = "/Users/ada"

    private fun folder(name: String, takes: Boolean = true, inRepository: Boolean = false) = FolderChoice(
        path = "$home/$name", shown = "~/$name", name = listOf(FoundRun(name, lit = false)), takes = takes,
        inRepository = inRepository, mark = null,
    )

    private fun choices(
        words: String = "",
        inside: FileCrumb? = null,
        above: String? = null,
        folders: List<FolderChoice> = emptyList(),
        recent: List<FolderChoice> = emptyList(),
        take: FolderChoice? = null,
        missing: String? = null,
    ) = FolderChoices(
        words = words, inside = inside, above = above, folders = folders, recent = recent, take = take, missing = missing,
        problem = null, loading = false,
    )

    @Test
    fun theFolderIsTakenFromThoseUsedSearchedForOrWalkedTo() {
        val desk = host(1, "desk")
        val amux = folder("amux", inRepository = true)
        val scratch = folder("scratch")
        val actions = mutableListOf<NewAgentAction>()
        val opened = NewAgentScreenState(
            hosts = listOf(desk), selectedHostId = desk.hostId, listing = NewAgentListingUi.Ready,
            repositories = listOf(Directory(amux.path, "amux")), recent = listOf(Directory(scratch.path, "scratch")),
            browsing = true,
        )
        var state by mutableStateOf(opened)
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                NewAgentScreen(state = state, onAction = { actions += it })
            }
        }
        fun tap(tag: String) = composeRule.onNodeWithTag(tag).performClick()

        // Nothing to take until the device has said what it has.
        composeRule.onNodeWithTag(FilesTags.LOADING).assertIsDisplayed()
        composeRule.onNodeWithTag(NewAgentTags.FOLDER_USE).assertDoesNotExist()

        state = opened.copy(choices = choices(folders = listOf(amux), recent = listOf(scratch)))
        tap(NewAgentTags.browseDirectory("amux"))
        assertEquals(NewAgentAction.ChooseDirectory(amux.path, inRepository = true), actions.last())

        // Held, a recent folder can be kept or forgotten, and a kept one let go.
        composeRule.onNodeWithTag(NewAgentTags.browseDirectory("scratch")).performTouchInput { longClick() }
        tap(NewAgentTags.FOLDER_REMOVE)
        assertEquals(NewAgentAction.RemoveFolder(scratch.path), actions.last())
        composeRule.onNodeWithTag(NewAgentTags.browseDirectory("scratch")).performTouchInput { longClick() }
        tap(NewAgentTags.FOLDER_KEEP)
        assertEquals(NewAgentAction.PinFolder(scratch.path, pinned = true), actions.last())
        composeRule.onNodeWithTag(NewAgentTags.browseDirectory("amux")).performTouchInput { longClick() }
        composeRule.onNodeWithTag(NewAgentTags.FOLDER_REMOVE).assertDoesNotExist()
        tap(NewAgentTags.FOLDER_KEEP)
        assertEquals(NewAgentAction.PinFolder(amux.path, pinned = false), actions.last())

        composeRule.onNodeWithTag(NewAgentTags.FOLDER_SEARCH).performTextInput("~/s")
        assertEquals(NewAgentAction.SearchFolders("~/s"), actions.last())

        tap(NewAgentTags.FOLDER_BROWSE)
        assertEquals(NewAgentAction.WalkTo("~"), actions.last())

        // Inside a folder: itself to use, its repositories to take or look
        // in, and the rest to look in.
        val notes = folder("notes", takes = false)
        val itself = FolderChoice(home, "~", listOf(FoundRun("~", lit = false)), takes = true, inRepository = false, mark = null)
        state = opened.copy(
            choices = choices(inside = FileCrumb("~", home), folders = listOf(amux, notes), take = itself),
        )
        composeRule.onNodeWithText("Use \u201CHome\u201D").performClick()
        assertEquals(NewAgentAction.ChooseDirectory(home, inRepository = false), actions.last())
        tap(NewAgentTags.browseDirectory("notes"))
        assertEquals(NewAgentAction.WalkTo(notes.path), actions.last())
        tap(NewAgentTags.folderOpen("amux"))
        assertEquals(NewAgentAction.WalkTo(amux.path), actions.last())

        // Back goes up from inside a folder, and off the page from its start.
        tap(NewAgentTags.FOLDERS_BACK)
        assertEquals(NewAgentAction.WalkTo(null), actions.last())
        state = opened.copy(choices = choices(inside = FileCrumb("notes", notes.path), above = home, take = notes))
        tap(NewAgentTags.FOLDERS_BACK)
        assertEquals(NewAgentAction.WalkTo(home), actions.last())
        state = opened.copy(choices = choices(folders = listOf(amux)))
        tap(NewAgentTags.FOLDERS_BACK)
        assertEquals(NewAgentAction.SetBrowsing(false), actions.last())

        state = opened.copy(folderWords = "~/nope/", choices = choices(words = "~/nope/", missing = "~/nope"))
        composeRule.onNodeWithTag(NewAgentTags.FOLDER_NOTE).assertTextEquals("desk has no folder called ~/nope.")

        // Allowed on the Mac's own screen, the folder is asked for again as it was.
        state = opened.copy(folderWords = "~/notes/", choices = choices(words = "~/notes/").copy(problem = FilesProblem.Ask))
        tap(FilesTags.TRY_AGAIN)
        assertEquals(NewAgentAction.SearchFolders("~/notes/"), actions.last())
        tap(NewAgentTags.FOLDER_SEARCH_CLEAR)
        assertEquals(NewAgentAction.SearchFolders(""), actions.last())
    }

    @Test
    fun aNewWorkspaceIsOfferedOnlyInARepository() {
        val desk = host(1, "desk")
        var state by mutableStateOf(
            NewAgentScreenState(hosts = listOf(desk), selectedHostId = desk.hostId, directory = "$home/notes"),
        )
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) { NewAgentScreen(state = state, onAction = {}) }
        }
        composeRule.onNodeWithTag(NewAgentTags.WORKTREE_ROW).assertDoesNotExist()
        state = state.copy(directory = "$home/amux", inRepository = true)
        composeRule.onNodeWithTag(NewAgentTags.WORKTREE_ROW).performScrollTo().assertIsDisplayed()
    }

    @Test
    fun validationErrorDisablesStartAndLargeTextRendersCleanly() {
        val desk = host(1, "desk")
        composeRule.setContent {
            val baseDensity = LocalDensity.current
            CompositionLocalProvider(
                LocalDensity provides Density(baseDensity.density, fontScale = 1.5f),
            ) {
                AmuxTheme(appearance = Appearance.Dark, photographed = true) {
                    NewAgentScreen(
                        state = NewAgentScreenState(
                            hosts = listOf(desk),
                            selectedHostId = desk.hostId,
                            offer = NewAgentOfferUi.Offered,
                            settings = sampleSettings,
                            listing = NewAgentListingUi.Ready,
                            directory = "/Users/ada/source/amux",
                            name = "Invalid Name",
                            nameProblem = AgentNameProblem.CHARACTERS,
                            failure = "The computer refused that name.",
                        ),
                        onAction = {},
                    )
                }
            }
        }

        composeRule.onNodeWithTag(NewAgentTags.HOST_ROW).assertIsDisplayed()
        composeRule.onNodeWithTag(NewAgentTags.DIRECTORY_ROW).assertIsDisplayed()
        composeRule.onNodeWithTag(NewAgentTags.NAME_ERROR).performScrollTo().assertIsDisplayed()
        composeRule.onNodeWithTag(NewAgentTags.FAILURE).assertIsDisplayed()
        composeRule.onNodeWithTag(NewAgentTags.START_BUTTON).assertIsNotEnabled()
    }
}
