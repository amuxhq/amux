package sh.amux.testsupport

import sh.amux.wire.ByteKey

import sh.amux.features.AccountUi
import sh.amux.features.AgentsHomeState
import sh.amux.push.Said
import sh.amux.push.Wants
import sh.amux.uistate.Activity
import sh.amux.uistate.ActivityKind
import sh.amux.uiview.ActivityLine
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Attention
import sh.amux.uistate.ExitCause
import sh.amux.wire.Filing
import sh.amux.uiview.FleetCard
import sh.amux.uiview.FleetRow
import sh.amux.uiview.FleetSection
import sh.amux.uiview.HostGroup
import sh.amux.appvalues.HostView
import sh.amux.wire.Kind
import sh.amux.wire.Platform
import sh.amux.uiview.Reach
import sh.amux.wire.RouteKind
import sh.amux.uiview.RowState
import sh.amux.uiview.SecondLine
import sh.amux.uiview.SectionKind

/**
 * The iOS catalogue's invented fleet (`StoryFleet` in
 * `apps/apple/Amux/Debug/Stories.swift`), value for value: four machines,
 * agents in every state, a family and a few the person closed, so the
 * fleet stories compare one to one with iOS's.
 */
internal object StoryFleet {
    private const val NOW_MS = CatalogFixtures.NOW_MS
    private const val MINUTE_MS = 60_000L

    val desk = host(1, "desk", Platform.MACOS)
    val studio = host(2, "studio", Platform.MACOS)
    val pi = host(3, "garage-pi", Platform.LINUX)
    val laptop = host(4, "laptop", Platform.MACOS, trusted = false, candidate = true)
    val studioFound = host(5, "studio", Platform.MACOS, trusted = false, candidate = true)

    /** A machine on the account that only the relay reaches. */
    val onTheAccount = host(6, "nova-test", Platform.LINUX, trusted = false, candidate = true, relayOnly = true)

    /** The laptop with its pairing window open, as `amux pair` holds it. */
    val laptopOpen = host(4, "laptop", Platform.MACOS, trusted = false, candidate = true, pairingOpen = true)

    val ada = AccountUi(id = "ada", name = "Ada", email = "ada@example.com", line = "3 devices", signedIn = true, selected = true)
    val lovelace = AccountUi(id = "ada-work", name = "Lovelace Labs", email = "ada@lovelace.dev", line = "2 devices", signedIn = true, selected = false)

