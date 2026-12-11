package sh.amux.shell

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import kotlinx.coroutines.delay
import sh.amux.core.runtime.StoreBundle
import sh.amux.core.runtime.failureDescription
import sh.amux.features.UsageAction
import sh.amux.features.UsageScreen
import sh.amux.wire.ByteKey
import sh.amux.words.UsageWords
import sh.amux.words.id

/** How often what is left is read again: a window resets with the clock alone. */
private const val READ_EVERY_MS = 30_000L

/** Keeps what is left current while a screen that draws it is in front. */
@Composable
internal fun ReadsUsage(stores: StoreBundle) {
    LaunchedEffect(stores) {
        while (true) {
            stores.usage.read()
            delay(READ_EVERY_MS)
        }
    }
}

/** What is left of every account and what the agents used, or the same of one [account]. */
@Composable
internal fun UsageRoute(account: ByteKey?, stores: StoreBundle, router: Router) {
    val page by stores.usage.state.collectAsState()
    ReadsUsage(stores)
    // What was used is asked for only while a page shows it.
    DisposableEffect(stores) {
        stores.usage.opened()
        onDispose { stores.usage.closed() }
    }
    UsageScreen(
        page = page,
        account = account,
        opens = { agent -> stores.fleet.snapshot.rows.any { it.id == agent } },
        redeem = { reset, of ->
            stores.usage.redeem(of.key, reset.id)
                .fold(onSuccess = UsageWords::redeemed, onFailure = { it.failureDescription })
        },
        onAction = { action ->
            when (action) {
                UsageAction.Back -> router.pop()
                is UsageAction.Range -> stores.usage.choose(action.range)
                is UsageAction.OpenAccount -> router.push(Route.Usage(action.key))
                is UsageAction.OpenAgent -> router.push(Route.Conversation(action.agent))
            }
        },
    )
}
