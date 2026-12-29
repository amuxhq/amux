package sh.amux.features

import android.view.ViewGroup
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.exclude
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.onConsumedWindowInsetsChanged
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCompositionContext
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollDispatcher
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.launch
import sh.amux.appcore.Act
import sh.amux.appcore.AskField
import sh.amux.appcore.ChatId
import sh.amux.appcore.Chip
import sh.amux.appcore.ComposerAct
import sh.amux.appcore.FieldId
import sh.amux.appcore.MessageAct
import sh.amux.appcore.Offer
import sh.amux.appcore.SecretLine
import sh.amux.appcore.fieldTyped
import sh.amux.appcore.keysIn
import sh.amux.appphone.PhoneIntent
import sh.amux.bridge.DrawnField
import sh.amux.core.mirror.PhoneMirror
import sh.amux.design.AmuxTheme
import sh.amux.drawn.PageView
import sh.amux.wire.ByteKey

/** What the app lends every page the core's toolkit draws. */
class DrawnWith(
    val mirror: PhoneMirror,
    val send: (PhoneIntent) -> Unit,
    val blob: (ByteKey) -> ByteArray?,
    val platform: ComposerPlatform,
    /** The web view of one of a chat's pages, while the chat has the page. */
    val web: (ChatId, ULong) -> DrawnWeb? = { _, _ -> null },
    /** Begins a report of a problem, of the screen as it is. */
    val report: () -> Unit,
) {
    val act: (Act) -> Unit = { send(PhoneIntent.Act(it)) }
    val press: (Offer) -> Unit = { it.act?.let(act) }
}

/** One of the app's fields on a page, as the page speaks to it. */
private interface Writes {
    /** Empties it as the person would. */
    fun clears()

    /** Tells the core what is half written in it. */
    fun handsOver() = Unit

    /** Puts these where its caret is. */
    fun picks(photos: Boolean) = Unit
}

