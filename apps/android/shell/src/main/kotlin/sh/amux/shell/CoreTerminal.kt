package sh.amux.shell

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import sh.amux.appcore.Act
import sh.amux.appcore.ChatId
import sh.amux.appcore.Offer
import sh.amux.appcore.TerminalProblem
import sh.amux.appcore.TerminalScreenView
import sh.amux.appcore.TerminalSized
import sh.amux.appcore.TerminalState
import sh.amux.appcore.TerminalsAct
import sh.amux.appvalues.TerminalHeader
import sh.amux.core.mirror.ChatMirror
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.features.TerminalCallbacks
import sh.amux.features.TerminalScreen
import sh.amux.features.TerminalScreenState
import sh.amux.appcore.TerminalCaptureOf as CoreCaptureOf
import sh.amux.appcore.TerminalCopyOf as CoreCopyOf
import sh.amux.appcore.TerminalCursorView as CoreCursorView
import sh.amux.appcore.TerminalItem as CoreItem
import sh.amux.appcore.TerminalKeyPress as CoreKeyPress
import sh.amux.appcore.TerminalLine as CoreLine
import sh.amux.appcore.TerminalLink as CoreLink
import sh.amux.appcore.TerminalLinkKind as CoreLinkKind
import sh.amux.appcore.TerminalMarkView as CoreMark
import sh.amux.appcore.TerminalNamedKey as CoreNamedKey
import sh.amux.appcore.TerminalPoint as CorePoint
import sh.amux.appcore.TerminalRowKey as CoreRowKey
import sh.amux.appcore.TerminalSelection as CoreSelection
import sh.amux.appvalues.TerminalCaptureOf
import sh.amux.appvalues.TerminalControlKey
import sh.amux.appvalues.TerminalCursorShape
import sh.amux.appvalues.TerminalCursorView
import sh.amux.appvalues.TerminalItem
import sh.amux.appvalues.TerminalKeyPress
import sh.amux.appvalues.TerminalLine
import sh.amux.appvalues.TerminalLink
import sh.amux.appvalues.TerminalLinkKind
import sh.amux.appvalues.TerminalMarkView
import sh.amux.appvalues.TerminalNamedKey
import sh.amux.appvalues.TerminalPoint
import sh.amux.appvalues.TerminalRowKey
import sh.amux.appvalues.TerminalRunState
import sh.amux.appvalues.TerminalSelection

/**
 * A view of a terminal on a page over its chat, as the core shows it. The
 * terminal screen draws the values the old app's runtime made, which have
 * the same shape as the core's, so they are copied across both ways here.
 */
@Composable
internal fun CoreTerminal(
    chat: ChatMirror,
    id: ChatId,
    view: ULong,
    press: (Offer) -> Unit,
    act: (Act) -> Unit,
    back: () -> Unit,
) {
    val context = LocalContext.current
    val terminals = chat.terminals.value
    val screen = terminals?.screen?.takeIf { it.view == view }
    val terminal = { it: TerminalsAct -> act(Act.Terminals(id, it)) }
    val dark = AmuxTheme.appearance == Appearance.Dark
    LaunchedEffect(view, dark) { terminal(TerminalsAct.Appearance(view, dark)) }
    val tab = terminals?.tabs?.firstOrNull { it.view == view }
    TerminalScreen(
        state = TerminalScreenState(
            header = screen?.let { header(it, tab?.shell) },
            lines = chat.terminalLines.map { it.old() },
            history = screen?.history.orEmpty().associate { it.row.toLong() to it.old() },
            terminals = terminals?.shells.orEmpty().map { it.old() },
            notOffered = terminals == null,
            unsent = screen?.unsent == true,
            failure = (screen?.state as? TerminalState.Failed)?.let { problem(it.why) },
            notice = terminals?.problem?.let { problem(it.why) },
        ),
        callbacks = TerminalCallbacks(
            onBack = back,
            onSize = { cols, rows -> terminal(TerminalsAct.Sized(view, cols.toUInt(), rows.toUInt())) },
            onPress = { terminal(TerminalsAct.Key(view, it.core())) },
            onRowKey = { terminal(TerminalsAct.RowKey(view, CoreRowKey.valueOf(it.name))) },
            onControl = { twice -> terminal(TerminalsAct.Control(view, twice)) },
            onPaste = { terminal(TerminalsAct.Paste(view, it)) },
            onTap = { line, column -> terminal(TerminalsAct.Tap(view, line.toUInt(), column.toUInt())) },
            onWheel = { up, line, column -> terminal(TerminalsAct.Wheel(view, up, line.toUInt(), column.toUInt())) },
            onFocus = { terminal(TerminalsAct.Focus(view, it)) },
            onUseThisPhone = { terminal(TerminalsAct.Raise(view)) },
            onLookBack = { first, count -> terminal(TerminalsAct.Read(view, first.toULong(), count.toULong())) },
            // The word comes back with the screen; a second hold picks it.
            wordAt = { at ->
                terminal(TerminalsAct.Hold(view, at.core()))
                screen?.word?.old()
            },
            onCopySelection = { terminal(TerminalsAct.Copy(view, CoreCopyOf.Selection(it.core()))) },
            onCopyText = { ShellPlatform.copyToClipboard(context, it) },
            onCopyOutput = { mark -> terminal(TerminalsAct.Copy(view, CoreCopyOf.Output(mark.row))) },
            onSend = { terminal(TerminalsAct.Send(view, it.core())) },
            onOpenLink = { terminal(TerminalsAct.OpenLink(view, it.core())) },
            onOpenTerminal = { shell -> terminals?.shells?.firstOrNull { it.id == shell }?.let { press(it.show) } },
            onNewTerminal = { terminals?.new?.let(press) },
            onClose = { screen?.close?.let(press) },
            // The screen has asked already over a command that runs.
            onEnd = {
                terminal(TerminalsAct.End(view))
                terminal(TerminalsAct.EndAnyway(view))
            },
            onTryAgain = { screen?.tryAgain?.let(press) },
            clipboard = { ShellPlatform.clipboardText(context) },
        ),
    )
    screen?.paste?.let { ask ->
        AlertDialog(
            onDismissRequest = { press(ask.keep) },
            text = { Text(pluralStringResource(R.plurals.shell_terminal_paste_lines, ask.lines.toInt(), ask.lines.toInt())) },
            confirmButton = { TextButton(onClick = { press(ask.paste) }) { Text(stringResource(R.string.shell_terminal_paste)) } },
            dismissButton = { TextButton(onClick = { press(ask.keep) }) { Text(stringResource(R.string.shell_terminal_keep)) } },
        )
    }
}

