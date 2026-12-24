package sh.amux.core.mirror

import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.runtime.snapshots.SnapshotStateMap
import sh.amux.appcore.AgentRow
import sh.amux.appcore.ChatId
import sh.amux.appcore.ChatPart
import sh.amux.appcore.NativeChat
import sh.amux.appcore.NativePages
import sh.amux.appcore.PagePart
import sh.amux.appcore.Row
import sh.amux.appcore.SharedMoved

/**
 * What the shell, the bars and the fields read beside the app's own frame: of
 * the pages of the profile in front, of its agents and of the chats that are
 * open.
 */
@Stable
class SharedMirror internal constructor(whole: NativePages) {
    val pages = PagesMirror(whole)
    val agents: SnapshotStateList<AgentRow> = rows()
    val chats: SnapshotStateMap<ChatId, ChatMirror> = mutableStateMapOf()

    internal fun apply(moved: List<SharedMoved>) {
        for (one in moved) {
            when (one) {
                is SharedMoved.Page -> pages.set(one.v1)
                is SharedMoved.Agents -> agents.move(
                    one.v1.removed,
                    one.v1.inserted.map { it.at to it.row },
                    one.v1.changed.map { it.at to it.row },
                )
                is SharedMoved.Opened -> chats[one.v1] = ChatMirror(one.v1, one.v2)
                is SharedMoved.Closed -> chats.remove(one.v1)
                is SharedMoved.Chat -> chats[one.v1]?.set(one.v2)
                is SharedMoved.Rows -> chats[one.v1]?.rows?.move(
                    one.v2.removed,
                    one.v2.inserted.map { it.at to it.row },
                    one.v2.changed.map { it.at to it.row },
                )
            }
        }
    }
}

/** The pages of the profile in front. One that is absent is not on screen. */
@Stable
class PagesMirror internal constructor(whole: NativePages) {
    val fleet = Part(whole.fleet)
    val devices = Part(whole.devices)
    val accounts = Part(whole.accounts)
    val appearance = Part(whole.appearance)
    val account = Part(whole.account)
    val devicesAround = Part(whole.devicesAround)
    val agents = Part(whole.agents)
    val crashes = Part(whole.crashes)
    val report = Part(whole.report)

    val whole: NativePages
        get() = NativePages(
            fleet = fleet.value,
            devices = devices.value,
            accounts = accounts.value,
            appearance = appearance.value,
            account = account.value,
            devicesAround = devicesAround.value,
            agents = agents.value,
            crashes = crashes.value,
            report = report.value,
        )

    internal fun set(part: PagePart) {
        when (part) {
            is PagePart.Fleet -> fleet.set(part.v1)
            is PagePart.Devices -> devices.set(part.v1)
            is PagePart.Accounts -> accounts.set(part.v1)
            is PagePart.Appearance -> appearance.set(part.v1)
            is PagePart.Account -> account.set(part.v1)
            is PagePart.DevicesAround -> devicesAround.set(part.v1)
            is PagePart.Agents -> agents.set(part.v1)
            is PagePart.Crashes -> crashes.set(part.v1)
            is PagePart.Report -> report.set(part.v1)
        }
    }
}

/** One open chat, as the core last handed it over. */
@Stable
class ChatMirror internal constructor(val id: ChatId, whole: NativeChat) {
    val feed = Part(whole.feed)
    val agent = Part(whole.agent)
    val composer = Part(whole.composer)
    val asks = Part(whole.asks)
    val card = Part(whole.card)
    val review = Part(whole.review)
    val terminals = Part(whole.terminals)
    val previews = Part(whole.previews)

    /** Oldest first. */
    val rows: SnapshotStateList<Row> = rows()

    val parts: NativeChat
        get() = NativeChat(
            feed = feed.value,
            agent = agent.value,
            composer = composer.value,
            asks = asks.value,
            card = card.value,
            review = review.value,
            terminals = terminals.value,
            previews = previews.value,
        )

    internal fun set(part: ChatPart) {
        when (part) {
            is ChatPart.Feed -> feed.set(part.v1)
            is ChatPart.Agent -> agent.set(part.v1)
            is ChatPart.Composer -> composer.set(part.v1)
            is ChatPart.Asks -> asks.set(part.v1)
            is ChatPart.Card -> card.set(part.v1)
            is ChatPart.Review -> review.set(part.v1)
            is ChatPart.Terminals -> terminals.set(part.v1)
            is ChatPart.Previews -> previews.set(part.v1)
        }
    }
}
