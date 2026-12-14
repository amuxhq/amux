import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// A row of a list of files: a folder, a file, a definition in one, a line
/// found, or the words over a group of them.
struct DrawnRow: Equatable, Identifiable {
    enum Shape: Equatable {
        /// The name of what is under it.
        case heading
        case row
        /// A definition in the file above it.
        case definition
        /// A name with where it is under it.
        case found
        /// A file lines were found in, over them: its name, where it is and
        /// how many.
        case group
        /// A line of text with its number.
        case text
        /// Words about the list itself: nothing found, why a folder can't
        /// be read.
        case note
    }

    var id: String
    var shape = Shape.row
    var depth = 0
    /// Whether it is open, for a row that opens; nil for one that does not.
    var open: Bool?
    var icon: AmuxIcon?
    /// A word before the name: what kind of definition it is.
    var word = ""
    var name: [FoundRun] = []
    var place: [FoundRun] = []
    /// A line's number.
    var number: String?
    var changed: LinesChanged?
    var comments: UInt32 = 0
    /// Something under it changed.
    var dot = false
    /// Read, and so done with.
    var ticked = false
    var quiet = false
    var struck = false
    /// The one being read.
    var strong = false
    var busy = false
    /// What a button at its end does, shown under the pointer.
    var act: String?
    /// Where pressing it goes, when that is not what its id names.
    var target: String?
    /// What it is, in words: its tooltip, and what VoiceOver says.
    var said = ""

    var height: CGFloat {
        switch shape {
        case .heading: 28
        case .row, .group: 26
        case .found: 42
        case .text, .definition: 24
        case .note: 28
        }
    }

    /// Whether the arrow keys stop at it.
    var stops: Bool { shape != .heading && shape != .note }

    static func heading(_ words: String, id: String? = nil) -> DrawnRow {
        DrawnRow(id: id ?? "h/\(words)", shape: .heading, name: [FoundRun(text: words, lit: false)], said: words)
    }

    static func note(_ words: String, id: String? = nil, depth: Int = 0, busy: Bool = false) -> DrawnRow {
        DrawnRow(
            id: id ?? "n/\(words)", shape: .note, depth: depth, name: [FoundRun(text: words, lit: false)], busy: busy,
            said: words)
    }
}

/// What a list of rows does when one is used.
struct DrawnListActions {
    /// Pressed, with ⌘ held or not.
    var press: @MainActor (DrawnRow, _ aside: Bool) -> Void = { _, _ in }
    /// Its arrow pressed, or the arrow keys on it. Without one, pressing the
    /// row does it.
    var twist: (@MainActor (DrawnRow) -> Void)?
    /// The button at its end.
    var act: @MainActor (DrawnRow) -> Void = { _ in }
    var menu: @MainActor (DrawnRow) -> NSMenu? = { _ in nil }
    var escape: @MainActor () -> Void = {}
}

/// A list of drawn rows that scrolls, for a repository's folders, a
/// review's files and what a search found: thousands of rows, each drawn
/// only while it shows.
struct DrawnList: NSViewRepresentable {
    let rows: [DrawnRow]
    /// The row for what is open beside the list.
    var lit: String?
    /// The row the keyboard is on.
    var cursor: String?
    var ground: NSColor = Palette.nsContent
    var label = FilesWords.files
    let actions: DrawnListActions

    func makeNSView(context: Context) -> DrawnListView { DrawnListView() }

    func updateNSView(_ view: DrawnListView, context: Context) {
        view.show(rows, lit: lit, cursor: cursor, ground: ground, label: label, actions: actions)
    }

    /// It fills the room it is given. Asked of the view, that is worked out
    /// from every row it shows, each time the rows change.
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: DrawnListView, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions(by: .zero)
    }

    /// How tall the rows are together, for a list no taller than it needs.
    static func height(_ rows: [DrawnRow]) -> CGFloat { rows.reduce(DrawnListView.padding * 2) { $0 + $1.height } }
}

