package sh.amux.features

import android.content.res.Configuration
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.PopupProperties
import kotlinx.coroutines.flow.drop
import sh.amux.appvalues.TerminalCaptureOf
import sh.amux.appvalues.TerminalHeader
import sh.amux.appvalues.TerminalItem
import sh.amux.appvalues.TerminalKeyPress
import sh.amux.appvalues.TerminalLine
import sh.amux.appvalues.TerminalLink
import sh.amux.appvalues.TerminalMarkView
import sh.amux.appvalues.TerminalPoint
import sh.amux.appvalues.TerminalRowKey
import sh.amux.appvalues.TerminalRunState
import sh.amux.appvalues.TerminalSelection
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.uiview.RowState
import sh.amux.words.ChatWords
import sh.amux.words.PlaceNames

/** Test tags of the terminal page. */
object TerminalTags {
    const val SCREEN: String = "terminal"
    const val BACK: String = "terminal.back"
    const val GRID: String = "terminal.grid"
    const val LIST_BUTTON: String = "terminal.switcher"
    const val MORE: String = "terminal.more"
    const val MENU_NEW: String = "terminal.menu.new"
    const val MENU_PASTE: String = "terminal.menu.paste"
    const val MENU_SEND_SCREEN: String = "terminal.menu.sendScreen"
    const val MENU_CLOSE: String = "terminal.menu.close"
    const val MENU_END: String = "terminal.menu.end"
    const val SIZED: String = "terminal.sizedFor"
    const val USE_PHONE: String = "terminal.usePhone"
    const val SAID: String = "terminal.said"
    const val TRY_AGAIN: String = "terminal.tryAgain"
    const val NOTICE: String = "terminal.notice"
    const val EXITED: String = "terminal.exited"
    const val COPY: String = "terminal.copy"
    const val SEND: String = "terminal.send"
    const val COPY_COMMAND: String = "terminal.copyCommand"
    const val COPY_OUTPUT: String = "terminal.copyOutput"
    const val NEW: String = "terminal.new"
    const val CONFIRM: String = "terminal.confirm"

    /** The key as iOS names it: `terminal.key.controlC`. */
    fun key(key: TerminalRowKey): String =
        "terminal.key." + key.name.lowercase().replace(Regex("_(.)")) { it.groupValues[1].uppercase() }
    fun row(place: Int): String = "terminal.row.$place"
}

/** What the terminal page draws. */
@Immutable
data class TerminalScreenState(
    /** The open terminal; null until its first screen comes. */
    val header: TerminalHeader? = null,
    /** The screen's lines, top first. */
    val lines: List<TerminalLine> = emptyList(),
    /** Rows above the screen, by their history row, as far as they have been read. */
    val history: Map<Long, TerminalLine> = emptyMap(),
    /** The workspace's terminals, oldest first. */
    val terminals: List<TerminalItem> = emptyList(),
    /** The agent's device runs no terminals. */
    val notOffered: Boolean = false,
    /** Its device has the open terminal no more. */
    val gone: Boolean = false,
    /** Why the last terminal asked for did not open. */
    val failure: String? = null,
    /** Why the last thing asked of the terminal came to nothing. */
    val notice: String? = null,
)

