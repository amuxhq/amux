package sh.amux.features

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.uistate.AgentKey
import sh.amux.uiview.ActivityRange
import sh.amux.uiview.ActivitySummary
import sh.amux.uiview.ResetView
import sh.amux.uiview.UsageAccount
import sh.amux.uiview.UsedView
import sh.amux.wire.ByteKey
import sh.amux.words.UsageChart
import sh.amux.words.UsagePage
import sh.amux.words.UsageWords
import sh.amux.words.tightestLimit

/** Test tags of [UsageScreen]. */
object UsageTags {
    const val SCREEN: String = "usage"
    const val BACK: String = "usage.back"
    const val CHART: String = "usage.chart"
    const val REDEEM: String = "usage.redeem"
    const val REDEEM_DIALOG: String = "usage.redeem.dialog"
    const val REDEEM_CONFIRM: String = "usage.redeem.confirm"
    const val REDEEMED: String = "usage.redeemed"

    fun account(provider: String): String = "usage.account.$provider"
    fun range(range: ActivityRange): String = "usage.range.${range.name.lowercase()}"
    fun agent(name: String): String = "usage.agent.$name"
}

/** What the Usage screen asks of whoever pushed it. */
sealed interface UsageAction {
    data object Back : UsageAction
    data class Range(val range: ActivityRange) : UsageAction
    data class OpenAccount(val key: ByteKey) : UsageAction
    data class OpenAgent(val agent: AgentKey) : UsageAction
}

/** Figures that line up under one another and do not jump as they change. */
internal val TextStyle.tabular: TextStyle
    get() = copy(fontFeatureSettings = "tnum")

/**
 * What is left of every provider account and what every agent used, or the
 * same of one [account], pushed from its row here.
 */
@Composable
fun UsageScreen(
    page: UsagePage,
    onAction: (UsageAction) -> Unit,
    modifier: Modifier = Modifier,
    account: ByteKey? = null,
    /** Whether an agent is still there to open. */
    opens: (AgentKey) -> Boolean = { true },
    /** Redeems a reset, which cannot be undone, and says what came of it. */
    redeem: suspend (ResetView, UsageAccount) -> String = { _, _ -> "" },
) {
    val shown = page.account(account)
    val scroll = rememberScrollState()
    AmuxGround(modifier = modifier.testTag(UsageTags.SCREEN)) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = AmuxTheme.colors.ink,
            topBar = {
                AmuxTopBar(
                    title = shown?.providerName ?: stringResource(R.string.usage_title),
                    subtitle = shown?.let(UsageWords::detail),
                    scrolled = scroll.canScrollBackward,
                    onNavigate = { onAction(UsageAction.Back) },
                    navigationModifier = Modifier.testTag(UsageTags.BACK),
                )
            },
        ) { inner ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(inner)
                    .verticalScroll(scroll)
                    .padding(top = Space.s, bottom = Space.xxl),
                verticalArrangement = Arrangement.spacedBy(Space.l),
            ) {
                if (shown == null) {
                    if (page.current.isNotEmpty()) Accounts(page, onAction)
                } else {
                    if (shown.signedIn) Limits(shown, page.nowMs)
                    Resets(shown, page, redeem)
                }
                Activity(page, shown?.key, opens, onAction)
            }
        }
    }
}

// Limits

@Composable
private fun Section(title: String, trailing: String? = null, content: @Composable () -> Unit) {
    Column {
        AmuxSectionHeader(title = title, trailing = trailing)
        content()
    }
}

@Composable
private fun Said(words: String, modifier: Modifier = Modifier) {
    Text(
        text = words,
        style = AmuxTheme.typography.detail,
        color = AmuxTheme.colors.inkMuted,
        modifier = modifier,
    )
}