    /**
     * A day's agents.
     *
     * @param nearby whether a machine this phone has not paired is on its
     *   network, offering itself above the list.
     * @param subagents lists the migration's subagents under it, as a person
     *   who opened its family sees them.
     */
    fun busy(
        away: Boolean = false,
        accounts: Int = 1,
        nearby: Boolean = true,
        subagents: Boolean = false,
    ): AgentsHomeState {
        val studioReach: Reach = if (away) Reach.Away else Reach.Online(RouteKind.DIRECT)
        val studioHost = studio.copy(reach = studioReach)
        val pinned = listOf(
            row(10, "nightly-triage", desk, Attention.IDLE, minutes = 95, filing = Filing.PINNED, second = SecondLine.LastSaid("Nothing new failed overnight.")),
        )
        val needs = listOf(
            row(
                1, "release-notes", desk, Attention.NEEDS_YOU, minutes = 2,
                second = SecondLine.Said(Said.Ask(key = "", wants = Wants.Question("Which changes should the release notes keep?"), why = "", more = 0)),
            ),
            row(
                2, "auth-refactor", studioHost, Attention.NEEDS_YOU, minutes = 6, reach = studioReach,
                state = if (away) RowState.HostAway else RowState.NeedsYou, branch = "refactor-auth",
                second = SecondLine.Said(Said.Ask(key = "", wants = Wants.Run("cargo test -p amux-auth"), why = "", more = 0)),
            ),
        )
        val family = if (subagents) {
            // Claude's subagents, by the titles Claude gave them; each its own
            // agent with no folder, listed under the parent that runs it.
            listOf(
                row(
                    12, "Port the schema to the new store", desk, Attention.WORKING, minutes = 3, handle = "sub-3f9a01c2", native = true,
                    second = SecondLine.Step(ActivityLine(activity(ActivityKind.Running("t2")), step = "cargo test -p store")),
                ),
                row(
                    13, "Check the old migrations still apply", desk, Attention.NEEDS_YOU, minutes = 1, handle = "sub-81c4d2e7", native = true,
                    second = SecondLine.Said(Said.Ask(key = "", wants = Wants.Run("sqlite3 fleet.db .schema"), why = "", more = 0)),
                ),
            )
        } else {
            emptyList()
        }
        val live = listOf(
            row(
                3, "flaky-e2e", desk, Attention.WORKING, minutes = 1,
                second = SecondLine.Step(ActivityLine(activity(ActivityKind.Running("t1")), step = "cargo test -p e2e reconnect")),
            ),
            row(
                4, "migration", desk, Attention.WORKING, minutes = 3, children = 2, expanded = subagents,
                second = SecondLine.Step(ActivityLine(activity(ActivityKind.Subagents(2u)), step = null)),
            ),
        ) + family + listOf(
            row(
                5, "docs-pass", studioHost, Attention.WORKING, minutes = 4, kind = Kind.CODEX, reach = studioReach,
                state = if (away) RowState.HostAway else RowState.Working,
                second = SecondLine.Step(ActivityLine(activity(ActivityKind.Thinking), step = null)),
            ),
            row(6, "licensing", desk, Attention.IDLE, minutes = 18, second = SecondLine.LastSaid("Drafted the licensing page; it's ready for you to read.")),
            row(7, "sensor-logger", pi, Attention.IDLE, minutes = 52, kind = Kind.CODEX, second = SecondLine.LastSaid("Running under systemd now.")),
        )
        val sections = listOf(
            FleetSection(SectionKind.PINNED, families = 1u, foldedByDefault = false, rows = pinned),
            FleetSection(SectionKind.NEEDS_YOU, families = 2u, foldedByDefault = false, rows = needs),
            FleetSection(SectionKind.LIVE, families = 5u, foldedByDefault = false, rows = live),
            FleetSection(SectionKind.CLOSED, families = 3u, foldedByDefault = true, rows = settled(studioReach)),
        )
        val signedIn = listOf(ada, lovelace).take(accounts)
        return AgentsHomeState(
            loaded = true,
            rows = sections.flatMap { it.rows },
            sections = sections,
            needYou = 2,
            working = 3,
            machines = listOf(desk, studioHost, pi),
            discoveredHosts = if (nearby) listOf(laptop) else emptyList(),
            orderedAtMs = NOW_MS,
            accounts = signedIn,
            selectedAccount = signedIn.firstOrNull { it.selected },
            accountPro = if (signedIn.isEmpty()) null else !away,
            heldAwayHost = if (away) studioHost.name else null,
            usage = UsageFixtures.nearlyOut,
        )
    }

    /**
     * A settled agent says what it last said, as it did on the list; one
     * that failed says why.
     */
    fun settled(studioReach: Reach = Reach.Online(RouteKind.DIRECT)): List<FleetRow> = listOf(
        row(
            8, "spike-quic", studio.copy(reach = studioReach), Attention.EXITED, minutes = 180, reach = studioReach, exit = ExitCause.Finished,
            filing = Filing.CLOSED, second = SecondLine.LastSaid("QUIC holds up behind both NATs. The notes are in spike/quic.md."),
        ),
        row(
            11, "readme-pass", desk, Attention.EXITED, minutes = 240, exit = ExitCause.Ended, filing = Filing.CLOSED,
            second = SecondLine.LastSaid("Added a Getting started section to the README."),
        ),
        row(
            9, "bisect-hang", desk, Attention.EXITED, minutes = 300, exit = ExitCause.Failed("Claude exited: exit code 1"), filing = Filing.CLOSED,
            second = SecondLine.Exited(ExitCause.Failed("Claude exited: exit code 1")),
        ),
    )

    fun noAgents(): AgentsHomeState = AgentsHomeState(
        loaded = true,
        machines = listOf(desk),
        orderedAtMs = NOW_MS,
        accounts = listOf(ada),
        selectedAccount = ada,
    )

