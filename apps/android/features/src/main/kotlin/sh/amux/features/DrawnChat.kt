package sh.amux.features

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCompositionContext
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.viewinterop.AndroidView
import kotlin.math.roundToInt
import sh.amux.appcore.Act
import sh.amux.appcore.ComposerAct
import sh.amux.appcore.FieldId
import sh.amux.appcore.MessageAct
import sh.amux.appcore.fieldTyped
import sh.amux.appphone.PhoneIntent
import sh.amux.bridge.DrawnField
import sh.amux.bridge.DrawnPage
import sh.amux.bridge.PageHost
import sh.amux.core.mirror.ChatMirror
import sh.amux.design.AmuxTheme
import sh.amux.drawn.PageMenu
import sh.amux.drawn.PageView
import sh.amux.wire.ByteKey

/**
 * A chat's page drawn by the core's own toolkit, under the app's own bar. The
 * field a message is written in is this app's, standing where the page has
 * room for it, and so are the menus the page opens.
 */
@Composable
internal fun DrawnChat(
    chat: ChatMirror,
    make: (PageHost) -> DrawnPage?,
    send: (PhoneIntent) -> Unit,
    act: (Act) -> Unit,
    blob: (ByteKey) -> ByteArray?,
    platform: ComposerPlatform,
    /** Begins a report of a problem, of the screen as it is. */
    report: () -> Unit,
    /** Rows go under the bar over the page, or none do. */
    scrolled: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val id = chat.id
    val write = { what: MessageAct -> act(Act.Composer(id, ComposerAct.Write(what))) }
    val field = rememberCoreChipField(
        given = { chat.composer.value.field },
        chips = { chat.composer.value.chips },
        typed = { write(MessageAct.Typed(it)) },
        pasted = { text, at -> write(MessageAct.AttachText(text, at)) },
    )
    var fields by remember(id) { mutableStateOf(emptyList<DrawnField>()) }
    var hosts by remember(id) { mutableStateOf<(List<DrawnField>) -> Unit>({}) }
    // The fields on it that hold words alone.
    val plain = remember(id) { HashMap<FieldId, CoreField>() }
    val focus = LocalFocusManager.current
    val browser = LocalUriHandler.current
    val sends by rememberUpdatedState(send)
    val writes by rememberUpdatedState(write)
    val page = remember(id) {
        make(
            object : PageHost {
                override fun does(intent: PhoneIntent) = sends(intent)

                override fun opens(url: String) = browser.openUri(url)

                override fun picks(photos: Boolean, into: FieldId) {
                    // Where the caret was as they asked, not where it is once they come back.
                    val at = field.state.selection.max.toUInt()
                    platform.pick(if (photos) AttachChoice.Photo else AttachChoice.File) { files ->
                        if (files.isNotEmpty()) writes(MessageAct.Attach(files, at))
                    }
                }

                override fun clears(which: FieldId) {
                    plain[which]?.edited(TextFieldValue())
                }

                // The bar over a chat has no search.
                override fun searchEnded() = Unit

                override fun writesIn(now: List<DrawnField>) {
                    fields = now
                    hosts(now)
                }

                override fun finishesWriting() = field.handOver()

                override fun reports() = report()

                override fun leavesField() = focus.clearFocus()
            },
        )
    } ?: return

    var menu by remember { mutableStateOf<PageMenu?>(null) }
    var view by remember { mutableStateOf<PageView?>(null) }
    val within = rememberCompositionContext()
    val dark = AmuxTheme.colors.dark
    val density = LocalDensity.current
    val text = density.fontScale
    val keyboard = WindowInsets.ime
    val foot = WindowInsets.navigationBars
    Box(modifier) {
        AndroidView(
            factory = { context ->
                PageView(context, page.view().toLong(), page).also { made ->
                    made.keyboard = { keyboard.getBottom(density) }
                    made.foot = { foot.getBottom(density) }
                    made.openMenu = { menu = it }
                    made.scrolled = scrolled
                    val hosted = HashMap<ULong, FieldId>()
                    // Before the page is drawn with a place for it.
                    val host = { now: List<DrawnField> ->
                        // The message's stays, with its caret, while an ask is open.
                        val gone = hosted.filter { (number, field) ->
                            field !is FieldId.Message && now.none { it.number == number }
                        }
                        for (number in gone.keys) {
                            made.unhost(number.toLong())
                            hosted -= number
                        }
                        for (new in now) {
                            if (hosted.put(new.number, new.field) != null) continue
                            val number = new.number.toLong()
                            val keys = FocusRequester()
                            made.host(
                                number,
                                ComposeView(context).apply {
                                    setParentCompositionContext(within)
                                    setContent {
                                        val within = Modifier
                                            .focusRequester(keys)
                                            .onFocusChanged { made.hasKeys(number, it.isFocused) }
                                        when (new.field) {
                                            is FieldId.Message -> Box(contentAlignment = Alignment.CenterStart) {
                                                MessageField(chat, field, blob, within)
                                            }
                                            else -> fields.find { it.number == new.number }?.let { PlainField(it, plain, act, within) }
                                        }
                                    }
                                },
                                giveKeys = { has -> if (has) keys.requestFocus() else focus.clearFocus() },
                            )
                        }
                    }
                    host(fields)
                    hosts = host
                    view = made
                }
            },
            update = {
                it.dark = dark
                it.text = text
            },
            onRelease = { page.destroy() },
            // Read here so that the window is drawn as they move. The view asks
            // for them itself: this comes after its frame is made.
            modifier = Modifier.layout { measurable, constraints ->
                keyboard.getBottom(this)
                foot.getBottom(this)
                val placed = measurable.measure(constraints)
                layout(placed.width, placed.height) { placed.place(0, 0) }
            },
        )
        menu?.let { open ->
            PageMenu(open, chosen = { view?.chosen(it) }) {
                menu = null
                view?.menuClosed()
            }
        }
    }
}