/** Each account by the window it is nearest running out of. */
@Composable
private fun Accounts(page: UsagePage, onAction: (UsageAction) -> Unit) {
    val colors = AmuxTheme.colors
    Section(stringResource(R.string.usage_limits)) {
        AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
            page.current.forEachIndexed { index, account ->
                if (index > 0) AmuxInsetHairline(leadingInset = Space.l)
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(role = Role.Button) { onAction(UsageAction.OpenAccount(account.key)) }
                        .testTag(UsageTags.account(account.provider))
                        .padding(Space.l),
                    verticalArrangement = Arrangement.spacedBy(Space.m),
                ) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(Space.m),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        ProviderMark(account.provider, account.providerName, size = 18.dp, ink = colors.ink)
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = account.providerName,
                                style = AmuxTheme.typography.bodyEmphasis,
                                color = colors.ink,
                            )
                            Text(
                                text = UsageWords.detail(account),
                                style = AmuxTheme.typography.caption,
                                color = colors.inkMuted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        AmuxDisclosureChevron()
                    }
                    val tightest = account.tightestLimit
                    if (tightest == null) {
                        Said(UsageWords.noLimits(account))
                    } else {
                        LimitLine(tightest, page.nowMs)
                    }
                }
            }
        }
    }
}

@Composable
private fun Limits(account: UsageAccount, nowMs: Long) {
    Section(stringResource(R.string.usage_limits), trailing = UsageWords.updated(account, nowMs)) {
        Column(
            modifier = Modifier.padding(horizontal = Space.margin),
            verticalArrangement = Arrangement.spacedBy(Space.l),
        ) {
            if (account.limits.isEmpty()) Said(UsageWords.noLimits(account))
            account.limits.forEach { LimitLine(it, nowMs) }
        }
    }
}

@Composable
private fun Resets(account: UsageAccount, page: UsagePage, redeem: suspend (ResetView, UsageAccount) -> String) {
    var confirming by remember { mutableStateOf<ResetView?>(null) }
    var outcome by rememberSaveable { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    if (account.resets.isEmpty() && outcome == null) return
    val colors = AmuxTheme.colors
    Section(stringResource(R.string.usage_resets)) {
        if (account.resets.isNotEmpty()) {
            AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
                account.resets.forEachIndexed { index, reset ->
                    if (index > 0) AmuxInsetHairline(leadingInset = Space.l)
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = Space.l, vertical = Space.m),
                        horizontalArrangement = Arrangement.spacedBy(Space.m),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = UsageWords.reset(reset),
                                style = AmuxTheme.typography.body,
                                color = colors.ink,
                            )
                            UsageWords.expires(reset, page.nowMs)?.let {
                                Text(text = it, style = AmuxTheme.typography.caption, color = colors.inkMuted)
                            }
                        }
                        AmuxActionButton(
                            label = stringResource(R.string.usage_redeem),
                            kind = ActionButtonKind.Quiet,
                            enabled = !page.redeeming && account.redeemOn != null,
                            onClick = { confirming = reset },
                            modifier = Modifier.testTag(UsageTags.REDEEM),
                        )
                    }
                }
            }
        }
        val words = outcome
            ?: stringResource(R.string.usage_redeem_unreachable).takeIf { account.redeemOn == null }
        if (words != null) {
            Said(
                words,
                modifier = Modifier
                    .padding(horizontal = Space.margin, vertical = Space.s)
                    .testTag(UsageTags.REDEEMED),
            )
        }
    }
    confirming?.let { reset ->
        AgentDialog(onDismiss = { confirming = null }) {
            RedeemCard(
                account = account,
                onDismiss = { confirming = null },
                onConfirm = {
                    confirming = null
                    outcome = null
                    scope.launch { outcome = redeem(reset, account) }
                },
            )
        }
    }
}

/** Asks before a reset is redeemed, which cannot be undone; drawn in a dialog, and by stories over a screen. */
@Composable
fun RedeemCard(account: UsageAccount, onDismiss: () -> Unit, onConfirm: () -> Unit, modifier: Modifier = Modifier) {
    AgentDialogCard(
        title = stringResource(R.string.usage_redeem_title),
        modifier = modifier.testTag(UsageTags.REDEEM_DIALOG),
        buttons = {
            DialogTextButton(label = stringResource(R.string.action_cancel), onClick = onDismiss)
            DialogTextButton(
                label = stringResource(R.string.usage_redeem_confirm),
                emphasis = true,
                onClick = onConfirm,
                modifier = Modifier.testTag(UsageTags.REDEEM_CONFIRM),
            )
        },
    ) {
        Said(UsageWords.redeemWarning(account))
    }
}

// Activity

