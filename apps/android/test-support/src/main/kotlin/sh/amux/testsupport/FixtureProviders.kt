package sh.amux.testsupport

import sh.amux.appvalues.Capabilities
import sh.amux.appvalues.HostProvider
import sh.amux.wire.Kind
import sh.amux.appvalues.ProviderLabel

/**
 * The agent programs the fixtures name, as a host would name them, and what
 * an agent of each can do: Claude, Codex, and for an ACP agent OpenCode. The iOS catalogue's fixtures name the same.
 */
object FixtureProviders {
    /** A fixture agent's program and what an agent of its kind can do. */
    fun of(kind: Kind): Pair<ProviderLabel, Capabilities> = when (kind) {
        Kind.CODEX -> ProviderLabel(provider = "codex", name = "Codex") to Capabilities(
            stopsJob = true, resumable = true, sendsNow = true,
            images = true, passesUnknownCommands = false,
        )
        Kind.ACP -> ProviderLabel(provider = "opencode", name = "OpenCode") to Capabilities(
            stopsJob = false, resumable = true, sendsNow = false,
            images = true, passesUnknownCommands = true,
        )
        Kind.CLAUDE, Kind.UNSPECIFIED -> ProviderLabel(provider = "claude", name = "Claude") to Capabilities(
            stopsJob = true, resumable = true, sendsNow = true,
            images = true, passesUnknownCommands = true,
        )
    }

    /** What an agent a host offers can do once started there. */
    fun capabilities(acp: Boolean, images: Boolean = true): Capabilities = Capabilities(
        stopsJob = !acp, resumable = true, sendsNow = !acp,
        images = images, passesUnknownCommands = true,
    )

    fun claude(signedIn: Boolean?): HostProvider = HostProvider(
        provider = "claude", name = "Claude", signInHint = "Run claude and sign in with /login.", version = "",
        capabilities = capabilities(acp = false), signedIn = signedIn,
    )

    fun codex(signedIn: Boolean?): HostProvider = HostProvider(
        provider = "codex", name = "Codex", signInHint = "Run codex login.", version = "",
        capabilities = capabilities(acp = false), signedIn = signedIn,
    )

    fun antigravity(signedIn: Boolean?): HostProvider = HostProvider(
        provider = "antigravity", name = "Antigravity", signInHint = "Log in with your Google account",
        version = "1.0.0", capabilities = capabilities(acp = true), signedIn = signedIn,
    )

    fun opencode(signedIn: Boolean?): HostProvider = HostProvider(
        provider = "opencode", name = "OpenCode", signInHint = "Run opencode auth login in the terminal",
        version = "1.18.33", capabilities = capabilities(acp = true), signedIn = signedIn,
    )
}
