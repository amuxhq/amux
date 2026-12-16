package sh.amux.android

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.unit.Density
import com.github.takahirom.roborazzi.ExperimentalRoborazziApi
import com.github.takahirom.roborazzi.RoborazziOptions
import com.github.takahirom.roborazzi.RoborazziTaskType
import com.github.takahirom.roborazzi.captureRoboImage
import java.io.File
import kotlinx.serialization.Serializable
import kotlinx.serialization.decodeFromString
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.testsupport.Stories
import sh.amux.testsupport.Story
import sh.amux.testsupport.StoryGeometry

/**
 * Headless JVM Robolectric + Roborazzi renderer for all registered [Stories].
 *
 * Gated behind `-Damux.storybook.capture=true` so ordinary `just android unit`
 * stays fast, while `just android storybook [filter]` renders Light and Dark
 * PNGs at Pixel 9 portrait viewport (412x915dp) into `target/android/storybook/png/`
 * (a story with a height of its own at that height, in a window tall enough),
 * and beside each the story's geometry report in `geometry/`: where its pieces
 * sit and the alignment near-misses among them ([StoryGeometry]). The report
 * is for reading; nothing in it fails the run.
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class StorybookCaptureTest {
    private companion object {
        /** The window a tall story is drawn in: room for the tallest. */
        const val TALL_WINDOW_DP = 6000

        const val TALL_STORY = "storybook.tall"
    }

    @get:Rule
    val composeRule = createComposeRule()

    @Serializable
    private data class CapturedStory(
        val id: String,
        val area: String,
        val title: String,
        val description: String,
        val fontScale: Float,
        val lightPng: String,
        val darkPng: String,
        val lightGeometry: String? = null,
        val darkGeometry: String? = null,
    )

    @Serializable
    private data class StorybookManifest(
        val stories: List<CapturedStory>,
    )

    private data class RenderSlot(
        val story: Story,
        val appearance: Appearance,
    )

    /** Every matching story a phone's screen holds, drawn on one. */
    @Test
    fun renderRegisteredStories() {
        render(tall = false)
    }

    /**
     * Every matching story drawn past the phone's screen ([Story.height]),
     * in a window tall enough for any of them, pictured at its own height.
     */
    @Test
    @Config(sdk = [34], qualifiers = "w412dp-h${TALL_WINDOW_DP}dp-xxhdpi")
    fun renderTallStories() {
        render(tall = true)
    }

    @OptIn(ExperimentalRoborazziApi::class)
    private fun render(tall: Boolean) {
        assumeTrue(
            "Pass -Damux.storybook.capture=true (via `just android storybook`) to render PNGs",
            System.getProperty("amux.storybook.capture") == "true",
        )

        val filter = System.getProperty("amux.storybook.filter")
        val matching = Stories.matching(filter)
        assertTrue("No stories matched filter '$filter'", matching.isNotEmpty())
        val selected = matching.filter { (it.height != null) == tall }
        assumeTrue("No ${if (tall) "tall" else "screen-sized"} stories matched filter '$filter'", selected.isNotEmpty())
        for (story in selected) {
            val height = story.height ?: continue
            assertTrue(
                "${story.id} is drawn ${height.value} dp tall, past the ${TALL_WINDOW_DP} dp window",
                height.value <= TALL_WINDOW_DP,
            )
        }

        val outRoot = System.getProperty("amux.storybook.out")
            ?.takeIf { it.isNotBlank() }
            ?.let(::File)
            ?: File("../../../target/android/storybook").canonicalFile
        val pngDir = File(outRoot, "png").apply { mkdirs() }
        val geometryDir = File(outRoot, "geometry").apply { mkdirs() }
        val json = Json { prettyPrint = true }

        var activeSlot by mutableStateOf<RenderSlot?>(null)

        composeRule.setContent {
            val slot = activeSlot
            if (slot != null) {
                val baseDensity = LocalDensity.current
                val scaledDensity = Density(
                    density = baseDensity.density,
                    fontScale = baseDensity.fontScale * slot.story.fontScale,
                )
                key(slot.story.id, slot.appearance) {
                    CompositionLocalProvider(LocalDensity provides scaledDensity) {
                        AmuxTheme(
                            appearance = slot.appearance,
                            photographed = true,
                        ) {
                            val height = slot.story.height
                            Box(
                                modifier = if (height == null) {
                                    Modifier.fillMaxSize()
                                } else {
                                    Modifier.fillMaxWidth().height(height).testTag(TALL_STORY)
                                },
                            ) {
                                slot.story.content()
                            }
                        }
                    }
                }
            }
        }

        val options = RoborazziOptions(taskType = RoborazziTaskType.Record)
        val manifestEntries = mutableListOf<CapturedStory>()

        for (story in selected) {
            val geometry = mutableMapOf<Appearance, String>()
            for (appearance in listOf(Appearance.Light, Appearance.Dark)) {
                activeSlot = RenderSlot(story = story, appearance = appearance)
                composeRule.waitForIdle()
                for (tag in story.taps) {
                    composeRule.onNodeWithTag(tag, useUnmergedTree = true).performClick()
                    composeRule.waitForIdle()
                }
                story.typed?.let { (field, words) ->
                    composeRule.onNodeWithTag(field, useUnmergedTree = true).performTextInput(words)
                    composeRule.waitForIdle()
                }
                val fileName = "${story.id}.${appearance.wireName}.png"
                val targetFile = File(pngDir, fileName)
                val pictured = if (story.height == null) {
                    composeRule.onAllNodes(isRoot()).onLast()
                } else {
                    composeRule.onNodeWithTag(TALL_STORY)
                }
                pictured.captureRoboImage(
                    filePath = targetFile.absolutePath,
                    roborazziOptions = options,
                )
                assertTrue(
                    "Expected non-empty storybook PNG at ${targetFile.absolutePath}",
                    targetFile.isFile && targetFile.length() > 0L,
                )
                writeGeometry(story, appearance, File(geometryDir, "${story.id}.${appearance.wireName}.json"), json)
                    ?.let { geometry[appearance] = "geometry/${it.name}" }
            }
            manifestEntries += CapturedStory(
                id = story.id,
                area = story.area,
                title = story.title,
                description = story.description,
                fontScale = story.fontScale,
                lightPng = "png/${story.id}.light.png",
                darkPng = "png/${story.id}.dark.png",
                lightGeometry = geometry[Appearance.Light],
                darkGeometry = geometry[Appearance.Dark],
            )
        }

        // The two tests share one manifest, each adding the stories it drew
        // to what the other already wrote.
        val manifest = File(outRoot, "manifest.json")
        val earlier = manifest.takeIf { it.isFile }
            ?.let { json.decodeFromString<StorybookManifest>(it.readText(Charsets.UTF_8)).stories }
            .orEmpty()
        val drawn = manifestEntries.map { it.id }.toSet()
        manifest.writeText(
            json.encodeToString(StorybookManifest(stories = earlier.filterNot { it.id in drawn } + manifestEntries)),
            Charsets.UTF_8,
        )
    }

    /**
     * Writes the drawn story's geometry report, or nothing when it cannot be
     * read: the report is an aid to reading the pictures, never a gate.
     */
    private fun writeGeometry(story: Story, appearance: Appearance, file: File, json: Json): File? = runCatching {
        val root = composeRule.onAllNodes(isRoot(), useUnmergedTree = true).fetchSemanticsNodes().last()
        val density = composeRule.density.density
        val elements = StoryGeometry.read(root, density, root.size.width.toFloat(), root.size.height.toFloat())
        val report = StoryGeometry.report(
            storyId = story.id,
            appearance = appearance.wireName,
            viewportWidthDp = root.size.width / density,
            viewportHeightDp = root.size.height / density,
            elements = elements,
            flags = StoryGeometry.flags(elements),
        )
        file.writeText(json.encodeToString(JsonObject.serializer(), report), Charsets.UTF_8)
        file
    }.onFailure { System.err.println("storybook: no geometry for ${story.id} (${appearance.wireName}): $it") }.getOrNull()
}