/// The row the arrow keys reach `by` rows from `from`, over the ones they
/// don't stop at.
extension [DrawnRow] {
    func step(from: String?, by: Int) -> String? {
        let stops = filter(\.stops)
        guard !stops.isEmpty else { return nil }
        guard let at = stops.firstIndex(where: { $0.id == from }) else { return by > 0 ? stops.first?.id : stops.last?.id }
        return stops[Swift.min(Swift.max(at + by, 0), stops.count - 1)].id
    }
}

/// The field over a list, which narrows it or searches from it. The arrows
/// move through the list under it and Return takes the row they are on, so
/// a file is found and opened without leaving the keys.
struct FindField: View {
    let prompt: String
    var hint = ""
    @Binding var text: String
    /// Whether it has the keyboard; the ones asking for it set this.
    @Binding var focus: Bool
    var move: @MainActor (Int) -> Void = { _ in }
    /// Return, with ⌘ held or not.
    var enter: @MainActor (_ aside: Bool) -> Void = { _ in }
    var escape: @MainActor () -> Void = {}
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 8) {
            Icon(.search, size: 14).foregroundStyle(Palette.textTertiary)
            TextField(prompt, text: $text)
                .textFieldStyle(.plain)
                .focused($focused)
                .onKeyPress(.downArrow) { move(1); return .handled }
                .onKeyPress(.upArrow) { move(-1); return .handled }
                .onKeyPress(keys: [.return], phases: .down) { press in
                    enter(press.modifiers.contains(.command))
                    return .handled
                }
                .onKeyPress(.escape) { escape(); return .handled }
            if !text.isEmpty {
                Button {
                    text = ""
                    focused = true
                } label: {
                    Icon(.x, size: 12, optical: false).foregroundStyle(Palette.textSecondary).frame(width: 18, height: 18)
                }
                .buttonStyle(HoverButtonStyle(radius: Radius.tag))
                .help("Clear")
                .accessibilityLabel("Clear")
            } else if !hint.isEmpty {
                Text(hint).font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
            }
        }
        .font(.ui(.body))
        .padding(.horizontal, 10)
        .frame(height: 30)
        .background(RoundedRectangle(cornerRadius: Radius.control, style: .continuous).fill(Palette.hover))
        .onAppear { if focus { focused = true } }
        .onChange(of: focus) { if focus != focused { focused = focus } }
        .onChange(of: focused) { if focus != focused { focus = focused } }
    }
}

@MainActor
final class DrawnListView: NSScrollView, NSTableViewDataSource, NSTableViewDelegate {
    static let padding: CGFloat = 6

    private let table = DrawnTable(frame: .zero)
    private(set) var rows: [DrawnRow] = []
    private var lit: String?
    private var cursor: String?
    /// The row the arrow keys are on while the list has the keyboard.
    private var own: String?
    /// The row last pressed, which the arrow keys go on from.
    private var pressed: String?
    private var hovered: Int?
    private var actions = DrawnListActions()

