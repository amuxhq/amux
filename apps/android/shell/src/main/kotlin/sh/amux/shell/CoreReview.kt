package sh.amux.shell

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.flow.first
import sh.amux.appcore.Act
import sh.amux.appcore.ChatId
import sh.amux.appcore.FilesAct
import sh.amux.appcore.FilesOf
import sh.amux.appcore.Offer
import sh.amux.appcore.ReviewAct
import sh.amux.appcore.ReviewPageView
import sh.amux.appcore.ReviewRoundView
import sh.amux.appcore.TextInstead
import sh.amux.appcore.Words
import sh.amux.core.mirror.ChatMirror
import sh.amux.features.ReviewAction
import sh.amux.features.ReviewPlaceholderScreen
import sh.amux.features.ReviewRoundContent
import sh.amux.features.ReviewScreen
import sh.amux.features.ReviewScreenState
import sh.amux.features.act
import sh.amux.features.notDone
import sh.amux.uiview.FileLink
import sh.amux.uiview.ReviewAnchor
import sh.amux.uiview.ReviewBanner
import sh.amux.uiview.ReviewPage
import sh.amux.uiview.ReviewRow
import sh.amux.uiview.ReviewRowOf
import sh.amux.uiview.SentReviewRef
import sh.amux.wire.ByteKey

/**
 * A chat's review on a page over it, as the core shows it: its rows, what
 * is picked and why the last thing came to nothing; or, in its place, a
 * round that was sent.
 */
@Composable
internal fun CoreReview(
    chat: ChatMirror,
    id: ChatId,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    back: () -> Unit,
) {
    val shown = chat.review.value
    // A fresh list each time the rows move: the screen indexes them by the
    // list it is given.
    val rows by remember(chat) { derivedStateOf { chat.reviewRows.toList() } }
    val round = shown?.round
    val page = shown?.page
    when {
        round != null -> CoreRound(round, rows, press, back)
        page != null -> CoreReviewPage(chat, id, page, rows, shown.trouble?.let { notDone(it.why) }, press, act, back)
        else -> ReviewPlaceholderScreen(failure = shown?.trouble?.let { notDone(it.why) }, onBack = back)
    }
}

