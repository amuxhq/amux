import AmuxAppCore
import AmuxDesign
import AmuxFeatures
import AmuxMirror
import AmuxTerminal
import AmuxValues
import Foundation
import Observation
import UIKit

/// Bridges `ChatMirror`'s core terminal state (`TerminalsView` + `chat.terminal`)
/// into `TerminalPageController` / `TerminalGridView`.
@MainActor
final class CoreTerminalPageController: AmuxViewController {
    private let chat: ChatMirror
    private let chatId: ChatId
    private let viewId: UInt64
    private let phone: PhoneDoing
    private let surface: CoreTerminalSurface
    private let terminalController: TerminalPageController
    private var sentInitialAppearance = false

    init(
        chat: ChatMirror,
        id: ChatId,
        viewId: UInt64,
        phone: PhoneDoing,
        toChat: @escaping @MainActor () -> Void
    ) {
        self.chat = chat
        self.chatId = id
        self.viewId = viewId
        self.phone = phone
        let surface = CoreTerminalSurface(id: id, viewId: viewId, phone: phone)
        surface.sync(chat: chat, id: id, viewId: viewId, phone: phone)
        self.surface = surface
        self.terminalController = TerminalPageController(
            surface: surface,
            openLink: { link in
                phone.act(.terminals(id, .openLink(view: viewId, link: link.core)))
            },
            toChat: toChat
        )
        super.init(design: .app)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        addChild(terminalController)
        terminalController.view.translatesAutoresizingMaskIntoConstraints = false
        view.addPinnedSubview(terminalController.view)
        terminalController.didMove(toParent: self)
        setNeedsUpdateProperties()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if !sentInitialAppearance {
            sentInitialAppearance = true
            phone.act(.terminals(chatId, .appearance(view: viewId, dark: traitCollection.userInterfaceStyle == .dark)))
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        if sentInitialAppearance {
            phone.act(.terminals(chatId, .appearance(view: viewId, dark: traitCollection.userInterfaceStyle == .dark)))
        }
    }

    override func updateProperties() {
        super.updateProperties()
        _ = chat.parts.terminals
        _ = chat.terminal
        surface.sync(chat: chat, id: chatId, viewId: viewId, phone: phone)
        navigationItem.title = terminalController.navigationItem.title
        navigationItem.titleView = terminalController.navigationItem.titleView
        navigationItem.rightBarButtonItems = terminalController.navigationItem.rightBarButtonItems
        navigationItem.largeTitleDisplayMode = terminalController.navigationItem.largeTitleDisplayMode
    }
}

@MainActor
@Observable
private final class CoreTerminalSurface: TerminalSurface {
    private(set) var terminal: TerminalScreen?
    private(set) var terminals: TerminalListView?
    private(set) var terminalProblem: String?
    private(set) var terminalUnsent = false

    @ObservationIgnored private var chatId: ChatId
    @ObservationIgnored private var viewId: UInt64
    @ObservationIgnored private var phone: PhoneDoing
    @ObservationIgnored private var currentView: TerminalsView?
    @ObservationIgnored private var currentScreen: TerminalScreenView?
    @ObservationIgnored private var historyMap: [UInt64: AmuxValues.TerminalLine] = [:]
    @ObservationIgnored private var openingSeq = 0

    init(id: ChatId, viewId: UInt64, phone: PhoneDoing) {
        self.chatId = id
        self.viewId = viewId
        self.phone = phone
    }