@Composable
private fun Activity(
    page: UsagePage,
    account: ByteKey?,
    opens: (AgentKey) -> Boolean,
    onAction: (UsageAction) -> Unit,
) {
    val margin = Modifier.padding(horizontal = Space.margin)
    Section(stringResource(R.string.usage_activity), trailing = page.activity?.let(UsageWords::missing)) {
        AmuxSegmentedChoice(
            options = ActivityRange.entries,
            selected = page.range,
            label = { UsageWords.range(it) },
            onSelect = { onAction(UsageAction.Range(it)) },
            tag = { UsageTags.range(it) },
            modifier = margin,
        )
    }
    val activity = page.activity
    val summary = page.summary(account)
    when {
        // The devices answer in a moment, and one out of reach only at the
        // end of it.
        activity == null || summary == null -> Said(stringResource(R.string.usage_asking), modifier = margin)
        summary.used.tokens == 0uL -> Said(UsageWords.nothingUsed(activity), modifier = margin)
        else -> {
            Figures(summary, modifier = margin)
            val chart = remember(summary, page.range) { UsageChart.of(summary, page.range) }
            TokenChart(chart, modifier = margin)
            Lists(summary, ofAccount = account != null, opens = opens, onAction = onAction)
        }
    }
}

/** Two to a line, and one under another at the largest text sizes. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Figures(summary: ActivitySummary, modifier: Modifier = Modifier) {
    val used = summary.used
    FlowRow(
        modifier = modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(Space.l),
        verticalArrangement = Arrangement.spacedBy(Space.l),
        maxItemsInEachRow = 2,
    ) {
        val each = Modifier
            .weight(1f)
            .widthIn(min = 140.dp)
        Figure(stringResource(R.string.usage_tokens), UsageWords.tokens(used.tokens), UsageWords.cached(used), each)
        Figure(
            stringResource(R.string.usage_working),
            UsageWords.working(used.workMs),
            summary.agents.size.takeIf { it > 0 }?.let(UsageWords::across),
            each,
        )
        Figure(stringResource(R.string.usage_value), UsageWords.cost(used), UsageWords.costNote(used), each)
    }
}

@Composable
private fun Figure(name: String, figure: String, note: String?, modifier: Modifier) {
    val colors = AmuxTheme.colors
    val type = AmuxTheme.typography
    Column(modifier = modifier.semantics(mergeDescendants = true) {}) {
        Text(text = name, style = type.caption, color = colors.inkMuted)
        Text(text = figure, style = type.screenTitle, color = colors.ink, maxLines = 1)
        if (note != null) Text(text = note, style = type.caption, color = colors.inkFaint)
    }
}

@Composable
private fun Lists(
    summary: ActivitySummary,
    ofAccount: Boolean,
    opens: (AgentKey) -> Boolean,
    onAction: (UsageAction) -> Unit,
) {
    val colors = AmuxTheme.colors
    UsedList(
        title = stringResource(R.string.usage_by_model),
        lines = summary.models.map { model ->
            UsedLine(name = model.name, used = model.used) {
                ProviderMark(model.provider, "", size = 16.dp, ink = colors.inkMuted)
            }
        },
    )
    UsedList(
        title = stringResource(R.string.usage_by_repository),
        lines = summary.repositories.map { of ->
            UsedLine(name = of.repository.name, note = UsageWords.agents(of.agents.toInt()), used = of.used) {
                RepositoryTile(of.repository, size = 18.dp)
            }
        },
    )
    if (!ofAccount) return
    UsedList(
        title = stringResource(R.string.usage_agents),
        lines = summary.agents.map { agent ->
            UsedLine(
                name = agent.name,
                note = UsageWords.place(agent),
                used = agent.used,
                quiet = agent.deleted,
                open = { onAction(UsageAction.OpenAgent(agent.agent)) }.takeIf { !agent.deleted && opens(agent.agent) },
            ) {
                RepositoryTile(agent.repository, size = 18.dp)
            }
        },
    )
}

private class UsedLine(
    val name: String,
    val used: UsedView,
    val note: String = "",
    val quiet: Boolean = false,
    val open: (() -> Unit)? = null,
    val mark: @Composable () -> Unit,
)

/** How many lines a list starts with, until the rest are asked for. */
private const val FEW = 5

