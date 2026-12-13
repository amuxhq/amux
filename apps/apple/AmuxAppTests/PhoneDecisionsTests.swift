import AmuxCore
import AmuxFeatures
import SwiftUI
import UIKit
import XCTest
@testable import Amux

/// Screens as a person meets them, drawn whole in a window: what the chat's
/// menus offer, what its buttons say, what a stop warns of, and how an ask
/// card, the home screen and the new-agent form read in the states QA found
/// them wrong.
@MainActor
final class PhoneDecisionsTests: XCTestCase {
    private var window: UIWindow?
    private let probe = Probe()
    private var acted: [ChatAction] = []

    @MainActor
    private final class Probe {
        var elements: [IdentifiedElement] = []
    }

    override func tearDown() async throws {
        window?.isHidden = true
        window?.rootViewController = nil
        window = nil
    }

    private func host<Content: View>(_ content: Content, size: DynamicTypeSize = .large) throws {
        let probe = self.probe
        let root = content
            .dynamicTypeSize(size)
            .reportingIdentifiedElements()
            .onPreferenceChange(IdentifiedElements.self) { declared in
                MainActor.assumeIsolated { probe.elements = declared }
            }
        let controller = UIHostingController(rootView: root)
        let scene = try XCTUnwrap(
            UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        self.window = window
    }

    private func chat(
        _ source: ScriptedChat, subject: ChatSubject = CatalogFixtures.subject, family: FamilyHeader? = nil,
        size: DynamicTypeSize = .large, showing: ChatOverlay? = nil, deleteWarning: DeleteWarningAsk? = nil
    ) async throws -> ChatModel {
        let model = ChatModel(source: source, loadingHintAfter: .zero)
        // In a navigation stack, as the app pushes it: the chat's menu and
        // title are the system bar's, which draws only inside one.
        try host(
            NavigationStack {
                ChatScreen(
                    model: model, subject: subject, family: family, showing: showing,
                    deleteWarning: deleteWarning
                ) { [unowned self] action in
                    acted.append(action)
                }
            }, size: size)
        await spin()
        return model
    }

    private func spin(_ seconds: Double = 0.5) async {
        try? await Task.sleep(for: .seconds(seconds))
    }

    private func element(_ identifier: String) -> IdentifiedElement? {
        probe.elements.first { $0.identifier == identifier }
    }

    /// Builds the screen's accessibility tree.
    private func accessible() async throws {
        try await AccessibilityReading.on(self)
    }

    /// Acts on a control the way VoiceOver does, which is the one way to
    /// press a SwiftUI button from inside the process.
    private func activate(_ identifier: String) throws {
        let window = try XCTUnwrap(window)
        let declared = try XCTUnwrap(element(identifier), "\(identifier) is not drawn")
        let control = VisibleTree.find(identifier, in: window)
            ?? VisibleTree.element(
                at: CGPoint(x: declared.frame.midX, y: declared.frame.midY), in: window, saying: declared.label)
        XCTAssertTrue(control?.accessibilityActivate() ?? false, "\(identifier) did not activate")
    }

    private func menuItem(_ title: String) throws -> (UIButton, UIAction)? {
        MenuSource.item(title, in: try XCTUnwrap(window))
    }

    /// The chat's menu, opened as a person opens it: the system's menu
    /// fills its rows in as it opens.
    private func chatMenuItem(_ title: String) async throws -> (UIButton, UIAction)? {
        try activate("chat.more")
        await spin()
        return try menuItem(title)
    }

    private var oneChild: FamilyHeader {
        FamilyHeader(
            parent: nil,
            children: [CatalogFixtures.family.children[1]],
            attention: .working,
            needYou: 0)
    }

    // MARK: - The overview

    /// The tab is there only for work under way, and brings in the card,
    /// whose rows ask the chat for what they open and put it away.
    func testTheOverviewComesInByItsTabAndItsRowsPutItAway() async throws {
        _ = try await chat(ScriptedChat(
            rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: .idle, git: CatalogFixtures.git),
            strip: ScriptedChat.strip(
                failedServers: [ServerView(name: "github", error: "spawn ENOENT", needsAuth: false)],
                totals: CatalogFixtures.changes)))
        XCTAssertNil(element("chat.tab"), "changed files and a tool server that failed are not under way")
        try await accessible()
        try activate("chat.title")
        await spin()
        XCTAssertNotNil(element("chat.overview"), "the agent's name opens it all the same")

        tearDownWindow()
        _ = try await chat(
            ScriptedChat(
                rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: .idle, git: CatalogFixtures.git),
                strip: ScriptedChat.strip(totals: CatalogFixtures.changes)),
            family: CatalogFixtures.family)
        XCTAssertEqual(element("chat.tab")?.value, "worker-2 needs you")
        XCTAssertNil(element("chat.overview"), "the card is not built while it is shut")
        try activate("chat.tab")
        await spin()
        XCTAssertNil(element("chat.tab"), "the tab has gone with the edge it was")
        XCTAssertEqual(element("chat.overview")?.value, "subagents")
        XCTAssertEqual(element("chat.overview.branch")?.value, "ada/refactor-auth")
        try activate("chat.overview.changes")
        await spin()
        XCTAssertEqual(acted.last, .review)
        XCTAssertNil(element("chat.overview"))
    }

    // MARK: - Close, delete, interrupt

    /// An agent the person has not closed is closed, not deleted, exited
    /// or not; only a closed one is deleted.
    func testAnUnclosedAgentOffersCloseAndOnlyAClosedOneOffersDelete() async throws {
        _ = try await chat(ScriptedChat(rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: .working)))
        let opened1 = try await chatMenuItem("Settle")
        XCTAssertNotNil(opened1, "a live agent's menu offers Settle")
        XCTAssertNil(try menuItem("Delete Agent"), "a live agent's menu offers Delete Agent; only a settled agent may be deleted")

        tearDownWindow()
        _ = try await chat(ScriptedChat(
            rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: .exited(cause: .ended))))
        let opened2 = try await chatMenuItem("Settle")
        XCTAssertNotNil(opened2, "an exited agent the person has not settled offers Settle")
        XCTAssertNil(try menuItem("Delete Agent"), "an exited agent nobody settled offers Delete Agent")

        tearDownWindow()
        _ = try await chat(
            ScriptedChat(rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: .exited(cause: .ended))),
            subject: CatalogFixtures.closedSubject)
        let opened3 = try await chatMenuItem("Delete Agent")
        XCTAssertNotNil(opened3, "a settled agent's menu offers Delete Agent")
        XCTAssertNotNil(try menuItem("Un-settle"), "a settled agent's menu offers Un-settle")
        XCTAssertNil(try menuItem("Settle"), "a settled agent has nothing to settle")
    }

    /// Only an agent with no parent is pinned; a subagent's menu has no Pin.
    func testOnlyATopLevelAgentOffersPin() async throws {
        _ = try await chat(ScriptedChat(rows: CatalogFixtures.conversation, frame: ScriptedChat.frame()))
        let opened4 = try await chatMenuItem("Pin")
        XCTAssertNotNil(opened4, "a top-level agent's menu offers Pin")

        tearDownWindow()
        _ = try await chat(
            ScriptedChat(rows: CatalogFixtures.conversation, frame: ScriptedChat.frame()),
            subject: CatalogFixtures.subagentSubject)
        let opened5 = try await chatMenuItem("Settle")
        XCTAssertNotNil(opened5, "the subagent's menu opened")
        XCTAssertNil(try menuItem("Pin"), "a subagent's menu offers Pin")
    }

    /// The square button under a working turn ends the turn, not the agent,
    /// and says so in words.
    func testTheComposersTurnButtonSaysInterrupt() async throws {
        _ = try await chat(ScriptedChat(rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: .working)))
        let button = try XCTUnwrap(element("chat.stop"), "a working chat with no draft shows its square button")
        XCTAssertEqual(button.label, "Interrupt", "the button that ends the turn reads \(String(reflecting: button.label))")
    }

    /// The ask card's way of ending the turn is called Interrupt too.
    func testTheAskCardsTurnButtonSaysInterrupt() async throws {
        _ = try await chat(ScriptedChat(
            rows: CatalogFixtures.conversation + [CatalogFixtures.askedCommand],
            frame: ScriptedChat.frame(phase: .needsYou),
            card: CatalogFixtures.card(
                .claude, .command(command: "cargo test -p amux-ui", cwd: "~/src/amux", reason: "", description: "Run the spec suite"),
                CatalogFixtures.claudePermissionChoices)))
        XCTAssertNil(try menuItem("Stop the turn"), "the ask card still offers \"Stop the turn\"")
        XCTAssertNotNil(try menuItem("Interrupt"), "the ask card offers Interrupt to end the turn")
    }

    /// Closing stops the agent now; when that cuts work, the confirm says
    /// what: the turn under way, its background jobs and its subagents.
    func testClosingAWorkingAgentNamesWhatTheCloseCuts() async throws {
        _ = try await chat(
            ScriptedChat(
                rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(name: "desk-1", phase: .working),
                strip: ScriptedChat.strip(background: 2)),
            subject: CatalogFixtures.workingSubject, family: oneChild)
        let found = try await chatMenuItem("Settle")
        let (button, close) = try XCTUnwrap(found)
        MenuSource.run(close, from: button)
        await spin()
        XCTAssertFalse(acted.contains(.close), "the agent was settled with no confirm naming what it cut")
        let said = probe.elements.map { [$0.label, $0.value].compactMap { $0 }.joined(separator: " ") }
            .joined(separator: " | ")
        XCTAssertTrue(
            said.contains("working") && said.contains("2 background jobs") && said.contains("1 subagent"),
            "the settle confirm names the turn, its 2 background jobs and its subagent: \(said)")
    }

    /// A settled agent in a worktree amux made: only its host can say
    /// whether the worktree goes with it and what it holds.
    private let suspendedInWorktree = ChatSubject(
        name: "refactor-auth", host: "Studio", directory: "/Users/ada/src/amux",
        reach: .online(.direct), filing: .closed)

    /// The host's preview: the worktree goes, with what it holds.
    private let counted = DeleteWarning.goes(
        WorkspaceGoes(uncommitted: ChangeTotals(files: 3, added: 42, removed: 7), branch: "ada/refactor-auth", branchCommits: nil))

    /// What the delete card says of the worktree, once it says `words`.
    private func deleteCardSays(_ words: String) async throws {
        let deadline = Date().addingTimeInterval(5)
        while element("chat.delete.workspace")?.label != words, Date() < deadline { await spin(0.05) }
        XCTAssertEqual(element("chat.delete.workspace")?.label, words)
    }

    private func deleteCard(answering ask: @escaping DeleteWarningAsk) async throws {
        _ = try await chat(
            ScriptedChat(rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: .exited(cause: .ended))),
            subject: suspendedInWorktree, showing: .delete, deleteWarning: ask)
        try await accessible()
    }

    /// Confirmed while its host is still being asked, the delete card has
    /// named no changes, so it agrees to lose none; the answer that comes
    /// after it is put away changes nothing.
    func testADeleteConfirmedWhileCheckingKeepsChanges() async throws {
        var answer: CheckedContinuation<Result<DeleteWarning?, RuntimeFailure>, Never>?
        var asked = 0
        try await deleteCard {
            asked += 1
            return await withCheckedContinuation { answer = $0 }
        }
        try await deleteCardSays("Checking whether its worktree is removed too\u{2026}")
        XCTAssertEqual(asked, 1, "the card did not ask its host once")
        try activate("chat.delete.confirm")
        await spin()
        XCTAssertEqual(acted, [.delete], "a card that was still checking agreed to lose changes")
        try XCTUnwrap(answer, "the card's question was never asked").resume(returning: .success(counted))
        await spin()
        XCTAssertEqual(acted, [.delete], "an answer after the card was put away acted again")
    }

    /// Once the host has counted the worktree's changes the card names them,
    /// and confirming then agrees to lose them.
    func testADeleteConsentsOnceItsHostHasCountedChanges() async throws {
        try await deleteCard { [counted] in .success(counted) }
        try await deleteCardSays("Its worktree is removed too, with 3 uncommitted files (+42 \u{2212}7).")
        try activate("chat.delete.confirm")
        await spin()
        XCTAssertEqual(acted, [.deleteDiscardingChanges], "a card that named the changes kept them")
    }

    /// A host that cannot be asked leaves a worktree with changes on disk,
    /// and the card says it couldn't check instead of promising anything.
    func testADeleteWhoseHostCannotSayKeepsChanges() async throws {
        try await deleteCard { .failure(RuntimeFailure("Studio cannot be reached")) }
        try await deleteCardSays(
            "Its worktree couldn\u{2019}t be checked. If it\u{2019}s removed too, it stays on disk while it "
                + "has uncommitted changes.")
        try activate("chat.delete.confirm")
        await spin()
        XCTAssertEqual(acted, [.delete], "a card that could not check agreed to lose changes")
    }

    // MARK: - Ask cards

    /// At a large text size a long question card squeezed into the space
    /// left overprints its options and pushes Send and Reply instead off
    /// screen, so a person cannot answer it. The card must fit the screen,
    /// every option stay clear of the question and of each other, and the
    /// ways to answer stay on screen.
    func testALongQuestionAtALargeTextSizeCanStillBeReadAndAnswered() async throws {
        let options = [
            ("Managed PostgreSQL", "Hosted by the cloud provider, with point-in-time recovery and read replicas across zones"),
            ("SQLite embedded", "One file beside the binary, no server to run, replicated by shipping the write-ahead log"),
            ("MongoDB Atlas", "Document store with a hosted control plane and automatic sharding once the standby copies are"),
            ("Self-hosted MySQL", "Runs on our own machines with the operational burden of backups, upgrades and failover"),
        ].map { OptionView(label: $0.0, description: $0.1, preview: "", recommended: false) }
        let question = QuestionView(
            header: "Database",
            question: "Which database should the service use for its durable state, given that we need replication, "
                + "point-in-time recovery and something the team already knows how to operate?",
            multiSelect: false, options: options, allowOther: true, secret: false)
        _ = try await chat(
            ScriptedChat(
                rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: .needsYou),
                card: CatalogFixtures.card(.claude, .question([question]), [])),
            size: .accessibility3)
        let bounds = try XCTUnwrap(window).bounds
        let asked = try XCTUnwrap(element("ask.question"), "the card shows its question")
        let card = try XCTUnwrap(element("ask"), "the card is drawn")
        XCTAssertTrue(bounds.contains(card.frame), "the card is taller than the screen at accessibility3: \(card.frame)")
        let drawn = probe.elements.filter { $0.identifier.hasPrefix("ask.option.") }
        XCTAssertEqual(drawn.count, options.count + 1, "every option and Something else is drawn")
        for (index, option) in drawn.enumerated() {
            XCTAssertFalse(
                option.frame.intersects(asked.frame),
                "\(option.identifier) (\(option.label ?? "")) is drawn over the question at accessibility3")
            for other in drawn.dropFirst(index + 1) where option.frame.intersects(other.frame) {
                XCTFail("\(option.identifier) and \(other.identifier) are drawn over each other at accessibility3")
            }
        }
        for way in ["ask.skip", "ask.reply"] {
            let control = try XCTUnwrap(element(way), "the card offers \(way)")
            XCTAssertTrue(
                bounds.contains(control.frame),
                "\(way) is off screen at accessibility3, so the question cannot be answered: \(control.frame)")
        }
    }

    /// A question whose options carry previews shows one before anything is
    /// picked: a phone has no hover, and the terminal shows the first
    /// option's preview from the start.
    func testAQuestionWithPreviewsShowsOneBeforeAnythingIsPicked() async throws {
        _ = try await chat(ScriptedChat(
            rows: CatalogFixtures.conversation, frame: ScriptedChat.frame(phase: .needsYou),
            card: CatalogFixtures.card(.claude, .question([CatalogFixtures.previewQuestion]), [])))
        XCTAssertNotNil(element("ask.question"), "the card shows its question")
        XCTAssertNotNil(element("ask.preview"), "a question whose options carry previews shows none until one is picked")
    }

    /// A multi-select carries the options ticked and the words typed as
    /// "Something else" together: typing does not untick anything.
    func testAMultiSelectSendsItsTicksAndItsOwnWordsTogether() async throws {
        var sent: [AskAction] = []
        try host(AskCardView(card: CatalogFixtures.card(.claude, .question([CatalogFixtures.platformQuestion]), [])) {
            sent.append($0)
        })
        await spin()
        try await accessible()
        try activate("ask.option.0")
        try activate("ask.option.2")
        try activate("ask.option.other")
        await spin()
        let window = try XCTUnwrap(window)
        let field = try XCTUnwrap(
            DoorWindow.allTextViews(in: window).first as? (any UIKeyInput & UIResponder),
            "Something else opens no field")
        _ = field.becomeFirstResponder()
        field.insertText("FreeBSD")
        await spin()
        try activate("ask.next")
        await spin()
        XCTAssertEqual(
            sent, [.respond([QuestionResponse(picked: [0, 2], other: "FreeBSD", note: "")])],
            "the ticks and the typed words do not both reach the answer")
    }

    /// An agent writes file names in its questions as code, between
    /// backticks. The card draws them as code, as the chat does, and never
    /// shows the backticks.
    func testAQuestionsCodeIsDrawnAsCodeWithoutItsBackticks() async throws {
        let question = QuestionView(
            header: "Exact target",
            question: "`q1/README.md` is absent; `../plan1/README.md` has two lines. Which should be used?",
            multiSelect: false,
            options: [
                OptionView(
                    label: "Create `README.md`", description: "Create the missing file with exactly one line: `UPDATED`.",
                    preview: "", recommended: true),
                OptionView(label: "Edit the other", description: "Change `../plan1/README.md` instead.", preview: "", recommended: false),
            ], allowOther: true, secret: false)
        try host(AskCardView(card: CatalogFixtures.card(.codex, .question([question]), [])) { _ in })
        await spin()
        try await accessible()
        let asked = try XCTUnwrap(element("ask.question"), "the card shows its question")
        XCTAssertEqual(
            asked.label, "q1/README.md is absent; ../plan1/README.md has two lines. Which should be used?")
        let said = VisibleTree.elements(of: try XCTUnwrap(window))
            .compactMap { [$0.label, $0.value].compactMap { $0 }.joined(separator: " ") }
            + probe.elements.compactMap(\.label)
        for text in said {
            XCTAssertFalse(text.contains("`"), "the card says \(String(reflecting: text))")
        }
        XCTAssertTrue(said.contains { $0.contains("Create README.md") }, "the first option is not drawn: \(said)")
    }

    /// A switch on an ask card is drawn whole, its rounded right end inside
    /// the card: the list the card's choices scroll in cut it flat.
    func testAnAskCardsSwitchesAreDrawnWhole() async throws {
        let plan = CatalogFixtures.card(.claude, .plan(title: CatalogFixtures.planTitle, body: CatalogFixtures.planBody), [
            Choice(outcome: .approvePlan(mode: "acceptEdits", modeName: "Accept edits"), primary: true, takesNote: false, refuses: false),
            Choice(outcome: .approvePlan(mode: "", modeName: ""), primary: false, takesNote: false, refuses: false),
            Choice(outcome: .sendBack, primary: false, takesNote: true, refuses: true),
        ])
        let form = CatalogFixtures.card(.claude, .form(
            server: "github", message: "Create the issue in which repository?", fields: CatalogFixtures.formFields), [
                Choice(outcome: .submit, primary: true, takesNote: false, refuses: false),
                Choice(outcome: .decline, primary: false, takesNote: false, refuses: true),
            ])
        for (name, card) in [("plan", plan), ("form", form)] {
            for size in [DynamicTypeSize.large, .xxxLarge] {
                try host(AskCardView(card: card) { _ in }.padding(.horizontal, 16), size: size)
                await spin()
                let window = try XCTUnwrap(window)
                let switches = Self.views(in: window).compactMap { $0 as? UISwitch }
                XCTAssertFalse(switches.isEmpty, "the \(name) card draws no switch")
                for control in switches {
                    let drawn = control.convert(control.bounds, to: window)
                    var above = control.superview
                    while let view = above {
                        if view.clipsToBounds {
                            let shown = view.convert(view.bounds, to: window)
                            XCTAssertTrue(
                                shown.contains(drawn),
                                "the \(name) card's switch at \(size) is cut: drawn \(drawn), shown \(shown)")
                        }
                        above = view.superview
                    }
                }
                tearDownWindow()
            }
        }
    }

    private static func views(in view: UIView) -> [UIView] {
        [view] + view.subviews.flatMap { views(in: $0) }
    }

    /// A plan whose only approval also changes the permission mode has no
    /// switch to offer, so the card says what Approve will do instead of
    /// changing the mode unannounced.
    func testAPlanApprovedOnlyWithASwitchSaysSoWhereTheSwitchWouldBe() async throws {
        let plan = CatalogFixtures.card(.claude, .plan(title: CatalogFixtures.planTitle, body: CatalogFixtures.planBody), [
            Choice(outcome: .approvePlan(mode: "acceptEdits", modeName: "Accept edits"), primary: true, takesNote: false, refuses: false),
            Choice(outcome: .sendBack, primary: false, takesNote: true, refuses: true),
        ])
        var sent: [AskAction] = []
        try host(AskCardView(card: plan) { sent.append($0) })
        await spin()
        let caption = try XCTUnwrap(element("ask.plan.switches"), "the card does not say Approve switches the mode")
        XCTAssertEqual(caption.label, "Switches to Accept edits")
        XCTAssertNil(element("ask.plan.auto"), "a switch is offered with no plain approval beside it")
        try activate("ask.approve")
        await spin()
        XCTAssertEqual(sent, [.choose(0, note: nil)])
    }

    // MARK: - Hosts

    /// A host that dropped this phone is offered again from its page, and
    /// its page says why it is out of reach in words, not as the dial's raw
    /// error with an address and a code.
    func testAHostThatNoLongerTrustsThisPhoneOffersPairingAgainInWords() async throws {
        let desk = HostId(UUID(uuidString: "00000000-0000-0000-0000-00000000de5c")!)
        let hosts = HostsStore()
        hosts.show([HostView(
            hostId: desk.bytes,
            name: "desk",
            local: false,
            trusted: true,
            candidate: false,
            reach: .offline(.revoked),
            group: .offline,
            link: 0,
            platform: .macos,
            version: nil,
            lastDialError: "127.0.0.1:55186: code: 'The service is currently unavailable', message: \"connection lost\"",
            addrs: ["127.0.0.1:55186"],
            through: nil,
            relayOnly: false,
            pairingOpen: false,
            signedIn: nil,
            current: false,
            providers: [])])
        var asked: [HostPageAction] = []
        try host(HostPage(model: hosts, host: desk) { asked.append($0) })
        await spin()
        for element in probe.elements {
            let said = [element.label, element.value].compactMap { $0 }.joined(separator: " ")
            XCTAssertFalse(
                said.contains("code:") || said.contains("55186:"),
                "\(element.identifier) shows the raw dial error: \(said)")
        }
        let again = try XCTUnwrap(element("host.pairAgain"), "the page offers no way to pair again")
        XCTAssertEqual(again.label, "Pair Again")
        try await accessible()
        try activate("host.pairAgain")
        await spin()
        XCTAssertEqual(asked, [.pairAgain(desk)])
    }

    // MARK: - Subagents

    /// A subagent its parent's provider runs takes no messages: where the
    /// field was, the chat says who runs it, and its Stop stops its own job,
    /// then reads Stopping, and after a refusal says why and offers it again.
    func testASubagentsChatOffersItsStopInPlaceOfTheField() async throws {
        typealias F = CatalogFixtures
        let source = ScriptedChat(rows: F.subagentWork, frame: F.nativeFrame(.offered(key: "toolu_02")))
        let model = try await chat(source, subject: F.nativeSubject, family: F.nativeFamily)
        XCTAssertNil(element("chat.field"), "a subagent's chat draws a field to type in")
        let native = try XCTUnwrap(element("chat.native"), "nothing says why there is no field")
        XCTAssertEqual(native.label, "Claude runs this subagent")
        XCTAssertEqual(native.value, "It takes no messages.")
        try await accessible()
        try activate("chat.native.stop")
        await spin()
        XCTAssertEqual(source.stoppedJobs, ["toolu_02"], "Stop did not stop the subagent's own job")

        source.show(frame: F.nativeFrame(.stopping))
        source.deliver(to: model)
        await spin()
        XCTAssertNotNil(element("chat.native.stopping"), "a stop on its way does not say so")
        XCTAssertNil(element("chat.native.stop"), "a stop on its way is offered again")

        let refusal = "Claude could not stop the task: it already finished."
        source.show(frame: F.nativeFrame(.refused(key: "toolu_02", error: refusal)))
        source.deliver(to: model)
        await spin()
        XCTAssertEqual(element("chat.native.refused")?.label, refusal, "the provider's refusal is not said")
        XCTAssertNotNil(element("chat.native.stop"), "a refused stop is not offered again")
    }

    /// A subagent goes with its parent and cannot be messaged: its menu
    /// renames it but has no address to copy, and settled, no Delete.
    func testASubagentsMenuHasNoAddressAndNoDelete() async throws {
        typealias F = CatalogFixtures
        let settled = ChatSubject(
            name: "Survey the relay’s retry path", host: "Studio", directory: "", reach: .online(.direct),
            filing: .closed, topLevel: false, native: true)
        _ = try await chat(
            ScriptedChat(rows: F.subagentWork, frame: F.nativeFrame(.unavailable, phase: .exited(cause: .finished))),
            subject: settled)
        let opened = try await chatMenuItem("Un-settle")
        XCTAssertNotNil(opened, "a settled subagent's menu offers Un-settle")
        XCTAssertNotNil(try menuItem("Rename"), "a subagent's menu offers Rename")
        XCTAssertNil(try menuItem("Delete Agent"), "a subagent's menu offers Delete Agent")
        XCTAssertNil(try menuItem("Pin"), "a subagent's menu offers Pin")
    }

    /// Four calls of one turn read as one row with what their subagents
    /// come to. Tapping it opens the group and nothing else; tapping a call
    /// then opens that subagent's chat, a gesture apart.
    func testAGroupOpensToItsCallsAndACallOpensItsSubagent() async throws {
        typealias F = CatalogFixtures
        let source = F.delegatingChat()
        let model = try await chat(source)
        let group = try XCTUnwrap(element("chat.row.subagent-group"), "the four calls are not one row")
        XCTAssertTrue(
            (group.label ?? "").contains("4 subagents") && (group.label ?? "").contains("1 waiting on you"),
            "the group does not say what its subagents come to: \(group.label ?? "")")
        XCTAssertEqual(group.value, "folded")
        XCTAssertFalse(probe.elements.contains { $0.identifier == "chat.row.subagent" }, "a folded group shows its calls")

        try await accessible()
        try activate("chat.row.subagent-group")
        source.deliver(to: model)
        await spin()
        let calls = probe.elements.filter { $0.identifier == "chat.row.subagent" }
        XCTAssertEqual(calls.count, 4, "the opened group does not list its four calls")
        XCTAssertEqual(
            calls.map { $0.value ?? "" }, ["running", "waiting on you", "done", "running"],
            "each call does not read how its subagent stands from the fleet")
        XCTAssertTrue(acted.isEmpty, "opening the group opened a chat: \(acted)")

        try activate("chat.row.subagent")
        await spin()
        XCTAssertEqual(acted, [.open(F.subagent(21))], "tapping a call does not open its subagent's chat")
    }

    // MARK: - Home and new agent

    /// An idle agent with work in the background says on its home row what
    /// it last said, not how many jobs run: those are its chat's business.
    func testAHomeRowSaysTheAgentsLastWordsAndNoJobCount() async throws {
        let card = FleetCard(
            agent: AgentKey(host: Array(repeating: 1, count: 16), agent: Array(repeating: 9, count: 16)),
            name: "cx",
            handle: "cx",
            kind: .codex,
            provider: "codex",
            providerName: "Codex",
            attention: .idle,
            state: .idle,
            exitCause: nil,
            branch: nil,
            folder: "~/src",
            repository: nil,
            phaseSinceMs: 0,
            host: "desk",
            hostReach: .online(.direct),
            place: "src", placeAndDevice: "src",
            familyAttention: .idle,
            members: 1,
            descendants: 0,
            backgroundJobs: 2,
            closeHeld: false,
            filing: .open,
            topLevel: true,
            native: false)
        let fleet = FleetStore()
        fleet.show(
            FleetView(
                sections: [FleetSection(kind: .live, families: 1, foldedByDefault: false, rows: [
                    FleetRow(card: card, secondLine: .lastSaid("Started the dev server."), memberAsks: false),
                ])],
                needYou: 0, working: 0),
            hosts: [])
        try host(AgentsHome(model: fleet, accounts: AccountRegistry(), hosts: HostsStore()) { _ in })
        await spin()
        let row = try XCTUnwrap(
            probe.elements.first { $0.identifier.hasPrefix("home.row.") }, "the agent's row is not drawn")
        XCTAssertTrue(
            (row.label ?? "").contains("Started the dev server."),
            "the row does not say what the agent last said: \(row.label ?? "")")
        XCTAssertFalse(
            (row.label ?? "").contains("background"),
            "the row counts its background jobs: \(row.label ?? "")")
    }

    /// A reopened app draws its home before its saved hosts are read; it must
    /// not say nothing is paired until it knows.
    func testHomeSaysNothingIsPairedOnlyOnceItHasReadItsHosts() async throws {
        let fleet = FleetStore()
        try host(AgentsHome(model: fleet, accounts: AccountRegistry(), hosts: HostsStore()) { _ in })
        await spin()
        XCTAssertNil(
            element("home.empty.firstRun"),
            "before its hosts are read, home says \"No agents yet\" and offers to pair")
        fleet.show(FleetView(sections: [], needYou: 0, working: 0), hosts: [])
        await spin()
        XCTAssertNotNil(element("home.empty.firstRun"), "with no hosts read, home invites pairing")
    }

    /// "desk cannot be reached" from a refused start goes once desk is back.
    func testTheNewAgentFormDropsAReachRefusalOnceTheHostIsBack() async throws {
        let desk = HostId(UUID(uuidString: "00000000-0000-0000-0000-00000000de5c")!)
        func view(_ reach: Reach) -> HostView {
            HostView(
                hostId: desk.bytes,
                name: "desk",
                local: false,
                trusted: true,
                candidate: false,
                reach: reach,
                group: reach.online ? .direct : .offline,
                link: 0,
                platform: .macos,
                version: nil,
                lastDialError: nil,
                addrs: [],
                through: nil,
                relayOnly: false,
                pairingOpen: false,
                signedIn: nil,
                current: true,
                providers: [])
        }
        let hosts = HostsStore()
        hosts.show([view(.offline(.plain))])
        let form = NewAgentStore()
        form.open(on: desk)
        form.notStarted("desk cannot be reached")
        try host(NewAgent(model: form, hosts: hosts) { _ in })
        await spin()
        hosts.show([view(.online(.direct))])
        await spin()
        XCTAssertNil(
            element("new-agent.refusal"),
            "desk is back (direct) and the form still says: \(element("new-agent.refusal")?.value ?? "")")
    }

    private func tearDownWindow() {
        window?.isHidden = true
        window?.rootViewController = nil
        window = nil
        probe.elements = []
    }
}