/** What the person does on the terminal page, and what the page asks of the terminal. */
@Immutable
data class TerminalCallbacks(
    val onBack: () -> Unit = {},
    /** The size the view has, in cells; the first says the page is ready to open a terminal. */
    val onSize: (cols: Int, rows: Int) -> Unit = { _, _ -> },
    val onPress: (TerminalKeyPress) -> Unit = {},
    val onRowKey: (TerminalRowKey) -> Unit = {},
    val onControl: (twice: Boolean) -> Unit = {},
    val onPaste: (String) -> Unit = {},
    /** A tap on a line of the screen, which moves the cursor in a command being typed. */
    val onTap: (line: Int, column: Int) -> Unit = { _, _ -> },
    val onWheel: (up: Boolean, line: Int, column: Int) -> Unit = { _, _, _ -> },
    val onFocus: (Boolean) -> Unit = {},
    /** The terminal takes this phone's size. */
    val onUseThisPhone: () -> Unit = {},
    val onLookBack: (first: Long, count: Int) -> Unit = { _, _ -> },
    val wordAt: (TerminalPoint) -> TerminalSelection? = { null },
    val onCopySelection: (TerminalSelection) -> Unit = {},
    val onCopyText: (String) -> Unit = {},
    val onCopyOutput: (TerminalMarkView) -> Unit = {},
    /** Captures what it names into the chat's composer. */
    val onSend: (TerminalCaptureOf) -> Unit = {},
    val onOpenLink: (TerminalLink) -> Unit = {},
    val onOpenTerminal: (id: String) -> Unit = {},
    val onNewTerminal: () -> Unit = {},
    /** Leaves the terminal on purpose, which ends one waiting at its prompt that nobody else views. */
    val onClose: () -> Unit = {},
    /** A pinch left the type at this size over the app's code size. */
    val onTextScale: (Float) -> Unit = {},
    val onEnd: (id: String) -> Unit = {},
    val onTryAgain: () -> Unit = {},
    /** The words on the clipboard, if any. */
    val clipboard: () -> String? = { null },
)

/**
 * A terminal in an agent's workspace, over the agent's chat. Keys go
 * straight to the shell, whose suggestions and completion draw as on any
 * terminal; the row over the keyboard has the keys a phone's has not.
 *
 * Nothing here asks a question while the person types: a terminal out of
 * reach keeps its last screen, dimmed, until it answers again.
 *
 * [selection] and [keyboardShown] are for the storybook, which has neither a
 * finger nor a keyboard.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TerminalScreen(
    state: TerminalScreenState,
    callbacks: TerminalCallbacks,
    modifier: Modifier = Modifier,
    selection: TerminalSelection? = null,
    keyboardShown: Boolean = WindowInsets.isImeVisible,
    /** The type's size over the app's code size, as a pinch last left it. */
    textScale: Float = 1f,
) {
    val colors = AmuxTheme.colors
    val header = state.header
    val context = LocalContext.current
    val viewport = remember { TerminalViewport(selection, textScale) }
    val keyboard = remember(context) { TerminalInputView(context) }
    var focused by remember { mutableStateOf(true) }
    var listOpen by remember { mutableStateOf(false) }
    var asking by remember { mutableStateOf<TerminalQuestion?>(null) }
    val live by rememberUpdatedState(callbacks)
    LaunchedEffect(viewport) { snapshotFlow { viewport.settledScale }.drop(1).collect { live.onTextScale(it) } }
    val bracketed by rememberUpdatedState(header?.bracketedPaste == true)

    // A key types at the cursor, so typing comes back to it.
    val paste: (String) -> Unit = remember(viewport) {
        { text ->
            viewport.top = null
            if (!bracketed && text.trimEnd('\n', '\r').any { it == '\n' || it == '\r' }) {
                asking = TerminalQuestion.Paste(text)
            } else {
                live.onPaste(text)
            }
        }
    }
    remember(keyboard) {
        keyboard.onPress = { press ->
            viewport.top = null
            viewport.selection = null
            live.onPress(press)
        }
        keyboard.onPaste = paste
        keyboard.onFocused = { has ->
            focused = has
            live.onFocus(has)
        }
        keyboard
    }
    val types = header != null && !header.exited && !state.gone
    LaunchedEffect(types, header?.id) { if (types) keyboard.showKeyboard() else keyboard.hideKeyboard() }
    LaunchedEffect(header?.id) { viewport.selection = selection }
    BackHandler(enabled = viewport.selection != null) { viewport.selection = null }

    AmuxGround(
        modifier = modifier
            .fillMaxSize()
            .testTag(TerminalTags.SCREEN),
    ) {
        Scaffold(
            containerColor = Color.Transparent,
            contentColor = colors.ink,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            topBar = {
                TerminalTopBar(
                    state = state,
                    callbacks = callbacks,
                    onOpenList = { listOpen = true },
                    onPaste = { callbacks.clipboard()?.takeIf { it.isNotEmpty() }?.let(paste) },
                    onEnd = {
                        if (header != null) {
                            if (header.item.state == TerminalRunState.RUNNING) {
                                asking = TerminalQuestion.End(header.item)
                            } else {
                                callbacks.onEnd(header.id)
                            }
                        }
                    },
                )
            },
        ) { innerPadding ->
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.ime)),
            ) {
                if (header != null && header.connected && !header.sizedHere && !header.exited && !state.gone) {
                    SizedFor(device = header.sizedFor, onUse = callbacks.onUseThisPhone)
                }
                (state.notice ?: state.failure?.takeIf { header != null })?.let { TerminalNotice(it) }
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .background(colors.ground),
                ) {
                    TerminalBody(
                        state = state,
                        callbacks = callbacks,
                        viewport = viewport,
                        focused = focused,
                        onKeyboard = { if (types) keyboard.showKeyboard() },
                        onPaste = { callbacks.clipboard()?.takeIf { it.isNotEmpty() }?.let(paste) },
                    )
                    // Off in a corner: the keyboard types into it, and
                    // nothing of it is drawn, said or touched.
                    AndroidView(
                        factory = { keyboard },
                        modifier = Modifier
                            .size(1.dp)
                            .clearAndSetSemantics {},
                    )
                }
                when {
                    header == null || state.gone -> Unit
                    header.exited -> TerminalExited(header = header, onNew = callbacks.onNewTerminal)
                    !hardwareKeyboard() -> TerminalKeyRow(
                        keys = header.keys,
                        control = header.control,
                        keyboardShown = keyboardShown,
                        onKey = { key ->
                            viewport.top = null
                            callbacks.onRowKey(key)
                        },
                        onControl = callbacks.onControl,
                        onKeyboard = { if (keyboardShown) keyboard.hideKeyboard() else keyboard.showKeyboard() },
                        modifier = Modifier.padding(vertical = Space.xxs),
                    )
                }
            }
        }
    }

    if (listOpen) {
        AmuxSheet(onDismissRequest = { listOpen = false }) {
            TerminalListContent(
                terminals = state.terminals,
                open = header?.id,
                onOpen = { id ->
                    listOpen = false
                    if (id != header?.id) callbacks.onOpenTerminal(id)
                },
                onNew = {
                    listOpen = false
                    callbacks.onNewTerminal()
                },
                onClose = { listOpen = false },
            )
        }
    }
    asking?.let { question ->
        TerminalAsk(
            question = question,
            onDismiss = { asking = null },
            onConfirm = {
                asking = null
                when (question) {
                    is TerminalQuestion.Paste -> callbacks.onPaste(question.text)
                    is TerminalQuestion.End -> callbacks.onEnd(question.item.id)
                }
            },
        )
    }
}

