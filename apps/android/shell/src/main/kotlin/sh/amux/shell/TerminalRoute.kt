package sh.amux.shell

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.IntSize
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import sh.amux.appvalues.TerminalCopyOf
import sh.amux.appvalues.TerminalLink
import sh.amux.appvalues.TerminalLinkKind
import sh.amux.appvalues.TerminalOutcome
import sh.amux.core.runtime.Bridge
import sh.amux.core.runtime.StoreBundle
import sh.amux.core.runtime.TerminalSessionState
import sh.amux.core.runtime.failureDescription
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.features.TerminalCallbacks
import sh.amux.features.TerminalScreen
import sh.amux.features.TerminalScreenState
import sh.amux.uistate.AgentKey
import sh.amux.uiview.FileLink
import sh.amux.words.OpenableLink

/**
 * A terminal in an agent's workspace, pushed over its chat. It opens
 * [asked], or the one used last, or a new one, once the page knows how many cells it has, and is
 * left when the page goes: the shell runs on at the agent's device.
 *
 * The route holds its own lease on the chat, whose deltas carry the
 * terminal, so the chat stays open under the page.
 */
@Composable
internal fun TerminalRoute(
    route: Route.Terminal,
    stores: StoreBundle,
    router: Router,
) {
    val agent = route.agent
    val asked = route.id
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var opens by remember { mutableIntStateOf(0) }
    val lease = rememberChatLease(stores = stores, agent = agent, retryNonce = opens)
    val model = lease?.getOrNull()?.model
    val session = model?.terminal
    val state by remember(session) {
        session?.state ?: MutableStateFlow(TerminalSessionState())
    }.collectAsState()

    val dark = AmuxTheme.appearance == Appearance.Dark
    var size by remember { mutableStateOf<IntSize?>(null) }
    var notice by remember { mutableStateOf<String?>(null) }
    // The terminal the page was on, to come back to it from a file it linked
    // to, whichever was used since.
    var showing by rememberSaveable(asked) { mutableStateOf(asked) }
    val onScreen = state.header?.id?.takeIf { !state.gone }
    LaunchedEffect(onScreen) { if (onScreen != null) showing = onScreen }

    // What this page opened last, to leave it by.
    var opening by remember(session) { mutableStateOf<Int?>(null) }
    DisposableEffect(session) {
        session?.follow()
        onDispose {
            opening?.let { session?.leave(it) }
            session?.unfollow()
        }
    }

    val open by rememberUpdatedState { id: String?, new: Boolean ->
        notice = null
        size?.let { cells -> opening = session?.open(id, new, cells.width, cells.height, dark) }
        Unit
    }
    val copy by rememberUpdatedState { of: TerminalCopyOf ->
        scope.launch {
            session?.copy(of)
                ?.onSuccess { if (it.isNotEmpty()) ShellPlatform.copyToClipboard(context, it) }
                ?.onFailure { notice = it.failureDescription }
        }
        Unit
    }
    val offered = state.list?.offered != false
    // Once there is a chat to open it on and a size to open it at.
    val ready = session != null && size != null && offered
    LaunchedEffect(session, ready, asked) { if (ready) open(showing, false) }

    LaunchedEffect(session, dark) { session?.appearance(dark) }

    // The page goes with its shell, whether ⌃D ended it here, another device
    // did or the menu's End did: by its route, since End's answer may have
    // taken it away already.
    val finished = state.header?.finished == true
    LaunchedEffect(finished) {
        if (finished) {
            session?.close()
            router.close(route)
        }
    }

    // One size for every terminal on this phone, kept across launches.
    val prefs = remember(context) { context.getSharedPreferences(TERMINAL_PREFS, Context.MODE_PRIVATE) }

    TerminalScreen(
        textScale = remember(prefs) { prefs.getFloat(TEXT_SCALE, 1f) },
        state = TerminalScreenState(
            header = state.header,
            lines = state.lines,
            history = state.history,
            terminals = state.list?.terminals.orEmpty(),
            notOffered = !offered,
            gone = state.gone,
            failure = state.failure ?: lease?.exceptionOrNull()?.failureDescription,
            notice = notice,
        ),
        callbacks = remember(session, model, stores, router, context, agent) {
            TerminalCallbacks(
                onBack = { router.pop() },
                onSize = { cols, rows ->
                    val first = size == null
                    size = IntSize(cols, rows)
                    if (!first) session?.resize(cols, rows)
                },
                onPress = { session?.press(it) },
                onRowKey = { session?.rowKey(it) },
                onControl = { twice -> session?.control(twice) },
                onPaste = { session?.paste(it) },
                onTap = { line, column -> session?.tap(line, column) },
                onWheel = { up, line, column -> session?.wheel(up, line, column) },
                onFocus = { session?.focus(it) },
                onUseThisPhone = { session?.raise() },
                onLookBack = { first, count -> session?.lookBack(first, count) },
                wordAt = { session?.wordAt(it) },
                onCopySelection = { copy(TerminalCopyOf.Selection(it)) },
                onCopyText = { ShellPlatform.copyToClipboard(context, it) },
                onCopyOutput = { mark -> copy(TerminalCopyOf.Output(mark.row)) },
                onSend = { of ->
                    scope.launch {
                        session?.capture(of)
                            ?.onSuccess { captured ->
                                model.attachCapture(captured)
                                router.pop()
                            }
                            ?.onFailure { notice = it.failureDescription }
                    }
                },
                onOpenLink = { link ->
                    when (link.kind) {
                        // A server's own address opens in the agent's preview, as a chat's link does.
                        TerminalLinkKind.URL -> {
                            val preview = PreviewEntry.forLink(link.target, stores.previewTarget(agent), Bridge::previewLink)
                            if (preview != null) {
                                router.push(Route.Browser(agent, preview))
                            } else {
                                OpenableLink.parse(link.target)?.let { ShellPlatform.openExternalLink(context, it) }
                            }
                        }
                        TerminalLinkKind.PATH -> router.push(PreviewEntry.fileRoute(agent, link.file()))
                    }
                },
                onOpenTerminal = { id -> open(id, false) },
                onNewTerminal = { open(null, true) },
                onClose = {
                    session?.close()
                    router.pop()
                },
                onEnd = { id ->
                    scope.launch {
                        when (val ended = session?.end(id)) {
                            is TerminalOutcome.Failed -> notice = ended.reason
                            else -> router.close(route)
                        }
                    }
                },
                onTextScale = { prefs.edit().putFloat(TEXT_SCALE, it).apply() },
                onTryAgain = { if (session != null) open(showing, false) else opens += 1 },
                clipboard = { ShellPlatform.clipboardText(context) },
            )
        },
    )
}

private fun TerminalLink.file(): FileLink = FileLink(path = target, line = line, lastLine = null)

private const val TERMINAL_PREFS = "terminal"
private const val TEXT_SCALE = "text-scale"