    init() {
        super.init(frame: .zero)
        hasVerticalScroller = true
        autohidesScrollers = true
        scrollerStyle = .overlay
        automaticallyAdjustsContentInsets = false
        contentInsets = NSEdgeInsets(top: Self.padding, left: 0, bottom: Self.padding, right: 0)
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("row"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.headerView = nil
        table.style = .plain
        table.intercellSpacing = .zero
        table.selectionHighlightStyle = .none
        table.dataSource = self
        table.delegate = self
        table.hover = { [weak self] in self?.hover($0) }
        table.press = { [weak self] row, x, aside in self?.press(row, x: x, aside: aside) }
        table.key = { [weak self] in self?.key($0) ?? false }
        table.left = { [weak self] in self?.letGo() }
        table.contextMenu = { [weak self] in
            guard let self, rows.indices.contains($0) else { return nil }
            return actions.menu(rows[$0])
        }
        documentView = table
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    func show(
        _ next: [DrawnRow], lit: String?, cursor: String?, ground: NSColor, label: String, actions: DrawnListActions
    ) {
        self.actions = actions
        if backgroundColor != ground {
            backgroundColor = ground
            contentView.backgroundColor = ground
            table.backgroundColor = ground
        }
        table.setAccessibilityLabel(label)
        if let cursor, self.cursor != cursor { letGo() }
        let before = rows
        // The same array again is known for it without looking through it.
        let same = before == next
        let stays = same || before.count == next.count && zip(before, next).allSatisfy { $0.id == $1.id && $0.height == $1.height }
        rows = next
        let moved = self.lit != lit ? lit : self.cursor != cursor ? cursor : nil
        let old = [self.lit, self.cursor]
        self.lit = lit
        self.cursor = cursor
        if stays {
            let marked = [lit, cursor] + old
            for index in next.indices where !same && next[index] != before[index] || marked.contains(next[index].id) {
                refresh(index)
            }
        } else {
            // What is at the top stays there as folders open above it.
            let top = documentVisibleRect.minY
            let held = table.row(at: NSPoint(x: 1, y: top + 1))
            let anchor = before.indices.contains(held) ? (before[held].id, top - table.rect(ofRow: held).minY) : nil
            hovered = nil
            change(from: before)
            if let anchor, let at = next.firstIndex(where: { $0.id == anchor.0 }), top > 0 {
                contentView.scroll(to: NSPoint(x: 0, y: table.rect(ofRow: at).minY + anchor.1))
                reflectScrolledClipView(contentView)
            }
        }
        if let moved { reveal(moved) }
    }

    /// Takes out the rows that went and puts in the ones that came, so a
    /// folder opening leaves the rest as they are; a list about something
    /// else is made anew.
    private func change(from before: [DrawnRow]) {
        let same = { (a: DrawnRow, b: DrawnRow) in a.id == b.id && a.height == b.height }
        let head = zip(before, rows).prefix { same($0, $1) }.count
        let tail = zip(before.dropFirst(head).reversed(), rows.dropFirst(head).reversed()).prefix { same($0, $1) }.count
        let went = before[head..<before.count - tail], came = rows[head..<rows.count - tail]
        let heights = Dictionary(went.map { ($0.id, $0.height) }) { $1 }
        // Finding what two long lists share takes longer than drawing one.
        guard went.count + came.count < 1_000, came.allSatisfy({ heights[$0.id] ?? $0.height == $0.height }) else {
            return table.reloadData()
        }
        let difference = came.map(\.id).difference(from: went.map(\.id))
        table.beginUpdates()
        table.removeRows(at: IndexSet(difference.removals.map { head + Self.offset($0) }), withAnimation: [])
        table.insertRows(at: IndexSet(difference.insertions.map { head + Self.offset($0) }), withAnimation: [])
        table.endUpdates()
        let shown = table.rows(in: table.visibleRect)
        for index in shown.location..<shown.location + shown.length { refresh(index) }
    }

    private static func offset(_ change: CollectionDifference<String>.Change) -> Int {
        switch change {
        case .insert(let offset, _, _), .remove(let offset, _, _): offset
        }
    }

    /// Brings a row into view, by no more than it must. Asked to scroll, the
    /// list shows its scroll bar and fades it out again, each time, though
    /// nobody is scrolling it.
    func reveal(_ id: String) {
        guard let at = rows.firstIndex(where: { $0.id == id }) else { return }
        let rect = table.rect(ofRow: at).insetBy(dx: 0, dy: -Self.padding), shown = contentView.bounds
        guard shown.height > 0, rect.minY < shown.minY || rect.maxY > shown.maxY else { return }
        contentView.setBoundsOrigin(NSPoint(x: 0, y: rect.minY < shown.minY ? rect.minY : rect.maxY - shown.height))
        reflectScrolledClipView(contentView)
    }

    private func refresh(_ index: Int) {
        guard rows.indices.contains(index),
            let cell = table.view(atColumn: 0, row: index, makeIfNecessary: false) as? DrawnRowView
        else { return }
        configure(cell, index)
    }

    private func configure(_ cell: DrawnRowView, _ index: Int) {
        let row = rows[index]
        cell.show(
            row, lit: row.id == lit, cursor: row.id == (own ?? cursor), hovered: index == hovered,
            press: { [weak self] in self?.actions.press(row, false) },
            act: { [weak self] in self?.actions.act(row) },
            twist: actions.twist.map { twist in { twist(row) } })
    }

    /// The keyboard goes on elsewhere.
    private func letGo() {
        pressed = nil
        guard let old = own else { return }
        own = nil
        if let at = rows.firstIndex(where: { $0.id == old }) { refresh(at) }
    }

    private func hover(_ index: Int?) {
        let next = index.flatMap { rows.indices.contains($0) && rows[$0].stops ? $0 : nil }
        guard next != hovered else { return }
        let old = hovered
        hovered = next
        if let old { refresh(old) }
        if let next { refresh(next) }
    }

    private func press(_ index: Int, x: CGFloat, aside: Bool) {
        guard rows.indices.contains(index) else { return }
        let row = rows[index]
        guard row.stops || row.shape == .note else { return }
        letGo()
        pressed = row.id
        if row.act != nil, let cell = table.view(atColumn: 0, row: index, makeIfNecessary: false) as? DrawnRowView,
            cell.actFrame.map({ x >= $0.minX }) == true
        {
            actions.act(row)
        } else if row.open != nil, let twist = actions.twist, x < DrawnRowView.twistEnd(row) {
            twist(row)
        } else {
            actions.press(row, aside)
        }
    }

    /// The keys while the list itself has them, after a press in it.
    private func key(_ event: NSEvent) -> Bool {
        let at = own ?? pressed ?? lit
        func on(_ id: String?) {
            let old = rows.firstIndex { $0.id == own }
            own = id
            if let old { refresh(old) }
            if let id, let now = rows.firstIndex(where: { $0.id == id }) {
                refresh(now)
                reveal(id)
            }
        }
        let row = rows.first { $0.id == at }
        switch event.keyCode {
        case 125: on(rows.step(from: at, by: 1))
        case 126: on(rows.step(from: at, by: -1))
        case 124: if let row, row.open == false { (actions.twist ?? { self.actions.press($0, false) })(row) }
        case 123:
            guard let row else { return true }
            if row.open == true {
                (actions.twist ?? { self.actions.press($0, false) })(row)
            } else if let at = rows.firstIndex(where: { $0.id == row.id }) {
                on(rows[..<at].last { $0.depth < row.depth && $0.open != nil }?.id ?? row.id)
            }
        case 36, 76: if let row { actions.press(row, event.modifierFlags.contains(.command)) }
        case 53: actions.escape()
        default: return false
        }
        return true
    }

    // MARK: The table

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }
    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat { rows[row].height }
    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let id = NSUserInterfaceItemIdentifier("drawn")
        let cell = tableView.makeView(withIdentifier: id, owner: self) as? DrawnRowView ?? DrawnRowView()
        cell.identifier = id
        configure(cell, row)
        return cell
    }
}

