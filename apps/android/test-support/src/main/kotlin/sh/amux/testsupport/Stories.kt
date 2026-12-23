package sh.amux.testsupport

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import java.io.ByteArrayOutputStream
import sh.amux.features.StoreFailureScreen
import sh.amux.shell.PhoneLocal
import sh.amux.shell.PhoneShell

/**
 * One named storybook screen rendered by both headless Roborazzi captures
 * (`just android storybook`) and the debug-only `StorybookActivity`.
 *
 * [taps] are test tags tapped in order once the story is drawn and before it
 * is pictured, and [typed] is words then put in a field, by its tag; the
 * interactive storybook leaves them to the person.
 *
 * A story with a [height] is drawn that tall, past the phone's own screen, so
 * its picture shows all of it.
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
 * Every phone story is drawn through [PhoneShell] from the screen state
 * produced by the shared Rust core (`crates/phone-stories`) via [PhoneScreens],
 * leaving only the pre-core native recovery view (`store.failure`) hand-built.
 */
object Stories {
    /**
     * Android's largest text size. Large-text stories draw at it, as iOS's
     * draw at an accessibility size.
     */
    const val LARGEST_FONT_SCALE: Float = 2.0f

    /**
     * Stories listed under `"clients": [..., "phone", ...]` in `tests/stories.json`
     * that Android does not draw, along with why.
     */
    val IOS_ONLY_STORIES: Map<String, String> = mapOf(
        "hosts.network-refused" to "Android asks no permission to look on the network; a phone that cannot look says so on the first run (fleet.first-run-refused).",
    )