/** A keyboard of keys is attached, which has the row's keys of its own. */
@Composable
private fun hardwareKeyboard(): Boolean = LocalConfiguration.current.run {
    keyboard == Configuration.KEYBOARD_QWERTY && hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO
}

private sealed interface TerminalQuestion {
    data class Paste(val text: String) : TerminalQuestion
    data class End(val item: TerminalItem) : TerminalQuestion
}

/** The grid, or what is said in its place. */
@Composable
private fun TerminalBody(
    state: TerminalScreenState,
    callbacks: TerminalCallbacks,
    viewport: TerminalViewport,
    focused: Boolean,
    onKeyboard: () -> Unit,
    onPaste: () -> Unit,
) {
    val header = state.header
    TerminalSizing(viewport = viewport, onSize = callbacks.onSize)
    if (header == null || state.gone) {
        // The size is measured before there is anything to draw, since a
        // terminal opens at it.
        Box(modifier = Modifier.fillMaxSize().measuredInto(viewport))
        TerminalSaid(state = state, callbacks = callbacks)
        return
    }
    var marked by remember(header.id) { mutableStateOf<Pair<TerminalMarkView, IntOffset>?>(null) }
    var pasteAt by remember(header.id) { mutableStateOf<IntOffset?>(null) }
    val live by rememberUpdatedState(callbacks)
    val show by rememberUpdatedState(onKeyboard)
    val touches = remember {
        TerminalTouches(
            onTap = { line, column ->
                show()
                if (line != null) live.onTap(line, column)
            },
            onLink = { live.onOpenLink(it) },
            onMark = { mark, at -> marked = mark to at },
            onHoldBlank = { pasteAt = it },
            wordAt = { live.wordAt(it) },
            onWheel = { up, line, column -> live.onWheel(up, line, column) },
        )
    }
    val spoken = stringResource(R.string.terminal_grid_spoken)
    val screen = remember(state.lines) {
        state.lines.joinToString("\n") { line -> line.spans.joinToString("") { it.text }.trimEnd() }.trim()
    }
    // A mark is a place in the margin to touch, which nobody hears: each
    // command on the screen is offered by its words instead, the newest first.
    val sending = state.lines.mapNotNull { it.mark }.filter { it.command.isNotEmpty() }.asReversed().map { mark ->
        CustomAccessibilityAction(
            stringResource(R.string.terminal_send_command, mark.command.lineSequence().first()),
        ) {
            live.onSend(TerminalCaptureOf.Command(mark.row))
            true
        }
    }
    // The screen's links, each once though its lines wrap or repeat it.
    val opening = state.lines.flatMap { it.links }.asReversed().distinctBy { it.target }.map { link ->
        CustomAccessibilityAction(stringResource(R.string.terminal_open_link, link.target)) {
            live.onOpenLink(link)
            true
        }
    }
    TerminalGrid(
        header = header,
        lines = state.lines,
        history = state.history,
        viewport = viewport,
        focused = focused,
        touches = touches,
        onLookBack = callbacks.onLookBack,
        modifier = Modifier
            .fillMaxSize()
            .alpha(if (header.connected || header.exited) 1f else DIMMED)
            .semantics {
                contentDescription = spoken
                stateDescription = screen
                customActions = sending + opening
            }
            .testTag(TerminalTags.GRID),
    )
    viewport.selection?.let { held ->
        SelectionBar(
            viewport = viewport,
            selection = held,
            header = header,
            onCopy = {
                viewport.selection = null
                callbacks.onCopySelection(held)
            },
            onSend = {
                viewport.selection = null
                callbacks.onSend(TerminalCaptureOf.Rows(first = held.start.row, last = held.end.row))
            },
        )
    }
    marked?.let { (mark, at) ->
        Box(modifier = Modifier.offset { at }) {
            MarkMenu(mark = mark, callbacks = callbacks, onDismiss = { marked = null })
        }
    }
    pasteAt?.let { at ->
        Box(modifier = Modifier.offset { at }) {
            TerminalMenu(onDismiss = { pasteAt = null }) {
                TerminalMenuItem(stringResource(R.string.terminal_paste), AmuxIcon.ClipboardList, TerminalTags.MENU_PASTE) {
                    pasteAt = null
                    onPaste()
                }
            }
        }
    }
}