@Composable
private fun CoreReviewPage(
    chat: ChatMirror,
    id: ChatId,
    view: ReviewPageView,
    rows: List<ReviewRow>,
    notice: String?,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    back: () -> Unit,
) {
    val review = { it: ReviewAct -> act(Act.Review(id, it)) }
    val loading = remember(rows) { rows.mapNotNull { (it.of as? ReviewRowOf.Loading)?.path }.distinct() }
    val picked = view.picked
    val selected = remember(rows, picked) {
        picked?.let { ends ->
            val first = rows.indexOfFirst { it.key == ends.first }
            val last = rows.indexOfFirst { it.key == ends.last }
            if (first < 0 || last < 0) null else first..last
        }
    }
    val state = ReviewScreenState(
        page = ReviewPage(
            header = view.header,
            banners = view.banners,
            rows = rows,
            empty = view.empty,
            toFetch = loading,
            opening = view.opening,
        ),
        selected = selected,
        anchor = selected?.takeIf { picked?.comment?.act != null }?.let { anchor(rows, it) },
        notice = notice,
    )
    // The screen writes a comment in its own sheet and hands over the words
    // once saved; the core is told to begin one, and the words go into it
    // when it has.
    var saving by remember { mutableStateOf<String?>(null) }
    val writing = view.writing
    LaunchedEffect(writing?.field?.rev, writing != null, saving) {
        val words = saving ?: return@LaunchedEffect
        val field = writing?.field ?: return@LaunchedEffect
        review(ReviewAct.Typed(Words(words, emptyList()), field.rev))
        review(ReviewAct.Save)
        saving = null
    }
    val search by rememberUpdatedState(view.search)
    ReviewScreen(
        state = state,
        onAction = { action ->
            when (action) {
                ReviewAction.Back -> back()
                ReviewAction.WriteMessage -> press(view.toMessage)
                ReviewAction.Refresh, ReviewAction.Reopen -> press(view.refresh)
                // The screen has asked already.
                ReviewAction.DiscardDrafts -> {
                    review(ReviewAct.AskDiscard)
                    review(ReviewAct.GoAhead)
                }
                ReviewAction.StartOver -> {
                    review(ReviewAct.AskStartOver)
                    review(ReviewAct.GoAhead)
                }
                is ReviewAction.Show -> review(ReviewAct.View(action.view))
                is ReviewAction.Fold -> review(ReviewAct.Fold(action.path, action.folded))
                is ReviewAction.MarkRead -> review(ReviewAct.Read(action.path, action.read))
                is ReviewAction.OnlyChanges -> review(ReviewAct.OnlyChanges(action.path))
                is ReviewAction.OpenFile -> {
                    val link = FileLink(action.path, action.line?.toUInt(), null)
                    act(Act.Files(FilesOf.Agent(id), FilesAct.Open(link, aside = false)))
                }
                is ReviewAction.ToggleComment -> review(ReviewAct.Toggle(action.id))
                is ReviewAction.ShowLines -> review(ReviewAct.Lines(action.path, action.lines.start, action.lines.end))
                is ReviewAction.Select -> rows.getOrNull(action.row)?.let { review(ReviewAct.Select(it.key)) }
                is ReviewAction.Extend -> rows.getOrNull(action.row)?.let { review(ReviewAct.Extend(it.key)) }
                ReviewAction.ClearSelection -> review(ReviewAct.Unselect)
                is ReviewAction.Comment -> picked?.comment?.let { offer ->
                    press(offer)
                    saving = action.text
                }
                is ReviewAction.Reword -> {
                    review(ReviewAct.Edit(action.id))
                    saving = action.text
                }
                is ReviewAction.Delete -> review(ReviewAct.Delete(action.id))
                is ReviewAction.Prioritize ->
                    review(ReviewAct.Reading(at = null, files = action.paths, jump = view.jump?.n ?: 0uL))
            }
        },
        find = { words ->
            review(ReviewAct.Search(Words(words, emptyList()), search.rev))
            snapshotFlow { chat.review.value?.page }.first { it == null || it.search.words.text == words }?.found
        },
    )
}

/** Where a comment on the picked rows goes, as the screen words it: a file's head is the whole file. */
private fun anchor(rows: List<ReviewRow>, picked: IntRange): ReviewAnchor? {
    fun number(row: ReviewRow?): UInt? = (row?.of as? ReviewRowOf.Line)?.v1?.let { it.newLine ?: it.oldLine }
    return when (val first = rows.getOrNull(picked.first)?.of) {
        is ReviewRowOf.File -> ReviewAnchor(commit = "", path = first.v1.path, start = 0u, end = 0u)
        is ReviewRowOf.Line -> {
            val start = number(rows[picked.first]) ?: return null
            ReviewAnchor(commit = "", path = first.v1.path, start = start, end = number(rows.getOrNull(picked.last)) ?: start)
        }
        else -> null
    }
}

/** A round that was sent, in the review's place: its rows, or the text the agent read and why. */
@Composable
private fun CoreRound(round: ReviewRoundView, rows: List<ReviewRow>, press: (Offer) -> Unit, back: () -> Unit) {
    val page = when (round.why) {
        null -> ReviewPage(round.header, round.banners, rows, null, emptyList(), round.opening)
        TextInstead.UNREACHABLE -> ReviewPage(null, listOf(ReviewBanner.Unreachable), emptyList(), null, emptyList(), false)
        TextInstead.NOT_HELD -> null
    }
    ReviewRoundContent(
        sent = SentReviewRef(reviewId = ByteKey(byteArrayOf()), round = round.number, inputId = ByteKey(byteArrayOf())),
        text = round.text.orEmpty(),
        asked = !round.opening,
        round = page,
        onOpenReview = { press(round.toReview) },
        onClose = back,
    )
}
