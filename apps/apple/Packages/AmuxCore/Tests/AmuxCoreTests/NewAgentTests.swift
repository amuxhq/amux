import Foundation
import XCTest

@testable import AmuxCore

@MainActor
final class NewAgentTests: XCTestCase {
    /// What desk offers: Claude, Codex, and an ACP agent signed out there.
    private let offered = [
        HostProvider(
            provider: "claude",
            name: "Claude",
            signInHint: "Run claude and sign in with /login.",
            version: "",
            signedIn: true,
            capabilities: Capabilities(
                stopsJob: true, resumable: true, sendsNow: true,
                images: true, passesUnknownCommands: true)),
        HostProvider(
            provider: "codex",
            name: "Codex",
            signInHint: "Run codex login.",
            version: "",
            signedIn: true,
            capabilities: Capabilities(
                stopsJob: true, resumable: true, sendsNow: true,
                images: true, passesUnknownCommands: false)),
        HostProvider(
            provider: "grok",
            name: "Grok",
            signInHint: "Sign in with Grok",
            version: "1.0.50",
            signedIn: false,
            capabilities: Capabilities(
                stopsJob: false, resumable: true, sendsNow: false,
                images: false, passesUnknownCommands: true)),
    ]

    /// A store opened on desk, which has listed what it offers.
    private func opened() -> NewAgentStore {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        store.machineOffers(offered)
        return store
    }

    private let listed = Directories(
        recent: [Directory(path: "/src/amux", name: "amux", repository: nil)],
        repositories: [
            Directory(path: "/src/web", name: "web", repository: nil),
            Directory(path: "/src/relay", name: "relay", repository: nil),
        ], history: [])

    func testTheMostRecentDirectoryIsPrefilledAndTheNameLeftToTheHost() {
        let store = opened()
        store.remember([Cards.row(1, "amux")])
        store.listed(.success(listed), asked: store.asking())
        XCTAssertEqual(store.listing, .ready)
        XCTAssertEqual(store.directory, "/src/amux")
        XCTAssertEqual(store.name, "", "nobody typed one")
        XCTAssertTrue(store.ready)
        XCTAssertEqual(
            store.request,
            NewAgent(
                     hostId: Cards.desk.bytes,
                     provider: "claude",
                     folder: "/src/amux",
                     name: "",
                     model: nil,
                     effort: nil,
                     permission: nil,
                     mode: nil,
                     newWorktree: false))
    }

    func testAFolderPinnedMovesToTheRepositoriesAtOnceAndHistoryIsListedOnce() {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        let notes = Directory(path: "/src/notes", name: "notes", repository: nil)
        store.listed(
            .success(Directories(
                recent: listed.recent, repositories: listed.repositories,
                history: [notes, Directory(path: "/src/amux", name: "amux", repository: nil)])),
            asked: store.asking())
        XCTAssertEqual(store.history.map(\.path), ["/src/notes"], "a recent folder is listed once")
        XCTAssertFalse(store.isPinned("/src/notes"))

        store.pinned(notes, true)
        XCTAssertTrue(store.isPinned("/src/notes"))
        XCTAssertEqual(store.repositories.map(\.path), ["/src/web", "/src/relay", "/src/notes"])
        XCTAssertTrue(store.history.isEmpty)

        store.pinned(notes, false)
        XCTAssertFalse(store.isPinned("/src/notes"))
        XCTAssertEqual(store.recent.first?.path, "/src/notes")

        store.removed(notes)
        XCTAssertFalse(store.recent.contains(notes))
    }

    /// A host whose person took every recent folder off says so with none:
    /// the folders the fleet's agents work in do not come back in their place.
    func testAHostThatListsNoRecentFoldersHasNone() {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        store.remember([Cards.row(1, "web")])
        store.listed(
            .success(Directories(recent: [], repositories: [], history: [])), asked: store.asking())
        XCTAssertEqual(store.recent, [])
        XCTAssertEqual(store.directory, "")
    }

    func testAHostThatCannotListOffersWhereItsAgentsWork() {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        store.remember([Cards.row(1, "web")])
        store.listed(.failure(RuntimeFailure("not available")), asked: store.asking())
        XCTAssertEqual(store.listing, .unavailable)
        XCTAssertEqual(store.recent.map(\.path), ["/Users/pat/source/web"])
        XCTAssertEqual(store.directory, "/Users/pat/source/web")
    }

