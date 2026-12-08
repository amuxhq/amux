import AmuxValues
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens
@testable import AmuxMacStories

/// Where the keyboard's keys go in the window: an ask's Return and Escape,
/// a line break in a draft, the commands over the composer, a paste, and
/// the agents list kept by the arrows. Keys are handed to a window of this
/// process that is never ordered in, as AppKit would hand them on.
@MainActor
final class KeyRouting: XCTestCase {
    // MARK: - The agents list

    func testTheOpenAgentStaysListedWhileItWorks() {
        let fleet = FleetContent(sections: [Self.section([Self.row(1, .idle), Self.row(2, .working), Self.row(3, .idle)])])
        let away = SidebarOrder(fleet: fleet, place: Place(), searching: false, selected: Self.key(1))
        XCTAssertEqual(away.rows.map(\.card.agent), [Self.key(1), Self.key(3)], "an agent at work is left out")
        XCTAssertEqual(away.working.count, 1)
        let open = SidebarOrder(fleet: fleet, place: Place(agent: Self.key(2)), searching: false, selected: Self.key(2))
        XCTAssertEqual(
            open.rows.map(\.card.agent), [Self.key(1), Self.key(2), Self.key(3)], "but not while it is the one open")
        XCTAssertEqual(open.step(1), Self.key(3), "and the arrows go on from it")
        XCTAssertEqual(open.step(-1), Self.key(1))
        XCTAssertEqual(away.step(1), Self.key(3), "past the agents left out")
        XCTAssertEqual(SidebarOrder(fleet: fleet, place: Place(), searching: false, selected: nil).step(1), Self.key(1))
    }

    /// Down from the search goes into what it found and leaves the keys
    /// with the list: the chat it opens leaves its composer alone, so the
    /// next arrow goes on down the list.
    func testTheArrowsGoOnDownTheListThroughTheChatsTheyOpen() throws {
        let window = Holder()
        let fleet = FleetContent(sections: [Self.section([Self.row(1, .idle), Self.row(2, .idle), Self.row(3, .idle)])])
        let stage = staged(
            Browsing(holder: window, content: MainContent(profiles: [], fleet: fleet)), size: CGSize(width: 900, height: 600))
        defer { close(stage) }
        spin()
        window.place.find()
        spin(0.4)
        XCTAssertFalse(window.place.finding, "the sidebar took Find")
        XCTAssertTrue(stage.window.firstResponder is NSText, "and its search has the keys")
        send(stage.window, Self.down)
        spin(0.4)
        XCTAssertEqual(window.place.agent, Self.key(1), "down from the search opens the first agent")
        send(stage.window, Self.down)
        spin(0.4)
        XCTAssertEqual(window.place.agent, Self.key(2), "the next arrow moves on down the list")
        XCTAssertFalse(stage.window.firstResponder is NSText, "the composer it opened left the keys alone")
        send(stage.window, Self.down)
        spin(0.4)
        XCTAssertEqual(window.place.agent, Self.key(3))
        stage.window.makeFirstResponder(nil)
        spin()
        XCTAssertFalse(window.place.browsing, "the keys gone from the list, the next chat's composer takes them")
    }

    /// Escape gives the list the keys with no agent open: its first arrow
    /// starts the browsing and opens a chat at once.
    func testTheFirstArrowAfterLeavingTheSearchKeepsTheKeysInTheList() {
        let window = Holder()
        let fleet = FleetContent(sections: [Self.section([Self.row(1, .idle), Self.row(2, .idle)])])
        let stage = staged(
            Browsing(holder: window, content: MainContent(profiles: [], fleet: fleet)), size: CGSize(width: 900, height: 600))
        defer { close(stage) }
        spin()
        window.place.find()
        spin(0.4)
        send(stage.window, Self.escape)
        spin(0.4)
        send(stage.window, Self.down)
        spin(0.4)
        XCTAssertEqual(window.place.agent, Self.key(1))
        XCTAssertFalse(stage.window.firstResponder is NSText, "the composer it opened left the keys alone")
        send(stage.window, Self.down)
        spin(0.4)
        XCTAssertEqual(window.place.agent, Self.key(2))
    }