private fun header(screen: TerminalScreenView, shell: CoreItem?): TerminalHeader {
    val state = screen.state
    return TerminalHeader(
        id = shell?.id.orEmpty(),
        item = shell?.old() ?: TerminalItem("", screen.title, TerminalRunState.PROMPT, "", null, "", "", screen.views, 0uL, 0uL),
        cols = screen.cols,
        rows = screen.rows,
        cursor = screen.cursor?.old(),
        title = screen.title,
        altScreen = screen.altScreen,
        mouse = screen.mouse,
        password = screen.password,
        // The core asks before a paste of many lines itself.
        bracketedPaste = true,
        sizedHere = screen.sized is TerminalSized.Here,
        sizedFor = (screen.sized as? TerminalSized.For)?.device.orEmpty(),
        views = screen.views,
        scrollback = screen.scrollback,
        connected = state is TerminalState.Live || state is TerminalState.Coming,
        exited = state is TerminalState.Ended,
        exitCode = (state as? TerminalState.Ended)?.exitCode,
        // The core takes the page away with its shell.
        finished = false,
        keys = screen.keys.map { TerminalRowKey.valueOf(it.name) },
        control = TerminalControlKey.valueOf(screen.control.name),
    )
}

@Composable
private fun problem(why: TerminalProblem): String = when (why) {
    TerminalProblem.Unreachable -> stringResource(R.string.shell_terminal_unreachable)
    TerminalProblem.NotOffered -> stringResource(R.string.shell_terminal_not_offered)
    TerminalProblem.Ended -> stringResource(R.string.shell_terminal_ended)
    TerminalProblem.Unreadable -> stringResource(R.string.shell_terminal_unreadable)
    is TerminalProblem.Said -> why.v1
}

// The core keeps a mark's row on its line.
private fun CoreLine.old() = TerminalLine(spans, wrapped, mark?.old(row), links.map { it.old() })

private fun CoreMark.old(row: ULong) = TerminalMarkView(command, exitCode, durationMs, row)

private fun CoreLink.old() = TerminalLink(column, cells, target, TerminalLinkKind.valueOf(kind.name), line)

private fun TerminalLink.core() = CoreLink(column, cells, target, CoreLinkKind.valueOf(kind.name), line)

private fun CoreCursorView.old() = TerminalCursorView(column, line, TerminalCursorShape.valueOf(shape.name), blinking)

private fun CoreItem.old() = TerminalItem(
    id, name, TerminalRunState.valueOf(state.name), command, exitCode, lastLine, cwd, views, runningSinceMs, usedAtMs,
)

private fun CoreSelection.old() = TerminalSelection(TerminalPoint(start.row, start.column), TerminalPoint(end.row, end.column))

private fun TerminalPoint.core() = CorePoint(row, column)

private fun TerminalSelection.core() = CoreSelection(start.core(), end.core())

private fun TerminalCaptureOf.core(): CoreCaptureOf = when (this) {
    is TerminalCaptureOf.Command -> CoreCaptureOf.Command(row)
    is TerminalCaptureOf.Rows -> CoreCaptureOf.Rows(first, last)
    TerminalCaptureOf.Screen -> CoreCaptureOf.Screen
}

private fun TerminalKeyPress.core(): CoreKeyPress = when (this) {
    is TerminalKeyPress.Text -> CoreKeyPress.Text(text)
    is TerminalKeyPress.Named -> CoreKeyPress.Named(CoreNamedKey.valueOf(key.name), shift, control, alt, command)
    is TerminalKeyPress.Chord -> CoreKeyPress.Chord(character, shift, control, alt, command)
}