private fun Modifier.measuredInto(viewport: TerminalViewport): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints)
    viewport.area = androidx.compose.ui.unit.IntSize(placeable.width, placeable.height)
    layout(placeable.width, placeable.height) { placeable.place(0, 0) }
}

/** How a terminal out of reach is drawn: its last screen, plainly not the newest, and still readable. */
private const val DIMMED = 0.45f

/** What the page says with no terminal to draw. */
@Composable
private fun TerminalSaid(state: TerminalScreenState, callbacks: TerminalCallbacks) {
    val colors = AmuxTheme.colors
    val said = when {
        state.notOffered -> stringResource(R.string.terminal_not_offered)
        state.gone -> stringResource(R.string.terminal_gone)
        else -> state.failure
    }
    if (said == null) {
        Row(
            modifier = Modifier
                .padding(start = Space.margin, end = Space.margin, top = Space.l)
                .semantics(mergeDescendants = true) {}
                .testTag(TerminalTags.SAID),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
        ) {
            AmuxStateMark(state = RowState.Working)
            Text(
                text = stringResource(R.string.terminal_opening),
                style = AmuxTheme.typography.bodyEmphasis,
                color = colors.ink,
            )
        }
        return
    }
    Column(
        modifier = Modifier.padding(start = Space.margin, end = Space.margin, top = Space.l),
        verticalArrangement = Arrangement.spacedBy(Space.l),
    ) {
        Text(
            text = said,
            style = AmuxTheme.typography.body,
            color = if (state.failure != null && !state.notOffered) colors.removed else colors.ink,
            modifier = Modifier.testTag(TerminalTags.SAID),
        )
        if (state.gone) {
            AmuxActionButton(
                label = stringResource(R.string.terminal_new),
                onClick = callbacks.onNewTerminal,
                modifier = Modifier.testTag(TerminalTags.NEW),
            )
        } else if (!state.notOffered) {
            AmuxActionButton(
                label = stringResource(R.string.terminal_try_again),
                onClick = callbacks.onTryAgain,
                modifier = Modifier.testTag(TerminalTags.TRY_AGAIN),
            )
        }
    }
}

