package sh.amux.features

import android.content.res.Configuration
import android.view.View
import android.view.ViewGroup
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import sh.amux.appcore.Act
import sh.amux.appcore.TerminalsAct
import sh.amux.bridge.DrawnHosts
import sh.amux.bridge.WebStands

/** The web view of one of a chat's pages. The app keeps it while the chat has the page. */
interface DrawnWeb {
    /** Another takes its place once its process has gone. */
    val view: View

    val stands: WebStands

    /** To the page it was on before, or forward again. */
    fun turns(forward: Boolean)

    /** Has it go where the core says and do what it asks of the system, while it is on screen. */
    @Composable
    fun Here(live: Boolean)
}

/**
 * What of the app's stands on a drawn page beside its fields: the web view of
 * one of a chat's pages, or what the keyboard types a terminal through.
 */
internal class DrawnHosted(private val drawn: Drawn) {
    private val hosts = drawn.page.hosts()
    private val view = drawn.view

    var web: DrawnWeb? = null
        private set
    val typing: TerminalInputView? = (hosts as? DrawnHosts.Keys)?.let { TerminalInputView(view.context) }

    @Composable
    fun Stands(with: DrawnWith, live: Boolean) = when (hosts) {
        is DrawnHosts.Web -> Web(hosts, with, live)
        is DrawnHosts.Keys -> Keys(hosts, typing!!, with)
        null -> Unit
    }

    @Composable
    private fun Web(of: DrawnHosts.Web, with: DrawnWith, live: Boolean) {
        val web = with.web(of.chat, of.page)
        SideEffect { this.web = web }
        if (web == null) return
        web.Here(live)
        val shows = web.view
        DisposableEffect(shows) {
            (shows.parent as? ViewGroup)?.removeView(shows)
            view.host(of.number.toLong(), shows, saysHowTall = false) { if (it) shows.requestFocus() else shows.clearFocus() }
            onDispose { view.unhost(of.number.toLong()) }
        }
        val stands = web.stands
        LaunchedEffect(stands) { drawn.page.webStands(stands) }
    }

    @OptIn(ExperimentalLayoutApi::class)
    @Composable
    private fun Keys(of: DrawnHosts.Keys, typing: TerminalInputView, with: DrawnWith) {
        val number = of.number.toLong()
        DisposableEffect(typing) {
            typing.onPress = { with.act(Act.Terminals(of.chat, TerminalsAct.Key(of.view, it))) }
            typing.onPaste = { with.act(Act.Terminals(of.chat, TerminalsAct.Paste(of.view, it))) }
            typing.onFocused = { view.hasKeys(number, it) }
            view.host(number, typing, saysHowTall = false) { if (it) typing.showKeyboard() else typing.hideKeyboard() }
            onDispose { view.unhost(number) }
        }
        val attached = LocalConfiguration.current.run {
            keyboard == Configuration.KEYBOARD_QWERTY && hardKeyboardHidden == Configuration.HARDKEYBOARDHIDDEN_NO
        }
        LaunchedEffect(attached) { drawn.page.attached(attached) }
        // Back puts the phone's keyboard away and says so to nobody. Without
        // one there is nothing to type with, and the page can offer it again.
        val up = WindowInsets.isImeVisible
        val was = remember { mutableStateOf(false) }
        LaunchedEffect(up) {
            if (up) typing.keyboardCame() else if (was.value && !attached && !typing.owed) typing.clearFocus()
            was.value = up
        }
    }
}