    func sync(chat: ChatMirror, id: ChatId, viewId: UInt64, phone: PhoneDoing) {
        self.chatId = id
        self.viewId = viewId
        self.phone = phone
        let view = chat.parts.terminals
        self.currentView = view
        let screenView = view?.screen.flatMap { $0.view == viewId ? $0 : nil }
        self.currentScreen = screenView

        if let view {
            terminals = TerminalListView(offered: true, terminals: view.shells.map(\.old))
            terminalProblem = view.problem.map { Self.problem($0.why) }
        } else {
            terminals = TerminalListView(offered: false, terminals: [])
            terminalProblem = nil
        }

        guard let screenView else {
            terminalUnsent = false
            return
        }
        terminalUnsent = screenView.unsent
        if case .failed(let why) = screenView.state {
            terminalProblem = Self.problem(why)
        }

        let tab = view?.tabs.first { $0.view == viewId }
        let header = Self.header(screenView, shell: tab?.shell)
        historyMap.removeAll(keepingCapacity: true)
        for line in screenView.history {
            historyMap[line.row] = line.old
        }

        let lines = chat.terminal.enumerated().map { index, line in
            TerminalLineAt(index: UInt32(index), line: line.old)
        }
        let delta = TerminalDelta(header: header, full: true, lines: lines, historyMoved: false)
        if let terminal {
            terminal.apply(delta)
        } else {
            let made = TerminalScreen { [weak self] first, count in
                guard let self else { return [] }
                self.phone.act(.terminals(self.chatId, .read(view: self.viewId, first: first, count: count)))
                return (first..<(first + count)).compactMap { row in
                    self.historyMap[row].map { TerminalHistoryLine(row: row, line: $0) }
                }
            }
            made.apply(delta)
            terminal = made
        }
    }

    func terminalScreen(_ id: String) -> TerminalScreen? { terminal }

    @discardableResult
    func openTerminal(
        _ id: String?, new: Bool, cols: Int, rows: Int, dark: Bool, opened: @escaping @MainActor (String) -> Void
    ) -> Int {
        openingSeq += 1
        phone.act(.terminals(chatId, .sized(view: viewId, cols: UInt32(max(1, cols)), rows: UInt32(max(1, rows)))))
        phone.act(.terminals(chatId, .appearance(view: viewId, dark: dark)))
        if new {
            if let offer = currentView?.new { phone.press(offer) }
        } else if let id, let shell = currentView?.shells.first(where: { $0.id == id }) {
            phone.press(shell.show)
        }
        if let currentId = terminal?.header?.id, !currentId.isEmpty {
            opened(currentId)
        }
        return openingSeq
    }

    func leaveTerminal(_ opening: Int) {}

    func endTerminal(_ id: String) {
        phone.act(.terminals(chatId, .end(view: viewId)))
    }

    func renameTerminal(_ id: String, to name: String) {
        phone.act(.terminals(chatId, .rename(view: viewId, name: name)))
    }

    func sendToChat(_ of: AmuxValues.TerminalCaptureOf) {
        phone.act(.terminals(chatId, .send(view: viewId, of: of.core)))
    }

    func pressTerminal(_ press: AmuxValues.TerminalKeyPress) {
        phone.act(.terminals(chatId, .key(view: viewId, press: press.core)))
    }

    func terminalRowKey(_ key: AmuxValues.TerminalRowKey) {
        phone.act(.terminals(chatId, .rowKey(view: viewId, key: key.core)))
    }

    func terminalControl(double: Bool) {
        phone.act(.terminals(chatId, .control(view: viewId, double: double)))
    }

    func pasteTerminal(_ text: String) {
        phone.act(.terminals(chatId, .paste(view: viewId, text: text)))
    }

    func tapTerminal(line: UInt32, column: UInt32) -> Bool {
        phone.act(.terminals(chatId, .tap(view: viewId, line: line, column: column)))
        return true
    }

    func wheelTerminal(up: Bool, line: UInt32, column: UInt32) {
        phone.act(.terminals(chatId, .wheel(view: viewId, up: up, line: line, column: column)))
    }

    func focusTerminal(_ focused: Bool) {
        phone.act(.terminals(chatId, .focus(view: viewId, focused: focused)))
    }

    func resizeTerminal(cols: Int, rows: Int) {
        phone.act(.terminals(chatId, .sized(view: viewId, cols: UInt32(max(1, cols)), rows: UInt32(max(1, rows)))))
    }

    func raiseTerminal() {
        phone.act(.terminals(chatId, .raise(view: viewId)))
    }

    func terminalAppearance(dark: Bool) {
        phone.act(.terminals(chatId, .appearance(view: viewId, dark: dark)))
    }

    func copyTerminal(_ of: AmuxValues.TerminalCopyOf) async -> String? {
        phone.act(.terminals(chatId, .copy(view: viewId, of: of.core)))
        return nil
    }