@Composable
private fun TerminalTopBar(
    state: TerminalScreenState,
    callbacks: TerminalCallbacks,
    onOpenList: () -> Unit,
    onPaste: () -> Unit,
    onEnd: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val header = state.header
    var moreOpen by remember { mutableStateOf(false) }
    val reaches = header != null && header.connected && !state.gone
    val under = when {
        header == null || state.gone -> null
        !header.connected && !header.exited -> stringResource(R.string.terminal_reconnecting)
        else -> PlaceNames.path(header.item.cwd)
    }
    AmuxTopBar(
        title = header?.item?.name?.ifEmpty { null } ?: stringResource(R.string.terminal_title),
        // One line, its front cut: the rows under it are the terminal's, and
        // the folder itself is at the path's end.
        subtitleContent = under?.let { words ->
            { Text(text = words, color = colors.inkMuted, maxLines = 1, overflow = TextOverflow.StartEllipsis) }
        },
        onNavigate = callbacks.onBack,
        navigationModifier = Modifier.testTag(TerminalTags.BACK),
    ) {
        if (state.notOffered) return@AmuxTopBar
        IconButton(onClick = onOpenList, modifier = Modifier.testTag(TerminalTags.LIST_BUTTON)) {
            Icon(icon = AmuxIcon.List, contentDescription = stringResource(R.string.terminal_list), tint = colors.ink)
        }
        Box {
            IconButton(onClick = { moreOpen = true }, modifier = Modifier.testTag(TerminalTags.MORE)) {
                Icon(
                    icon = AmuxIcon.EllipsisVertical,
                    contentDescription = stringResource(R.string.action_more),
                    tint = colors.ink,
                )
            }
            if (moreOpen) {
                TerminalMenu(onDismiss = { moreOpen = false }) {
                    TerminalMenuItem(stringResource(R.string.terminal_new), AmuxIcon.Plus, TerminalTags.MENU_NEW) {
                        moreOpen = false
                        callbacks.onNewTerminal()
                    }
                    if (reaches && header?.exited == false) {
                        TerminalMenuItem(
                            stringResource(R.string.terminal_paste),
                            AmuxIcon.ClipboardList,
                            TerminalTags.MENU_PASTE,
                        ) {
                            moreOpen = false
                            onPaste()
                        }
                    }
                    if (reaches) {
                        TerminalMenuItem(
                            stringResource(R.string.terminal_send_screen),
                            AmuxIcon.MessageSquareText,
                            TerminalTags.MENU_SEND_SCREEN,
                        ) {
                            moreOpen = false
                            callbacks.onSend(TerminalCaptureOf.Screen)
                        }
                    }
                    if (header != null) {
                        TerminalMenuItem(stringResource(R.string.terminal_close), AmuxIcon.X, TerminalTags.MENU_CLOSE) {
                            moreOpen = false
                            callbacks.onClose()
                        }
                    }
                    if (reaches && header?.exited == false) {
                        TerminalMenuItem(
                            stringResource(R.string.terminal_end),
                            AmuxIcon.Stop,
                            TerminalTags.MENU_END,
                            destructive = true,
                        ) {
                            moreOpen = false
                            onEnd()
                        }
                    }
                }
            }
        }
    }
}

