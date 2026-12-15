package sh.amux.testsupport

import sh.amux.wire.ByteKey
import sh.amux.words.PlaceNames

import sh.amux.features.AccountUi
import sh.amux.features.AgentsHomeState
import sh.amux.push.Said
import sh.amux.push.Wants
import sh.amux.appcore.LastStep
import sh.amux.uistate.AgentKey
import sh.amux.uistate.Attention
import sh.amux.uistate.ExitCause
import sh.amux.wire.Filing
import sh.amux.appcore.FleetCard
import sh.amux.appcore.FleetRow
import sh.amux.appcore.FleetSection
import sh.amux.fixtures.deviceFixture
import sh.amux.appcore.DeviceLine
import sh.amux.appcore.DevicePlace
import sh.amux.appvalues.HostView
import sh.amux.wire.Kind
import sh.amux.wire.Platform
import sh.amux.appcore.Reach
import sh.amux.wire.RouteKind
import sh.amux.appcore.RowState
import sh.amux.appcore.SecondLine
import sh.amux.appcore.SectionKind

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
    val laptop = host(4, "laptop", Platform.MACOS, DeviceLine.Nearby)
    val studioFound = host(5, "studio", Platform.MACOS, DeviceLine.Nearby)

    /** A machine on the account that only the relay reaches. */
    val onTheAccount = host(6, "nova-test", Platform.LINUX, DeviceLine.NeedsPro)

    val ada = AccountUi(id = "ada", name = "Ada", email = "ada@example.com", line = "3 devices", signedIn = true, selected = true)
    val lovelace = AccountUi(id = "ada-work", name = "Lovelace Labs", email = "ada@lovelace.dev", line = "2 devices", signedIn = true, selected = false)

    /**
     * A day's agents.
     *
     * @param subagents one of the migration's subagents waits on the
     *   person, and the migration's card speaks for it.
     */
    fun busy(
        away: Boolean = false,
        accounts: Int = 1,
        subagents: Boolean = false,
    ): AgentsHomeState {
        val studioReach: Reach = if (away) Reach.Away else Reach.Online(RouteKind.DIRECT)
        val studioHost = studio.copy(reach = studioReach)
        val pinned = listOf(
            row(10, "nightly-triage", desk, Attention.IDLE, minutes = 95, filing = Filing.PINNED, second = SecondLine.LastSaid("Nothing new failed overnight.")),
        )
        // Waiting on its two subagents, it says what it last said; once one of
        // them asks, its card says what that one asks, among those that need
        // the person.
        val migration = row(
            4, "migration", desk, Attention.WORKING, minutes = 3, children = 2, memberAsks = subagents,
            second = if (subagents) {
                SecondLine.Said(Said.Ask(key = "", wants = Wants.Run("sqlite3 fleet.db .schema"), why = "", more = 0))
            } else {
                SecondLine.LastSaid("Splitting the port between two subagents.")
            },
        )
        val needs = (if (subagents) listOf(migration) else emptyList()) + listOf(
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
        // A machine out of reach has nobody at work on it from here.
        val docs = row(
            5, "docs-pass", studioHost, Attention.WORKING, minutes = 4, kind = Kind.CODEX, reach = studioReach,
            state = if (away) RowState.HostAway else RowState.Working,
            second = SecondLine.Step(LastStep(words = "Update the guide's install page", code = false)),
        )
        val atWork = listOf(
            row(
                3, "flaky-e2e", desk, Attention.WORKING, minutes = 1,
                second = SecondLine.Step(LastStep(words = "cargo test -p e2e reconnect", code = true)),
            ),
        ) + (if (subagents) emptyList() else listOf(migration)) + (if (away) emptyList() else listOf(docs))
        // Finished and not looked at; finished with a job of its own still
        // running; and long since read.
        val live = (if (away) listOf(docs) else emptyList()) + listOf(
            row(6, "licensing", desk, Attention.IDLE, minutes = 18, unseen = true, second = SecondLine.LastSaid("Drafted the licensing page; it's ready for you to read.")),
            row(12, "docs-theme", desk, Attention.IDLE, minutes = 31, unseen = true, jobs = 1, second = SecondLine.LastSaid("The dev server is up on port 4321.")),
            row(7, "sensor-logger", pi, Attention.IDLE, minutes = 52, kind = Kind.CODEX, second = SecondLine.LastSaid("Running under systemd now.")),
        )
        val sections = listOf(
            FleetSection(SectionKind.PINNED, families = 1u, foldedByDefault = false, rows = pinned),
            FleetSection(SectionKind.NEEDS_YOU, families = needs.size.toUInt(), foldedByDefault = false, rows = needs),
            FleetSection(SectionKind.LIVE, families = live.size.toUInt(), foldedByDefault = false, rows = live),
            FleetSection(SectionKind.WORKING, families = atWork.size.toUInt(), foldedByDefault = false, rows = atWork),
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
            orderedAtMs = NOW_MS,
            accounts = signedIn,
            selectedAccount = signedIn.firstOrNull { it.selected },
            accountPro = if (signedIn.isEmpty()) null else !away,
            heldAwayHost = if (away) studioHost.name else null,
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
            readyHosts = found,
            nowMs = NOW_MS,
            orderedAtMs = NOW_MS,
            accounts = signedIn,
            selectedAccount = signedIn.firstOrNull { it.selected },
            accountPro = pro,
        )
    }

    /** A paired machine, or one ready to pair that [ready] says how was found. */
    fun host(index: Int, name: String, platform: Platform, ready: DeviceLine? = null): HostView = deviceFixture(
        hostId = ByteKey(ByteArray(16) { index.toByte() }),
        name = name,
        place = if (ready == null) DevicePlace.PAIRED else DevicePlace.READY,
        addrs = if (ready == DeviceLine.Nearby) listOf("192.168.1.$index:4433") else emptyList(),
        line = ready ?: DeviceLine.Direct,
        platform = platform,
        providers = listOf(FixtureProviders.claude(true), FixtureProviders.codex(true)),
    )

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
        memberAsks: Boolean = false,
        handle: String? = null,
        native: Boolean = false,
        unseen: Boolean = false,
        jobs: Int = 0,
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
            // The runtime reads a head speaking for an asking member as needing
            // the person.
            state = state ?: if (memberAsks) RowState.NeedsYou else liveState(attention, exit, filing),
            folder = if (native) "" else "/Users/ada/src/$name",
            phaseSinceMs = NOW_MS - minutes * MINUTE_MS,
            host = host.name,
            hostReach = reach,
            // The home stories list agents on several devices, so every card
            // names its device.
            place = if (native) PlaceNames.host(host.name) else name,
            placeAndDevice = if (native) PlaceNames.host(host.name) else "$name · ${PlaceNames.host(host.name)}",
            familyAttention = attention,
            members = (children + 1).toUInt(),
            descendants = children.toUInt(),
            backgroundJobs = jobs.toUInt(),
            unseen = unseen,
            done = unseen && jobs == 0 && children == 0,
            closeHeld = false,
            filing = filing,
            topLevel = !native,
            native = native,
            branch = branch,
            exitCause = exit,
            repository = null,
        ),
        secondLine = second,
        memberAsks = memberAsks,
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