    /// The settled agents' way back is Escape in the list, and only there.
    func testEscapeLeavesTheSettledAgentsOnlyFromTheList() {
        let window = Holder()
        window.place.settled = true
        let settled = FleetSection(
            kind: .closed, families: 1, foldedByDefault: true, rows: [Self.row(9, .exited, filing: .closed)])
        let content = MainContent(profiles: [], fleet: FleetContent(sections: [Self.section([Self.row(1, .idle)]), settled]))
        let stage = staged(Browsing(holder: window, content: content, composer: false))
        defer { close(stage) }
        spin(0.4)
        stage.window.makeFirstResponder(nil)
        spin()
        send(stage.window, Self.escape)
        spin()
        XCTAssertTrue(window.place.settled, "Escape with the keys nowhere leaves the settled agents be")
        window.place.settled = false
        spin()
        window.place.settled = true
        spin(0.4)
        send(stage.window, Self.escape)
        spin()
        XCTAssertFalse(window.place.settled, "Escape in the list leads back")
    }

    // MARK: - An ask's keys

    func testReturnAndEscapeAnswerOnlyWithNoFieldElsewhere() {
        let chat = StillChat(rows: [], frame: nil, ask: Self.ask)
        let stage = staged(AskBeside(chat: chat))
        defer { close(stage) }
        spin(0.4)
        XCTAssertTrue(stage.window.firstResponder is NSText, "the field beside the ask has the keys")
        send(stage.window, Self.escape)
        send(stage.window, Self.return)
        spin()
        XCTAssertNotNil(chat.ask, "Escape and Return in another field answer nothing")
        stage.window.makeFirstResponder(nil)
        spin(0.4)
        send(stage.window, Self.escape)
        spin()
        XCTAssertNil(chat.ask, "with no field in the way, Escape refuses with the first refusal, which takes no note")
        chat.ask = Self.ask
        spin(0.4)
        send(stage.window, Self.return)
        spin()
        XCTAssertNil(chat.ask, "and Return answers")
    }

    // MARK: - The composer

    func testShiftAndOptionReturnBreakTheLineAtTheCaret() {
        let box = Box()
        let stage = staged(Shell(box: box))
        defer { close(stage) }
        spin(0.4)
        for character in ["a", "b"] { send(stage.window, Self.typed(character)) }
        send(stage.window, Self.left)
        spin()
        send(stage.window, Self.return.with(.shift))
        spin()
        XCTAssertEqual(box.text, "a\nb")
        send(stage.window, Self.return.with(.option))
        spin()
        XCTAssertEqual(box.text, "a\n\nb")
        XCTAssertEqual(box.submitted, 0)
        send(stage.window, Self.return)
        spin()
        XCTAssertEqual(box.submitted, 1, "Return alone submits")
    }

    func testTheArrowsAndTabGoToWhatIsListedOverTheField() {
        let box = Box()
        let stage = staged(Shell(box: box))
        defer { close(stage) }
        spin(0.4)
        send(stage.window, Self.typed("/"))
        send(stage.window, Self.down)
        send(stage.window, Self.up)
        send(stage.window, Self.tab)
        spin()
        XCTAssertEqual(box.keys, [.downArrow, .upArrow, .tab])
        XCTAssertTrue(stage.window.firstResponder is NSText, "Tab stayed in the field")
    }

    func testALineBreakTakesTheSelectionsPlace() {
        var text = "one two"
        var selection: TextSelection? = TextSelection(range: text.index(text.startIndex, offsetBy: 3)..<text.index(text.startIndex, offsetBy: 4))
        text.insertLine(at: &selection)
        XCTAssertEqual(text, "one\ntwo")
        guard case .selection(let caret) = selection?.indices else { return XCTFail("no caret") }
        XCTAssertEqual(text.distance(from: text.startIndex, to: caret.lowerBound), 4)
        var unknown: TextSelection?
        text.insertLine(at: &unknown)
        XCTAssertEqual(text, "one\ntwo\n", "with no caret known, at the end")
    }

    func testWhatPasteAttaches() throws {
        let board = NSPasteboard(name: NSPasteboard.Name("amux-test-\(UUID().uuidString)"))
        defer { board.releaseGlobally() }
        let png = try XCTUnwrap(Self.png())
        board.clearContents()
        board.setData(png, forType: .png)
        XCTAssertEqual(PasteWatch.pasted(board), .image(png), "a screenshot")
        board.clearContents()
        let file = URL(filePath: "/tmp/notes.txt")
        board.writeObjects([file as NSURL])
        XCTAssertEqual(PasteWatch.pasted(board), .files([file]), "a file copied in the Finder")
        board.clearContents()
        board.setString("caption", forType: .string)
        board.setData(png, forType: .png)
        XCTAssertNil(PasteWatch.pasted(board), "words copied with an image are words")
        board.clearContents()
        board.setString("just words", forType: .string)
        XCTAssertNil(PasteWatch.pasted(board))
    }