/**
 * A page drawn by the core's own toolkit. The fields on it are this app's,
 * standing where the page has room for them, and so are the menus it opens.
 * One that is not [live] takes in nothing new, and stays as it was.
 * One that [hugs] is as tall as what is in it. A finger that pulls down at its
 * top moves what is around it where that [gives], as a sheet does.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun DrawnPlace(drawn: Drawn, with: DrawnWith, modifier: Modifier = Modifier, hugs: Boolean = false, gives: Boolean = false, live: Boolean = true) {
    val view = drawn.view
    val focus = LocalFocusManager.current
    val browser = LocalUriHandler.current
    val within = rememberCompositionContext()
    val writes = remember(drawn) { HashMap<FieldId, Writes>() }
    val dark = AmuxTheme.colors.dark
    val density = LocalDensity.current
    val text = density.fontScale

    // What covers the page's foot, less what the app keeps clear below it.
    var consumed by remember { mutableStateOf(WindowInsets(0, 0, 0, 0)) }
    val keyboard = WindowInsets.ime.exclude(consumed)
    val foot = WindowInsets.navigationBars.exclude(consumed)

    val here = remember(drawn) { DrawnHosted(drawn) }
    here.Stands(with, live)

    val scrolls = remember { NestedScrollDispatcher() }
    val scope = rememberCoroutineScope()
    val over = remember(scrolls, scope) {
        object : PageView.Pulled {
            override fun by(down: Float) {
                val by = Offset(0f, down)
                val taken = scrolls.dispatchPreScroll(by, NestedScrollSource.UserInput)
                scrolls.dispatchPostScroll(taken, by - taken, NestedScrollSource.UserInput)
            }

            override fun ends(down: Float) {
                scope.launch {
                    val by = Velocity(0f, down)
                    val taken = scrolls.dispatchPreFling(by)
                    scrolls.dispatchPostFling(taken, by - taken)
                }
            }
        }
    }

    DisposableEffect(drawn, within) {
        val hosted = HashMap<ULong, FieldId>()

        fun host(new: DrawnField) {
            val number = new.number.toLong()
            val keys = FocusRequester()
            val field = ComposeView(view.context).apply {
                setParentCompositionContext(within)
                setContent {
                    val now = drawn.fields.find { it.number == new.number } ?: remember { new }
                    val modifier = Modifier
                        .focusRequester(keys)
                        .onFocusChanged { view.hasKeys(number, it.isFocused) }
                    Written(now, writes, with, modifier)
                }
            }
            view.host(number, field) { has -> if (has) keys.requestFocus() else focus.clearFocus() }
        }

        val around = object : Drawn.Around {
            override fun opens(url: String) = browser.openUri(url)

            override fun picks(photos: Boolean, into: FieldId) = writes[into]?.picks(photos) ?: Unit

            override fun clears(field: FieldId) = writes[field]?.clears() ?: Unit

            override fun writesIn(fields: List<DrawnField>) {
                // A chat's message keeps its caret while an ask is in its place.
                val gone = hosted.filter { (number, field) -> field !is FieldId.Message && fields.none { it.number == number } }
                for (number in gone.keys) {
                    view.unhost(number.toLong())
                    hosted -= number
                }
                for (new in fields) if (hosted.put(new.number, new.field) == null) host(new)
            }

            override fun finishesWriting() = writes.values.forEach { it.handsOver() }

            override fun reports() = with.report()

            override fun leavesField() = focus.clearFocus()

            override fun turnsWeb(forward: Boolean) = here.web?.turns(forward) ?: Unit

            override fun pastes() = here.typing?.let { typing -> view.pasted()?.let(typing.onPaste) } ?: Unit
        }
        drawn.around = around
        around.writesIn(drawn.fields)
        onDispose {
            drawn.around = null
            drawn.menu = null
            for (number in hosted.keys) view.unhost(number.toLong())
            // Another place may have it by now.
            if (view.over != null) view.over = null
        }
    }
    DisposableEffect(drawn, live) {
        if (!live && view.hasFocus()) focus.clearFocus()
        drawn.page.onScreen(live)
        onDispose { drawn.page.onScreen(false) }
    }

    Box(modifier.onConsumedWindowInsetsChanged { consumed = it }) {
        AndroidView(
            factory = {
                (view.parent as? ViewGroup)?.removeView(view)
                view.hugs = hugs
                view
            },
            update = {
                it.over = if (gives) over else null
                it.keyboard = { keyboard.getBottom(density) }
                it.foot = { foot.getBottom(density) }
                it.dark = dark
                it.text = text
            },
            // Read here so that the window is drawn as they move. The view asks
            // for them itself: this comes after its frame is made.
            modifier = Modifier
                .nestedScroll(NothingScrolls, scrolls)
                .layout { measurable, constraints ->
                    keyboard.getBottom(this)
                    foot.getBottom(this)
                    val placed = measurable.measure(constraints)
                    layout(placed.width, placed.height) { placed.place(0, 0) }
                },
        )
        drawn.menu?.let { open ->
            DrawnMenu(open, view.width, chosen = view::chosen) {
                drawn.menu = null
                view.menuClosed()
            }
        }
    }
}

private object NothingScrolls : NestedScrollConnection

@Composable
private fun Written(drawn: DrawnField, among: MutableMap<FieldId, Writes>, with: DrawnWith, modifier: Modifier) {
    val pages = with.mirror.shared
    when (val field = drawn.field) {
        is FieldId.Message -> {
            val there = pages.chats[field.v1]?.composer
            // The chat is gone before its page is out of sight.
            var last by remember { mutableStateOf(there) }
            if (there != null && there !== last) last = there
            val composer = last ?: return
            // Its commands are offered only while the caret is at its end.
            val caretAway = CoreChipField.CaretAway(
                known = { composer.value.caretAway },
                says = { with.act(Act.Composer(field.v1, ComposerAct.CaretAway(it))) },
            )
            MessageField(drawn, field.v1, among, with, chips = { composer.value.chips }, caretAway, modifier)
        }
        else -> PlainField(drawn, among, with, modifier)
    }
}

/** The message being written in a chat, with its files among its words. */
@Composable
private fun MessageField(
    drawn: DrawnField,
    chat: ChatId,
    among: MutableMap<FieldId, Writes>,
    with: DrawnWith,
    chips: () -> List<Chip>,
    caretAway: CoreChipField.CaretAway,
    modifier: Modifier,
) {
    val now by rememberUpdatedState(drawn)
    val write = { what: MessageAct -> with.act(Act.Composer(chat, ComposerAct.Write(what))) }
    val field = rememberCoreChipField(
        given = { now.given },
        chips = chips,
        typed = { write(MessageAct.Typed(it)) },
        pasted = { text, at -> write(MessageAct.AttachText(text, at)) },
        caretAway = caretAway,
    )
    Among(drawn.field, among, field) {
        object : Writes {
            override fun clears() = field.state.edit { replace(0, length, "") }

            override fun handsOver() = field.handOver()

            override fun picks(photos: Boolean) {
                // Where the caret was as they asked, not where it is once they come back.
                val at = field.state.selection.max.toUInt()
                with.platform.pick(if (photos) AttachChoice.Photo else AttachChoice.File) { files ->
                    if (files.isNotEmpty()) write(MessageAct.Attach(files, at))
                }
            }
        }
    }
    val colors = AmuxTheme.colors
    val markdown = remember(colors) { DraftMarkdown(faint = colors.inkFaint, muted = colors.inkMuted) }
    Box(contentAlignment = Alignment.CenterStart) {
        DraftTextField(
            field = field,
            images = with.blob,
            placeholder = drawn.hint,
            style = AmuxTheme.typography.body.copy(color = colors.ink),
            outputTransformation = markdown,
            modifier = modifier
                .fillMaxWidth()
                .semantics { contentDescription = drawn.called }
                .testTag(TestTags.CHAT_FIELD),
        )
    }
}

/** Goes to the address written in a web page's field. Whether it was one. */
private fun DrawnWith.visits(address: FieldId.Address): Boolean {
    val page = { mirror.shared.chats[address.v1]?.previews?.value?.pages.orEmpty().firstOrNull { it.id == address.v2 } }
    page()?.let { press(it.visit) }
    return page()?.mistyped == null
}

