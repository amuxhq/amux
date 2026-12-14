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

    func testTheArrowsGoOnFromTheListIntoTheAgentsAtWork() {
        let fleet = FleetContent(sections: [
            Self.section([Self.row(1, .idle), Self.row(3, .idle)]),
            Self.section([Self.row(2, .working), Self.row(4, .working)], .working),
        ])
        func order(_ open: UInt8?, offered: Bool = false, flipped: Bool = false) -> SidebarOrder {
            var place = Place(agent: open.map(Self.key))
            place.workingFlipped = flipped
            return SidebarOrder(
                fleet: fleet, place: place, searching: false, offered: offered, selected: open.map(Self.key))
        }
        XCTAssertEqual(order(1).rows.map(\.card.agent), [1, 3, 2, 4].map(Self.key))
        XCTAssertEqual(order(3).step(1), .agent(Self.key(2)), "under the list, the agents at work")
        XCTAssertEqual(order(2).step(-1), .agent(Self.key(3)))
        XCTAssertEqual(order(nil).step(1), .agent(Self.key(1)))

        // A card takes their room, until the person asks for them.
        XCTAssertEqual(order(1, offered: true).rows.map(\.card.agent), [1, 3].map(Self.key))
        XCTAssertEqual(order(1, offered: true).working.count, 2)
        XCTAssertEqual(order(1, offered: true, flipped: true).rows.count, 4)
        XCTAssertEqual(order(1, flipped: true).rows.count, 2, "and with none, they fold when asked")

        let open = order(4, flipped: true)
        XCTAssertEqual(open.rows.map(\.card.agent), [1, 3, 4].map(Self.key), "the one open stays")
        XCTAssertEqual(open.step(-1), .agent(Self.key(3)), "and the arrows go on from it")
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
        let terminal = TerminalGridView()
        stage.window.contentView?.addSubview(terminal)
        XCTAssertTrue(stage.window.makeFirstResponder(terminal))
        send(stage.window, Self.escape)
        send(stage.window, Self.return)
        spin()
        XCTAssertNotNil(chat.ask, "nor in a terminal")
        terminal.removeFromSuperview()
        stage.window.makeFirstResponder(nil)
        spin(0.8)
        send(stage.window, Self.escape)
        spin()
        XCTAssertNil(chat.ask, "with no field in the way, Escape refuses with the first refusal, which takes no note")
        chat.ask = Self.ask
        spin(0.8)
        send(stage.window, Self.return)
        spin()
        XCTAssertNil(chat.ask, "and Return answers")
    }

    /// A Return meant for a message, or for the ask before this one, lands
    /// on an ask nobody has read: it answers only once the ask has stood a
    /// while with no key pressed. The wait here is longer than the app's, so
    /// that a busy machine is not taken for a pause in the typing.
    func testAnAskTakesReturnAndEscapeOnlyOnceTheTypingHasStopped() {
        let chat = StillChat(rows: [], frame: nil, ask: nil)
        let stage = staged(AskAlone(chat: chat, wait: .seconds(2)))
        defer { close(stage) }
        spin()
        func pass(_ seconds: Double) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }
        chat.ask = Self.ask
        pass(0.2)
        press(stage.window, Self.return)
        pass(0.1)
        press(stage.window, Self.escape)
        pass(0.1)
        XCTAssertNotNil(chat.ask, "a key as the ask appears answers nothing")
        for _ in 0..<12 {
            pass(0.2)
            press(stage.window, Self.typed("a"))
        }
        press(stage.window, Self.return)
        pass(0.1)
        XCTAssertNotNil(chat.ask, "nor does one at the end of words typed on past it")
        pass(2.5)
        // The next ask takes this one's place in the same card.
        var next = Self.ask
        next.key = "b"
        chat.ask = next
        pass(0.2)
        press(stage.window, Self.return)
        pass(0.1)
        XCTAssertEqual(chat.ask?.key, "b", "each ask waits for itself")
        pass(2.5)
        press(stage.window, Self.return)
        spin()
        XCTAssertNil(chat.ask, "and once it has been there to read, Return answers")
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
        XCTAssertEqual(box.message.words, "a\nb")
        send(stage.window, Self.return.with(.option))
        spin()
        XCTAssertEqual(box.message.words, "a\n\nb")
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
        XCTAssertEqual(box.keys, [.down, .up, .tab])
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

    /// A line break under the last line shown takes the field with it.
    func testTheCaretStaysInViewAsLinesAreAddedPastTheLastShown() throws {
        let box = Box()
        let stage = staged(Shell(box: box))
        defer { close(stage) }
        spin(0.4)
        let field = try field(stage)
        for _ in 0..<30 {
            send(stage.window, Self.return.with(.shift))
            spin(0.02)
        }
        spin()
        let scroll = try XCTUnwrap(field.enclosingScrollView)
        XCTAssertGreaterThan(field.frame.height, scroll.contentSize.height, "more lines than the field shows")
        let caret = field.firstRect(forCharacterRange: field.selectedRange(), actualRange: nil)
        let shown = stage.window.convertToScreen(scroll.convert(scroll.bounds, to: nil))
        XCTAssertGreaterThanOrEqual(caret.minY, shown.minY - 1)
        XCTAssertLessThanOrEqual(caret.maxY, shown.maxY + 1)
        XCTAssertEqual(field.visibleRect.maxY, field.frame.height, accuracy: 1, "scrolled to its end")
        box.message = Draft(parts: [])
        spin()
        XCTAssertEqual(field.string, "", "a message sent leaves the field")
        XCTAssertEqual(scroll.contentView.bounds.origin.y, 0)
    }

    func testWhatPasteTakes() throws {
        let board = board()
        defer { board.releaseGlobally() }
        let png = try XCTUnwrap(Self.png())
        board.setData(png, forType: .png)
        XCTAssertEqual(Pasted.on(board), .image(png), "a screenshot")
        board.clearContents()
        let file = URL(filePath: "/tmp/notes.txt")
        board.writeObjects([file as NSURL])
        XCTAssertEqual(Pasted.on(board), .files([file]), "a file copied in the Finder")
        board.clearContents()
        board.setString("caption", forType: .string)
        board.setData(png, forType: .png)
        XCTAssertEqual(Pasted.on(board), .words("caption"), "words copied with an image are words")
        board.clearContents()
        XCTAssertNil(Pasted.on(board))
    }

    /// Pasted pictures stand where the caret was, each with a name of its
    /// own, and go and come back as typing does.
    func testAPastedPictureStandsAtTheCaretAndCanBeTakenOutAgain() throws {
        let box = Box()
        let board = board()
        defer { board.releaseGlobally() }
        let stage = staged(Shell(box: box))
        defer { close(stage) }
        spin(0.4)
        let field = try field(stage)
        field.pasteboard = board
        for character in ["a", "b"] { send(stage.window, Self.typed(character)) }
        send(stage.window, Self.left)
        board.setData(try XCTUnwrap(Self.png()), forType: .png)
        field.paste(nil)
        spin()
        XCTAssertEqual(box.message.text, "a \u{FFFC} b")
        field.paste(nil)
        spin()
        XCTAssertEqual(box.message.attachments?.compactMap(\.blob?.name), ["Pasted image.png", "Pasted image 2.png"])
        XCTAssertEqual(box.message.text, "a \u{FFFC} \u{FFFC} b")

        // The first one's ✕, at the end of its chip.
        let manager = try XCTUnwrap(field.layoutManager)
        let container = try XCTUnwrap(field.textContainer)
        let glyph = manager.glyphIndexForCharacter(at: 2)
        let line = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        let cross = NSPoint(
            x: line.minX + manager.location(forGlyphAt: glyph).x + manager.attachmentSize(forGlyphAt: glyph).width - 9,
            y: line.midY)
        XCTAssertEqual(manager.chip(at: cross, in: container)?.cross, true)
        // The app's event loop ends a step to undo after each event; a test
        // runner has no such loop.
        let undos = try XCTUnwrap(field.undoManager)
        while undos.groupingLevel > 0 { undos.endUndoGrouping() }
        undos.beginUndoGrouping()
        field.mouseDown(with: try press(stage.window, at: field.convert(cross, to: nil)))
        undos.endUndoGrouping()
        spin()
        XCTAssertEqual(box.message.attachments?.compactMap(\.blob?.name), ["Pasted image 2.png"])
        undos.undo()
        spin()
        XCTAssertEqual(box.message.attachments?.count, 2, "⌘Z puts it back")
    }

    func testChipsAreCopiedAsTheAttachmentsTheyAreAndAsTheirNamesElsewhere() throws {
        let box = Box()
        let board = board()
        defer { board.releaseGlobally() }
        let log = DraftAttachment.text(name: "Pasted text", text: "one\ntwo")
        box.message = Draft(parts: [.text("see "), .attachment(log)])
        let stage = staged(Shell(box: box))
        defer { close(stage) }
        spin(0.4)
        let field = try field(stage)
        field.pasteboard = board
        field.selectAll(nil)
        field.cut(nil)
        spin()
        XCTAssertTrue(box.message.isBlank)
        XCTAssertEqual(board.string(forType: .string), "see [Pasted text]")
        field.paste(nil)
        spin()
        XCTAssertEqual(box.message, Draft(parts: [.text("see "), .attachment(log)]))
    }

    func testALongPasteIsOneChip() throws {
        let box = Box()
        let board = board()
        defer { board.releaseGlobally() }
        let stage = staged(Shell(box: box))
        defer { close(stage) }
        spin(0.4)
        let field = try field(stage)
        field.pasteboard = board
        board.setString("short", forType: .string)
        field.paste(nil)
        XCTAssertEqual(box.message, Draft(parts: [.text("short")]))
        let log = (1...40).map(String.init).joined(separator: "\n")
        board.clearContents()
        board.setString(log, forType: .string)
        field.paste(nil)
        XCTAssertEqual(box.message.attachments, [.text(name: "Pasted text", text: log)])
        XCTAssertEqual(box.message.text, "short \u{FFFC} ")
    }

    // MARK: - The tool window's edge

    /// The divider in the title row stands on the one between the chat and
    /// the tools under it, whatever the widths.
    func testTheTitleRowsDividerStandsOnTheToolWindowsEdge() throws {
        for width: CGFloat in [1100, 1283] {
            var place = Place(agent: Self.key(1))
            place.show(.review)
            let fleet = FleetContent(sections: [Self.section([Self.row(1, .idle)])])
            var content = MainContent(profiles: [], fleet: fleet)
            content.opened = OpenAgentBar()
            let screen = MainScreen(content: content, place: .constant(place)) {
                Color.clear
            } inspector: {
                Color.clear
            }
            let stage = staged(screen, size: CGSize(width: width, height: 700))
            defer { close(stage) }
            spin(0.4)
            let image = try XCTUnwrap(stage.host.bitmapImageRepForCachingDisplay(in: stage.host.bounds))
            stage.host.cacheDisplay(in: stage.host.bounds, to: image)
            let scale = CGFloat(image.pixelsWide) / width
            func edges(atY y: CGFloat) -> [Int] {
                let row = Int(y * scale)
                let shades = (Int(width / 2 * scale)..<Int((width - 60) * scale)).map { x in
                    (x, image.colorAt(x: x, y: row)?.usingColorSpace(.deviceRGB)?.redComponent ?? 0)
                }
                return zip(shades, shades.dropFirst()).filter { abs($0.1 - $1.1) > 0.01 }.map { $1.0 }
            }
            let under = edges(atY: 500)
            XCTAssertEqual(under.count, 2, "one line parts the chat from the tools")
            let over = edges(atY: Metrics.titleRow / 2)
            XCTAssertTrue(under.allSatisfy(over.contains), "\(over) has no line over \(under) at \(width)")
        }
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

    /// An ask with nothing else in the window to type in.
    private struct AskAlone: View {
        let chat: StillChat
        let wait: Duration

        var body: some View {
            VStack {
                if let ask = chat.ask {
                    AskCardView(card: ask, chat: chat, wait: wait)
                }
            }
            .padding()
        }
    }

    /// A message being written, its files held here.
    @Observable
    final class Box: DraftSurface {
        var message = Draft(parts: [])
        @ObservationIgnored var files: [[UInt8]: Data] = [:]
        @ObservationIgnored var submitted = 0
        @ObservationIgnored var keys: [DraftKey] = []

        func take(_ data: Data, name: String, mime: String, image: Bool) -> DraftAttachment? {
            StillFiles.take(data, name: name, mime: mime, image: image, into: &files)
        }
        func pastesAsAttachment(_ words: String) -> Bool { StillFiles.pastesAsAttachment(words) }
        func bytes(of blob: BlobRef) -> Data? { files[blob.hash] }
    }

    private struct Shell: View {
        let box: Box
        @State private var field = DraftFieldHandle()

        var body: some View {
            ComposerShell(
                surface: box, field: field, placeholder: "Write", lines: 2...12, submit: { box.submitted += 1 },
                key: { key in
                    box.keys.append(key)
                    return true
                }
            ) {
                EmptyView()
            } controls: {
                EmptyView()
            } action: {
                EmptyView()
            }
            .onAppear { field.focus() }
            .padding()
        }
    }

    private func field(_ stage: Stage) throws -> DraftTextView {
        try XCTUnwrap(stage.window.firstResponder as? DraftTextView, "the composer's field has the keys")
    }

    /// An empty pasteboard of the test's own.
    private func board() -> NSPasteboard {
        let board = NSPasteboard(name: NSPasteboard.Name("amux-test-\(UUID().uuidString)"))
        board.clearContents()
        return board
    }

    private func press(_ window: NSWindow, at point: NSPoint) throws -> NSEvent {
        try XCTUnwrap(NSEvent.mouseEvent(
            with: .leftMouseDown, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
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
            place: "amux", placeAndDevice: "amux",
            familyAttention: attention,
            members: 1,
            descendants: 0,
            backgroundJobs: 0,
            unseen: false, done: false,
            closeHeld: false,
            filing: filing,
            topLevel: true,
            native: false)
        return FleetRow(card: card, secondLine: .blank, memberAsks: false)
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

    private static func section(_ rows: [FleetRow], _ kind: SectionKind = .live) -> FleetSection {
        FleetSection(kind: kind, families: UInt32(rows.count), foldedByDefault: false, rows: rows)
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

    // MARK: - The place picker

    func testThePlacePickersArrowsAndReturnPickAFolderOnAnyDevice() {
        let surface = Stories.starting()
        let recent = PlacePicker.recent(surface.places)
        var done = 0
        let stage = staged(PlacePicker(surface: surface) { done += 1 }, size: CGSize(width: 560, height: 420))
        defer { close(stage) }
        spin(0.4)
        send(stage.window, Self.down)
        spin()
        send(stage.window, Self.return)
        spin()
        XCTAssertEqual(surface.directory, recent[1].directory.path, "↓ then Return picks the second recent folder")
        XCTAssertEqual(surface.machine, recent[1].device.host.hostId, "on the device it is on")
        XCTAssertEqual(done, 1)
        // Right looks in a repository rather than taking it; from there
        // Return opens a folder until one has nothing more in it.
        send(stage.window, Self.up)
        spin()
        send(stage.window, Self.right)
        spin()
        send(stage.window, Self.down)
        spin()
        for _ in 0..<4 {
            send(stage.window, Self.return)
            spin()
        }
        XCTAssertEqual(surface.machine, surface.places[0].host.hostId)
        XCTAssertEqual(surface.directory, recent[0].directory.path + "/crates/relay/src")
        XCTAssertEqual(done, 2)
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
    private static let right = Key(characters: "\u{F703}", code: 124, modifiers: [.function, .numericPad])
    private static let left = Key(characters: "\u{F702}", code: 123, modifiers: [.function, .numericPad])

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

    /// `key` as the system hands it on: to the app first, where what
    /// watches its keys sees it, then to the window, which the app does not
    /// pass it on to itself while the window is not the key one.
    private func press(_ window: NSWindow, _ key: Key) {
        let event = key.event(window)
        NSApp.sendEvent(event)
        window.sendEvent(event)
    }

    /// Runs the main loop for `seconds`, and on until nothing is waiting on
    /// it: focus moving reaches a view's shortcuts over several passes,
    /// which on a busy machine take longer than any wait worth writing.
    private func spin(_ seconds: Double = 0.2) {
        RunLoop.main.run(until: Date().addingTimeInterval(seconds))
        var quiet = 0
        let limit = Date().addingTimeInterval(10)
        while quiet < 3, Date() < limit {
            quiet = CFRunLoopRunInMode(.defaultMode, 0.02, true) == .timedOut ? quiet + 1 : 0
        }
    }
}