    func testChoosingAnotherHostForgetsTheLastOnesListing() {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        store.listed(.success(listed), asked: store.asking())
        let other = HostId(UUID())
        store.point(at: other)
        XCTAssertEqual(store.listing, .none)
        XCTAssertEqual(store.directory, "")
        XCTAssertFalse(store.ready)
    }

    func testAStaleListingIsDropped() {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        let stale = store.asking()
        store.point(at: HostId(UUID()))
        store.listed(.success(listed), asked: stale)
        XCTAssertEqual(store.listing, .none)
    }

    /// The agents offered are the host's, by its ids and names: nothing
    /// starts until it has said, and then the request names the agent by
    /// the id the host lists it by, whatever kind it runs as.
    func testTheAgentsOfferedAreTheHostsAndTheRequestNamesOneById() {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        store.choose(directory: "/src/x")
        XCTAssertNil(store.provider)
        XCTAssertFalse(store.ready, "no agent to start until the host lists one")
        store.machineOffers(offered)
        XCTAssertEqual(store.agents.map(\.name), ["Claude", "Codex", "Grok"])
        XCTAssertEqual(store.provider, "claude", "the host's first")
        XCTAssertEqual(store.request?.provider, "claude")
        store.choose(provider: "grok")
        XCTAssertEqual(store.chosenAgent?.signedIn, false)
        XCTAssertEqual(store.chosenAgent?.signInHint, "Sign in with Grok")
        XCTAssertEqual(store.request?.provider, "grok")
        XCTAssertEqual(store.unasked, ["claude", "codex", "grok"])
    }

    /// A pick the host stops offering gives way to its first agent, and
    /// another host lists its own.
    func testAnAgentTheHostNoLongerOffersGivesWay() {
        let store = opened()
        store.choose(provider: "grok")
        store.machineOffers(Array(offered.prefix(2)))
        XCTAssertEqual(store.provider, "claude")
        store.point(at: HostId(UUID()))
        XCTAssertTrue(store.agents.isEmpty)
        store.machineOffers([offered[1]])
        XCTAssertEqual(store.provider, "codex")
    }

    /// The chooser lists the host's repositories, in its person's order, then
    /// where agents worked lately; a repository is not listed twice.
    func testRepositoriesComeBeforeRecentFoldersAndAreListedOnce() {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        store.listed(.success(Directories(
            recent: [Directory(path: "/src/scratch", name: "scratch", repository: nil, lastUsedMs: 1)],
            repositories: [
                Directory(path: "/src/web", name: "web", repository: nil),
                Directory(path: "/src/relay", name: "relay", repository: nil, lastUsedMs: 2),
            ], history: [])), asked: store.asking())
        XCTAssertEqual(store.repositories.map(\.name), ["web", "relay"])
        XCTAssertEqual(store.recent.map(\.name), ["scratch"])
        XCTAssertEqual(store.likely.map(\.name), ["relay", "scratch", "web"])
        XCTAssertEqual(store.directory, "/src/relay", "where an agent worked last is prefilled, repository or not")
    }

    func testAHostWithOnlyRepositoriesPrefillsTheFirst() {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        store.listed(.success(Directories(
            recent: [], repositories: [Directory(path: "/src/web", name: "web", repository: nil)], history: [])),
            asked: store.asking())
        XCTAssertEqual(store.directory, "/src/web")
    }

    func testTheAgentStartsAsTheOneMostRecentlyAtWorkUntilOneIsPicked() {
        let store = opened()
        store.remember([
            Cards.row(1, "old", minutesAgo: 30, kind: .claude),
            Cards.row(2, "new", minutesAgo: 2, kind: .acp, provider: "grok"),
        ])
        XCTAssertEqual(store.provider, "grok")
        store.choose(provider: "claude")
        store.remember([Cards.row(3, "newer", minutesAgo: 1, kind: .codex)])
        XCTAssertEqual(store.provider, "claude", "the fleet arriving does not undo a pick")
        store.open(on: Cards.desk)
        store.remember([Cards.row(4, "latest", minutesAgo: 1, kind: .codex)])
        store.machineOffers(offered)
        XCTAssertEqual(store.provider, "codex", "listed after the fleet arrived, the one at work still leads")
        store.open(on: Cards.desk)
        store.remember([])
        store.machineOffers(offered)
        XCTAssertEqual(store.provider, "claude", "with no agents, the host's first")
    }