    func terminalCursorRoom() -> TerminalCursorRoom? {
        currentScreen?.cursorRoom.map { TerminalCursorRoom(before: $0.before, after: $0.after) }
    }

    func terminalWord(at point: AmuxValues.TerminalPoint) -> AmuxValues.TerminalSelection? {
        phone.act(.terminals(chatId, .hold(view: viewId, at: point.core)))
        return currentScreen?.held?.word?.old
    }

    private static func header(_ screen: TerminalScreenView, shell: AmuxAppCore.TerminalItem?) -> TerminalHeader {
        let connected: Bool
        let exited: Bool
        let exitCode: Int32?
        switch screen.state {
        case .live, .coming:
            connected = true
            exited = false
            exitCode = nil
        case .ended(let code):
            connected = false
            exited = true
            exitCode = code
        case .making, .lost, .failed:
            connected = false
            exited = false
            exitCode = nil
        }
        let sizedHere: Bool
        let sizedFor: String
        switch screen.sized {
        case .here:
            sizedHere = true
            sizedFor = ""
        case .for(let device, _):
            sizedHere = false
            sizedFor = device
        }
        return TerminalHeader(
            id: shell?.id ?? "",
            item: shell?.old ?? AmuxValues.TerminalItem(
                id: "", name: screen.title, state: .prompt, command: "", exitCode: nil,
                lastLine: "", cwd: "", views: screen.views, runningSinceMs: 0, usedAtMs: 0),
            cols: screen.cols,
            rows: screen.rows,
            cursor: screen.cursor?.old,
            title: screen.title,
            altScreen: screen.altScreen,
            mouse: screen.mouse,
            password: screen.password,
            bracketedPaste: true,
            sizedHere: sizedHere,
            sizedFor: sizedFor,
            views: screen.views,
            scrollback: screen.scrollback,
            connected: connected,
            exited: exited,
            exitCode: exitCode,
            finished: false,
            keys: screen.keys.map(\.old),
            control: screen.control.old
        )
    }

