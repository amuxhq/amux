import AmuxTerminal
import AmuxValues
import AppKit
import SwiftUI

/// The terminal's grid in the Mac's tool window: an AppKit view, because
/// the keyboard, input methods, the pointer and the scroll wheel all come
/// to a terminal as AppKit gives them. It draws what the shared painter
/// draws and says nothing of its own.
struct TerminalGrid: NSViewRepresentable {
    let surface: any TerminalSurface
    /// What is drawn; nil while the terminal opens.
    let screen: TerminalScreen?
    /// The screen's revision, read by the parent so a moved screen redraws.
    let revision: Int
    let fontSize: CGFloat
    let dark: Bool
    /// Takes the keyboard once it shows.
    let focus: Bool
    let focused: () -> Void
    /// The grid's size, when first laid out and each time it changes.
    let sized: (Int, Int) -> Void
    /// ⌘T: another terminal.
    let another: () -> Void
    let zoom: (TerminalZoom.Step) -> Void
    let openLink: (TerminalLink) -> Void

    func makeNSView(context: Context) -> TerminalGridView {
        let view = TerminalGridView()
        update(view)
        return view
    }

    func updateNSView(_ view: TerminalGridView, context: Context) {
        update(view)
    }

    private func update(_ view: TerminalGridView) {
        view.surface = surface
        view.sized = sized
        view.another = another
        view.zoom = zoom
        view.openLink = openLink
        view.tookFocus = focused
        view.show(screen: screen, fontSize: fontSize, dark: dark, focus: focus)
    }
}

final class TerminalGridView: NSView, @preconcurrency NSTextInputClient {
    static let gutter: CGFloat = 16

    var surface: (any TerminalSurface)?
    var sized: (Int, Int) -> Void = { _, _ in }
    var another: () -> Void = {}
    var zoom: (TerminalZoom.Step) -> Void = { _ in }
    var openLink: (TerminalLink) -> Void = { _ in }
    var tookFocus: () -> Void = {}

    private var screen: TerminalScreen?
    private var metrics = TerminalGridView.metrics(12)
    private var fontSize = TextSize.row.rawValue
    private var theme = TerminalTheme.dark
    private var grid: (cols: Int, rows: Int)?
    private var wantsFocus = false

