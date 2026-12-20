import AmuxAppCore
import AmuxMirror
import AmuxTerminal
import AmuxValues
import AppKit

/// The painter's own names for what it draws, apart from the core's.
fileprivate typealias PaintedLine = AmuxValues.TerminalLine
fileprivate typealias PaintedPoint = AmuxValues.TerminalPoint
fileprivate typealias PaintedSelection = AmuxValues.TerminalSelection
fileprivate typealias CoreLine = AmuxAppCore.TerminalLine
fileprivate typealias CoreMark = AmuxAppCore.TerminalMarkView

final class TerminalGridView: NSView, @preconcurrency NSTextInputClient, SurfaceActiveAware {
    static let gutter: CGFloat = 16

    var act: @MainActor (TerminalsAct) -> Void = { _ in }
    var keys: FocusFollower<KeysTarget>? {
        didSet { if oldValue !== keys { mount() } }
    }
    var target: KeysTarget = .other
    var sends = false

    private var view: UInt64 = 0
    private var screen: TerminalScreenView?
    private var lines: [CoreLine] = []
    /// The history the core read back, by row.
    private var history: [UInt64: CoreLine] = [:]
    private var metrics = TerminalGridView.metrics(12)
    private var fontSize = TextSize.row.rawValue
    private var theme = TerminalTheme.dark
    private var dark: Bool?
    /// The size last told to the core, for the view it was told for.
    private var told: (view: UInt64, cols: Int, rows: Int)?
    /// The history row at the top while the reader is scrolled back; nil
    /// while following the screen.
    private var scrolledTo: UInt64?
    /// The history last asked for.
    private var reading: (first: UInt64, count: UInt64)?