private final class DrawnTable: NSTableView {
    var hover: (Int?) -> Void = { _ in }
    var press: (Int, CGFloat, Bool) -> Void = { _, _, _ in }
    var key: (NSEvent) -> Bool = { _ in false }
    var contextMenu: (Int) -> NSMenu? = { _ in nil }
    /// Something else has the keyboard.
    var left: () -> Void = {}
    private var tracking: NSTrackingArea?

    override func resignFirstResponder() -> Bool {
        left()
        return super.resignFirstResponder()
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { super.hitTest(point) == nil ? nil : self }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(
            rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self)
        addTrackingArea(area)
        tracking = area
    }

    private func at(_ event: NSEvent) -> (row: Int, x: CGFloat)? {
        let point = convert(event.locationInWindow, from: nil)
        let row = row(at: point)
        return row < 0 ? nil : (row, point.x)
    }

    override func mouseMoved(with event: NSEvent) { hover(at(event)?.row) }
    override func mouseExited(with event: NSEvent) { hover(nil) }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        guard let at = at(event) else { return }
        press(at.row, at.x, event.modifierFlags.contains(.command))
    }

    override func keyDown(with event: NSEvent) {
        if !key(event) { super.keyDown(with: event) }
    }

    override func menu(for event: NSEvent) -> NSMenu? { at(event).flatMap { contextMenu($0.row) } }
}