    private var selection: TerminalSelection?
    private var anchor: TerminalPoint?
    private var dragged = false
    private var hadSelection = false
    private var hovered: TerminalLinkPlace?
    private var composing = ""
    private var wheel: CGFloat = 0
    private var blinkShown = true
    private var blink: Timer?

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }
    override var isOpaque: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    func show(screen: TerminalScreen?, fontSize: CGFloat, dark: Bool, focus: Bool) {
        if self.screen !== screen {
            selection = nil
            hovered = nil
            self.screen = screen
        }
        if self.fontSize != fontSize {
            self.fontSize = fontSize
            metrics = Self.metrics(fontSize)
            measure()
        }
        screen?.shown = visibleRows
        theme = .panel(dark: dark)
        if focus, !wantsFocus {
            wantsFocus = true
            takeFocus()
        } else if !focus {
            wantsFocus = false
        }
        needsDisplay = true
        setAccessibilityValue(screen?.lines.map { $0.spans.map(\.text).joined() }.joined(separator: "\n"))
    }

    static func metrics(_ size: CGFloat) -> TerminalMetrics {
        let size = TextSize(rawValue: size)
        return TerminalMetrics(
            font: Faces.mono(size) as CTFont, bold: Faces.mono(size, weight: .bold) as CTFont,
            italic: Faces.mono(size, italic: true) as CTFont,
            boldItalic: Faces.mono(size, weight: .bold, italic: true) as CTFont, leading: 1.06)
    }

    private func takeFocus() {
        guard wantsFocus, let window else { return }
        if window.makeFirstResponder(self) { tookFocus() }
    }

    // MARK: - Laying out and drawing

    override func layout() {
        super.layout()
        measure()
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
        blink?.invalidate()
        blink = nil
        if window != nil {
            blink = Timer.scheduledTimer(withTimeInterval: 0.55, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.blinked() }
            }
            takeFocus()
        }
    }

    private func blinked() {
        guard isFocused, screen?.header?.cursor?.blinking == true else {
            if !blinkShown { blinkShown = true; needsDisplay = true }
            return
        }
        blinkShown.toggle()
        needsDisplay = true
    }

    @objc private func keyChanged() {
        blinkShown = true
        needsDisplay = true
    }

    private var isFocused: Bool { window?.isKeyWindow == true && window?.firstResponder === self }

    private func measure() {
        guard bounds.width > 1, bounds.height > 1 else { return }
        let now = metrics.grid(fitting: bounds.size, gutter: Self.gutter)
        screen?.shown = visibleRows
        if grid == nil || grid! != now {
            grid = now
            sized(now.cols, now.rows)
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
        guard let screen else { return }
        var picture = TerminalPicture(screen, rows: visibleRows)
        picture.selection = selection
        picture.hovered = hovered
        picture.composing = composing
        if !blinkShown { picture.cursor = nil }
        TerminalPainter(
            picture: picture, metrics: metrics, theme: theme, gutter: Self.gutter, focused: isFocused, on: cg
        ).draw(bounds.size)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }

    // MARK: - The keyboard

    override func becomeFirstResponder() -> Bool {
        surface?.focusTerminal(true)
        blinkShown = true
        needsDisplay = true
        return super.becomeFirstResponder()
    }

    override func resignFirstResponder() -> Bool {
        surface?.focusTerminal(false)
        composing = ""
        needsDisplay = true
        return super.resignFirstResponder()
    }

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        guard !flags.contains(.command) else { return super.keyDown(with: event) }
        typed()
        let (shift, control, alt) = (
            flags.contains(.shift), flags.contains(.control), flags.contains(.option)
        )
        if composing.isEmpty, let key = Self.named[event.keyCode] {
            surface?.pressTerminal(.named(key: key, shift: shift, control: control, alt: alt, command: false))
            return
        }
        if control, let character = event.charactersIgnoringModifiers, !character.isEmpty {
            surface?.pressTerminal(
                .chord(character: character, shift: shift, control: true, alt: alt, command: false))
            return
        }
        // A letter held repeats, as keys do in a terminal; the system would
        // offer its accents instead.
        if event.isARepeat, composing.isEmpty, let held = event.characters, !held.isEmpty {
            surface?.pressTerminal(.text(text: held))
            return
        }
        interpretKeyEvents([event])
    }

    /// Typing goes to the screen: the view follows it, the selection goes.
    private func typed() {
        blinkShown = true
        selection = nil
        screen?.follow()
        needsDisplay = true
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        guard window?.firstResponder === self, flags.contains(.command), !flags.contains(.control),
              !flags.contains(.option)
        else { return super.performKeyEquivalent(with: event) }
        switch event.charactersIgnoringModifiers {
        case "+", "=": zoom(.larger)
        case "-", "_": zoom(.smaller)
        case "0": zoom(.reset)
        case "k": clear(nil)
        case "t": another()
        default: return super.performKeyEquivalent(with: event)
        }
        return true
    }

    /// The keys a terminal names rather than types.
    private static let named: [UInt16: TerminalNamedKey] = [
        36: .enter, 76: .enter, 48: .tab, 51: .backspace, 53: .escape, 126: .up, 125: .down, 123: .left,
        124: .right, 115: .home, 119: .end, 116: .pageUp, 121: .pageDown, 117: .delete, 114: .insert,
        122: .f1, 120: .f2, 99: .f3, 118: .f4, 96: .f5, 97: .f6, 98: .f7, 100: .f8, 101: .f9, 109: .f10,
        103: .f11, 111: .f12,
    ]

    func insertText(_ string: Any, replacementRange: NSRange) {
        composing = ""
        let text = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        if !text.isEmpty { surface?.pressTerminal(.text(text: text)) }
        needsDisplay = true
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        composing = (string as? NSAttributedString)?.string ?? string as? String ?? ""
        needsDisplay = true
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
        guard let window, let screen, let cursor = screen.header?.cursor else { return .zero }
        let row = screen.scrollback + UInt64(cursor.line)
        let line = row >= screen.top ? CGFloat(row - screen.top) : 0
        let rect = NSRect(
            x: Self.gutter + CGFloat(cursor.column) * metrics.cell.width, y: line * metrics.cell.height,
            width: metrics.cell.width, height: metrics.cell.height)
        return window.convertToScreen(convert(rect, to: nil))
    }

    // MARK: - Copy and paste

    @objc func copy(_ sender: Any?) {
        guard let selection else { return }
        take(.selection(selection: selection))
    }

    private func take(_ of: TerminalCopyOf) {
        guard let surface else { return }
        Task {
            if let text = await surface.copyTerminal(of), !text.isEmpty { Self.put(text) }
        }
    }

    @objc func paste(_ sender: Any?) {
        guard let text = NSPasteboard.general.string(forType: .string), !text.isEmpty else { return }
        typed()
        let lines = text.trimmingCharacters(in: .newlines).contains(where: \.isNewline)
        guard lines, screen?.header?.bracketedPaste != true, let window else {
            surface?.pasteTerminal(text)
            return
        }
        // Without bracketed paste each line runs as it lands.
        let alert = NSAlert()
        alert.messageText = "Paste several lines?"
        alert.informativeText = "Each line runs as a command as soon as it is pasted."
        alert.addButton(withTitle: "Paste")
        alert.addButton(withTitle: "Cancel")
        alert.beginSheetModal(for: window) { [weak self] answer in
            if answer == .alertFirstButtonReturn { self?.surface?.pasteTerminal(text) }
        }
    }

    override func selectAll(_ sender: Any?) {
        guard let screen else { return }
        selection = TerminalSelection(
            start: TerminalPoint(row: 0, column: 0),
            end: TerminalPoint(
                row: screen.scrollback + UInt64(max(0, screen.lines.count - 1)), column: screen.lastColumn))
        needsDisplay = true
    }

    // MARK: - VoiceOver

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .textArea }
    override func accessibilityLabel() -> String? { String(localized: "Terminal") }
    override func accessibilityValue() -> Any? { screen?.text }

    /// What a right-click on a command offers, for each command on the
    /// screen, the last first: its mark is only a place to click. Then the
    /// screen's links, opened as ⌘-click opens them.
    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        guard let screen else { return nil }
        let commands = screen.lines.reversed().compactMap(\.mark).flatMap { mark in
            [
                NSAccessibilityCustomAction(name: String(localized: "Send “\(mark.command)” to Chat")) {
                    [weak self] in
                    self?.surface?.sendToChat(.command(row: mark.row))
                    return true
                },
                NSAccessibilityCustomAction(name: String(localized: "Copy the output of “\(mark.command)”")) {
                    [weak self] in
                    self?.take(.output(row: mark.row))
                    return true
                },
            ]
        }
        let links = screen.links.map { link in
            NSAccessibilityCustomAction(name: String(localized: "Open “\(link.target)”")) { [weak self] in
                self?.openLink(link)
                return true
            }
        }
        return commands + links
    }

    @objc private func clear(_ sender: Any?) {
        surface?.pressTerminal(.chord(character: "l", shift: false, control: true, alt: false, command: false))
    }

    private static func put(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    // MARK: - The pointer

    private func point(_ event: NSEvent) -> TerminalPoint {
        let at = convert(event.locationInWindow, from: nil)
        let cols = Int(screen?.header?.cols ?? 1)
        return TerminalCanvas.point(
            at: at, top: screen?.top ?? 0, metrics: metrics, gutter: Self.gutter, cols: max(1, cols),
            rows: visibleRows)
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let at = point(event)
        if event.modifierFlags.contains(.command), let place = screen?.link(at: at) {
            openLink(place.link)
            return
        }
        hadSelection = selection != nil
        dragged = false
        switch event.clickCount {
        case 2:
            selection = surface?.terminalWord(at: at)
            dragged = true
        case 3...:
            selection = TerminalSelection(
                start: TerminalPoint(row: at.row, column: 0),
                end: TerminalPoint(row: at.row, column: screen?.lastColumn ?? 0))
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
        if location.y < 0 { screen?.scroll(by: -1) } else if location.y > bounds.height { screen?.scroll(by: 1) }
        let at = point(event)
        if at != anchor || dragged {
            dragged = true
            selection = TerminalSelection(start: anchor, end: at)
            needsDisplay = true
        }
    }

    override func mouseUp(with event: NSEvent) {
        defer { anchor = nil }
        guard !dragged, !hadSelection, event.clickCount == 1, let screen else { return }
        let at = point(event)
        let x = convert(event.locationInWindow, from: nil).x
        if x < Self.gutter, let mark = screen.command(at: at.row), mark.row == at.row {
            commandMenu(mark).popUp(positioning: nil, at: convert(event.locationInWindow, from: nil), in: self)
            return
        }
        if screen.scrolledTo == nil, let line = screen.screenLine(of: at.row) {
            _ = surface?.tapTerminal(line: line, column: at.column)
        }
    }

    override func scrollWheel(with event: NSEvent) {
        guard let screen, let header = screen.header else { return }
        wheel += event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : event.scrollingDeltaY * metrics.cell.height
        let rows = Int((wheel / metrics.cell.height).rounded(.towardZero))
        guard rows != 0 else { return }
        wheel -= CGFloat(rows) * metrics.cell.height
        if header.mouse {
            let at = point(event)
            let line = screen.screenLine(of: at.row) ?? 0
            for _ in 0..<abs(rows) { surface?.wheelTerminal(up: rows > 0, line: line, column: at.column) }
        } else if header.altScreen {
            // A pager reads the arrow keys.
            for _ in 0..<abs(rows) {
                surface?.pressTerminal(
                    .named(key: rows > 0 ? .up : .down, shift: false, control: false, alt: false, command: false))
            }
        } else {
            screen.scroll(by: -rows)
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
        hover(command ? screen?.link(at: point(event)) : nil)
    }

    private func hover(_ place: TerminalLinkPlace?) {
        (place == nil ? NSCursor.iBeam : NSCursor.pointingHand).set()
        guard hovered != place else { return }
        hovered = place
        needsDisplay = true
    }

    override func resetCursorRects() { addCursorRect(bounds, cursor: .iBeam) }

    // MARK: - Commands and menus

    private func commandMenu(_ mark: TerminalMarkView) -> NSMenu {
        let menu = NSMenu()
        addCommandItems(mark, to: menu)
        return menu
    }

    private func addCommandItems(_ mark: TerminalMarkView, to menu: NSMenu) {
        menu.addItem(ActionItem("Copy Command") { Self.put(mark.command) })
        menu.addItem(ActionItem("Copy Output") { [weak self] in
            self?.take(.output(row: mark.row))
        })
        menu.addItem(ActionItem("Send to Chat") { [weak self] in self?.surface?.sendToChat(.command(row: mark.row)) })
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let at = point(event)
        let menu = NSMenu()
        if let place = screen?.link(at: at) {
            menu.addItem(ActionItem(place.link.kind == .url ? "Open Link" : "Open File") { [weak self] in
                self?.openLink(place.link)
            })
            menu.addItem(.separator())
        }
        if let selection {
            menu.addItem(ActionItem("Copy") { [weak self] in self?.copy(nil) })
            let (first, last) = selection.start.row <= selection.end.row
                ? (selection.start.row, selection.end.row) : (selection.end.row, selection.start.row)
            menu.addItem(ActionItem("Send Selected Lines to Chat") { [weak self] in
                self?.surface?.sendToChat(.rows(first: first, last: last))
            })
            menu.addItem(.separator())
        } else if let mark = screen?.command(at: at.row), !mark.command.isEmpty {
            let title = NSMenuItem(title: mark.command, action: nil, keyEquivalent: "")
            title.isEnabled = false
            menu.addItem(title)
            addCommandItems(mark, to: menu)
            menu.addItem(.separator())
        }
        menu.addItem(ActionItem("Paste") { [weak self] in self?.paste(nil) })
        menu.addItem(ActionItem("Send Screen to Chat") { [weak self] in self?.surface?.sendToChat(.screen) })
        menu.addItem(ActionItem("Clear") { [weak self] in self?.clear(nil) })
        return menu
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

/// A menu item that runs a closure.
private final class ActionItem: NSMenuItem {
    private let run: () -> Void

    init(_ title: String, _ run: @escaping () -> Void) {
        self.run = run
        super.init(title: title, action: #selector(act), keyEquivalent: "")
        target = self
    }

    @available(*, unavailable) required init(coder: NSCoder) { fatalError() }

    @objc private func act() { run() }
}

/// The text size every terminal on this Mac has, remembered: it fits the
/// person's eyes and screen, not what one shell runs.
enum TerminalZoom {
    enum Step { case larger, smaller, reset }

    static let key = "terminalTextSize"
    /// A terminal is read as the chat beside it is, not glanced at as a
    /// snippet in it, so its lowercase stands as tall as a turn's work does
    /// and just under the prose's.
    static let usual = Double(TextSize.row.rawValue)

    static func stepped(_ size: Double, _ step: Step) -> Double {
        switch step {
        case .larger: min(28, size + 1)
        case .smaller: max(8, size - 1)
        case .reset: usual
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