/**
 * A menu that leaves the terminal its keyboard: one that took the keyboard
 * with the focus would drop the key row behind it and reflow the terminal,
 * and do it again on closing.
 */
@Composable
private fun TerminalMenu(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    DropdownMenu(
        expanded = true,
        onDismissRequest = onDismiss,
        properties = PopupProperties(flags = WindowManager.LayoutParams.FLAG_ALT_FOCUSABLE_IM),
        containerColor = AmuxTheme.colors.raised,
    ) { content() }
}

@Composable
private fun TerminalMenuItem(
    label: String,
    icon: AmuxIcon,
    tag: String,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = AmuxTheme.colors
    DropdownMenuItem(
        text = { Text(text = label, color = if (destructive) colors.removed else colors.ink) },
        leadingIcon = {
            Icon(icon = icon, contentDescription = null, tint = if (destructive) colors.removed else colors.inkMuted)
        },
        onClick = onClick,
        modifier = Modifier.testTag(tag),
    )
}

/** What a command's mark offers: how it ended, its words and its output, and the way to the agent. */
@Composable
private fun MarkMenu(mark: TerminalMarkView, callbacks: TerminalCallbacks, onDismiss: () -> Unit) {
    val colors = AmuxTheme.colors
    TerminalMenu(onDismiss = onDismiss) {
        Column(
            modifier = Modifier
                .padding(horizontal = Space.m, vertical = Space.xs)
                .semantics(mergeDescendants = true) {},
        ) {
            Text(
                text = mark.command.lineSequence().first().ifEmpty { stringResource(R.string.terminal_mark_unknown) },
                style = AmuxTheme.typography.monoSmall,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = terminalEnded(mark.exitCode, mark.durationMs),
                style = AmuxTheme.typography.caption,
                color = if ((mark.exitCode ?: 0) != 0) colors.removed else colors.inkMuted,
            )
        }
        if (mark.command.isNotEmpty()) {
            TerminalMenuItem(stringResource(R.string.terminal_copy_command), AmuxIcon.Copy, TerminalTags.COPY_COMMAND) {
                onDismiss()
                callbacks.onCopyText(mark.command)
            }
        }
        TerminalMenuItem(stringResource(R.string.terminal_copy_output), AmuxIcon.Copy, TerminalTags.COPY_OUTPUT) {
            onDismiss()
            callbacks.onCopyOutput(mark)
        }
        TerminalMenuItem(stringResource(R.string.terminal_send), AmuxIcon.MessageSquareText, TerminalTags.SEND) {
            onDismiss()
            callbacks.onSend(TerminalCaptureOf.Command(mark.row))
        }
    }
}

/** How a command ended, and after how long; that it runs on with no [exitCode]. */
@Composable
internal fun terminalEnded(exitCode: Int?, durationMs: ULong?): String {
    if (exitCode == null) return stringResource(R.string.terminal_mark_running)
    val took = durationMs?.toLong() ?: 0L
    // A command that came straight back has no duration worth a word.
    if (took < 1_000L) return stringResource(R.string.terminal_mark_done, exitCode)
    return stringResource(R.string.terminal_mark_done_after, exitCode, ChatWords.duration(took))
}

