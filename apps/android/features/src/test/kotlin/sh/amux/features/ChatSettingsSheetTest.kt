package sh.amux.features

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.uiview.Changeability
import sh.amux.uiview.CommandView
import sh.amux.uiview.ContextView
import sh.amux.uiview.EffortChoice
import sh.amux.wire.Kind
import sh.amux.uiview.ModeChoice
import sh.amux.uiview.ModelChoice
import sh.amux.uiview.PermissionChoice
import sh.amux.uiview.SettingChange
import sh.amux.uiview.SettingsView

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class ChatSettingsSheetTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun pickableSettingsEmitModelEffortPermissionModeAndCommandCallbacks() {
        val changes = mutableListOf<SettingChange>()
        val selectedCommands = mutableListOf<CommandView>()
        val settings = SettingsView(
            models = listOf(
                ModelChoice("opus", "Opus 4", "Most capable", listOf("low", "high"), current = true, unlisted = false, defaultEffort = "high"),
                ModelChoice("sonnet", "Sonnet 4", "Fast and balanced", listOf("low", "high"), current = false, unlisted = false, defaultEffort = "high"),
            ),
            efforts = listOf(
                EffortChoice("low", current = false, default = false, unlisted = false),
                EffortChoice("high", current = true, default = true, unlisted = false),
            ),
            permissions = listOf(
                PermissionChoice("default", "Ask before editing", custom = false, current = true, unlisted = false, normal = true, neverAsks = false, settable = true),
                PermissionChoice("auto", "Auto-approve", custom = false, current = false, unlisted = false, normal = false, neverAsks = true, settable = true),
            ),
            modes = listOf(
                ModeChoice("default", "Default", current = true, unlisted = false, normal = true),
                ModeChoice("plan", "Plan", current = false, unlisted = false, normal = false),
            ),
            changeable = Changeability(
                model = true,
                effort = true,
                permission = true,
                mode = true,
            ),
            commands = listOf(
                CommandView("compact", "Compact conversation", "", "builtin", "/", anywhere = false),
            ),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatSettingsSheetContent(
                    state = ChatSettingsState(
                        settings = settings,
                        provider = "Codex",
                        context = ContextView(usedTokens = 90_000uL, nearFull = false, percent = 45uL, windowTokens = 200_000uL),
                    ),
                    onChange = { changes += it },
                    onDismiss = {},
                    onSelectCommand = { selectedCommands += it },
                )
            }
        }

        composeRule.onNodeWithTag(AskReviewTags.chatSettingsModel("sonnet")).performScrollTo().performClick()
        assertEquals(SettingChange.Model("sonnet"), changes.last())

        composeRule.onNodeWithTag(AskReviewTags.chatSettingsEffort("low")).performScrollTo().performClick()
        assertEquals(SettingChange.Effort("low"), changes.last())

        composeRule.onNodeWithTag(AskReviewTags.chatSettingsPermission("auto")).performScrollTo().performClick()
        assertEquals(SettingChange.Permission("auto"), changes.last())

        composeRule.onNodeWithTag(AskReviewTags.chatSettingsMode("plan")).performScrollTo().performClick()
        assertEquals(SettingChange.Mode("plan"), changes.last())

        composeRule.onNodeWithTag(AskReviewTags.CHAT_SETTINGS_CONTEXT).performScrollTo().assertIsDisplayed()

        composeRule.onNodeWithTag(AskReviewTags.chatSettingsCommand("compact")).performScrollTo().performClick()
        assertEquals("compact", selectedCommands.last().name)
    }

    @Test
    fun settingsNoPickChangesShowTheirCurrentValuesOnly() {
        val changes = mutableListOf<SettingChange>()
        val settings = SettingsView(
            models = listOf(
                ModelChoice("sonnet", "Sonnet 4", "", emptyList(), current = true, unlisted = false),
            ),
            efforts = listOf(
                EffortChoice("medium", current = true, default = true, unlisted = false),
            ),
            permissions = listOf(
                PermissionChoice("default", "Ask before editing", custom = false, current = true, unlisted = false, normal = true, neverAsks = false, settable = false),
            ),
            modes = emptyList(),
            changeable = Changeability(model = false, effort = false, permission = false, mode = false),
            commands = emptyList(),
        )

        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ChatSettingsSheetContent(
                    state = ChatSettingsState(settings = settings, provider = "Claude"),
                    onChange = { changes += it },
                    onDismiss = {},
                )
            }
        }

        composeRule.onNodeWithTag(AskReviewTags.chatSettingsModel("sonnet")).assertIsDisplayed().performClick()
        composeRule.onNodeWithTag(AskReviewTags.chatSettingsEffort("medium")).assertIsDisplayed()
        composeRule.onNodeWithText("Ask before editing").assertIsDisplayed()
        assertTrue("a value no pick changes takes no pick: $changes", changes.isEmpty())
    }
}