/** What was used, told apart by one thing: most first. */
@Composable
private fun UsedList(title: String, lines: List<UsedLine>) {
    if (lines.isEmpty()) return
    var whole by rememberSaveable(title) { mutableStateOf(false) }
    val colors = AmuxTheme.colors
    Section(title) {
        AmuxRowCard(modifier = Modifier.padding(horizontal = Space.margin)) {
            (if (whole) lines else lines.take(FEW)).forEachIndexed { index, line ->
                if (index > 0) AmuxInsetHairline(leadingInset = Space.l)
                UsedRow(line)
            }
            if (lines.size > FEW && !whole) {
                AmuxInsetHairline(leadingInset = Space.l)
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = ThumbTarget.MinSize)
                        .clickable(role = Role.Button) { whole = true }
                        .padding(horizontal = Space.l),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    Text(
                        text = stringResource(R.string.usage_show_all, lines.size),
                        style = AmuxTheme.typography.detail,
                        color = colors.inkMuted,
                    )
                }
            }
        }
    }
}

@Composable
private fun UsedRow(line: UsedLine) {
    val colors = AmuxTheme.colors
    val type = AmuxTheme.typography
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = ThumbTarget.MinSize)
            .let { base ->
                line.open?.let { base.clickable(role = Role.Button, onClick = it).testTag(UsageTags.agent(line.name)) }
                    ?: base.semantics(mergeDescendants = true) {}
            }
            .padding(horizontal = Space.l, vertical = Space.s),
        horizontalArrangement = Arrangement.spacedBy(Space.m),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(modifier = Modifier.width(18.dp), contentAlignment = Alignment.Center) { line.mark() }
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = line.name,
                style = type.body,
                color = if (line.quiet) colors.inkMuted else colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (line.note.isNotEmpty()) {
                Text(
                    text = line.note,
                    style = type.caption,
                    color = colors.inkFaint,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Column(horizontalAlignment = Alignment.End) {
            Text(text = UsageWords.tokens(line.used.tokens), style = type.body.tabular, color = colors.ink, maxLines = 1)
            Text(
                text = UsageWords.cost(line.used),
                style = type.caption.tabular,
                color = colors.inkMuted,
                maxLines = 1,
            )
        }
    }
}

private fun providerColour(rgb: UInt): Color = Color(0xFF000000L or rgb.toLong())

