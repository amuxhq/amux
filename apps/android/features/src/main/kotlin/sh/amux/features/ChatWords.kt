package sh.amux.features

import sh.amux.uiformat.AttachmentView
import sh.amux.appcore.SettleCuts
import sh.amux.appcore.SettleWarning
import java.util.Locale

/** What the app itself says of a chat: its chips, and what it asks before something is cut short or deleted. */
internal object ChatWords {
    data class ChipParts(
        val name: String,
        val detail: String,
    )

    enum class AttachmentKind {
        Image,
        Video,
        File,
        Text,
        Review,
        Page,
        Terminal,
        Empty,
    }

    /** `"12 KB"`, `"3.4 MB"`, `"900 B"`. */
    fun bytes(size: Long): String = when {
        size < 1_024L -> "$size B"
        size < 1_048_576L -> "${size / 1_024L} KB"
        else -> String.format(Locale.US, "%.1f MB", size.toDouble() / 1_048_576.0)
    }

    /** An attachment as its chip names it, from the reference alone. */
    private val PASTED_NAME = Regex("^pasted-\\d+$")

    fun chip(view: AttachmentView): String {
        val (name, detail) = chipParts(view)
        return if (detail.isEmpty()) name else "$name · $detail"
    }

    /**
     * A chip's name and what it measures, apart: at a large text size the
     * name wraps and the size goes under it, and neither cuts the other.
     */
    fun chipParts(view: AttachmentView): ChipParts = when (view) {
        is AttachmentView.Image -> ChipParts(view.v1.name, bytes(view.v1.size.toLong()))
        is AttachmentView.Video -> ChipParts(view.v1.name, bytes(view.v1.size.toLong()))
        is AttachmentView.File -> ChipParts(view.v1.name, bytes(view.v1.size.toLong()))
        is AttachmentView.Text -> {
            val label = if (view.name.isEmpty() || PASTED_NAME.matches(view.name)) PASTED_TEXT else view.name
            ChipParts(label, if (view.lines == 1u) "1 line" else "${view.lines} lines")
        }
        is AttachmentView.SentReview ->
            ChipParts("Review", if (view.comments == 1u) "1 comment" else "${view.comments} comments")
        is AttachmentView.Page ->
            ChipParts(view.title, if (view.comments == 1u) "1 comment" else "${view.comments} comments")
        is AttachmentView.Terminal -> {
            val card = view.v1
            if (card.command.isEmpty()) {
                ChipParts(card.name, card.file?.let { bytes(it.size.toLong()) } ?: lines(lineCount(card.text.orEmpty())))
            } else {
                val failed = card.exitCode?.takeIf { it != 0 }
                ChipParts("$ " + card.command.lineSequence().first(), failed?.let { "exit $it" }.orEmpty())
            }
        }
        AttachmentView.Empty -> ChipParts("Attachment", "")
    }

    fun chipKind(view: AttachmentView): AttachmentKind = when (view) {
        is AttachmentView.Image -> AttachmentKind.Image
        is AttachmentView.Video -> AttachmentKind.Video
        is AttachmentView.File -> AttachmentKind.File
        is AttachmentView.Text -> AttachmentKind.Text
        is AttachmentView.SentReview -> AttachmentKind.Review
        is AttachmentView.Page -> AttachmentKind.Page
        is AttachmentView.Terminal -> AttachmentKind.Terminal
        AttachmentView.Empty -> AttachmentKind.Empty
    }

    fun firstLine(text: String): String {
        val newline = text.indexOf('\n')
        return if (newline < 0) text else text.substring(0, newline)
    }

    /** `"1 line"`, `"12 lines"`. */
    fun lines(count: Int): String = if (count == 1) "1 line" else "$count lines"

    /** Lines as the chat counts them: a last line break ends a line rather than starting one. */
    private fun lineCount(text: String): Int = text.split('\n').let { if (it.last().isEmpty()) it.size - 1 else it.size }

    /** The chip's ✕ asks this before the drafts go. */
    fun discardDrafts(count: Int): String =
        if (count == 1) "Discard 1 draft?" else "Discard $count drafts?"

    const val DISCARD_DRAFTS_DETAIL: String = "Comments not yet sent are deleted. Sent comments stay."

    const val START_OVER_QUESTION: String = "Start the review over?"

