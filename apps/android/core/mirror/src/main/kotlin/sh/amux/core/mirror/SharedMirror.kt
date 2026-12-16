package sh.amux.core.mirror

import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.runtime.snapshots.SnapshotStateMap
import sh.amux.appcore.AgentRow
import sh.amux.appcore.ChatId
import sh.amux.appcore.ChatPart
import sh.amux.appcore.ChatParts
import sh.amux.appcore.FilesOf
import sh.amux.appcore.FilesPart
import sh.amux.appcore.FilesParts
import sh.amux.appcore.FoldersMoved
import sh.amux.appcore.Listing
import sh.amux.appcore.PagePart
import sh.amux.appcore.Pages
import sh.amux.appcore.ReviewRow
import sh.amux.appcore.Row
import sh.amux.appcore.SharedMoved
import sh.amux.appcore.TerminalLine
import sh.amux.appcore.FolderRow

/**
 * What every app shows beside its own frame: the pages of the profile in
 * front, the rows of its list of agents, the chats that are open and the
 * files being looked through.
 */
@Stable
class SharedMirror internal constructor(whole: Pages) {
    val pages = PagesMirror(whole)
    val agents: SnapshotStateList<AgentRow> = rows()
    val chats: SnapshotStateMap<ChatId, ChatMirror> = mutableStateMapOf()
    val files: SnapshotStateMap<FilesOf, FilesMirror> = mutableStateMapOf()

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
                is SharedMoved.TerminalLines -> chats[one.v1]?.terminalLines?.move(
                    one.v2.removed,
                    one.v2.inserted.map { it.at to it.line },
                    one.v2.changed.map { it.at to it.line },
                )
                is SharedMoved.ReviewRows -> chats[one.v1]?.reviewRows?.move(
                    one.v2.removed,
                    one.v2.inserted.map { it.at to it.row },
                    one.v2.changed.map { it.at to it.row },
                )
                is SharedMoved.FilesOpened -> files[one.v1] = FilesMirror(one.v2)
                is SharedMoved.FilesClosed -> files.remove(one.v1)
                is SharedMoved.Files -> files[one.v1]?.set(one.v2)
                is SharedMoved.Folder -> files[one.v1]?.move(one.v2, one.v3)
            }
        }
    }
}

/** The pages of the profile in front. One that is absent is not on screen. */
@Stable
class PagesMirror internal constructor(whole: Pages) {
    val fleet = Part(whole.fleet)
    val newAgent = Part(whole.newAgent)
    val devices = Part(whole.devices)
    val setup = Part(whole.setup)
    val usage = Part(whole.usage)
    val accounts = Part(whole.accounts)
    val settings = Part(whole.settings)
    val pro = Part(whole.pro)
    val appearance = Part(whole.appearance)
    val account = Part(whole.account)
    val devicesAround = Part(whole.devicesAround)
    val agents = Part(whole.agents)
    val crashes = Part(whole.crashes)
    val report = Part(whole.report)
    val export = Part(whole.export)
    val update = Part(whole.update)
    val network = Part(whole.network)
    val notifications = Part(whole.notifications)
    val keys = Part(whole.keys)

    val whole: Pages
        get() = Pages(
            fleet = fleet.value,
            newAgent = newAgent.value,
            devices = devices.value,
            setup = setup.value,
            usage = usage.value,
            accounts = accounts.value,
            settings = settings.value,
            pro = pro.value,
            appearance = appearance.value,
            account = account.value,
            devicesAround = devicesAround.value,
            agents = agents.value,
            crashes = crashes.value,
            report = report.value,
            export = export.value,
            update = update.value,
            network = network.value,
            notifications = notifications.value,
            keys = keys.value,
        )