/// One row, drawn whole.
private final class DrawnRowView: NSView {
    private var row = DrawnRow(id: "")
    private var lit = false
    private var cursor = false
    private var hovered = false
    private var press: () -> Void = {}
    /// Where the button at its end was drawn.
    private(set) var actFrame: CGRect?
    /// Made for a row that waits on something, which few do.
    private var spinner: NSProgressIndicator?

    private static let step: CGFloat = 14
    private static let start: CGFloat = 14

    static func twistEnd(_ row: DrawnRow) -> CGFloat { start + CGFloat(row.depth) * step + 18 }

    override var isFlipped: Bool { true }

    func show(
        _ row: DrawnRow, lit: Bool, cursor: Bool, hovered: Bool, press: @escaping () -> Void,
        act: @escaping () -> Void, twist: (() -> Void)?
    ) {
        self.press = press
        var offered: [NSAccessibilityCustomAction] = []
        if let name = row.act { offered.append(NSAccessibilityCustomAction(name: name) { act(); return true }) }
        if let open = row.open, let twist {
            let name = open ? String(localized: "Fold") : String(localized: "Open")
            offered.append(NSAccessibilityCustomAction(name: name) { twist(); return true })
        }
        setAccessibilityCustomActions(offered)
        guard self.row != row || self.lit != lit || self.cursor != cursor || self.hovered != hovered else { return }
        if row.busy, spinner == nil {
            let spinner = NSProgressIndicator()
            spinner.style = .spinning
            spinner.controlSize = .mini
            spinner.startAnimation(nil)
            addSubview(spinner)
            self.spinner = spinner
        } else if !row.busy, let spinner {
            spinner.removeFromSuperview()
            self.spinner = nil
        }
        if row.busy { needsLayout = true }
        self.row = row
        self.lit = lit
        self.cursor = cursor
        self.hovered = hovered
        toolTip = row.stops ? row.said : nil
        needsDisplay = true
        setAccessibilityElement(true)
        setAccessibilityRole(row.stops ? .button : .staticText)
        setAccessibilityLabel(row.said)
        setAccessibilityValue(
            [lit ? "selected" : nil, row.open.map { $0 ? "open" : "closed" }, row.ticked ? "read" : nil]
                .compactMap { $0 }.joined(separator: ", "))
    }

    override func accessibilityPerformPress() -> Bool {
        press()
        return true
    }

    override func layout() {
        super.layout()
        spinner?.frame = CGRect(x: Self.start + CGFloat(row.depth) * Self.step, y: (bounds.height - 12) / 2, width: 12, height: 12)
    }

    // MARK: Drawing

    override func draw(_ dirty: NSRect) {
        actFrame = nil
        if row.stops, lit || hovered || cursor {
            (lit || cursor ? Palette.nsChip : Palette.nsHover).setFill()
            NSBezierPath(
                roundedRect: bounds.insetBy(dx: 8, dy: 1), xRadius: Radius.tag, yRadius: Radius.tag
            ).fill()
        }
        switch row.shape {
        case .heading:
            let words = Self.set(row.name, .ui(.caption, .medium), Palette.nsTextTertiary, cut: .byTruncatingHead)
            var width = bounds.width - Self.start * 2
            if let number = row.number {
                let count = Self.set([FoundRun(text: number, lit: false)], .ui(.caption, digits: true), Palette.nsTextTertiary)
                let wide = ceil(count.size().width)
                width -= wide + 8
                Self.draw(count, in: CGRect(x: Self.start + width + 8, y: 8, width: wide, height: bounds.height - 8))
            }
            Self.draw(words, in: CGRect(x: Self.start, y: 8, width: width, height: bounds.height - 8))
        case .note:
            let x = Self.start + CGFloat(row.depth) * Self.step + (row.busy ? 20 : row.depth > 0 ? 20 : 0)
            Self.draw(
                Self.set(row.name, .ui(.meta), Palette.nsTextTertiary),
                in: CGRect(x: x, y: 0, width: bounds.width - x - Self.start, height: bounds.height))
        case .found: drawFound()
        case .group: drawGroup()
        case .text: drawText()
        case .row, .definition: drawRow()
        }
    }