    const val START_OVER_DETAIL: String =
        "Every comment on it is deleted, sent or not, and the next look is a first look. The chat keeps what was sent."

    const val DELETE_COMMENT_QUESTION: String = "Delete this comment?"

    const val DELETE_COMMENT_DETAIL: String = "This can’t be undone."

    /**
     * What settling an agent cuts short, in whole sentences.
     */
    fun closeCuts(name: String, warning: SettleWarning): String? =
        warning.cutsSummary?.let { closeCuts(name = name, cuts = it) }

    /** Formats one [SettleCuts] combination as a whole sentence. */
    fun closeCuts(name: String, cuts: SettleCuts): String = when (cuts) {
        SettleCuts.Working -> "$name is working."
        is SettleCuts.WorkingAndJobs ->
            if (cuts.jobs == 1u) {
                "$name is working and has 1 background job."
            } else {
                "$name is working and has ${cuts.jobs} background jobs."
            }
        is SettleCuts.WorkingAndSubagents ->
            if (cuts.subagents == 1u) {
                "$name is working and has 1 subagent."
            } else {
                "$name is working and has ${cuts.subagents} subagents."
            }
        is SettleCuts.WorkingAndBoth -> when {
            cuts.jobs == 1u && cuts.subagents == 1u ->
                "$name is working and has 1 background job and 1 subagent."
            cuts.jobs == 1u ->
                "$name is working and has 1 background job and ${cuts.subagents} subagents."
            cuts.subagents == 1u ->
                "$name is working and has ${cuts.jobs} background jobs and 1 subagent."
            else ->
                "$name is working and has ${cuts.jobs} background jobs and ${cuts.subagents} subagents."
        }
        SettleCuts.NeedsYou -> "$name needs you mid-turn."
        is SettleCuts.NeedsYouAndJobs ->
            if (cuts.jobs == 1u) {
                "$name needs you mid-turn and has 1 background job."
            } else {
                "$name needs you mid-turn and has ${cuts.jobs} background jobs."
            }
        is SettleCuts.NeedsYouAndSubagents ->
            if (cuts.subagents == 1u) {
                "$name needs you mid-turn and has 1 subagent."
            } else {
                "$name needs you mid-turn and has ${cuts.subagents} subagents."
            }
        is SettleCuts.NeedsYouAndBoth -> when {
            cuts.jobs == 1u && cuts.subagents == 1u ->
                "$name needs you mid-turn and has 1 background job and 1 subagent."
            cuts.jobs == 1u ->
                "$name needs you mid-turn and has 1 background job and ${cuts.subagents} subagents."
            cuts.subagents == 1u ->
                "$name needs you mid-turn and has ${cuts.jobs} background jobs and 1 subagent."
            else ->
                "$name needs you mid-turn and has ${cuts.jobs} background jobs and ${cuts.subagents} subagents."
        }
        is SettleCuts.Jobs ->
            if (cuts.jobs == 1u) {
                "$name has 1 background job."
            } else {
                "$name has ${cuts.jobs} background jobs."
            }
        is SettleCuts.Subagents ->
            if (cuts.subagents == 1u) {
                "$name has 1 subagent."
            } else {
                "$name has ${cuts.subagents} subagents."
            }
        is SettleCuts.JobsAndSubagents -> when {
            cuts.jobs == 1u && cuts.subagents == 1u ->
                "$name has 1 background job and 1 subagent."
            cuts.jobs == 1u ->
                "$name has 1 background job and ${cuts.subagents} subagents."
            cuts.subagents == 1u ->
                "$name has ${cuts.jobs} background jobs and 1 subagent."
            else ->
                "$name has ${cuts.jobs} background jobs and ${cuts.subagents} subagents."
        }
    }

    /** A file's counts with a zero side left out: `"+20"`, `"−12"`, `"+25 −8"`. */
    fun counts(added: Int, removed: Int): String =
        listOfNotNull(
            if (added > 0) "+$added" else null,
            if (removed > 0) "\u2212$removed" else null,
        ).joinToString(" ")

    /** The question that stops a job, by the words it runs. */
    fun stopJob(command: String): String = "Stop ${firstLine(command)}?"

    /** What stopping a subagent from its own chat leaves alone. */
    const val STOP_SUBAGENT_LEAVES: String = "The agent that started it carries on without it."

    private const val PASTED_TEXT: String = "Pasted text"
}