/** A field that holds words alone, in the frame the page draws. */
@Composable
private fun PlainField(drawn: DrawnField, among: MutableMap<FieldId, Writes>, with: DrawnWith, modifier: Modifier) {
    val act = with.act
    val focus = LocalFocusManager.current
    val colors = AmuxTheme.colors
    val now by rememberUpdatedState(drawn)
    val field = rememberCoreField(given = { now.given }, typed = { act(fieldTyped(now.field, it)) })
    var had by remember { mutableStateOf(false) }
    Among(drawn.field, among, field) {
        object : Writes {
            override fun clears() = field.edited(TextFieldValue())
        }
    }
    val type = AmuxTheme.typography
    val style = when (drawn.field) {
        is FieldId.Ask -> type.detail
        is FieldId.SandboxText -> type.monoSmall
        else -> type.body
    }.copy(color = colors.ink)
    val hidden = when {
        drawn.secret -> PasswordVisualTransformation()
        drawn.hidesKeys -> HiddenKeys(field.value.selection.takeIf { had })
        else -> VisualTransformation.None
    }
    BasicTextField(
        value = field.value,
        onValueChange = field::edited,
        textStyle = style,
        cursorBrush = SolidColor(colors.accent),
        singleLine = drawn.isOneLine(),
        visualTransformation = hidden,
        keyboardOptions = drawn.keyboard(),
        keyboardActions = KeyboardActions(
            onGo = {
                val address = now.field as? FieldId.Address
                if (address == null || with.visits(address)) focus.clearFocus()
            },
        ),
        modifier = modifier
            .fillMaxWidth()
            .onFocusChanged {
                // Another address is written over the one that stands there.
                if (it.isFocused && !had && now.field is FieldId.Address) {
                    field.edited(field.value.copy(selection = TextRange(0, field.value.text.length)))
                }
                had = it.isFocused
            }
            .semantics { contentDescription = drawn.called },
    ) { written ->
        // The page may give it more height than its one line has.
        Box(contentAlignment = if (drawn.isOneLine()) Alignment.CenterStart else Alignment.TopStart) {
            if (field.value.text.isEmpty()) Text(text = drawn.hint, style = style, color = colors.inkFaint)
            written()
        }
    }
}

/**
 * A dot for each letter of the keys, but on the lines where the person is. Each dot is as long as what it stands for,
 * so every place in it is one in the words.
 */
private data class HiddenKeys(val selected: TextRange?) : VisualTransformation {
    override fun filter(text: AnnotatedString): TransformedText {
        val words = text.text
        val shows = selected?.let {
            val from = words.lastIndexOf('\n', it.min - 1) + 1
            val to = words.indexOf('\n', it.max).takeIf { end -> end >= 0 } ?: words.length
            from..to
        }
        val shown = StringBuilder(words)
        for (key in keysIn(words)) {
            val (start, end) = key.start.toInt() to key.end.toInt()
            if (shows == null || end < shows.first || start > shows.last) {
                for (at in start until end) shown.setCharAt(at, '•')
            }
        }
        return TransformedText(AnnotatedString(shown.toString(), text.spanStyles), OffsetMapping.Identity)
    }
}

@Composable
private fun Among(field: FieldId, all: MutableMap<FieldId, Writes>, of: Any, writes: () -> Writes) =
    DisposableEffect(field, of) {
        val its = writes()
        all[field] = its
        onDispose { all.remove(field, its) }
    }

/** It is looked for by, or is a name: a line of its own ends no such thing. */
private fun DrawnField.isOneLine() = secret || numberWanted || isSearch() || when (val field = field) {
    is FieldId.Ask -> when (val line = field.v3) {
        is AskField.Key -> line.v2 == SecretLine.NAME
        else -> line is AskField.Form
    }
    is FieldId.Secret -> field.v2 == SecretLine.NAME
    is FieldId.NewAgentName, is FieldId.AgentName, FieldId.AccountEmail, is FieldId.Address, is FieldId.SandboxCode -> true
    else -> false
}

private fun DrawnField.isSearch() = when (field) {
    is FieldId.AgentSearch, is FieldId.FindFiles, is FieldId.FileSearch, is FieldId.NewAgentFolder, is FieldId.StartFrom, is FieldId.FindRepository, is FieldId.ReviewSearch -> true
    else -> false
}

private fun DrawnField.keyboard() = when {
    secret -> KeyboardOptions(keyboardType = KeyboardType.Password)
    numberWanted -> KeyboardOptions(keyboardType = KeyboardType.Decimal)
    field is FieldId.Address -> KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go)
    field == FieldId.AccountEmail -> KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email)
    field is FieldId.SandboxCode || field is FieldId.SandboxText -> KeyboardOptions(autoCorrectEnabled = false)
    isSearch() -> KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search)
    isOneLine() -> KeyboardOptions.Default
    else -> KeyboardOptions(capitalization = KeyboardCapitalization.Sentences)
}