/** Copy and Send to Chat, over the selection or under it when there is no room over it. */
@Composable
private fun SelectionBar(
    viewport: TerminalViewport,
    selection: TerminalSelection,
    header: TerminalHeader,
    onCopy: () -> Unit,
    onSend: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val painter = rememberGridPainter(viewport, header)
    Surface(
        shape = RoundedCornerShape(AmuxTheme.metrics.controlRadius),
        color = colors.raised,
        contentColor = colors.ink,
        shadowElevation = AmuxTheme.metrics.floatElevation,
        border = androidx.compose.foundation.BorderStroke(AmuxTheme.metrics.hairline, colors.hairline),
        modifier = Modifier.layout { measurable, constraints ->
            val bar = measurable.measure(Constraints(maxWidth = constraints.maxWidth, maxHeight = constraints.maxHeight))
            val gap = Space.s.roundToPx()
            layout(constraints.maxWidth, constraints.maxHeight) {
                val place = TerminalPlace(
                    header = header,
                    cellWidth = painter.cellWidth,
                    cellHeight = painter.cellHeight,
                    area = viewport.area,
                    gutter = Space.margin.toPx(),
                    padding = Space.s.toPx(),
                    top = viewport.top,
                )
                val over = place.y(selection.start.row.toLong()).toInt() - bar.height - gap
                // Clear of the handles, which hang under the last line.
                val under = (place.y(selection.end.row.toLong()) + place.cellHeight).toInt() + 3 * gap
                val most = (constraints.maxHeight - bar.height - gap).coerceAtLeast(gap)
                val y = if (over >= gap) over else under
                bar.place(x = (constraints.maxWidth - bar.width) / 2, y = y.coerceIn(gap, most))
            }
        },
    ) {
        Row {
            SelectionAction(stringResource(R.string.terminal_copy), AmuxIcon.Copy, TerminalTags.COPY, onCopy)
            SelectionAction(stringResource(R.string.terminal_send), AmuxIcon.MessageSquareText, TerminalTags.SEND, onSend)
        }
    }
}

@Composable
private fun SelectionAction(label: String, icon: AmuxIcon, tag: String, onClick: () -> Unit) {
    val colors = AmuxTheme.colors
    Row(
        modifier = Modifier
            .heightIn(min = ThumbTarget.MinSize)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = Space.m)
            .testTag(tag),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Icon(icon = icon, contentDescription = null, tint = colors.inkMuted, modifier = Modifier.size(18.dp))
        Text(text = label, style = AmuxTheme.typography.detail, color = colors.ink, maxLines = 1)
    }
}

/** Whose size the terminal has, and the way to have it here. */
@Composable
private fun SizedFor(device: String, onUse: () -> Unit) {
    val colors = AmuxTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.ground)
            .padding(start = Space.margin, end = Space.s)
            .testTag(TerminalTags.SIZED),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = if (device.isEmpty()) {
                stringResource(R.string.terminal_sized_elsewhere)
            } else {
                stringResource(R.string.terminal_sized_for, device)
            },
            style = AmuxTheme.typography.detail,
            color = colors.inkMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = onUse, modifier = Modifier.testTag(TerminalTags.USE_PHONE)) {
            Text(
                text = stringResource(R.string.terminal_use_this_phone),
                style = AmuxTheme.typography.detail,
                color = colors.accent,
            )
        }
    }
}

@Composable
private fun TerminalNotice(text: String) {
    val colors = AmuxTheme.colors
    Text(
        text = text,
        style = AmuxTheme.typography.detail,
        color = colors.removed,
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.ground)
            .padding(horizontal = Space.margin, vertical = Space.s)
            .testTag(TerminalTags.NOTICE),
    )
}

/** In the key row's place once the shell is gone; its last screen stays above. */
@Composable
private fun TerminalExited(header: TerminalHeader, onNew: () -> Unit) {
    val colors = AmuxTheme.colors
    val code = header.exitCode
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.ground)
            .padding(horizontal = Space.margin, vertical = Space.xs)
            .testTag(TerminalTags.EXITED),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Text(
            text = if (code == null || code == 0) {
                stringResource(R.string.terminal_exited)
            } else {
                stringResource(R.string.terminal_exited_with, code)
            },
            style = AmuxTheme.typography.detail,
            color = colors.inkMuted,
            modifier = Modifier.weight(1f),
        )
        AmuxActionButton(
            label = stringResource(R.string.terminal_new),
            kind = ActionButtonKind.Outline,
            onClick = onNew,
            modifier = Modifier.testTag(TerminalTags.NEW),
        )
    }
}