    private func drawRow() {
        var x = Self.start + CGFloat(row.depth) * Self.step
        if let open = row.open {
            icon(open ? .chevronDown : .chevronRight, 11, x: x, Palette.nsTextTertiary)
        }
        x += row.shape == .definition ? 18 : 17
        if let symbol = row.icon {
            icon(symbol, 14, x: x, Palette.nsTextTertiary)
            x += 20
        }
        let right = ends()
        if !row.word.isEmpty {
            let word = Self.set([FoundRun(text: row.word, lit: false)], .ui(.meta), Palette.nsTextTertiary)
            let width = ceil(word.size().width)
            Self.draw(word, in: CGRect(x: x, y: 0, width: width, height: bounds.height))
            x += width + 5
        }
        let ink = row.quiet || row.struck && !lit ? Palette.nsTextTertiary
            : row.shape == .definition && !row.strong ? Palette.nsTextSecondary : Palette.nsText
        Self.draw(
            Self.set(
                row.name, .ui(row.shape == .definition ? .meta : .body, row.strong ? .medium : .regular), ink, struck: row.struck, cut: .byTruncatingMiddle),
            in: CGRect(x: x, y: 0, width: max(0, right - x), height: bounds.height))
    }

    private func drawFound() {
        if let symbol = row.icon { icon(symbol, 14, x: Self.start, Palette.nsTextTertiary) }
        let x = Self.start + (row.icon == nil ? 0 : 22)
        let width = max(0, ends() - x)
        // At the top there is nowhere to name under it.
        let placed = row.place.contains { !$0.text.isEmpty }
        var name = row.name
        if !row.word.isEmpty { name.insert(FoundRun(text: row.word + " ", lit: false), at: 0) }
        Self.draw(
            Self.set(name, .ui(.body), Palette.nsText, struck: row.struck, cut: .byTruncatingMiddle),
            in: CGRect(x: x, y: placed ? 5 : 0, width: width, height: placed ? 17 : bounds.height))
        guard placed else { return }
        Self.draw(
            Self.set(row.place, .ui(.caption), Palette.nsTextTertiary, cut: .byTruncatingMiddle),
            in: CGRect(x: x, y: 21, width: width, height: 15))
    }

    private func drawGroup() {
        var right = bounds.width - Self.start
        if let number = row.number {
            let words = Self.set([FoundRun(text: number, lit: false)], .ui(.caption, digits: true), Palette.nsTextTertiary)
            let width = ceil(words.size().width)
            Self.draw(words, in: CGRect(x: right - width, y: 0, width: width, height: bounds.height))
            right -= width + 8
        }
        let name = Self.set(row.name, .ui(.body), Palette.nsText, cut: .byTruncatingMiddle)
        let width = min(ceil(name.size().width), right - Self.start)
        Self.draw(name, in: CGRect(x: Self.start, y: 0, width: width, height: bounds.height))
        let x = Self.start + width + 7
        Self.draw(
            Self.set(row.place, .ui(.caption), Palette.nsTextTertiary, cut: .byTruncatingHead),
            in: CGRect(x: x, y: 1, width: max(0, right - x), height: bounds.height - 1))
    }

    private func drawText() {
        var x = Self.start
        if let number = row.number {
            let words = Self.set([FoundRun(text: number, lit: false)], .mono, Palette.nsTextTertiary)
            let width = ceil(words.size().width)
            Self.draw(words, in: CGRect(x: x + max(0, 30 - width), y: 0, width: width, height: bounds.height))
            x += max(30, width) + 10
        }
        Self.draw(
            Self.set(row.name, .mono, Palette.nsTextSecondary),
            in: CGRect(x: x, y: 0, width: max(0, bounds.width - x - Self.start), height: bounds.height))
    }

