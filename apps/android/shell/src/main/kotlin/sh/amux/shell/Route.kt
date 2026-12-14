package sh.amux.shell

import sh.amux.core.runtime.FilesOf
import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.PairingInvitation
import sh.amux.uistate.AgentKey
import sh.amux.features.ReviewPlace
import sh.amux.uiview.FileLink
import sh.amux.uiview.FolderChoice
import sh.amux.wire.ByteKey

/**
 * The two top-level bottom navigation destinations.
 */
enum class Tab(val wireName: String) {
    Agents("agents"),
    Hosts("hosts"),
}

/**
 * Full-screen routes pushed onto a tab's back stack.
 */
sealed interface Route {
    /**
     * An agent's chat. [writing] is the chat again, over the file or the review its message is about: the
     * keyboard is up, and going back returns to the lines that were being read.
     */
    data class Conversation(val agent: AgentKey, val writing: Boolean = false) : Route

    /** An agent's review, pushed over its chat, or over a file to read what changed at [place] in it. */
    data class Review(val agent: AgentKey, val place: ReviewPlace? = null) : Route

    /** A folder of an agent's files or of a device's: the one at [path], or the top one. */
    data class Folder(val of: FilesOf, val path: String? = null) : Route

    /** A search of files, from the folder at [folder]. */
    data class FilesSearch(val of: FilesOf, val folder: String) : Route

    /** A file. [fromTop] reads its path from the top of the agent's repository, as the review writes them. */
    data class File(val of: FilesOf, val link: FileLink, val fromTop: Boolean = false) : Route

    /** A preview of an agent's pages, pushed over its chat. */
    data class Browser(val agent: AgentKey, val opening: BrowserOpening) : Route

    /**
     * A terminal in an agent's workspace, pushed over its chat: [id]'s, or the one used last, or a new one.
     * The page can move on to another terminal, so a notification's [tap] is told apart from the last
     * one's about the same terminal, and opens what it names again.
     */
    data class Terminal(val agent: AgentKey, val id: String? = null, val tap: Int = 0) : Route
    data class Host(val host: HostId) : Route
    data object Settled : Route
    data object Settings : Route

    /** What is left of the provider accounts and what the agents used, or one account's. */
    data class Usage(val account: ByteKey? = null) : Route

    /** Starting an agent, on [host] in [folder] when it was asked for there. */
    data class NewAgent(val host: HostId? = null, val folder: FolderChoice? = null) : Route
    data class Paywall(val from: Tab) : Route

    /** Preferred owning tab when pushed from outside a tab context. */
    val preferredTab: Tab?
        get() = when (this) {
            is Conversation, is Review, is Browser, is Terminal, is Usage, Settled -> Tab.Agents
            is Folder -> of.tab
            is FilesSearch -> of.tab
            is File -> of.tab
            is Host -> Tab.Hosts
            is Paywall -> from
            is NewAgent, Settings -> null
        }

    /** The agent whose page this is, if it is one's. */
    val ofAgent: AgentKey?
        get() = when (this) {
            is Conversation -> agent
            is Review -> agent
            is Browser -> agent
            is Terminal -> agent
            is Folder -> of.agent
            is FilesSearch -> of.agent
            is File -> of.agent
            is Host, Settled, Settings, is Usage, is NewAgent, is Paywall -> null
        }

    val routeName: String
        get() = when (this) {
            is Conversation -> "conversation"
            is Review -> "review"
            is Folder -> "folder"
            is FilesSearch -> "files-search"
            is File -> "file"
            is Browser -> "browser"
            is Terminal -> "terminal"
            is Host -> "host"
            Settled -> "settled"
            Settings -> "settings"
            is Usage -> "usage"
            is NewAgent -> "new-agent"
            is Paywall -> "paywall"
        }
}

/** An agent's files stand over its chat, a device's over its page. */
private val FilesOf.tab: Tab get() = if (agent != null) Tab.Agents else Tab.Hosts

/**
 * Modal pairing sheet raised over whichever tab asked for it.
 */
sealed interface PairingModal {
    data class Device(val host: HostId) : PairingModal
    data class Link(val invitation: PairingInvitation) : PairingModal
}
