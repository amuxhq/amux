package sh.amux.features

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import java.time.Instant
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.uiview.CardState
import sh.amux.uistate.Composer
import sh.amux.uiview.ComposerView
import sh.amux.wire.Filing
import sh.amux.uistate.PhaseView
import sh.amux.words.ChatWords

/**
 * Everything that stands under the transcript: a held settle, Claude's own
 * view switched away, and a notice of something that did not happen, then
 * either the open ask in the composer's place or the composer with its dock.
 *
 * The first three stay while an ask is docked, since they are exactly what
 * a person acting on the ask needs to see. The ask takes what height is
 * left under them; past it the ask's content scrolls over its pinned
 * buttons.
 */
@Composable
internal fun ChatBottomDock(
    state: ChatScreenState,
    callbacks: ChatScreenCallbacks,
    clock: ElapsedClock,
    onOpenSettings: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val activeAsk = state.ask
    val frame = state.frame

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = Space.m, end = Space.m, top = Space.xs, bottom = Space.s + Space.xxs),
        verticalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        if (state.subject.closeHeld) {
            HeldStopBanner(
                host = state.subject.host,
                onCancelStop = callbacks.onCancelSettle,
            )
        }

        val notice = state.notice
        if (!notice.isNullOrEmpty()) {
            // Every notice is something that did not happen, so it reads in
            // the failure ink rather than the accent kept for asks.
            Text(
                text = notice,
                style = AmuxTheme.typography.detail,
                color = colors.removed,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 6.dp)
                    .testTag(ChatComposerTags.NOTICE),
            )
        }

        if (activeAsk != null && activeAsk.state !is CardState.Dismissed) {
            AskCardView(
                card = activeAsk,
                onAction = callbacks.onAskAction,
                keptDraft = state.keptAskDraft,
                onDraftChange = { draft -> callbacks.onAskDraftChange(activeAsk.key, draft) },
                reducer = callbacks.askReducer ?: LocalAskReducer.current,
                onInterrupt = callbacks.onInterrupt,
                onCopyCode = callbacks.onCopyCode,
            )
            return@Column
        }

        if (activeAsk != null) {
            AskCardView(
                card = activeAsk,
                onAction = callbacks.onAskAction,
                keptDraft = state.keptAskDraft,
                onDraftChange = { draft -> callbacks.onAskDraftChange(activeAsk.key, draft) },
                reducer = callbacks.askReducer ?: LocalAskReducer.current,
                onInterrupt = callbacks.onInterrupt,
                onCopyCode = callbacks.onCopyCode,
            )
        }

        // The clock is read only while a limit is reached, the one time the
        // placeholder counts down; otherwise a tick leaves the dock alone.
        val usage = state.overview?.usageNearLimit
        val usageLimitMessage = if (usage != null && usage.blocked) {
            ChatWords.limitReached(usage, now = Instant.ofEpochMilli(clock.nowMs()))
        } else {
            null
        }

        val composerView = frame?.composer ?: ComposerView(
            mode = Composer.Send,
            activity = null,
        )

        ChatComposer(
            state = ChatComposerState(
                composer = composerView,
                message = state.message,
                draftEdits = state.draftEdits,
                images = state.draftImages,
                replied = state.replied,
                host = state.subject.host,
                reach = state.subject.reach,
                connecting = state.subject.connecting,
                phase = frame?.phase ?: PhaseView.Idle,
                provider = frame?.provider?.name,
                providerId = frame?.provider?.provider,
                settled = state.subject.filing == Filing.CLOSED,
                canSend = state.canSend,
                canResume = state.canResume,
                activitySubject = state.activitySubject,
                liveSubagents = state.liveSubagents,
                signIn = frame?.signIn,
                queued = frame?.queue.orEmpty(),
                underway = state.landingInQueue,
                refused = frame?.refused.orEmpty(),
                slashMatches = state.slashMatches,
                uploadingCount = state.uploadingCount,
                reviewChip = state.reviewChip,
                controls = frame?.controls,
                context = frame?.context,
                settingsAvailable = state.settings != null,
                usageLimitMessage = usageLimitMessage,
                dictationEnabled = state.dictationEnabled,
                dictationActive = state.dictationActive,
                dictationSentence = state.dictationSentence,
                dictationDenied = state.dictationDenied,
            ),
            callbacks = ChatComposerCallbacks(
                onDraftChange = callbacks.onDraftChange,
                pastesAsAttachment = callbacks.pastesAsAttachment,
                onSend = callbacks.onSend,
                onResume = callbacks.onResume,
                onInterrupt = callbacks.onInterrupt,
                onAttach = callbacks.onAttach,
                onOpenReview = callbacks.onOpenReview,
                onDiscardReviewDrafts = callbacks.onDiscardReviewDrafts,
                onPickCommand = callbacks.onPickCommand,
                onSendNow = callbacks.onSendNow,
                onWithdraw = callbacks.onWithdraw,
                onResend = callbacks.onResend,
                onDiscard = callbacks.onDiscard,
                onDismissRefused = callbacks.onDismissRefused,
                onStopNative = callbacks.onStopJob,
                onOpenSettings = onOpenSettings,
                onToggleDictation = callbacks.onToggleDictation,
                onOpenDictationSettings = callbacks.onOpenDictationSettings,
            ),
        )
    }
}
