package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space

/** Test tags of a preview's browser. */
object BrowserTags {
    const val SCREEN: String = "browser"
    const val BACK: String = "browser.back"
    const val ADDRESS: String = "browser.address"
    const val LABEL: String = "browser.label"
    const val MORE: String = "browser.more"
    const val COPY_ADDRESS: String = "browser.copyAddress"
    const val RELOAD_MENU: String = "browser.reloadMenu"
    const val PROGRESS: String = "browser.progress"
    const val PAGE: String = "browser.page"
    const val GO_BACK: String = "browser.goBack"
    const val GO_FORWARD: String = "browser.goForward"
    const val RELOAD: String = "browser.reload"
    const val PROBLEM: String = "browser.problem"
    const val PROBLEM_TITLE: String = "browser.problem.title"
    const val PROBLEM_DETAIL: String = "browser.problem.detail"
    const val TRY_AGAIN: String = "browser.tryAgain"
    const val NOTICE: String = "browser.notice"
    const val LEARN_MORE: String = "browser.notice.learnMore"
    const val DISMISS_NOTICE: String = "browser.notice.dismiss"
    const val RELOADED: String = "browser.reloaded"
    const val DISMISS_RELOADED: String = "browser.reloaded.dismiss"
}

/** Why the page did not load, in the words the preview's proxy gave, or none when it gave none. */
@Immutable
data class BrowserProblem(
    /** One line: what happened; null for a failure the proxy did not see. */
    val title: String?,
    /** What to do about it, or the web view's own description of the failure. */
    val detail: String,
)

/** The page called a literal loopback address, which on the phone is the phone. */
@Immutable
data class BrowserNotice(
    /** The first such address the page called, as `localhost:3000`. */
    val address: String,
    /** The device the workspace lives on. */
    val device: String,
)

/** What a preview's browser draws around its page. */
@Immutable
data class BrowserScreenState(
    /** The address as its field shows it: the workspace's name read as `localhost`. */
    val address: String,
    /** The workspace the preview belongs to, by its folder. */
    val label: String,
    /** How far the page has loaded, while it loads. */
    val progress: Float? = null,
    val canGoBack: Boolean = false,
    val canGoForward: Boolean = false,
    /** The page did not load: drawn in place of it. */
    val problem: BrowserProblem? = null,
    val notice: BrowserNotice? = null,
    /**
     * The page loaded again on the app's return because the device's
     * connections closed while it was away: the device, said above the page.
     */
    val reloadedFrom: String? = null,
)

/** What the person does in a preview's browser. */
sealed interface BrowserAction {
    /** Leaves the browser for the chat it was opened from. */
    data object Leave : BrowserAction

    /** An address typed into the field. */
    data class Go(val typed: String) : BrowserAction
    data object GoBack : BrowserAction
    data object GoForward : BrowserAction
    data object Reload : BrowserAction

    /** The page's real address, under `.localhost`, to the clipboard. */
    data object CopyAddress : BrowserAction
    data object DismissNotice : BrowserAction
    data object DismissReloaded : BrowserAction
    data object LearnMore : BrowserAction
}

/**
 * A preview: an agent's pages as its workspace's device serves them, in a
 * browser bound to that workspace. The address field over the page, its
 * loading line, a notice when the page calls the phone's own loopback, and
 * page back, forward and reload under it. [page] draws the page itself.
 */
@Composable
fun BrowserScreen(
    state: BrowserScreenState,
    onAction: (BrowserAction) -> Unit,
    modifier: Modifier = Modifier,
    page: @Composable BoxScope.() -> Unit,
) {
    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .testTag(BrowserTags.SCREEN),
    ) {
        Column(modifier = Modifier.fillMaxSize()) {
            BrowserTopBar(state = state, onAction = onAction)
            BrowserProgress(progress = state.progress)
            state.reloadedFrom?.let { device ->
                BrowserReloadedLine(device = device, onAction = onAction)
            }
            state.notice?.let { notice ->
                BrowserNoticeBanner(notice = notice, onAction = onAction)
            }
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .testTag(BrowserTags.PAGE),
            ) {
                page()
                state.problem?.let { problem ->
                    BrowserProblemView(problem = problem, onAction = onAction)
                }
            }
            BrowserToolbar(state = state, onAction = onAction)
        }
    }
}