    private var selection: PaintedSelection?
    private var anchor: PaintedPoint?
    private var dragged = false
    private var hadSelection = false
    private var hovered: TerminalLinkPlace?
    /// A double-click asked the core for the word under it, which becomes
    /// the selection once it comes.
    private var askedWord = false
    private var composing = ""
    private var wheel: CGFloat = 0
    private var isSurfaceActive = true
    private let cursorView = TerminalCursorView()
    private var cursorRectInGrid: CGRect = .zero

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        wantsLayer = true
        cursorView.drawCursor = { [weak self] cg in
            guard let self, self.screen != nil else { return }
            cg.setShouldSmoothFonts(false)
            cg.translateBy(x: -self.cursorRectInGrid.minX, y: -self.cursorRectInGrid.minY)
            var pic = self.picture(rows: self.visibleRows)
            pic.selection = self.selection
            pic.hovered = self.hovered
            pic.composing = self.composing
            TerminalPainter(
                picture: pic, metrics: self.metrics, theme: self.theme, gutter: Self.gutter,
                focused: self.isFocused, on: cg
            ).drawCursorOnly()
        }
        addSubview(cursorView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    override func makeBackingLayer() -> CALayer {
        let layer = super.makeBackingLayer()
        layer.contentsFormat = .RGBA8Uint
        return layer
    }

    nonisolated override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { isSurfaceActive }
    nonisolated override var isOpaque: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    isolated deinit {
        NotificationCenter.default.removeObserver(self)
    }

    func setSurfaceActive(_ active: Bool) {
        guard isSurfaceActive != active else { return }
        isSurfaceActive = active
        if active && window != nil {
            mount()
            updateCursorLayer()
        } else {
            keys?.unmount(target)
            cursorView.layer?.removeAllAnimations()
            cursorView.isHidden = true
        }
    }

    func show(view: UInt64, screen: TerminalScreenView?, lines: [AmuxAppCore.TerminalLine], fontSize: CGFloat, dark: Bool) {
        if self.view != view {
            self.view = view
            selection = nil
            hovered = nil
            scrolledTo = nil
            reading = nil
            self.dark = nil
            measure()
        }
        if askedWord, let held = screen?.held, held != self.screen?.held {
            askedWord = false
            if let word = held.word { selection = PaintedSelection(start: painted(word.start), end: painted(word.end)) }
        }
        self.screen = screen
        self.lines = lines
        history = Dictionary((screen?.history ?? []).map { ($0.row, $0) }, uniquingKeysWith: { $1 })
        if let top = scrolledTo, top >= scrollback { scrolledTo = nil }
        if self.fontSize != fontSize {
            self.fontSize = fontSize
            metrics = Self.metrics(fontSize)
            measure()
        }
        theme = .panel(dark: dark)
        if self.dark != dark {
            self.dark = dark
            act(.appearance(view: view, dark: dark))
        }
        needsDisplay = true
        updateCursorLayer()
    }

    static func metrics(_ size: CGFloat) -> TerminalMetrics {
        let size = TextSize(rawValue: size)
        return TerminalMetrics(
            font: Faces.mono(size) as CTFont, bold: Faces.mono(size, weight: .bold) as CTFont,
            italic: Faces.mono(size, italic: true) as CTFont,
            boldItalic: Faces.mono(size, weight: .bold, italic: true) as CTFont, leading: 1.06)
    }

    /// Offers the core a place to put the keys while the grid is in a
    /// window.
    private func mount() {
        guard window != nil, isSurfaceActive else { return }
        keys?.mount(target) { [weak self] in
            guard let self, self.isSurfaceActive, let window = self.window else { return false }
            return window.makeFirstResponder(self)
        }
    }

    // MARK: - Laying out and drawing

    override func layout() {
        super.layout()
        measure()
        updateCursorLayer()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        setAccessibilityElement(true)
        setAccessibilityRole(.textArea)
        setAccessibilityLabel("Terminal")
        NotificationCenter.default.removeObserver(self)
        for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification] {
            NotificationCenter.default.addObserver(
                self, selector: #selector(keyChanged), name: name, object: window)
        }
        if window != nil && isSurfaceActive {
            mount()
            updateCursorLayer()
        } else {
            if window == nil { isFirstResponder = false }
            keys?.unmount(target)
            cursorView.layer?.removeAllAnimations()
            cursorView.isHidden = true
        }
    }

    @objc private func keyChanged() {
        updateCursorLayer()
    }

    private var isFirstResponder = false
    private var isFocused: Bool { window?.isKeyWindow == true && isFirstResponder }

    /// A shell is made, and attached, at the size of the place it is drawn
    /// in: the core hears it for each view, and again as it changes.
    private func measure() {
        guard bounds.width > 1, bounds.height > 1 else { return }
        let now = metrics.grid(fitting: bounds.size, gutter: Self.gutter)
        if told.map({ $0.view != view || $0.cols != now.cols || $0.rows != now.rows }) ?? true {
            told = (view, now.cols, now.rows)
            act(.sized(view: view, cols: UInt32(now.cols), rows: UInt32(now.rows)))
        }
        needsDisplay = true
    }

    private var visibleRows: Int { max(1, Int((bounds.height / metrics.cell.height).rounded(.down))) }

    override func draw(_ dirtyRect: NSRect) {
        guard let cg = NSGraphicsContext.current?.cgContext else { return }
        // The system thickens type drawn on an opaque ground; the chat's
        // beside it is not.
        cg.setShouldSmoothFonts(false)
        cg.setFillColor(theme.background.cgColor)
        cg.fill(bounds)
        guard screen != nil else { return }
        var picture = picture(rows: visibleRows)
        picture.selection = selection
        picture.hovered = hovered
        picture.composing = composing
        // The cursor renders on its own `CALayer` so blinking runs on the GPU
        // without redrawing the terminal grid twice a second.
        if composing.isEmpty { picture.cursor = nil }
        TerminalPainter(
            picture: picture, metrics: metrics, theme: theme, gutter: Self.gutter, focused: isFocused, on: cg
        ).draw(bounds.size)
    }

    private func updateCursorLayer() {
        guard window != nil, isSurfaceActive, screen != nil, bounds.width > 1, bounds.height > 1 else {
            cursorView.layer?.removeAllAnimations()
            cursorView.isHidden = true
            return
        }
        var pic = picture(rows: visibleRows)
        pic.composing = composing
        guard let rect = TerminalPainter.cursorRect(picture: pic, metrics: metrics, gutter: Self.gutter) else {
            cursorView.layer?.removeAllAnimations()
            cursorView.isHidden = true
            return
        }
        cursorRectInGrid = rect
        cursorView.isHidden = false
        if cursorView.frame != rect {
            cursorView.frame = rect
        }
        cursorView.needsDisplay = true

        let shouldBlink = isFocused && screen?.cursor?.blinking == true
        if shouldBlink {
            let anim = CAKeyframeAnimation(keyPath: "opacity")
            anim.values = [1.0, 0.0]
            anim.keyTimes = [0.0, 0.5]
            anim.calculationMode = .discrete
            anim.duration = 1.1
            anim.repeatCount = .infinity
            cursorView.layer?.add(anim, forKey: "amux.cursor.blink")
        } else {
            cursorView.layer?.removeAnimation(forKey: "amux.cursor.blink")
            cursorView.layer?.opacity = 1
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
        updateCursorLayer()
    }

    // MARK: - The screen and its history

    private var scrollback: UInt64 { screen?.scrollback ?? 0 }

    /// The top while following: the screen's first row, or far enough down
    /// it to keep the cursor in a view shorter than the terminal.
    private var followTop: UInt64 {
        let shown = visibleRows
        guard lines.count > shown else { return scrollback }
        let cursor = screen?.cursor.map { Int($0.line) } ?? lines.count - 1
        return scrollback + UInt64(max(0, min(lines.count - shown, cursor - shown + 1)))
    }

    private var top: UInt64 { scrolledTo ?? followTop }

    /// The line at a row of the whole history; history the core has not
    /// read back yet is nil.
    private func line(at row: UInt64) -> CoreLine? {
        if row >= scrollback {
            let index = Int(row - scrollback)
            return index < lines.count ? lines[index] : nil
        }
        return history[row]
    }

    private func picture(rows count: Int) -> TerminalPicture {
        let top = top
        var cursor = screen?.cursor.map(painted)
        if let at = cursor {
            let row = scrollback + UInt64(at.line)
            if row >= top, row < top + UInt64(count) { cursor?.line = UInt32(row - top) } else { cursor = nil }
        }
        let shown = (0..<UInt64(count)).map { row in line(at: top + row).map(painted) ?? PaintedLine.blank }
        return TerminalPicture(lines: shown, top: top, cursor: cursor)
    }

    /// Scrolls by `rows`, up when negative; back at the screen it follows
    /// it again. History scrolled into is asked of the core.
    private func scroll(by rows: Int) {
        let newest = Int64(followTop)
        let target = max(0, min(newest, Int64(top) + Int64(rows)))
        scrolledTo = target >= newest ? nil : UInt64(target)
        if let first = scrolledTo {
            let count = UInt64(visibleRows)
            if reading.map({ $0.first != first || $0.count != count }) ?? true {
                reading = (first, count)
                act(.read(view: view, first: first, count: count))
            }
        }
        needsDisplay = true
        updateCursorLayer()
    }

    private func follow() {
        guard scrolledTo != nil else { return }
        scrolledTo = nil
        needsDisplay = true
        updateCursorLayer()
    }

    /// The command a row belongs to: its mark's row, at or above it.
    private func command(at row: UInt64) -> (row: UInt64, mark: CoreMark)? {
        var at = Int64(row)
        while at >= 0, Int64(row) - at < 4_000, let line = line(at: UInt64(at)) {
            if let mark = line.mark { return (UInt64(at), mark) }
            at -= 1
        }
        return nil
    }

    /// The link on a cell, as the core has it.
    private func coreLink(at point: PaintedPoint) -> AmuxAppCore.TerminalLink? {
        line(at: point.row)?.links.first { point.column >= $0.column && point.column < $0.column + $0.cells }
    }

    private func link(at point: PaintedPoint) -> TerminalLinkPlace? {
        coreLink(at: point).map { TerminalLinkPlace(row: point.row, link: painted($0)) }
    }

    /// The screen's line a whole-history row is on, if it is on the screen.
    private func screenLine(of row: UInt64) -> UInt32? {
        row >= scrollback ? UInt32(row - scrollback) : nil
    }

    private var lastColumn: UInt32 { max(1, screen?.cols ?? 1) - 1 }

    private var text: String {
        lines.map { $0.spans.map(\.text).joined() }.joined(separator: "\n")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    // MARK: - The keyboard

    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok {
            isFirstResponder = true
            act(.focus(view: view, focused: true))
            keys?.took(target)
            updateCursorLayer()
        }
        return ok
    }

    override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        if ok {
            isFirstResponder = false
            act(.focus(view: view, focused: false))
            keys?.lost(target)
            composing = ""
            needsDisplay = true
            updateCursorLayer()
        }
        return ok
    }

    private func press(_ press: AmuxAppCore.TerminalKeyPress) { act(.key(view: view, press: press)) }

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        guard !flags.contains(.command) else { return super.keyDown(with: event) }
        typed()
        let (shift, control, alt) = (
            flags.contains(.shift), flags.contains(.control), flags.contains(.option)
        )
        if composing.isEmpty, let key = Self.named[event.keyCode] {
            press(.named(key: key, shift: shift, control: control, alt: alt, command: false))
            return
        }
        if control, let character = event.charactersIgnoringModifiers, !character.isEmpty {
            press(.chord(character: character, shift: shift, control: true, alt: alt, command: false))
            return
        }
        // A letter held repeats, as keys do in a terminal; the system would
        // offer its accents instead.
        if event.isARepeat, composing.isEmpty, let held = event.characters, !held.isEmpty {
            press(.text(text: held))
            return
        }
        interpretKeyEvents([event])
    }