    /// What stands at the row's end, from the right; answers where the name
    /// must stop.
    private func ends() -> CGFloat {
        var right = bounds.width - Self.start
        if hovered || cursor, let act = row.act {
            let words = Self.set([FoundRun(text: act, lit: false)], .ui(.caption, .medium), Palette.nsText)
            let width = ceil(words.size().width) + 16
            let frame = CGRect(x: right - width + 2, y: (bounds.height - 20) / 2, width: width, height: 20)
            Palette.nsCard.setFill()
            let shape = NSBezierPath(roundedRect: frame, xRadius: 5, yRadius: 5)
            shape.fill()
            Palette.nsRule.setStroke()
            shape.lineWidth = 0.5
            shape.stroke()
            Self.draw(words, in: frame.insetBy(dx: 8, dy: 0))
            actFrame = frame
            return frame.minX - 8
        }
        if row.ticked {
            icon(.check, 13, x: right - 13, Palette.nsTextTertiary)
            right -= 19
        } else if let changed = row.changed {
            let digits = Face.ui(.caption, digits: true)
            for (sign, count, ink) in [
                ("\u{2212}", changed.removed, Palette.nsRemoved), ("+", changed.added, Palette.nsAdded),
            ] where count > 0 {
                let words = Self.set([FoundRun(text: "\(sign)\(count)", lit: false)], digits, ink)
                let width = ceil(words.size().width)
                right -= width
                Self.draw(words, in: CGRect(x: right, y: 0, width: width, height: bounds.height))
                right -= 5
            }
        }
        if row.dot {
            Palette.nsTextTertiary.setFill()
            NSBezierPath(ovalIn: CGRect(x: right - 6, y: (bounds.height - 5) / 2, width: 5, height: 5)).fill()
            right -= 12
        }
        if row.comments > 0 {
            let words = Self.set(
                [FoundRun(text: "\(row.comments)", lit: false)], .ui(.caption, digits: true), Palette.nsAccent)
            let width = ceil(words.size().width)
            right -= width
            Self.draw(words, in: CGRect(x: right, y: 0, width: width, height: bounds.height))
            right -= 15
            icon(.messageSquareText, 12, x: right, Palette.nsAccent)
            right -= 3
        }
        return right - 4
    }

    private func icon(_ icon: AmuxIcon, _ side: CGFloat, x: CGFloat, _ ink: NSColor) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.saveGState()
        context.translateBy(x: x, y: (bounds.height - side) / 2)
        icon.draw(in: context, side: side, ink: ink.cgColor)
        context.restoreGState()
    }

    private enum Face {
        case ui(TextSize, NSFont.Weight = .regular, digits: Bool = false)
        case mono

        func font(lit: Bool) -> NSFont {
            switch self {
            case .ui(let size, let weight, let digits): Faces.ui(size, weight: lit ? .semibold : weight, digits: digits)
            case .mono: Faces.mono(.small, weight: lit ? .semibold : .regular)
            }
        }
    }

    private static func set(
        _ runs: [FoundRun], _ face: Face, _ ink: NSColor, struck: Bool = false, cut: NSLineBreakMode = .byTruncatingTail
    ) -> NSAttributedString {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = cut
        let out = NSMutableAttributedString()
        for run in runs {
            var attributes: [NSAttributedString.Key: Any] = [
                .font: face.font(lit: run.lit),
                .foregroundColor: run.lit ? Palette.nsAccent : ink, .paragraphStyle: style,
            ]
            if struck { attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            out.append(NSAttributedString(string: run.text, attributes: attributes))
        }
        return out
    }

    private static func draw(_ words: NSAttributedString, in rect: CGRect) {
        let height = ceil(words.size().height)
        words.draw(
            with: CGRect(x: rect.minX, y: rect.minY + floor((rect.height - height) / 2), width: rect.width, height: height),
            options: .usesLineFragmentOrigin)
    }
}