    func testANameIsOptionalAndARefusalIsSaid() throws {
        let store = opened()
        store.choose(directory: "/src/x")
        store.choose(name: "  ")
        XCTAssertTrue(store.ready, "nobody has to name an agent")
        XCTAssertEqual(store.request?.name, "", "the host names it")
        store.choose(name: "x")
        let asked = try XCTUnwrap(store.request)
        store.starts(Cards.key(9))
        XCTAssertFalse(store.ready, "a second press starts nothing")
        store.refuse(RefusedStart(agent: Cards.key(9), reason: "the host is busy", asked: asked))
        XCTAssertEqual(store.failure, "the host is busy")
        XCTAssertEqual(store.refused?.agent, Cards.key(9))
        XCTAssertTrue(store.ready, "the same start can be tried again")
        store.open(on: Cards.desk)
        XCTAssertNil(store.failure)
        XCTAssertNil(store.refused, "a page opened afresh has nothing to bring back")
        store.notStarted("nothing is running")
        XCTAssertEqual(store.failure, "nothing is running")
    }

    /// The page has moved on since a start it sent was refused: it comes
    /// back as that start asked for it, with why.
    func testARefusedStartBringsThePageBackAsItWasSent() throws {
        let store = opened()
        let asked = NewAgent(
            hostId: Cards.desk.bytes, provider: "codex", folder: "/src/x", name: "fixer",
            model: "gpt-6-astra", effort: "high", permission: nil, mode: "plan", newWorktree: true)
        store.open(on: Cards.desk)
        store.machineOffers(offered)
        store.choose(directory: "/src/other")
        store.choose(provider: "claude")
        store.bringBack(RefusedStart(agent: Cards.key(9), reason: "the host is busy", asked: asked))
        XCTAssertEqual(store.request, asked)
        XCTAssertEqual(store.failure, "the host is busy")
    }

    /// A screen that stays open between agents is on the same folder for the
    /// next, with the agent it was started as and that agent's own settings.
    func testTheNextAgentStaysWhereTheLastWasStarted() {
        let store = opened()
        store.choose(directory: "/src/x")
        store.choose(provider: "codex")
        store.offered(.success(codex), for: "codex", asked: store.askingOffer(for: "codex"))
        store.choose(.model("gpt-6-astra"))
        store.choose(.permission("auto"))
        store.newWorktree = true
        store.starts(Cards.key(1))
        store.next()
        XCTAssertEqual(
            store.request,
            NewAgent(
                hostId: Cards.desk.bytes, provider: "codex", folder: "/src/x", name: "",
                model: nil, effort: nil, permission: nil, mode: nil, newWorktree: true))
    }

    /// A screen open for days is not moved to another agent because one got
    /// to work, nor loses its choices while its host has nothing to say.
    func testTheAgentStandsWhileTheScreenIsOpen() {
        let store = opened()
        store.choose(directory: "/src/x")
        store.remember([Cards.row(1, "a", minutesAgo: 3, kind: .codex)])
        XCTAssertEqual(store.provider, "codex")
        store.offered(.success(codex), for: "codex", asked: store.askingOffer(for: "codex"))
        store.choose(.model("gpt-6-astra"))
        store.remember([Cards.row(2, "b", minutesAgo: 1, kind: .claude)])
        store.machineOffers([])
        XCTAssertFalse(store.ready, "no host says it can run it")
        store.machineOffers(offered)
        XCTAssertEqual(store.request?.provider, "codex")
        XCTAssertEqual(store.request?.model, "gpt-6-astra")
        _ = store.askingOffer(for: "codex")
        XCTAssertNotNil(store.settings, "what it offered stands while it is asked again")
    }

    /// Every host's folders are held at once, for a chooser that lists them
    /// together; a change to one leaves the others.
    func testEachHostsFoldersAreHeldApart() {
        let store = opened()
        let other = HostId(UUID())
        store.listed(.success(listed), asked: store.asking())
        let web = Directory(path: "/srv/web", name: "web", repository: nil)
        store.listed(
            .success(Directories(recent: [web], repositories: [], history: [])), asked: store.asking(other, quietly: true))
        XCTAssertEqual(store.directory, "/src/amux", "another host's folders do not move the page")
        XCTAssertEqual(store.folders[other]?.recent, [web])
        store.pinned(web, true, at: other)
        XCTAssertEqual(store.folders[other]?.repositories, [web])
        XCTAssertEqual(store.repositories, listed.repositories)
        store.point(at: other)
        XCTAssertEqual(store.directory, "/srv/web", "listed already, so it is on its folder at once")
    }