    private static func problem(_ why: TerminalProblem) -> String {
        switch why {
        case .unreachable: String(localized: "This device can’t be reached.")
        case .notOffered: String(localized: "This device doesn’t offer terminals.")
        case .ended: String(localized: "This terminal has ended.")
        case .unreadable: String(localized: "Couldn’t read from this terminal.")
        case .said(let message): message
        }
    }
}

// MARK: - Type conversions between AmuxAppCore and AmuxValues terminal types

private extension AmuxAppCore.TerminalLine {
    var old: AmuxValues.TerminalLine {
        AmuxValues.TerminalLine(
            spans: spans,
            wrapped: wrapped,
            mark: mark.map { AmuxValues.TerminalMarkView(command: $0.command, exitCode: $0.exitCode, durationMs: $0.durationMs, row: row) },
            links: links.map(\.old)
        )
    }
}

private extension AmuxAppCore.TerminalLink {
    var old: AmuxValues.TerminalLink {
        AmuxValues.TerminalLink(column: column, cells: cells, target: target, kind: kind.old, line: line)
    }
}

private extension AmuxValues.TerminalLink {
    var core: AmuxAppCore.TerminalLink {
        AmuxAppCore.TerminalLink(column: column, cells: cells, target: target, kind: kind.core, line: line)
    }
}

private extension AmuxAppCore.TerminalLinkKind {
    var old: AmuxValues.TerminalLinkKind {
        switch self {
        case .url: .url
        case .path: .path
        }
    }
}

private extension AmuxValues.TerminalLinkKind {
    var core: AmuxAppCore.TerminalLinkKind {
        switch self {
        case .url: .url
        case .path: .path
        }
    }
}

private extension AmuxAppCore.TerminalCursorView {
    var old: AmuxValues.TerminalCursorView {
        AmuxValues.TerminalCursorView(column: column, line: line, shape: shape.old, blinking: blinking)
    }
}

private extension AmuxAppCore.TerminalCursorShape {
    var old: AmuxValues.TerminalCursorShape {
        switch self {
        case .block: .block
        case .bar: .bar
        case .underline: .underline
        }
    }
}

private extension AmuxAppCore.TerminalItem {
    var old: AmuxValues.TerminalItem {
        AmuxValues.TerminalItem(
            id: id, name: name, state: state.old, command: command, exitCode: exitCode,
            lastLine: lastLine, cwd: cwd, views: views, runningSinceMs: runningSinceMs, usedAtMs: usedAtMs)
    }
}

private extension AmuxAppCore.TerminalRunState {
    var old: AmuxValues.TerminalRunState {
        switch self {
        case .prompt: .prompt
        case .running: .running
        case .exited: .exited
        }
    }
}

private extension AmuxAppCore.TerminalRowKey {
    var old: AmuxValues.TerminalRowKey {
        switch self {
        case .escape: .escape
        case .tab: .tab
        case .control: .control
        case .up: .up
        case .down: .down
        case .left: .left
        case .right: .right
        case .controlC: .controlC
        case .quit: .quit
        case .space: .space
        case .keyboard: .keyboard
        }
    }
}

private extension AmuxValues.TerminalRowKey {
    var core: AmuxAppCore.TerminalRowKey {
        switch self {
        case .escape: .escape
        case .tab: .tab
        case .control: .control
        case .up: .up
        case .down: .down
        case .left: .left
        case .right: .right
        case .controlC: .controlC
        case .quit: .quit
        case .space: .space
        case .keyboard: .keyboard
        }
    }
}

private extension AmuxAppCore.TerminalControlKey {
    var old: AmuxValues.TerminalControlKey {
        switch self {
        case .off: .off
        case .armed: .armed
        case .locked: .locked
        }
    }
}

private extension AmuxAppCore.TerminalPoint {
    var old: AmuxValues.TerminalPoint { AmuxValues.TerminalPoint(row: row, column: column) }
}

private extension AmuxValues.TerminalPoint {
    var core: AmuxAppCore.TerminalPoint { AmuxAppCore.TerminalPoint(row: row, column: column) }
}

private extension AmuxAppCore.TerminalSelection {
    var old: AmuxValues.TerminalSelection { AmuxValues.TerminalSelection(start: start.old, end: end.old) }
}

private extension AmuxValues.TerminalSelection {
    var core: AmuxAppCore.TerminalSelection { AmuxAppCore.TerminalSelection(start: start.core, end: end.core) }
}

private extension AmuxValues.TerminalCaptureOf {
    var core: AmuxAppCore.TerminalCaptureOf {
        switch self {
        case .command(let row): .command(row: row)
        case .rows(let first, let last): .rows(first: first, last: last)
        case .screen: .screen
        }
    }
}

private extension AmuxValues.TerminalCopyOf {
    var core: AmuxAppCore.TerminalCopyOf {
        switch self {
        case .selection(let selection): .selection(selection: selection.core)
        case .output(let row): .output(row: row)
        }
    }
}

private extension AmuxValues.TerminalKeyPress {
    var core: AmuxAppCore.TerminalKeyPress {
        switch self {
        case .text(let text): .text(text: text)
        case .named(let key, let shift, let control, let alt, let command):
            .named(key: key.core, shift: shift, control: control, alt: alt, command: command)
        case .chord(let character, let shift, let control, let alt, let command):
            .chord(character: character, shift: shift, control: control, alt: alt, command: command)
        }
    }
}

private extension AmuxValues.TerminalNamedKey {
    var core: AmuxAppCore.TerminalNamedKey {
        switch self {
        case .enter: .enter
        case .backspace: .backspace
        case .tab: .tab
        case .escape: .escape
        case .up: .up
        case .down: .down
        case .left: .left
        case .right: .right
        case .home: .home
        case .end: .end
        case .pageUp: .pageUp
        case .pageDown: .pageDown
        case .delete: .delete
        case .insert: .insert
        case .f1: .f1
        case .f2: .f2
        case .f3: .f3
        case .f4: .f4
        case .f5: .f5
        case .f6: .f6
        case .f7: .f7
        case .f8: .f8
        case .f9: .f9
        case .f10: .f10
        case .f11: .f11
        case .f12: .f12
        }
    }
}