@Composable
private fun MessageField(
    chat: ChatMirror,
    field: CoreChipField,
    blob: (ByteKey) -> ByteArray?,
    modifier: Modifier,
) {
    val colors = AmuxTheme.colors
    val hint = messageHint(chat)
    val markdown = remember(colors) { DraftMarkdown(faint = colors.inkFaint, muted = colors.inkMuted) }
    DraftTextField(
        field = field,
        images = blob,
        placeholder = hint,
        style = AmuxTheme.typography.body.copy(color = colors.ink),
        outputTransformation = markdown,
        modifier = modifier
            .fillMaxWidth()
            .semantics { contentDescription = hint }
            .testTag(ChatComposerTags.INPUT_FIELD),
    )
}

/** A field of an ask's, in the frame the page draws. */
@Composable
private fun PlainField(
    drawn: DrawnField,
    among: MutableMap<FieldId, CoreField>,
    act: (Act) -> Unit,
    modifier: Modifier,
) {
    val colors = AmuxTheme.colors
    val style = AmuxTheme.typography.detail.copy(color = colors.ink)
    val now by rememberUpdatedState(drawn)
    val field = rememberCoreField(given = { now.given }, typed = { act(fieldTyped(now.field, it)) })
    DisposableEffect(field) {
        among[drawn.field] = field
        onDispose { among.remove(drawn.field, field) }
    }
    BasicTextField(
        value = field.value,
        onValueChange = field::edited,
        textStyle = style,
        cursorBrush = SolidColor(colors.accent),
        singleLine = drawn.secret || drawn.numberWanted,
        visualTransformation = if (drawn.secret) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = when {
            drawn.secret -> KeyboardOptions(keyboardType = KeyboardType.Password)
            drawn.numberWanted -> KeyboardOptions(keyboardType = KeyboardType.Decimal)
            else -> KeyboardOptions.Default
        },
        modifier = modifier.fillMaxWidth().semantics { contentDescription = drawn.hint },
    ) { written ->
        if (field.value.text.isEmpty()) Text(text = drawn.hint, style = style, color = colors.inkFaint)
        written()
    }
}

/** The menu a page asked for, beside what it is of. */
@Composable
private fun PageMenu(menu: PageMenu, chosen: (Int) -> Unit, close: () -> Unit) {
    val of = menu.of
    Box(
        Modifier
            .offset { IntOffset(of.left.roundToInt(), of.top.roundToInt()) }
            .layout { measurable, _ ->
                val size = Constraints.fixed(of.width().roundToInt(), of.height().roundToInt())
                val placed = measurable.measure(size)
                layout(placed.width, placed.height) { placed.place(0, 0) }
            },
    ) {
        DropdownMenu(expanded = true, onDismissRequest = close) {
            for (entry in menu.entries) {
                if (entry is PageMenu.Item) {
                    DropdownMenuItem(
                        text = { Text(entry.name) },
                        enabled = entry.off == null,
                        // What was chosen is told first.
                        onClick = {
                            chosen(entry.number)
                            close()
                        },
                    )
                }
            }
        }
    }
}