/** The workspace's terminals, oldest first, with how each stands and what it said last. */
@Composable
fun TerminalListContent(
    terminals: List<TerminalItem>,
    open: String?,
    onOpen: (id: String) -> Unit,
    onNew: () -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val scroll = rememberScrollState()
    Column(modifier = modifier.fillMaxWidth()) {
        AmuxSheetHeader(
            title = stringResource(R.string.terminal_list),
            scrolled = scroll.canScrollBackward,
            onClose = onClose,
        )
        Column(modifier = Modifier.weight(1f, fill = false).verticalScroll(scroll)) {
            AmuxActionRow(
                icon = AmuxIcon.Plus,
                label = stringResource(R.string.terminal_new),
                onClick = onNew,
                modifier = Modifier.testTag(TerminalTags.NEW),
            )
            if (terminals.isEmpty()) {
                Text(
                    text = stringResource(R.string.terminal_list_empty),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                    modifier = Modifier.padding(horizontal = Space.margin, vertical = Space.m),
                )
            }
            terminals.forEachIndexed { place, item ->
                AmuxInsetHairline()
                TerminalRow(
                    item = item,
                    open = item.id == open,
                    onOpen = { onOpen(item.id) },
                    modifier = Modifier.testTag(TerminalTags.row(place)),
                )
            }
        }
    }
}

@Composable
private fun TerminalRow(item: TerminalItem, open: Boolean, onOpen: () -> Unit, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    val failed = item.state == TerminalRunState.PROMPT && (item.exitCode ?: 0) != 0
    Row(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .background(if (open) colors.sunken else Color.Transparent)
            .clickable(role = Role.Button, onClick = onOpen)
            .padding(horizontal = Space.margin, vertical = Space.s),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        AmuxStateMark(
            state = when (item.state) {
                TerminalRunState.RUNNING -> RowState.Working
                TerminalRunState.PROMPT -> RowState.Idle
                TerminalRunState.EXITED -> RowState.Settled
            },
        )
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = item.name,
                style = AmuxTheme.typography.bodyEmphasis,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (item.lastLine.isNotBlank()) {
                Text(
                    text = item.lastLine.trim(),
                    style = AmuxTheme.typography.monoSmall,
                    color = colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Text(
            text = when {
                failed -> stringResource(R.string.terminal_state_failed, item.exitCode ?: 0)
                item.state == TerminalRunState.RUNNING -> stringResource(R.string.terminal_state_running)
                item.state == TerminalRunState.EXITED -> stringResource(R.string.terminal_state_exited)
                else -> stringResource(R.string.terminal_state_prompt)
            },
            style = AmuxTheme.typography.caption,
            color = if (failed) colors.removed else colors.inkMuted,
        )
    }
}

@Composable
private fun TerminalAsk(question: TerminalQuestion, onDismiss: () -> Unit, onConfirm: () -> Unit) {
    val colors = AmuxTheme.colors
    val paste = question is TerminalQuestion.Paste
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.raised,
        titleContentColor = colors.ink,
        textContentColor = colors.inkMuted,
        title = {
            Text(
                text = stringResource(if (paste) R.string.terminal_paste_title else R.string.terminal_end_title),
                style = AmuxTheme.typography.bodyEmphasis,
            )
        },
        text = {
            when (question) {
                is TerminalQuestion.Paste -> Column(verticalArrangement = Arrangement.spacedBy(Space.s)) {
                    Text(
                        text = stringResource(R.string.terminal_paste_detail),
                        style = AmuxTheme.typography.detail,
                        color = colors.inkMuted,
                    )
                    Text(
                        text = question.text.trimEnd(),
                        style = AmuxTheme.typography.monoSmall,
                        color = colors.ink,
                        maxLines = 6,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                is TerminalQuestion.End -> Text(
                    text = stringResource(
                        R.string.terminal_end_detail,
                        question.item.command.ifEmpty { question.item.name },
                    ),
                    style = AmuxTheme.typography.detail,
                    color = colors.inkMuted,
                )
            }
        },
        confirmButton = {
            TextButton(onClick = onConfirm, modifier = Modifier.testTag(TerminalTags.CONFIRM)) {
                Text(
                    text = stringResource(if (paste) R.string.terminal_paste else R.string.terminal_end),
                    style = AmuxTheme.typography.bodyEmphasis,
                    color = if (paste) colors.ink else colors.removed,
                )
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