    /** Nothing paired, with what this phone has found on its network. */
    fun firstRun(
        found: List<HostView> = listOf(laptop),
        accounts: Int = 1,
        pro: Boolean? = null,
    ): AgentsHomeState {
        val signedIn = listOf(ada, lovelace).take(accounts)
        return AgentsHomeState(
            loaded = true,
            machines = emptyList(),
            discoveredHosts = found,
            orderedAtMs = NOW_MS,
            accounts = signedIn,
            selectedAccount = signedIn.firstOrNull { it.selected },
            accountPro = pro,
        )
    }

    /** A machine; one nobody paired was found on this network unless only the relay reaches it. */
    fun host(
        index: Int,
        name: String,
        platform: Platform,
        trusted: Boolean = true,
        candidate: Boolean = false,
        relayOnly: Boolean = false,
        pairingOpen: Boolean = false,
    ): HostView = HostView(
        hostId = ByteKey(ByteArray(16) { index.toByte() }),
        link = 0uL,
        name = name,
        local = false,
        trusted = trusted,
        candidate = candidate,
        reach = Reach.Online(RouteKind.DIRECT),
        group = if (!candidate) HostGroup.DIRECT else if (relayOnly) HostGroup.RELAYED else HostGroup.LOCAL,
        addrs = if (candidate && !relayOnly) listOf("192.168.1.$index:4433") else emptyList(),
        relayOnly = relayOnly,
        pairingOpen = pairingOpen,
        current = true,
        providers = listOf(
            FixtureProviders.claude(true),
            FixtureProviders.codex(true),
        ),
        platform = platform,
    )

    private fun activity(kind: ActivityKind): Activity =
        Activity(kind = kind, sinceMs = NOW_MS - MINUTE_MS, turnSinceMs = NOW_MS - MINUTE_MS)

    fun row(
        index: Int,
        name: String,
        host: HostView,
        attention: Attention,
        minutes: Long,
        kind: Kind = Kind.CLAUDE,
        reach: Reach = Reach.Online(RouteKind.DIRECT),
        state: RowState? = null,
        children: Int = 0,
        branch: String? = null,
        exit: ExitCause? = null,
        filing: Filing = Filing.OPEN,
        expanded: Boolean = false,
        handle: String? = null,
        native: Boolean = false,
        second: SecondLine,
    ): FleetRow = FleetRow(
        card = FleetCard(
            agent = AgentKey(host = host.hostId, agent = ByteKey(ByteArray(16) { index.toByte() })),
            name = name,
            handle = handle ?: name,
            kind = kind,
            provider = FixtureProviders.of(kind).first.provider,
            providerName = FixtureProviders.of(kind).first.name,
            attention = attention,
            state = state ?: liveState(attention, exit, filing),
            folder = if (native) "" else "/Users/ada/src/$name",
            phaseSinceMs = NOW_MS - minutes * MINUTE_MS,
            host = host.name,
            hostReach = reach,
            children = children.toUInt(),
            familyAttention = attention,
            members = (children + 1).toUInt(),
            descendants = children.toUInt(),
            backgroundJobs = 0u,
            closeHeld = false,
            filing = filing,
            topLevel = !native,
            native = native,
            branch = branch,
            exitCause = exit,
            repository = null,
        ),
        depth = if (native) 1u else 0u,
        expanded = expanded,
        secondLine = second,
    )
}

/** The state the runtime gives an agent on a reachable host. */
private fun liveState(attention: Attention, exit: ExitCause? = null, filing: Filing = Filing.OPEN): RowState =
    when (attention) {
        Attention.NEEDS_YOU -> RowState.NeedsYou
        Attention.WORKING -> RowState.Working
        Attention.STARTING -> RowState.Starting
        Attention.IDLE -> RowState.Idle
        Attention.EXITED -> when {
            exit is ExitCause.Failed -> RowState.Exited(exit)
            filing == Filing.CLOSED -> RowState.Settled
            else -> RowState.Exited(exit ?: ExitCause.Ended)
        }
    }
