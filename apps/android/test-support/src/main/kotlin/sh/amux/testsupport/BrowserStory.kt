package sh.amux.testsupport

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.amux.appvalues.PreviewProblemKind
import sh.amux.features.BrowserProblem
import sh.amux.features.BrowserScreenState

/**
 * The preview the storybook draws: the journey's site on the desk, at
 * `site-7c2e.localhost:41873`, with the words the runtime gives each way a
 * preview's connection fails.
 */
internal object BrowserStory {
    private const val DEVICE = "desk"
    private const val PORT = 41873

    val state = BrowserScreenState(address = "localhost:$PORT", label = "site")

    /** The proxy's words for a connection that ran into [kind], as the runtime words them. */
    fun problem(kind: PreviewProblemKind): BrowserScreenState = state.copy(
        problem = when (kind) {
            PreviewProblemKind.NOTHING_LISTENING -> BrowserProblem(
                title = "Nothing is running on port $PORT",
                detail = "Nothing on $DEVICE is listening on localhost:$PORT. Start the server there, or ask the agent to, then reload.",
            )
            PreviewProblemKind.UNREACHABLE -> BrowserProblem(
                title = "$DEVICE can't be reached",
                detail = "The preview loads again once $DEVICE is back online.",
            )
            PreviewProblemKind.PLAN_LAPSED -> BrowserProblem(
                title = "$DEVICE is reachable only through the relay",
                detail = "The relay carries a device's links on a paid plan, and this account's plan has lapsed.",
            )
            PreviewProblemKind.TUNNELS_OFF -> BrowserProblem(
                title = "Previews are off on $DEVICE",
                detail = "Switch on the Tunnels experiment in $DEVICE's settings to preview its pages.",
            )
            PreviewProblemKind.NOT_THE_DEVICE -> BrowserProblem(
                title = "example.com:443 isn't on $DEVICE",
                detail = "A preview reaches only $DEVICE's own localhost and names under .localhost.",
            )
            PreviewProblemKind.FAILED -> BrowserProblem(
                title = "site-7c2e.localhost:$PORT didn't load",
                detail = "The connection was reset by the device.",
            )
        },
    )

    /** The page before anything of it has arrived: the web view's own blank. */
    @Composable
    fun Blank() {
        Box(modifier = Modifier.fillMaxSize().background(Color.White))
    }

    /**
     * A stand-in for the journey's page, which no web view draws in the
     * storybook: its heading in its stylesheet's green, and the words it
     * fetched through the tunnel.
     */
    @Composable
    fun Page() {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .background(Color.White)
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = "Served on the desk",
                style = TextStyle(fontSize = 32.sp, fontWeight = FontWeight.Bold, color = Color(0xFF14783C)),
            )
            Text(
                text = "fetched through the tunnel",
                style = TextStyle(fontSize = 16.sp, color = Color.Black),
            )
        }
    }
}