    /// A second agent started before the host answers the first: a refusal
    /// names the agent it refused, so the other's start and chat stay.
    func testTwoStartsUnderWayAreAnsweredEachForItself() throws {
        let store = opened()
        store.choose(directory: "/src/x")
        let first = try XCTUnwrap(store.request)
        store.starts(Cards.key(1))
        store.open(on: Cards.desk)
        store.machineOffers(offered)
        store.choose(directory: "/src/y")
        XCTAssertFalse(store.starting, "a fresh page starts nothing until its press")
        let second = try XCTUnwrap(store.request)
        store.starts(Cards.key(2))
        store.refuse(RefusedStart(agent: Cards.key(1), reason: "the host is busy", asked: first))
        XCTAssertEqual(store.refused?.agent, Cards.key(1))
        XCTAssertEqual(store.refused?.asked.folder, "/src/x", "what the first asked for")
        XCTAssertTrue(store.starting, "the second is still on its way")
        store.refuse(RefusedStart(agent: Cards.key(2), reason: "no such folder", asked: second))
        XCTAssertEqual(store.refused?.agent, Cards.key(2))
        XCTAssertEqual(store.refused?.asked.folder, "/src/y")
        XCTAssertFalse(store.starting)
    }

    /// A worktree is made from a repository, so the choice is there only for
    /// a folder in one, and what was chosen for another folder is not sent.
    func testAWorkspaceIsOfferedOnlyInARepository() {
        let store = opened()
        let git = Directory(path: "/src/web", name: "web", repository: Repository(key: "web", name: "web", mark: "WE", tint: 1, colour: 0))
        store.listed(
            .success(Directories(
                recent: [Directory(path: "/notes", name: "notes", repository: nil)], repositories: [git], history: [])),
            asked: store.asking())
        store.choose(directory: "/src/web")
        XCTAssertTrue(store.offersWorkspace)
        store.newWorktree = true
        XCTAssertEqual(store.request?.newWorktree, true)
        store.choose(directory: "/notes")
        XCTAssertFalse(store.offersWorkspace)
        XCTAssertEqual(store.request?.newWorktree, false)
        store.choose(directory: "/elsewhere", inRepository: false)
        XCTAssertFalse(store.offersWorkspace, "what the folder's page said of it")
        store.choose(directory: "/somewhere")
        XCTAssertTrue(store.offersWorkspace, "a folder nobody has listed may be in one")

        // What was said of a folder on one device says nothing of another's.
        let other = HostId(UUID())
        store.choose(directory: "/notes", inRepository: true)
        store.point(at: other)
        XCTAssertTrue(store.directory.isEmpty)
        store.listed(
            .success(Directories(
                recent: [Directory(path: "/notes", name: "notes", repository: nil)], repositories: [], history: [])),
            asked: store.asking())
        XCTAssertEqual(store.directory, "/notes")
        XCTAssertFalse(store.offersWorkspace)
    }

    private let codex = Catalogue(
        models: [
            OfferedModel(value: "gpt-6-astra", displayName: "GPT-6-Astra", description: "", efforts: ["low", "high"], defaultEffort: "low", resolvedModel: "", default: false),
            OfferedModel(value: "gpt-6-sol", displayName: "GPT-6-Sol", description: "", efforts: ["low"], defaultEffort: "low", resolvedModel: "", default: false),
        ],
        commands: [],
        permissions: [
            OfferedPermission(value: "default", displayName: "Default", normal: true, neverAsks: false, models: []),
            OfferedPermission(value: "auto", displayName: "Auto", normal: false, neverAsks: false, models: ["gpt-6-astra"]),
        ],
        modes: [
            OfferedMode(value: "default", displayName: "Default", normal: true, plans: false, holdsPermission: false, afterPermission: "", notPlanning: ""),
            OfferedMode(value: "plan", displayName: "Plan", normal: false, plans: true, holdsPermission: false, afterPermission: "", notPlanning: "default"),
        ],
        skills: [], newAgent: nil)