    func testCommandVInTheComposerAttachesAndElsewhereDoesNot() throws {
        let board = NSPasteboard(name: NSPasteboard.Name("amux-test-\(UUID().uuidString)"))
        defer { board.releaseGlobally() }
        board.clearContents()
        board.setData(try XCTUnwrap(Self.png()), forType: .png)
        let stage = staged(Color.clear)
        defer { close(stage) }
        let watch = PasteWatch()
        watch.pasteboard = board
        watch.window = stage.window
        var attached: [[URL]] = []
        var read: [Data] = []
        watch.attach = { urls in
            attached.append(urls)
            read += urls.compactMap { try? Data(contentsOf: $0) }
        }
        watch.start()
        defer { watch.stop() }
        NSApp.sendEvent(Self.paste.event(stage.window))
        XCTAssertTrue(attached.isEmpty, "not while the field lacks the keys")
        watch.focused = true
        NSApp.sendEvent(Self.paste.event(stage.window))
        XCTAssertEqual(attached.map { $0.map(\.lastPathComponent) }, [["Pasted image.png"]])
        XCTAssertEqual(read.count, 1, "the image was there to read as it was attached")
        XCTAssertFalse(FileManager.default.fileExists(atPath: attached[0][0].path), "and is gone after")
    }

    // MARK: - Views

    @Observable
    final class Holder {
        var place = Place()
    }

    /// The agents sidebar beside a composer for the agent open, as the
    /// window has them.
    private struct Browsing: View {
        let holder: Holder
        let content: MainContent
        var composer = true
        @State private var search = ""

        var body: some View {
            let place = Binding(get: { holder.place }, set: { holder.place = $0 })
            HStack(spacing: 0) {
                FleetSidebar(
                    content: content, place: place, search: $search, actions: MainActions(),
                    edits: AgentEdits(rename: { _ in }, delete: { _ in }))
                    .frame(width: 280)
                if composer, let agent = holder.place.agent {
                    Composer(chat: StillChat(rows: [], frame: nil), name: "agent", host: "here", reach: nil)
                        .id(agent)
                        .padding()
                }
            }
            .environment(\.browsingList, holder.place.browsing)
        }
    }

    /// An ask with a field beside it that has the keys, as the sidebar's
    /// search or a comment would.
    private struct AskBeside: View {
        let chat: StillChat
        @State private var words = ""
        @FocusState private var typing: Bool

        var body: some View {
            VStack {
                TextField("Search", text: $words, axis: .vertical).focused($typing)
                if let ask = chat.ask {
                    AskCardView(card: ask, chat: chat)
                }
            }
            .padding()
            .onAppear { Task { @MainActor in typing = true } }
        }
    }

    final class Box {
        var text = ""
        var submitted = 0
        var keys: [KeyEquivalent] = []
    }

    private struct Shell: View {
        let box: Box
        @State private var text = ""
        @FocusState private var focused: Bool

        var body: some View {
            ComposerShell(
                placeholder: "Write", text: $text, lines: 2...12, focused: $focused, submit: { box.submitted += 1 },
                key: { press in
                    box.keys.append(press.key)
                    return .handled
                }
            ) {
                EmptyView()
            } controls: {
                EmptyView()
            } action: {
                EmptyView()
            }
            .onChange(of: text) { _, now in box.text = now }
            .onAppear { Task { @MainActor in focused = true } }
            .padding()
        }
    }

    // MARK: - Fixtures

    private static func key(_ number: UInt8) -> AgentKey {
        AgentKey(host: Array(repeating: 1, count: 16), agent: Array(repeating: number, count: 16))
    }

    private static func row(_ number: UInt8, _ attention: Attention, filing: Filing = .open) -> FleetRow {
        let card = FleetCard(
            agent: key(number),
            name: "Agent \(number)",
            handle: "agent-\(number)",
            kind: .claude,
            provider: "claude",
            providerName: "Claude",
            attention: attention,
            state: Self.state(attention, filing: filing),
            exitCause: attention == .exited ? .finished : nil,
            branch: "main",
            folder: "/src/amux",
            repository: nil,
            phaseSinceMs: 0,
            host: "here",
            hostReach: .online(.direct),
            children: 0,
            familyAttention: attention,
            members: 1,
            descendants: 0,
            backgroundJobs: 0,
            closeHeld: false,
            filing: filing,
            topLevel: true,
            native: false)
        return FleetRow(card: card, depth: 0, expanded: false, secondLine: .blank, loud: nil)
    }