@Composable
private fun BrowserTopBar(state: BrowserScreenState, onAction: (BrowserAction) -> Unit) {
    val colors = AmuxTheme.colors
    var moreOpen by remember { mutableStateOf(false) }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.ground)
            .windowInsetsPadding(TopAppBarDefaults.windowInsets)
            .heightIn(min = 64.dp)
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(
            onClick = { onAction(BrowserAction.Leave) },
            modifier = Modifier.testTag(BrowserTags.BACK),
        ) {
            Icon(
                icon = AmuxIcon.ArrowLeft,
                contentDescription = stringResource(R.string.action_back),
                tint = colors.ink,
            )
        }
        AddressField(
            address = state.address,
            label = state.label,
            onGo = { onAction(BrowserAction.Go(it)) },
            modifier = Modifier
                .weight(1f)
                .padding(horizontal = 4.dp),
        )
        Box {
            IconButton(
                onClick = { moreOpen = true },
                modifier = Modifier.testTag(BrowserTags.MORE),
            ) {
                Icon(
                    icon = AmuxIcon.EllipsisVertical,
                    contentDescription = stringResource(R.string.action_more),
                    tint = colors.ink,
                )
            }
            DropdownMenu(
                expanded = moreOpen,
                onDismissRequest = { moreOpen = false },
                containerColor = colors.raised,
            ) {
                BrowserMenuItem(
                    label = stringResource(R.string.browser_copy_address),
                    icon = AmuxIcon.Copy,
                    tag = BrowserTags.COPY_ADDRESS,
                ) {
                    moreOpen = false
                    onAction(BrowserAction.CopyAddress)
                }
                BrowserMenuItem(
                    label = stringResource(R.string.browser_reload),
                    icon = AmuxIcon.RefreshCw,
                    tag = BrowserTags.RELOAD_MENU,
                ) {
                    moreOpen = false
                    onAction(BrowserAction.Reload)
                }
            }
        }
    }
}

@Composable
private fun BrowserMenuItem(label: String, icon: AmuxIcon, tag: String, onClick: () -> Unit) {
    val colors = AmuxTheme.colors
    DropdownMenuItem(
        text = { Text(text = label, color = colors.ink) },
        leadingIcon = { Icon(icon = icon, contentDescription = null, tint = colors.inkMuted) },
        onClick = onClick,
        modifier = Modifier.testTag(tag),
    )
}

/**
 * The page's address as the field shows it, with the workspace it belongs
 * to beside it. Editing starts from that address, all of it selected, and
 * Go hands what was typed over; leaving the field puts the page's address
 * back.
 */
@Composable
private fun AddressField(
    address: String,
    label: String,
    onGo: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val focus = LocalFocusManager.current
    var editing by remember { mutableStateOf(false) }
    var value by remember { mutableStateOf(TextFieldValue(address)) }
    LaunchedEffect(address, editing) {
        if (!editing) value = TextFieldValue(address)
    }
    AmuxField(
        value = value,
        onValueChange = { value = it },
        textStyle = AmuxTheme.typography.body,
        keyboardOptions = KeyboardOptions(
            keyboardType = KeyboardType.Uri,
            imeAction = ImeAction.Go,
            autoCorrectEnabled = false,
        ),
        keyboardActions = KeyboardActions(
            onGo = {
                onGo(value.text)
                focus.clearFocus()
            },
        ),
        trailingIcon = if (label.isEmpty()) {
            null
        } else {
            { WorkspaceLabel(label = label) }
        },
        // The address is what the screen is about, as a title is elsewhere:
        // TalkBack's heading navigation lands on it first.
        modifier = modifier
            .testTag(BrowserTags.ADDRESS)
            .semantics { heading() }
            .onFocusChanged { state ->
                if (state.isFocused && !editing) {
                    value = TextFieldValue(value.text, selection = TextRange(0, value.text.length))
                }
                editing = state.isFocused
            },
    )
}