/**
 * Tokens by day, or by hour for today, stacked by provider. Touching a bar
 * says what it holds where the legend was.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TokenChart(chart: UsageChart, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    val type = AmuxTheme.typography
    var touched by remember(chart) { mutableStateOf<Int?>(null) }
    val bar = touched?.let(chart.bars::getOrNull)
    Column(modifier = modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.m)) {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(Space.m),
            verticalArrangement = Arrangement.spacedBy(Space.xs),
        ) {
            if (bar != null) {
                Text(text = UsageWords.total(bar), style = type.caption, color = colors.ink)
            }
            (bar?.parts ?: chart.legend).forEach { part ->
                Row(
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        modifier = Modifier
                            .size(10.dp)
                            .clip(RoundedCornerShape(3.dp))
                            .background(providerColour(part.colour)),
                    )
                    Text(
                        text = if (bar == null) part.name else "${part.name} ${part.tokens}",
                        style = type.caption,
                        color = colors.inkMuted,
                    )
                }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s)) {
            Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.xs)) {
                Plot(chart, touched) { touched = if (touched == it) null else it }
                // Each label under the middle of its bar, kept inside the plot.
                Spread(chart.bars.size, chart.bars.map { it.label })
            }
            Ticks(chart.ticks)
        }
    }
}

private val PlotHeight = 170.dp

@Composable
private fun Plot(chart: UsageChart, touched: Int?, onTouch: (Int) -> Unit) {
    val colors = AmuxTheme.colors
    val hairline = AmuxTheme.metrics.hairline
    val dimmed by animateFloatAsState(if (touched == null) 1f else 0.4f, label = "untouched")
    // One node for TalkBack: every bar's words, in order.
    val spoken = chart.bars.filter { it.parts.isNotEmpty() }.joinToString(". ", transform = UsageWords::bar)
    Canvas(
        modifier = Modifier
            .fillMaxWidth()
            .height(PlotHeight)
            .testTag(UsageTags.CHART)
            .semantics { contentDescription = spoken }
            .pointerInput(chart) {
                detectTapGestures { at ->
                    if (chart.bars.isNotEmpty()) {
                        val slot = size.width.toFloat() / chart.bars.size
                        onTouch((at.x / slot).toInt().coerceIn(chart.bars.indices))
                    }
                }
            },
    ) {
        chart.ticks.forEach { tick ->
            val y = size.height * (1 - tick.share)
            val ink = if (tick.share == 0f) colors.inkFaint else colors.hairline
            drawLine(ink, Offset(0f, y), Offset(size.width, y), hairline.toPx())
        }
        val slot = size.width / chart.bars.size.coerceAtLeast(1)
        val width = (slot * 0.62f).coerceIn(3.dp.toPx(), 26.dp.toPx())
        chart.bars.forEachIndexed { index, bar ->
            val alpha = if (index == touched) 1f else dimmed
            stack(bar, x = slot * index + (slot - width) / 2, width = width, alpha = alpha)
        }
    }
}

/** A gap of the ground between its parts, its top rounded. */
private fun DrawScope.stack(bar: UsageChart.Bar, x: Float, width: Float, alpha: Float) {
    var foot = size.height
    bar.parts.forEachIndexed { index, part ->
        val top = index == bar.parts.lastIndex
        val gap = if (top) 0f else 2.dp.toPx()
        val height = (size.height * part.share - gap).coerceAtLeast(1.5.dp.toPx())
        val colour = providerColour(part.colour)
        val at = Offset(x, foot - height)
        if (top) {
            val radius = CornerRadius(minOf(3.dp.toPx(), height))
            val path = Path().apply {
                addRoundRect(
                    RoundRect(Rect(at, Size(width, height)), topLeft = radius, topRight = radius),
                )
            }
            drawPath(path, colour, alpha = alpha)
        } else {
            drawRect(colour, at, Size(width, height), alpha = alpha)
        }
        foot -= height + gap
    }
}

@Composable
private fun Spread(slots: Int, labels: List<String?>) {
    Layout(
        modifier = Modifier
            .fillMaxWidth()
            .clearAndSetSemantics {},
        content = {
            labels.filterNotNull().forEach { label ->
                Text(
                    text = label,
                    style = AmuxTheme.typography.badge,
                    color = AmuxTheme.colors.inkFaint,
                    maxLines = 1,
                )
            }
        },
    ) { measurables, constraints ->
        val placed = measurables.map { it.measure(constraints.copy(minWidth = 0)) }
        val at = labels.mapIndexedNotNull { index, label -> index.takeIf { label != null } }
        layout(constraints.maxWidth, placed.maxOfOrNull { it.height } ?: 0) {
            // A label that would touch the one before it is left out.
            var from = 0
            placed.zip(at).forEach { (label, index) ->
                val middle = constraints.maxWidth * (index + 0.5f) / slots
                val x = (middle - label.width / 2f).toInt()
                    .coerceIn(0, (constraints.maxWidth - label.width).coerceAtLeast(0))
                if (x >= from) {
                    label.placeRelative(x, 0)
                    from = x + label.width + Space.xs.roundToPx()
                }
            }
        }
    }
}

/** What the plot's lines come to, each centred on its line. */
@Composable
private fun Ticks(ticks: List<UsageChart.Tick>) {
    Layout(
        modifier = Modifier
            .height(PlotHeight)
            .clearAndSetSemantics {},
        content = {
            ticks.forEach { tick ->
                Text(
                    text = tick.label,
                    style = AmuxTheme.typography.badge.tabular,
                    color = AmuxTheme.colors.inkFaint,
                    maxLines = 1,
                )
            }
        },
    ) { measurables, constraints ->
        val placed = measurables.map { it.measure(constraints.copy(minHeight = 0)) }
        layout(placed.maxOfOrNull { it.width } ?: 0, constraints.maxHeight) {
            placed.zip(ticks).forEach { (label, tick) ->
                label.placeRelative(0, (constraints.maxHeight * (1 - tick.share) - label.height / 2f).toInt())
            }
        }
    }
}
