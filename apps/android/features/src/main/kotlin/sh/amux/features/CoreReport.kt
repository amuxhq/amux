package sh.amux.features

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import sh.amux.appcore.Act
import sh.amux.appcore.Area
import sh.amux.appcore.FrameSize
import sh.amux.appcore.Offer
import sh.amux.appcore.OpenReport
import sh.amux.appcore.Records
import sh.amux.appcore.ReportStanding
import sh.amux.appcore.ReportView
import sh.amux.appcore.ReportsAct
import sh.amux.design.AmuxTheme
import sh.amux.design.Space

/**
 * The report the core has on screen: the offer to report what a screenshot
 * caught, at the foot of the screen, or the report itself over everything,
 * drawn on the frozen screen the platform holds as [picture].
 */
@Composable
fun CoreReport(
    report: ReportView,
    picture: (ULong) -> ByteArray?,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    copy: (String) -> Unit,
) {
    when (report) {
        is ReportView.Offered -> Box(
            modifier = Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .padding(horizontal = Space.margin, vertical = Space.s),
            contentAlignment = Alignment.TopCenter,
        ) {
            ReportOfferBanner(onOpen = { press(report.take) }, onDismiss = { press(report.no) })
        }
        is ReportView.Open -> OpenCoreReport(report.v1, picture, press, act, copy)
    }
}

@Composable
private fun OpenCoreReport(
    report: OpenReport,
    picture: (ULong) -> ByteArray?,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    copy: (String) -> Unit,
) {
    val source = report.pictures.firstOrNull()?.source
    // The picture is read off the main thread, once for each frozen screen.
    val bytes by produceState<ByteArray?>(null, source) {
        value = source?.let { withContext(Dispatchers.IO) { picture(it) } }
    }
    val (width, height) = when (val size = report.size) {
        is FrameSize.Points -> size.width to size.height
        is FrameSize.Cells -> size.width.toDouble() to size.height.toDouble()
    }
    val w = width.takeIf { it > 0.0 } ?: 1.0
    val h = height.takeIf { it > 0.0 } ?: 1.0
    val notSent = (report.standing as? ReportStanding.NotSent)?.let { notTaken(it.v1) }
    val state = ReportUiState(
        imageBytes = bytes,
        frameAspectRatio = (w / h).toFloat(),
        note = report.note.words.text,
        marks = report.marks.map { mark ->
            ReportMarkUi.normalized(
                x1 = (mark.area.x / w).toFloat(),
                y1 = (mark.area.y / h).toFloat(),
                x2 = ((mark.area.x + mark.area.width) / w).toFloat(),
                y2 = ((mark.area.y + mark.area.height) / h).toFloat(),
                note = mark.note.words.text,
                redact = mark.hidden,
            )
        },
        screenshotPending = source != null && bytes == null,
        dumpPending = report.records == Records.ON_THEIR_WAY,
        dumpReady = report.records == Records.HERE,
        locked = report.standing !is ReportStanding.Writing,
        delivery = when (val standing = report.standing) {
            ReportStanding.Writing -> ReportDeliveryUi.Ready
            ReportStanding.Sending -> ReportDeliveryUi.Sending
            is ReportStanding.NotSent -> ReportDeliveryUi.Failed(notSent.orEmpty())
            is ReportStanding.Sent -> ReportDeliveryUi.Sent(standing.reference)
        },
    )
    val reports = { it: ReportsAct -> act(Act.Reports(it)) }
    val note = rememberHeldWords(report.note)
    val markNotes = report.marks.map { key(it.id) { rememberHeldWords(it.note) } }
    ReportOverlay(
        state = state,
        onAction = { action ->
            when (action) {
                ReportAction.Dismiss -> press(report.close)
                is ReportAction.SetNote -> note.typed(action.note)?.let { reports(ReportsAct.NoteTyped(it)) }
                is ReportAction.AddMark -> reports(
                    ReportsAct.Mark(
                        Area(
                            x = action.mark.left * w,
                            y = action.mark.top * h,
                            width = action.mark.width * w,
                            height = action.mark.height * h,
                        ),
                    ),
                )
                is ReportAction.UpdateMarkNote -> report.marks.getOrNull(action.index)?.let { mark ->
                    markNotes[action.index].typed(action.note)?.let { reports(ReportsAct.MarkTyped(mark.id, it)) }
                }
                is ReportAction.ToggleMarkRedact -> report.marks.getOrNull(action.index)?.let { press(it.hide) }
                is ReportAction.RemoveMark -> report.marks.getOrNull(action.index)?.let { press(it.remove) }
                ReportAction.Send -> press(report.send)
                is ReportAction.CopyReference -> copy(action.referenceId)
            }
        },
    )
    report.question?.let { question ->
        val colors = AmuxTheme.colors
        AlertDialog(
            onDismissRequest = { press(question.no) },
            containerColor = colors.raised,
            titleContentColor = colors.ink,
            textContentColor = colors.inkMuted,
            title = { Text(stringResource(R.string.report_throw_away_title), style = AmuxTheme.typography.identifier) },
            text = { Text(stringResource(R.string.report_throw_away_detail), style = AmuxTheme.typography.detail) },
            confirmButton = {
                TextButton(onClick = { press(question.yes) }) {
                    Text(stringResource(R.string.report_throw_away), style = AmuxTheme.typography.bodyEmphasis, color = colors.removed)
                }
            },
            dismissButton = {
                TextButton(onClick = { press(question.no) }) {
                    Text(stringResource(R.string.report_keep_writing), style = AmuxTheme.typography.body, color = colors.inkMuted)
                }
            },
        )
    }
}