    func testTheChoicesComeFromTheHostsCatalogueAndGoInTheRequest() {
        let store = NewAgentStore()
        store.open(on: Cards.desk)
        store.machineOffers(offered)
        store.choose(directory: "/src/x")
        store.choose(provider: "codex")
        let asked = store.askingOffer(for: "codex")
        XCTAssertNil(store.catalogue, "nothing is offered until the host says")
        store.offered(.success(codex), for: "codex", asked: asked)
        XCTAssertEqual(store.catalogue, codex)

        let values = { (choices: [PermissionChoice]) in choices.map(\.value) }
        XCTAssertEqual(values(store.settings?.permissions ?? []), ["default"],
                       "a permission naming models waits for one of them")
        store.choose(.model("gpt-6-astra"))
        XCTAssertNil(store.effort, "a model's own default effort is no pick of the person's")
        XCTAssertEqual(store.settings?.efforts.first(where: \.current)?.value, "low")
        XCTAssertEqual(store.settings?.efforts.map(\.value), ["low", "high"])
        XCTAssertEqual(values(store.settings?.permissions ?? []), ["default", "auto"])
        XCTAssertEqual(store.settings?.modes.map(\.value), ["default", "plan"])
        XCTAssertEqual(store.settings?.modes.first(where: \.current)?.value, "default",
                       "none chosen: the normal mode is in force")
        store.choose(.effort("high"))
        store.choose(.permission("auto"))
        store.choose(.mode("plan"))
        store.newWorktree = true
        XCTAssertEqual(
            store.request,
            NewAgent(
                     hostId: Cards.desk.bytes,
                     provider: "codex",
                     folder: "/src/x",
                     name: "",
                     model: "gpt-6-astra",
                     effort: "high",
                     permission: "auto",
                     mode: "plan",
                     newWorktree: true))

        // Another model starts at its own default effort and gives up a
        // permission it does not take for the normal one.
        store.choose(.model("gpt-6-sol"))
        XCTAssertNil(store.effort)
        XCTAssertEqual(store.permission, "default")
        store.choose(.mode("default"))
        XCTAssertNil(store.mode, "the normal mode is no choice at all")
    }

    func testAnotherAgentStartsAfresh() {
        let store = opened()
        store.choose(directory: "/src/x")
        store.choose(provider: "codex")
        store.offered(.success(codex), for: "codex", asked: store.askingOffer(for: "codex"))
        store.choose(.model("gpt-6-astra"))
        store.choose(.mode("plan"))
        store.choose(provider: "claude")
        XCTAssertNil(store.model)
        XCTAssertNil(store.mode)
        XCTAssertNil(store.catalogue, "Claude's catalogue was not asked for")
        XCTAssertNil(store.request?.mode)
        XCTAssertEqual(store.request?.newWorktree, false, "the switch is off until turned on")
    }

    /// An ACP agent's modes name no normal one: unpicked, no mode is sent
    /// and the agent starts in its own; a picked one is sent, never
    /// remembered. With no models listed yet there is no model to pick.
    func testAnAcpAgentsModeIsSentOnlyWhenPicked() {
        let store = opened()
        store.choose(directory: "/src/x")
        store.choose(provider: "grok")
        let modes = Catalogue(
            models: [], commands: [], permissions: [],
            modes: [
                OfferedMode(value: "default", displayName: "Default", normal: false, plans: false, holdsPermission: false, afterPermission: "", notPlanning: ""),
                OfferedMode(value: "plan", displayName: "Plan", normal: false, plans: true, holdsPermission: false, afterPermission: "", notPlanning: "default"),
            ],
            skills: [], newAgent: nil)
        store.offered(.success(modes), for: "grok", asked: store.askingOffer(for: "grok"))
        XCTAssertEqual(store.settings?.models, [])
        XCTAssertNil(store.settings?.modes.first(where: \.current), "nothing is in force until picked")
        XCTAssertNil(store.request?.mode)
        store.choose(.mode("plan"))
        XCTAssertEqual(store.request?.mode, "plan")
        XCTAssertNil(store.request?.model)
        store.choose(.mode(nil))
        XCTAssertNil(store.request?.mode, "back to the agent's own")
    }

    func testAnOfferForAHostLeftBehindIsDropped() {
        let store = opened()
        store.choose(provider: "codex")
        let stale = store.askingOffer(for: "codex")
        store.point(at: HostId(UUID()))
        store.offered(.success(codex), for: "codex", asked: stale)
        XCTAssertNil(store.offers["codex"])
        let failed = store.askingOffer(for: "codex")
        store.offered(.failure(RuntimeFailure("no route")), for: "codex", asked: failed)
        XCTAssertEqual(store.offers["codex"], .unavailable)
    }

    func testAskingBothCataloguesLeavesTheListingCurrent() {
        let store = opened()
        let listing = store.asking()
        _ = store.askingOffer(for: "claude")
        _ = store.askingOffer(for: "codex")
        store.listed(.success(listed), asked: listing)
        XCTAssertEqual(store.listing, .ready)
        XCTAssertEqual(store.directory, "/src/amux")
        XCTAssertEqual(store.unasked, ["grok"])
    }
}