/** The workspace a preview belongs to, set small beside its address. */
@Composable
private fun WorkspaceLabel(label: String) {
    val colors = AmuxTheme.colors
    Box(
        modifier = Modifier
            .padding(end = Space.s)
            .clip(AmuxShapes.Pill)
            .background(colors.sunken)
            .padding(horizontal = Space.s, vertical = Space.xxs)
            .testTag(BrowserTags.LABEL),
    ) {
        Text(
            text = label,
            style = AmuxTheme.typography.caption,
            color = colors.inkMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * A thin line under the bar, as long as the page has loaded, while it
 * loads; the same room is kept empty once it has, so the page does not
 * move when loading ends.
 */
@Composable
private fun BrowserProgress(progress: Float?) {
    val colors = AmuxTheme.colors
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(2.dp),
    ) {
        if (progress != null) {
            val shown = progress.coerceIn(0.05f, 1f)
            Box(
                modifier = Modifier
                    .fillMaxHeight()
                    .fillMaxWidth(shown)
                    .background(colors.accent)
                    .semantics { progressBarRangeInfo = ProgressBarRangeInfo(shown, 0f..1f) }
                    .testTag(BrowserTags.PROGRESS),
            )
        }
    }
}

/** Said when the page loaded again because the app was away long enough for its connections to close. */
@Composable
private fun BrowserReloadedLine(device: String, onAction: (BrowserAction) -> Unit) {
    val colors = AmuxTheme.colors
    val said = stringResource(R.string.browser_reloaded, device)
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(colors.sunken)
                .padding(start = Space.margin, end = Space.xs, top = Space.xs, bottom = Space.xs)
                .testTag(BrowserTags.RELOADED)
                .semantics { reportedValue = said },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Icon(
                icon = AmuxIcon.RefreshCw,
                contentDescription = null,
                tint = colors.inkMuted,
                modifier = Modifier.size(IconSize.Inline),
            )
            Text(
                text = said,
                style = AmuxTheme.typography.detail,
                color = colors.ink,
                modifier = Modifier.weight(1f).padding(vertical = Space.xs),
            )
            IconButton(
                onClick = { onAction(BrowserAction.DismissReloaded) },
                modifier = Modifier.testTag(BrowserTags.DISMISS_RELOADED),
            ) {
                Icon(
                    icon = AmuxIcon.X,
                    contentDescription = stringResource(R.string.browser_dismiss_notice),
                    tint = colors.inkMuted,
                    modifier = Modifier.size(IconSize.Control),
                )
            }
        }
        AmuxHairline(color = colors.hairline)
    }
}

