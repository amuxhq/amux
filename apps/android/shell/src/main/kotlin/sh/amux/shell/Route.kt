package sh.amux.shell

import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.PairingInvitation
import sh.amux.uistate.AgentKey
import sh.amux.uiview.FileLink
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
    data class Conversation(val agent: AgentKey) : Route

    /** An agent's review, pushed over its chat. */
    data class Review(val agent: AgentKey) : Route

    /** A file an agent named, pushed over its chat or over a file that links to it. */
    data class File(val agent: AgentKey, val link: FileLink) : Route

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
    data object NewAgent : Route
    data class Paywall(val from: Tab) : Route

    /** Preferred owning tab when pushed from outside a tab context. */
    val preferredTab: Tab?
        get() = when (this) {
            is Conversation, is Review, is File, is Browser, is Terminal, is Usage, Settled -> Tab.Agents
            is Host -> Tab.Hosts
            is Paywall -> from
            Settings, NewAgent -> null
        }

    val routeName: String
        get() = when (this) {
            is Conversation -> "conversation"
            is Review -> "review"
            is File -> "file"
            is Browser -> "browser"
            is Terminal -> "terminal"
            is Host -> "host"
            Settled -> "settled"
            Settings -> "settings"
            is Usage -> "usage"
            NewAgent -> "new-agent"
            is Paywall -> "paywall"
        }
}

/**
 * Modal pairing sheet raised over whichever tab asked for it.
 */
sealed interface PairingModal {
    data class Code(val host: HostId) : PairingModal
    data class Link(val invitation: PairingInvitation) : PairingModal

    val modalName: String
        get() = when (this) {
            is Code -> "pin"
            is Link -> "pair-confirm"
        }
}