    val all: List<Story> = listOf(
        // --- Fleet ---------------------------------------------------------
        phoneStory(
            id = "fleet.busy",
            area = "Fleet",
            title = "Busy fleet",
            description = "A day's agents across machines, one away: needs you, working, idle, a family, and settled.",
        ),
        phoneStory(
            id = "fleet.subagents",
            area = "Fleet",
            title = "Expanded subagent family",
            description = "A family opened to its Claude subagents, listed under their parent by the titles Claude gave them, one waiting on you.",
        ),
        phoneStory(
            id = "fleet.signed-out",
            area = "Fleet",
            title = "Busy fleet (signed out)",
            description = "Busy agent list on a phone with no account signed in.",
        ),
        phoneStory(
            id = "fleet.settled",
            area = "Fleet",
            title = "Settled agents",
            description = "The busy fleet's settled agents on a page of their own, with the way back.",
        ),
        phoneStory(
            id = "fleet.unsent",
            area = "Fleet",
            title = "Unsent messages",
            description = "Messages begun to three agents and never sent: the two at rest carry the mark, the one that failed says so.",
        ),
        phoneStory(
            id = "fleet.no-agents",
            area = "Fleet",
            title = "No agents yet",
            description = "Paired with a device that has no agents running yet.",
        ),
        phoneStory(
            id = "fleet.first-run",
            area = "Fleet",
            title = "First run (device found)",
            description = "No devices paired yet, with one nearby device discovered on the network.",
        ),
        phoneStory(
            id = "fleet.first-run-looking",
            area = "Fleet",
            title = "First run (looking)",
            description = "Nothing paired and nothing found yet: still looking, and how to pair by scanning a code instead.",
        ),
        phoneStory(
            id = "fleet.first-run-refused",
            area = "Fleet",
            title = "First run (can't see this network)",
            description = "Nothing paired on a phone with no local network: it says it cannot look, and how to put that right.",
        ),
        phoneStory(
            id = "fleet.first-run-signed-out",
            area = "Fleet",
            title = "First run (signed out)",
            description = "Nothing paired on a phone with no account, offering Sign In below pairing.",
        ),
        phoneStory(
            id = "fleet.first-run-on-the-account-free",
            area = "Fleet",
            title = "First run (relayed device on free plan)",
            description = "Nothing paired on the free plan, with a device on the account reachable only through the relay.",
        ),
        phoneStory(
            id = "fleet.filter",
            area = "Fleet",
            title = "Filtered fleet",
            description = "Search bar expanded and list narrowed to matching agents.",
        ),
        phoneStory(
            id = "fleet.no-matches",
            area = "Fleet",
            title = "No matching agents",
            description = "Search narrowed to zero matches with Clear action.",
        ),
        phoneStory(
            id = "fleet.large-text",
            area = "Fleet",
            title = "Busy fleet (large text)",
            description = "Busy agent list at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE,
        ),

        // --- Devices -------------------------------------------------------
        phoneStory(
            id = "hosts.list",
            area = "Devices",
            title = "Devices list",
            description = "Every paired machine, each saying how it is reached, one away, with one found nearby and not paired.",
        ),
        phoneStory(
            id = "hosts.ignored",
            area = "Devices",
            title = "Ignored devices",
            description = "The ignored devices at the foot of the list, each with a way back.",
        ),
        phoneStory(
            id = "hosts.unpaired",
            area = "Devices",
            title = "Unpaired devices",
            description = "Devices this one cannot talk to yet or any more.",
        ),
        phoneStory(
            id = "hosts.empty",
            area = "Devices",
            title = "No devices",
            description = "Devices with no other machine paired or found.",
        ),
        phoneStory(
            id = "hosts.on-the-account-free",
            area = "Devices",
            title = "Relayed device on free plan",
            description = "Devices on the free plan with a machine on the account only the relay reaches.",
        ),
        phoneStory(
            id = "hosts.large-text",
            area = "Devices",
            title = "Devices (large text)",
            description = "Devices list at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE,
        ),
        phoneStory(
            id = "host.page",
            area = "Devices",
            title = "Device page",
            description = "One machine's page: how it is reached, what it runs, its addresses and key.",
        ),

        // --- Pairing -------------------------------------------------------
        phoneStory(
            id = "pair.connecting",
            area = "Pairing",
            title = "Pairing (connecting)",
            description = "Pair was pressed, and the number is on its way.",
        ),
        phoneStory(
            id = "pair.compare",
            area = "Pairing",
            title = "Pairing (compare number)",
            description = "The number both devices show, to say whether they match.",
        ),
        phoneStory(
            id = "pair.waiting",
            area = "Pairing",
            title = "Pairing (waiting)",
            description = "This person said they match, and the other device has not been answered yet.",
        ),
        phoneStory(
            id = "pair.paired",
            area = "Pairing",
            title = "Pairing (paired)",
            description = "The pairing done.",
        ),
        phoneStory(
            id = "pair.nobody",
            area = "Pairing",
            title = "Pairing (nobody answered)",
            description = "The number came and went with nobody at the other device.",
        ),
        phoneStory(
            id = "pair.unreachable",
            area = "Pairing",
            title = "Pairing (unreachable)",
            description = "A device that does not answer, with its code as the way round.",
        ),
        phoneStory(
            id = "pair.already-paired",
            area = "Pairing",
            title = "Pairing (already paired)",
            description = "A device that still holds this phone under another key.",
        ),
        phoneStory(
            id = "pair.needs-pro",
            area = "Pairing",
            title = "Pairing (needs Pro)",
            description = "A machine only the relay can carry, on the free plan.",
        ),
        phoneStory(
            id = "pair.scanned",
            area = "Pairing",
            title = "Pairing (scanned code)",
            description = "A scanned code, which proved the device: Pair, with no number to compare.",
        ),
        phoneStory(
            id = "pair.scanned-unreachable",
            area = "Pairing",
            title = "Pairing (scanned, unreachable)",
            description = "A scanned code whose device does not answer: why, and pairing through the account.",
        ),
        phoneStory(
            id = "pair.scanned-used",
            area = "Pairing",
            title = "Pairing (scanned, used)",
            description = "A scanned code that was used already or is no longer shown.",
        ),
        phoneStory(
            id = "pair.needs-account",
            area = "Pairing",
            title = "Pairing (needs account)",
            description = "A code for a machine only the relay can reach, on a phone with no account.",
        ),

        // --- Usage ---------------------------------------------------------
        phoneStory(
            id = "usage.overview",
            area = "Usage",
            title = "Usage overview",
            description = "What is left of each provider account, one nearly out, and what the agents used this week.",
        ),
        phoneStory(
            id = "usage.account",
            area = "Usage",
            title = "Usage account",
            description = "One account nearly out: its windows and their pace, resets to redeem, and what its agents used.",
        ),
        phoneStory(
            id = "usage.today",
            area = "Usage",
            title = "Usage today",
            description = "Accounts well within their limits, and today's use by the hour.",
        ),
        phoneStory(
            id = "usage.no-limits",
            area = "Usage",
            title = "Usage (no limits)",
            description = "Accounts paid by use, which have no limits to show.",
        ),
        phoneStory(
            id = "usage.blocked",
            area = "Usage",
            title = "Usage (blocked)",
            description = "An account used up until its window resets.",
        ),

        // --- New Agent -----------------------------------------------------
        phoneStory(
            id = "new-agent.claude",
            area = "New Agent",
            title = "New Claude agent",
            description = "Starting a Claude agent: device, folder, name, model, effort, and permission.",
        ),
        phoneStory(
            id = "new-agent.browsing",
            area = "New Agent",
            title = "New Agent folder",
            description = "Choosing the folder a new agent starts in: repositories kept, recent folders, and a typed path.",
        ),
        phoneStory(
            id = "new-agent.large-text",
            area = "New Agent",
            title = "New Agent (large text)",
            description = "New Agent form at Android's largest text size with stacked values and sticky Start bar.",
            fontScale = LARGEST_FONT_SCALE,
        ),

        // --- Chat ----------------------------------------------------------
        phoneStory(
            id = "chat.loading",
            area = "Chat",
            title = "Loading conversation",
            description = "Opening conversation before initial transcript rows have arrived.",
        ),
        phoneStory(
            id = "chat.not-opened",
            area = "Chat",
            title = "Chat could not be opened",
            description = "Unavailable conversation screen explaining why the chat could not be opened.",
        ),
        phoneStory(
            id = "chat.working",
            area = "Chat",
            title = "Working turn",
            description = "A turn at work: what it has said so far and the step it is on.",
        ),
        phoneStory(
            id = "chat.conversation",
            area = "Chat",
            title = "Conversation",
            description = "A finished conversation of several turns: prompts, steps, replies and the composer.",
        ),
        phoneStory(
            id = "chat.asking",
            area = "Chat",
            title = "Agent asking",
            description = "A chat whose agent is asking: the ask stands in the composer's place.",
        ),
        phoneStory(
            id = "chat.subagents",
            area = "Chat",
            title = "Subagents group",
            description = "A parent whose turn started several subagents at once.",
        ),
        phoneStory(
            id = "chat.subagent",
            area = "Chat",
            title = "Provider subagent",
            description = "A subagent's own chat: its task, its steps and answer, and a read-only composer with Stop.",
        ),
        phoneStory(
            id = "chat.plan",
            area = "Chat",
            title = "Plan approval",
            description = "A plan the agent proposes, read whole, waiting to be approved.",
        ),
        phoneStory(
            id = "chat.queued",
            area = "Chat",
            title = "Queued prompts",
            description = "Prompts queued behind a turn still running.",
        ),
        phoneStory(
            id = "chat.away",
            area = "Chat",
            title = "Device away with kept draft",
            description = "A chat whose host is away, keeping the typed draft until the host returns.",
        ),
        phoneStory(
            id = "chat.exited",
            area = "Chat",
            title = "Exited agent",
            description = "A chat whose agent exited, ready to be resumed.",
        ),
        phoneStory(
            id = "chat.signed-out",
            area = "Chat",
            title = "Provider signed out",
            description = "The provider refused its sign-in: in the composer's place, how to sign in on its host.",
        ),
        phoneStory(
            id = "chat.overview",
            area = "Chat",
            title = "Overview",
            description = "The overview: where the agent works, what it changed, its task list, background jobs and tool servers.",
        ),
        phoneStory(
            id = "chat.overview-family",
            area = "Chat",
            title = "Overview with subagents",
            description = "The overview with the agents this one started.",
        ),
        phoneStory(
            id = "chat.overview-stop",
            area = "Chat",
            title = "Stop a background job",
            description = "Stopping one background job from the overview asks first and says the agent keeps running.",
        ),
        phoneStory(
            id = "chat.overview-quiet",
            area = "Chat",
            title = "Overview with nothing under way",
            description = "The overview of a chat with nothing under way and no changes.",
        ),
        phoneStory(
            id = "chat.settings",
            area = "Chat",
            title = "Chat settings sheet",
            description = "Changing the agent's model, effort or permission from its chat.",
        ),
        phoneStory(
            id = "chat.delete",
            area = "Chat",
            title = "Delete agent confirmation",
            description = "Deleting a settled agent from its chat.",
        ),
        phoneStory(
            id = "chat.rename",
            area = "Chat",
            title = "Rename agent",
            description = "Renaming the agent from its chat.",
        ),
        phoneStory(
            id = "chat.large-text",
            area = "Chat",
            title = "Chat (large text)",
            description = "A chat at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE,
        ),
        phoneStory(
            id = "ask.question-large-text",
            area = "Chat",
            title = "Question ask (large text)",
            description = "A question ask at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE,
        ),

        // --- Review --------------------------------------------------------
        phoneStory(
            id = "review.page",
            area = "Review",
            title = "Review page",
            description = "The review page over a diff of several files, with a comment written.",
        ),
        phoneStory(
            id = "review.since-last",
            area = "Review",
            title = "Since your last review",
            description = "The review page on Since your last review: earlier comments sent and a draft on a new line.",
        ),
        phoneStory(
            id = "review.drafts-stale",
            area = "Review",
            title = "Stale review drafts",
            description = "The review page held on its drafts' snapshot after the agent changed code, offering to refresh.",
        ),
        phoneStory(
            id = "review.empty",
            area = "Review",
            title = "Empty review",
            description = "The review page with nothing left to review.",
        ),
        phoneStory(
            id = "review.round",
            area = "Review",
            title = "Review round",
            description = "What a review sent into the chat opens: the round it closed with each comment on its lines.",
        ),

        // --- Tools ---------------------------------------------------------
        phoneStory(
            id = "files.folder",
            area = "Tools",
            title = "Agent folder",
            description = "Files in an agent's workspace.",
        ),
        phoneStory(
            id = "files.file",
            area = "Tools",
            title = "File viewer",
            description = "A file open from an agent's workspace.",
        ),
        phoneStory(
            id = "terminal.live",
            area = "Tools",
            title = "Live terminal",
            description = "A terminal open in an agent's workspace.",
        ),
        phoneStory(
            id = "browser.live",
            area = "Tools",
            title = "Preview browser",
            description = "A preview page open in an agent's workspace.",
        ),

        // --- Settings ------------------------------------------------------
        phoneStory(
            id = "settings.signed-in",
            area = "Settings",
            title = "Settings (signed in)",
            description = "The settings screen with an account signed in, this phone, and help.",
        ),
        phoneStory(
            id = "settings.signed-out",
            area = "Settings",
            title = "Settings (signed out)",
            description = "Settings on a phone with no account signed in.",
        ),
        phoneStory(
            id = "settings.paywall",
            area = "Settings",
            title = "Pro paywall",
            description = "Subscribing: the plans, the one chosen, and restoring a purchase.",
        ),
        phoneStory(
            id = "settings.delete",
            area = "Settings",
            title = "Delete account",
            description = "Asking before an account is deleted, with the address typed to confirm.",
        ),
        phoneStory(
            id = "settings.large-text",
            area = "Settings",
            title = "Settings (large text)",
            description = "Settings at Android's largest text size.",
            fontScale = LARGEST_FONT_SCALE,
        ),

        // --- Report --------------------------------------------------------
        phoneStory(
            id = "report.ready",
            area = "Report",
            title = "Report a problem",
            description = "Reporting a problem over a frozen copy of the screen, nothing written yet.",
        ),
        phoneStory(
            id = "report.sent",
            area = "Report",
            title = "Report sent",
            description = "A sent report and the reference to quote.",
        ),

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

    private fun phoneStory(
        id: String,
        area: String,
        title: String,
        description: String,
        fontScale: Float = 1.0f,
        height: Dp? = null,
    ): Story = Story(
        id = id,
        area = area,
        title = title,
        description = description,
        fontScale = fontScale,
        height = height,
    ) {
        val context = LocalContext.current
        val (mirror, held) = remember(id) {
            PhoneScreens.phone(id, context.assets) to PhoneScreens.held(id, context.assets)
        }
        val reportPicture = remember(id) {
            if (id.startsWith("report.")) sampleReportPngBytes() else null
        }
        PhoneShell(
            mirror = mirror,
            send = {},
            blob = held::blob,
            file = held::file,
            local = PhoneLocal(appVersion = "0.11.0"),
            picture = { reportPicture },
        )
    }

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
