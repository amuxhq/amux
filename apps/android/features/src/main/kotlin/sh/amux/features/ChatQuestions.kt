package sh.amux.features

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import sh.amux.appcore.Offer
import sh.amux.appcore.ReviewQuestion
import sh.amux.core.mirror.ChatMirror
import sh.amux.design.AmuxTheme

/** What is asked over the whole of a chat before it is done. */
@Composable
internal fun ChatQuestions(chat: ChatMirror, press: (Offer) -> Unit) {
    // Whether to stop the subagent this chat is of. A job of the agent's
    // is asked about on the card, under its row.
    chat.card.value?.stopping?.takeIf { it.job == null }?.let { question ->
        ReviewConfirm(
            question = ChatWords.stopJob(chat.agent.value.name),
            detail = ChatWords.STOP_SUBAGENT_LEAVES,
            confirm = stringResource(R.string.chat_composer_native_stop),
            onConfirm = { press(question.stop) },
            onDismiss = { press(question.keep) },
        )
    }
    // The review's drafts are discarded from the composer's chip too,
    // and the review asks first.
    (chat.review.value?.question as? ReviewQuestion.Discard)?.let { question ->
        ReviewConfirm(
            question = ChatWords.discardDrafts(question.comments.toInt()),
            detail = ChatWords.DISCARD_DRAFTS_DETAIL,
            confirm = stringResource(R.string.review_discard_drafts),
            onConfirm = { press(question.confirm) },
            onDismiss = { press(question.cancel) },
        )
    }
}

/** A question the review asks before it deletes comments, which cannot be had back. */
sealed interface ReviewAsking {
    /** The comments not sent yet. */
    data class Discard(val comments: Int) : ReviewAsking

    /** The whole review, sent comments too. */
    data object StartOver : ReviewAsking

    /** One comment. */
    data object Delete : ReviewAsking
}

/** What the review asks before it deletes comments. */
@Composable
internal fun ReviewAsked(asking: ReviewAsking, answer: (Boolean) -> Unit) {
    when (asking) {
        is ReviewAsking.Discard -> ReviewConfirm(
            question = ChatWords.discardDrafts(asking.comments),
            detail = ChatWords.DISCARD_DRAFTS_DETAIL,
            confirm = stringResource(R.string.review_discard_drafts),
            onConfirm = { answer(true) },
            onDismiss = { answer(false) },
        )
        ReviewAsking.StartOver -> ReviewConfirm(
            question = ChatWords.START_OVER_QUESTION,
            detail = ChatWords.START_OVER_DETAIL,
            confirm = stringResource(R.string.review_start_over),
            onConfirm = { answer(true) },
            onDismiss = { answer(false) },
        )
        ReviewAsking.Delete -> ReviewConfirm(
            question = ChatWords.DELETE_COMMENT_QUESTION,
            detail = ChatWords.DELETE_COMMENT_DETAIL,
            confirm = stringResource(R.string.review_delete),
            onConfirm = { answer(true) },
            onDismiss = { answer(false) },
        )
    }
}

@Composable
internal fun ReviewConfirm(
    question: String,
    detail: String,
    confirm: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = AmuxTheme.colors
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.raised,
        titleContentColor = colors.ink,
        textContentColor = colors.inkMuted,
        title = { Text(text = question, style = AmuxTheme.typography.bodyEmphasis) },
        text = { Text(text = detail, style = AmuxTheme.typography.detail, color = colors.inkMuted) },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(text = confirm, style = AmuxTheme.typography.bodyEmphasis, color = colors.removed)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(
                    text = stringResource(R.string.action_cancel),
                    style = AmuxTheme.typography.body,
                    color = colors.inkMuted,
                )
            }
        },
    )
}