/** The page called the phone's own loopback, which is not the workspace's device. */
@Composable
private fun BrowserNoticeBanner(notice: BrowserNotice, onAction: (BrowserAction) -> Unit) {
    val colors = AmuxTheme.colors
    val said = stringResource(R.string.browser_notice, notice.address, notice.device)
    Column(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(colors.sunken)
                .padding(start = Space.margin, end = Space.xs, top = Space.xs, bottom = Space.xs)
                .testTag(BrowserTags.NOTICE)
                .semantics { reportedValue = said },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            Icon(
                icon = AmuxIcon.Info,
                contentDescription = null,
                tint = colors.inkMuted,
                modifier = Modifier.size(IconSize.Inline),
            )
            Column(modifier = Modifier.weight(1f).padding(vertical = Space.xs)) {
                Text(
                    text = said,
                    style = AmuxTheme.typography.detail,
                    color = colors.ink,
                )
                TextButton(
                    onClick = { onAction(BrowserAction.LearnMore) },
                    modifier = Modifier.testTag(BrowserTags.LEARN_MORE),
                    contentPadding = PaddingValues(0.dp),
                ) {
                    Text(
                        text = stringResource(R.string.browser_learn_more),
                        style = AmuxTheme.typography.detail,
                        color = colors.accent,
                    )
                }
            }
            IconButton(
                onClick = { onAction(BrowserAction.DismissNotice) },
                modifier = Modifier.testTag(BrowserTags.DISMISS_NOTICE),
            ) {
                Icon(
                    icon = AmuxIcon.X,
                    contentDescription = stringResource(R.string.browser_dismiss_notice),
                    tint = colors.inkMuted,
                    modifier = Modifier.size(IconSize.Control),
                )
            }
        }
        AmuxHairline(color = colors.hairline)
    }
}

/** Drawn over the page in place of the web view's own error page. */
@Composable
private fun BrowserProblemView(problem: BrowserProblem, onAction: (BrowserAction) -> Unit) {
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(colors.ground)
            .padding(horizontal = Space.margin, vertical = Space.xl)
            .testTag(BrowserTags.PROBLEM),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Text(
            text = problem.title ?: stringResource(R.string.browser_not_loaded),
            style = AmuxTheme.typography.sectionTitle,
            color = colors.ink,
            modifier = Modifier
                .semantics { heading() }
                .testTag(BrowserTags.PROBLEM_TITLE),
        )
        Text(
            text = problem.detail,
            style = AmuxTheme.typography.body,
            color = colors.inkMuted,
            modifier = Modifier.testTag(BrowserTags.PROBLEM_DETAIL),
        )
        AmuxActionButton(
            label = stringResource(R.string.browser_try_again),
            kind = ActionButtonKind.Outline,
            onClick = { onAction(BrowserAction.Reload) },
            modifier = Modifier
                .padding(top = Space.s)
                .testTag(BrowserTags.TRY_AGAIN),
        )
    }
}

/** Page back, forward and reload, under the page where the thumb is. */
@Composable
private fun BrowserToolbar(state: BrowserScreenState, onAction: (BrowserAction) -> Unit) {
    val colors = AmuxTheme.colors
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.raised)
            .windowInsetsPadding(WindowInsets.navigationBars),
    ) {
        AmuxHairline(color = colors.hairline.copy(alpha = 0.7f))
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.s, vertical = Space.xs),
            horizontalArrangement = Arrangement.SpaceEvenly,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ToolbarButton(
                icon = AmuxIcon.ArrowLeft,
                label = stringResource(R.string.browser_go_back),
                enabled = state.canGoBack,
                tag = BrowserTags.GO_BACK,
            ) { onAction(BrowserAction.GoBack) }
            ToolbarButton(
                icon = AmuxIcon.ArrowRight,
                label = stringResource(R.string.browser_go_forward),
                enabled = state.canGoForward,
                tag = BrowserTags.GO_FORWARD,
            ) { onAction(BrowserAction.GoForward) }
            ToolbarButton(
                icon = AmuxIcon.RefreshCw,
                label = stringResource(R.string.browser_reload),
                enabled = true,
                tag = BrowserTags.RELOAD,
            ) { onAction(BrowserAction.Reload) }
        }
    }
}

@Composable
private fun ToolbarButton(
    icon: AmuxIcon,
    label: String,
    enabled: Boolean,
    tag: String,
    onClick: () -> Unit,
) {
    val colors = AmuxTheme.colors
    IconButton(
        onClick = onClick,
        enabled = enabled,
        modifier = Modifier.testTag(tag),
    ) {
        Icon(
            icon = icon,
            contentDescription = label,
            tint = if (enabled) colors.ink else colors.inkFaint,
        )
    }
}