    internal fun set(part: PagePart) {
        when (part) {
            is PagePart.Fleet -> fleet.set(part.v1)
            is PagePart.NewAgent -> newAgent.set(part.v1)
            is PagePart.Devices -> devices.set(part.v1)
            is PagePart.Setup -> setup.set(part.v1)
            is PagePart.Usage -> usage.set(part.v1)
            is PagePart.Accounts -> accounts.set(part.v1)
            is PagePart.Settings -> settings.set(part.v1)
            is PagePart.Pro -> pro.set(part.v1)
            is PagePart.Appearance -> appearance.set(part.v1)
            is PagePart.Account -> account.set(part.v1)
            is PagePart.DevicesAround -> devicesAround.set(part.v1)
            is PagePart.Agents -> agents.set(part.v1)
            is PagePart.Crashes -> crashes.set(part.v1)
            is PagePart.Report -> report.set(part.v1)
            is PagePart.Export -> export.set(part.v1)
            is PagePart.Update -> update.set(part.v1)
            is PagePart.Network -> network.set(part.v1)
            is PagePart.Notifications -> notifications.set(part.v1)
            is PagePart.Keys -> keys.set(part.v1)
        }
    }
}

/** One open chat, as the core last handed it over. */
@Stable
class ChatMirror internal constructor(val id: ChatId, whole: ChatParts) {
    val feed = Part(whole.feed)
    val ruler = Part(whole.ruler)
    val agent = Part(whole.agent)
    val gone = Part(whole.gone)
    val start = Part(whole.start)
    val composer = Part(whole.composer)
    val asks = Part(whole.asks)
    val card = Part(whole.card)
    val review = Part(whole.review)
    val reviewMap = Part(whole.reviewMap)
    val terminals = Part(whole.terminals)
    val previews = Part(whole.previews)
    val bytes = Part(whole.bytes)

    /** Oldest first. */
    val rows: SnapshotStateList<Row> = rows()

    /** The lines of the terminal on screen. */
    val terminalLines: SnapshotStateList<TerminalLine> = rows()

    /** The rows of its review, while that is on screen. */
    val reviewRows: SnapshotStateList<ReviewRow> = rows()

    val parts: ChatParts
        get() = ChatParts(
            feed = feed.value,
            ruler = ruler.value,
            agent = agent.value,
            gone = gone.value,
            start = start.value,
            composer = composer.value,
            asks = asks.value,
            card = card.value,
            review = review.value,
            reviewMap = reviewMap.value,
            terminals = terminals.value,
            previews = previews.value,
            bytes = bytes.value,
        )

    internal fun set(part: ChatPart) {
        when (part) {
            is ChatPart.Feed -> feed.set(part.v1)
            is ChatPart.Ruler -> ruler.set(part.v1)
            is ChatPart.Agent -> agent.set(part.v1)
            is ChatPart.Gone -> gone.set(part.v1)
            is ChatPart.Start -> start.set(part.v1)
            is ChatPart.Composer -> composer.set(part.v1)
            is ChatPart.Asks -> asks.set(part.v1)
            is ChatPart.Card -> card.set(part.v1)
            is ChatPart.Review -> review.set(part.v1)
            is ChatPart.ReviewMap -> reviewMap.set(part.v1)
            is ChatPart.Terminals -> terminals.set(part.v1)
            is ChatPart.Previews -> previews.set(part.v1)
            is ChatPart.Bytes -> bytes.set(part.v1)
        }
    }
}

/** Files being looked through, as the core last handed them over. */
@Stable
class FilesMirror internal constructor(whole: FilesParts) {
    val folders = Part(whole.folders)
    val refresh = Part(whole.refresh)
    val finds = Part(whole.finds)
    val open = Part(whole.open)
    val failed = Part(whole.failed)

    /** The rows of each folder on screen that has any. */
    val rows: SnapshotStateMap<Listing, SnapshotStateList<FolderRow>> = mutableStateMapOf()

    val parts: FilesParts
        get() = FilesParts(
            folders = folders.value,
            refresh = refresh.value,
            finds = finds.value,
            open = open.value,
            failed = failed.value,
        )

    internal fun set(part: FilesPart) {
        when (part) {
            is FilesPart.Folders -> folders.set(part.v1)
            is FilesPart.Refresh -> refresh.set(part.v1)
            is FilesPart.Finds -> finds.set(part.v1)
            is FilesPart.Open -> open.set(part.v1)
            is FilesPart.Failed -> failed.set(part.v1)
        }
    }

    /** A folder left with no rows is no longer on screen. */
    internal fun move(at: Listing, moved: FoldersMoved) {
        val folder = rows.getOrPut(at) { rows() }
        folder.move(
            moved.removed,
            moved.inserted.map { it.at to it.row },
            moved.changed.map { it.at to it.row },
        )
        if (folder.isEmpty()) rows.remove(at)
    }
}