    /// Typing goes to the screen: the view follows it, the selection goes.
    private func typed() {
        selection = nil
        follow()
        needsDisplay = true
        updateCursorLayer()
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        guard window?.firstResponder === self, flags.contains(.command), !flags.contains(.control),
              !flags.contains(.option), event.charactersIgnoringModifiers == "k"
        else { return super.performKeyEquivalent(with: event) }
        clear(nil)
        return true
    }

    /// The keys a terminal names rather than types.
    private static let named: [UInt16: AmuxAppCore.TerminalNamedKey] = [
        36: .enter, 76: .enter, 48: .tab, 51: .backspace, 53: .escape, 126: .up, 125: .down, 123: .left,
        124: .right, 115: .home, 119: .end, 116: .pageUp, 121: .pageDown, 117: .delete, 114: .insert,
        122: .f1, 120: .f2, 99: .f3, 118: .f4, 96: .f5, 97: .f6, 98: .f7, 100: .f8, 101: .f9, 109: .f10,
        103: .f11, 111: .f12,
    ]

    func insertText(_ string: Any, replacementRange: NSRange) {
        composing = ""
        let text = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        if !text.isEmpty { press(.text(text: text)) }
        needsDisplay = true
        updateCursorLayer()
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        composing = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        needsDisplay = true
        updateCursorLayer()
    }