    /// The state the runtime gives a row on a reachable host.
    private static func state(_ attention: Attention, filing: Filing) -> RowState {
        switch attention {
        case .needsYou: .needsYou
        case .working: .working
        case .starting: .starting
        case .idle: .idle
        case .exited: filing == .closed ? .settled : .exited(.finished)
        }
    }

    private static func section(_ rows: [FleetRow]) -> FleetSection {
        FleetSection(kind: .live, families: UInt32(rows.count), foldedByDefault: false, rows: rows)
    }

    /// A command to allow, with two refusals: the first takes no note.
    private static let ask = AskCard(
        kind: .claude, key: "a", itemKey: "r1", position: 1, count: 1,
        body: .command(command: "cargo test", cwd: "/src/amux", reason: "", description: "Run the tests"),
        choices: [
            Choice(outcome: .allowOnce, primary: true, takesNote: false, refuses: false),
            Choice(outcome: .deny, primary: false, takesNote: false, refuses: true),
            Choice(outcome: .denyAndStop, primary: false, takesNote: true, refuses: true),
        ],
        replyInstead: false, stopsTurn: true,
        defaultToNo: false, state: .open)

    private static func png() -> Data? {
        let image = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: 2, pixelsHigh: 2, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
        return image?.representation(using: .png, properties: [:])
    }

    // MARK: - Keys

    // MARK: - The folder chooser

    func testTheFolderChoosersArrowsAndReturnPickAFolder() {
        let surface = Stories.starting()
        let folders = surface.repositories + surface.recent + surface.history
        XCTAssertGreaterThan(folders.count, 1)
        XCTAssertNotEqual(surface.directory, folders[1].path)
        var done = 0
        let stage = staged(DirectoryChooser(surface: surface) { done += 1 }, size: CGSize(width: 400, height: 420))
        defer { close(stage) }
        spin(0.4)
        send(stage.window, Self.down)
        spin()
        send(stage.window, Self.return)
        spin()
        XCTAssertEqual(surface.directory, folders[1].path, "↓ then Return picks the second folder")
        XCTAssertEqual(done, 1)
    }

    private struct Key {
        let characters: String
        let code: UInt16
        var modifiers: NSEvent.ModifierFlags = []

        func with(_ more: NSEvent.ModifierFlags) -> Key { Key(characters: characters, code: code, modifiers: modifiers.union(more)) }

        func event(_ window: NSWindow) -> NSEvent {
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: modifiers,
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code)!
        }
    }

    private static let `return` = Key(characters: "\r", code: 36)
    private static let escape = Key(characters: "\u{1b}", code: 53)
    private static let tab = Key(characters: "\t", code: 48)
    private static let up = Key(characters: "\u{F700}", code: 126, modifiers: [.function, .numericPad])
    private static let down = Key(characters: "\u{F701}", code: 125, modifiers: [.function, .numericPad])
    private static let left = Key(characters: "\u{F702}", code: 123, modifiers: [.function, .numericPad])
    private static let paste = Key(characters: "v", code: 9, modifiers: .command)

    private static func typed(_ character: String) -> Key {
        Key(characters: character, code: ["a": 0, "b": 11, "/": 44][character] ?? 0)
    }

    /// `view` in a window ordered in, which takes keys as the app's does:
    /// AppKit hands an unseen window's keys on differently, past an ask's
    /// Return and Escape. It stays past the edge of every display, behind
    /// everything, as the storybook's captures do.
    private func staged(_ view: some View, size: CGSize = CGSize(width: 900, height: 640)) -> Stage {
        let stage = Stage(view, size: size)
        stage.window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        XCTAssertEqual(stage.window.frame.origin.x, -20000, "the window stays past the edge of every display")
        stage.window.orderBack(nil)
        return stage
    }

    private func close(_ stage: Stage) {
        stage.window.orderOut(nil)
        stage.close()
    }

    private func send(_ window: NSWindow, _ key: Key) {
        window.sendEvent(key.event(window))
    }

    private func spin(_ seconds: Double = 0.2) {
        RunLoop.main.run(until: Date().addingTimeInterval(seconds))
    }
}