    /// What was composing stands as typed.
    func unmarkText() {
        if !composing.isEmpty { insertText(composing, replacementRange: NSRange(location: NSNotFound, length: 0)) }
    }

    func hasMarkedText() -> Bool { !composing.isEmpty }
    func markedRange() -> NSRange {
        composing.isEmpty ? NSRange(location: NSNotFound, length: 0) : NSRange(location: 0, length: composing.utf16.count)
    }
    func selectedRange() -> NSRange { NSRange(location: composing.utf16.count, length: 0) }
    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }
    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        nil
    }
    func characterIndex(for point: NSPoint) -> Int { 0 }
    /// Every key an input method hands back as a command was taken as a
    /// named key before it: nothing is left to do, or to beep at.
    override func doCommand(by selector: Selector) {}

    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let window, let cursor = screen?.cursor else { return .zero }
        let row = scrollback + UInt64(cursor.line)
        let line = row >= top ? CGFloat(row - top) : 0
        let rect = NSRect(
            x: Self.gutter + CGFloat(cursor.column) * metrics.cell.width, y: line * metrics.cell.height,
            width: metrics.cell.width, height: metrics.cell.height)
        return window.convertToScreen(convert(rect, to: nil))
    }

    // MARK: - Copy and paste

    @objc func copy(_ sender: Any?) {
        guard let selection else { return }
        act(.copy(view: view, of: .selection(selection: core(selection))))
    }

    /// Several lines pasted at a program that would run each as it comes
    /// are asked about by the core first.
    @objc func paste(_ sender: Any?) {
        guard let text = NSPasteboard.general.string(forType: .string), !text.isEmpty else { return }
        typed()
        act(.paste(view: view, text: text))
    }

    override func selectAll(_ sender: Any?) {
        selection = PaintedSelection(
            start: PaintedPoint(row: 0, column: 0),
            end: PaintedPoint(row: scrollback + UInt64(max(0, lines.count - 1)), column: lastColumn))
        needsDisplay = true
    }

    private func send(_ of: AmuxAppCore.TerminalCaptureOf) { act(.send(view: view, of: of)) }

    private func copyOutput(_ row: UInt64) { act(.copy(view: view, of: .output(row: row))) }

    private func open(_ link: AmuxAppCore.TerminalLink) { act(.openLink(view: view, link: link)) }

    // MARK: - VoiceOver

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .textArea }
    override func accessibilityLabel() -> String? { String(localized: "Terminal") }
    override func accessibilityValue() -> Any? { text }

    /// What a right-click on a command offers, for each command on the
    /// screen, the last first: its mark is only a place to click. Then the
    /// screen's links, opened as ⌘-click opens them.
    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        let marked = lines.reversed().compactMap { line in line.mark.map { (row: line.row, mark: $0) } }
        var actions: [NSAccessibilityCustomAction] = []
        for (row, mark) in marked {
            if sends {
                actions.append(
                    NSAccessibilityCustomAction(name: String(localized: "Send “\(mark.command)” to Chat")) {
                        [weak self] in
                        self?.send(.command(row: row))
                        return true
                    })
            }
            actions.append(
                NSAccessibilityCustomAction(name: String(localized: "Copy the output of “\(mark.command)”")) {
                    [weak self] in
                    self?.copyOutput(row)
                    return true
                })
        }
        var seen: Set<String> = []
        let links = lines.reversed().flatMap { $0.links.reversed() }.filter { seen.insert($0.target).inserted }
        for link in links {
            actions.append(
                NSAccessibilityCustomAction(name: String(localized: "Open “\(link.target)”")) { [weak self] in
                    self?.open(link)
                    return true
                })
        }
        return actions
    }

    @objc private func clear(_ sender: Any?) {
        press(.chord(character: "l", shift: false, control: true, alt: false, command: false))
    }

    private static func put(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    // MARK: - The pointer

    private func point(_ event: NSEvent) -> PaintedPoint {
        let at = convert(event.locationInWindow, from: nil)
        let cols = Int(screen?.cols ?? 1)
        return TerminalCells.point(
            at: at, top: top, metrics: metrics, gutter: Self.gutter, cols: max(1, cols), rows: visibleRows)
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let at = point(event)
        if event.modifierFlags.contains(.command), let link = coreLink(at: at) {
            open(link)
            return
        }
        hadSelection = selection != nil
        dragged = false
        switch event.clickCount {
        case 2:
            // What a word is on the screen is the core's to say.
            selection = nil
            askedWord = true
            act(.hold(view: view, at: core(at)))
            dragged = true
        case 3...:
            selection = PaintedSelection(
                start: PaintedPoint(row: at.row, column: 0), end: PaintedPoint(row: at.row, column: lastColumn))
            dragged = true
        default:
            selection = nil
            anchor = at
        }
        needsDisplay = true
    }

    override func mouseDragged(with event: NSEvent) {
        guard let anchor else { return }
        let location = convert(event.locationInWindow, from: nil)
        if location.y < 0 { scroll(by: -1) } else if location.y > bounds.height { scroll(by: 1) }
        let at = point(event)
        if at != anchor || dragged {
            dragged = true
            selection = PaintedSelection(start: anchor, end: at)
            needsDisplay = true
        }
    }

    override func mouseUp(with event: NSEvent) {
        defer { anchor = nil }
        guard !dragged, !hadSelection, event.clickCount == 1 else { return }
        let at = point(event)
        let x = convert(event.locationInWindow, from: nil).x
        if x < Self.gutter, let (row, mark) = command(at: at.row), row == at.row {
            commandMenu(row: row, mark: mark).popUp(
                positioning: nil, at: convert(event.locationInWindow, from: nil), in: self)
            return
        }
        if scrolledTo == nil, let line = screenLine(of: at.row) {
            act(.tap(view: view, line: line, column: at.column))
        }
    }

    /// The wheel goes to a program that takes the mouse, and to a
    /// full-screen program as arrows; otherwise it scrolls the history.
    override func scrollWheel(with event: NSEvent) {
        guard let screen else { return }
        wheel += event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : event.scrollingDeltaY * metrics.cell.height
        let rows = Int((wheel / metrics.cell.height).rounded(.towardZero))
        guard rows != 0 else { return }
        wheel -= CGFloat(rows) * metrics.cell.height
        if screen.mouse || screen.altScreen {
            let at = point(event)
            let line = screenLine(of: at.row) ?? 0
            for _ in 0..<abs(rows) { act(.wheel(view: view, up: rows > 0, line: line, column: at.column)) }
        } else {
            scroll(by: -rows)
        }
        needsDisplay = true
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect],
                owner: self))
    }

    override func mouseMoved(with event: NSEvent) { point(event, command: event.modifierFlags.contains(.command)) }
    override func mouseExited(with event: NSEvent) { hover(nil) }
    override func flagsChanged(with event: NSEvent) {
        super.flagsChanged(with: event)
        guard let window else { return }
        let location = convert(window.mouseLocationOutsideOfEventStream, from: nil)
        guard bounds.contains(location) else { return hover(nil) }
        point(event, command: event.modifierFlags.contains(.command))
    }

    /// With ⌘ down, the link under the pointer is drawn underlined and a
    /// click opens it.
    private func point(_ event: NSEvent, command: Bool) {
        hover(command ? link(at: point(event)) : nil)
    }

    private func hover(_ place: TerminalLinkPlace?) {
        (place == nil ? NSCursor.iBeam : NSCursor.pointingHand).set()
        guard hovered != place else { return }
        hovered = place
        needsDisplay = true
    }

    override func resetCursorRects() { addCursorRect(bounds, cursor: .iBeam) }

    // MARK: - Commands and menus

    private func commandMenu(row: UInt64, mark: CoreMark) -> NSMenu {
        let menu = NSMenu()
        addCommandItems(row: row, mark: mark, to: menu)
        return menu
    }

    private func addCommandItems(row: UInt64, mark: CoreMark, to menu: NSMenu) {
        menu.addItem(ActionItem("Copy Command") { Self.put(mark.command) })
        menu.addItem(ActionItem("Copy Output") { [weak self] in self?.copyOutput(row) })
        if sends {
            menu.addItem(ActionItem("Send to Chat") { [weak self] in self?.send(.command(row: row)) })
        }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let at = point(event)
        let menu = NSMenu()
        if let link = coreLink(at: at) {
            menu.addItem(ActionItem(link.kind == .url ? "Open Link" : "Open File") { [weak self] in
                self?.open(link)
            })
            menu.addItem(.separator())
        }
        if let selection {
            menu.addItem(ActionItem("Copy") { [weak self] in self?.copy(nil) })
            if sends {
                let (first, last) = selection.start.row <= selection.end.row
                    ? (selection.start.row, selection.end.row) : (selection.end.row, selection.start.row)
                menu.addItem(ActionItem("Send Selected Lines to Chat") { [weak self] in
                    self?.send(.rows(first: first, last: last))
                })
            }
            menu.addItem(.separator())
        } else if let (row, mark) = command(at: at.row), !mark.command.isEmpty {
            let title = NSMenuItem(title: mark.command, action: nil, keyEquivalent: "")
            title.isEnabled = false
            menu.addItem(title)
            addCommandItems(row: row, mark: mark, to: menu)
            menu.addItem(.separator())
        }
        menu.addItem(ActionItem("Paste") { [weak self] in self?.paste(nil) })
        if sends {
            menu.addItem(ActionItem("Send Screen to Chat") { [weak self] in self?.send(.screen) })
        }
        menu.addItem(ActionItem("Clear") { [weak self] in self?.clear(nil) })
        return menu
    }

    // MARK: - The core's values as the painter takes them

    private func painted(_ line: CoreLine) -> PaintedLine {
        PaintedLine(
            spans: line.spans, wrapped: line.wrapped,
            mark: line.mark.map {
                AmuxValues.TerminalMarkView(
                    command: $0.command, exitCode: $0.exitCode, durationMs: $0.durationMs, row: line.row)
            },
            links: line.links.map(painted))
    }

    private func painted(_ link: AmuxAppCore.TerminalLink) -> AmuxValues.TerminalLink {
        AmuxValues.TerminalLink(
            column: link.column, cells: link.cells, target: link.target, kind: link.kind == .url ? .url : .path,
            line: link.line)
    }

    private func painted(_ cursor: AmuxAppCore.TerminalCursorView) -> AmuxValues.TerminalCursorView {
        let shape: AmuxValues.TerminalCursorShape = switch cursor.shape {
        case .block: .block
        case .bar: .bar
        case .underline: .underline
        }
        return AmuxValues.TerminalCursorView(
            column: cursor.column, line: cursor.line, shape: shape, blinking: cursor.blinking)
    }

    private func painted(_ point: AmuxAppCore.TerminalPoint) -> PaintedPoint {
        PaintedPoint(row: point.row, column: point.column)
    }

    private func core(_ point: PaintedPoint) -> AmuxAppCore.TerminalPoint {
        AmuxAppCore.TerminalPoint(row: point.row, column: point.column)
    }

    private func core(_ selection: PaintedSelection) -> AmuxAppCore.TerminalSelection {
        AmuxAppCore.TerminalSelection(start: core(selection.start), end: core(selection.end))
    }
}

extension TerminalGridView: NSMenuItemValidation {
    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(copy(_:)): selection != nil
        case #selector(paste(_:)): NSPasteboard.general.string(forType: .string) != nil
        default: true
        }
    }
}

extension TerminalTheme {
    /// The theme on the window's panel, which in light is a shade off white.
    static func panel(dark: Bool) -> TerminalTheme {
        var theme = appearance(dark: dark)
        if !dark { theme.background = TerminalColour(hex: 0xFCFCFC) }
        return theme
    }
}

/// Overlay view rendering only the terminal cursor cell on its own 8-bit layer
/// so cursor blinking runs purely on the GPU via `CAKeyframeAnimation`.
@MainActor
private final class TerminalCursorView: NSView {
    var drawCursor: (@MainActor (CGContext) -> Void)?

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        wantsLayer = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    nonisolated override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func makeBackingLayer() -> CALayer {
        let layer = super.makeBackingLayer()
        layer.contentsFormat = .RGBA8Uint
        return layer
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let cg = NSGraphicsContext.current?.cgContext else { return }
        drawCursor?(cg)
    }
}
