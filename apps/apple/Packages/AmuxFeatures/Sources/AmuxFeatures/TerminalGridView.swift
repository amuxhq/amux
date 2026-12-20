import AmuxDesign
import AmuxTerminal
import AmuxValues
import AmuxWords
import UIKit

/// What the page around the grid does to it and reads from it.
@MainActor
@Observable
final class TerminalHands {
    @ObservationIgnored weak var view: TerminalGridView?
    /// The grid has the keyboard.
    var typing = false
    /// The phone's own keyboard is up, rather than one connected to it.
    var onGlass = false

    func type() { _ = view?.becomeFirstResponder() }
    func putDown() { _ = view?.resignFirstResponder() }
    /// A key of the row was pressed: the view goes back to the screen.
    func typed() { view?.typed() }
}

/// The terminal's grid on the phone: a UIKit scroll view, because the keyboard
/// and its input methods, the pan's momentum and the long press all come to a
/// terminal as UIKit gives them. It draws what the shared painter draws.
///
/// It is a scroll view, so history has the system's momentum, rubber band
/// and status-bar tap. While a full-screen program has the screen there is
/// no history: the same scroll turns the program's wheel, or its arrow keys.
final class TerminalGridView: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate {
    static let gutter: CGFloat = 10
    /// What all code on the phone is read at, a terminal among it.
    private static func kept(for traits: UITraitCollection) -> CGFloat {
        CodeSize.drawn(AmuxEnvironment.current.codeSize, traits: traits)
    }

    var surface: (any TerminalSurface)?
    var sized: (Int, Int) -> Void = { _, _ in }
    var openLink: (TerminalLink) -> Void = { _ in }
    var send: (TerminalCaptureOf) -> Void = { _ in }
    var confirmPaste: (String) -> Void = { _ in }
    var keyboardMoved: (Bool) -> Void = { _ in }
    var keyboardOnGlass: (Bool) -> Void = { _ in }

    private let canvas = Canvas()
    private let cursorOverlay = CursorOverlay()
    private var screen: TerminalScreen?
    private var theme = TerminalTheme.dark
    private var textSize: CGFloat
    private var metrics: TerminalMetrics
    private var grid: (cols: Int, rows: Int)?
    /// The view stays at the screen as it moves, until a finger scrolls back.
    private var following = true
    private var cursorBlinkActive = false

    // Selecting.
    private var selection: TerminalSelection?
    private var anchor: TerminalSelection?
    private var loupe: UITextLoupeSession?
    private let handles = (start: Handle(.start), end: Handle(.end))
    private lazy var menu = UIEditMenuInteraction(delegate: self)
    /// What the next menu is about, when not a selection.
    private var marked: TerminalMarkView?

    // Scrolling a full-screen program.
    private var wheelAt: CGFloat = 0
    private var wheelRest: CGFloat = 0
    private static let wheelRoom: CGFloat = 1_000_000

    /// How far a nudge has moved the cursor already.
    private var nudged: CGFloat = 0
    /// How far this drag may take the cursor, in characters, and how far it
    /// has; nil where the shell does not say.
    private var movable: ClosedRange<Int>?
    private var movedBy = 0
    private var floatingFrom: CGFloat = 0
    private lazy var nudge = UIPanGestureRecognizer(target: self, action: #selector(nudging(_:)))

    // The text an input method is composing: everything the text system
    // knows of the terminal, whose own text is the shell's.
    private var composing = ""
    private var caret = 0
    weak var inputDelegate: (any UITextInputDelegate)?
    lazy var tokenizer: any UITextInputTokenizer = UITextInputStringTokenizer(textInput: self)
    var markedTextStyle: [NSAttributedString.Key: Any]?

    init() {
        let initialTraits = UITraitCollection(
            preferredContentSizeCategory: UIApplication.shared.preferredContentSizeCategory)
        textSize = Self.kept(for: initialTraits)
        metrics = Self.metrics(textSize)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        delegate = self
        contentInsetAdjustmentBehavior = .never
        alwaysBounceVertical = true
        showsHorizontalScrollIndicator = false
        keyboardDismissMode = .interactive
        canvas.isOpaque = true
        canvas.contentMode = .redraw
        canvas.owner = self
        addSubview(canvas)
        cursorOverlay.isOpaque = false
        cursorOverlay.backgroundColor = .clear
        cursorOverlay.isUserInteractionEnabled = false
        cursorOverlay.isHidden = true
        canvas.addSubview(cursorOverlay)
        for handle in [handles.start, handles.end] {
            handle.isHidden = true
            addSubview(handle)
            let pan = UIPanGestureRecognizer(target: self, action: #selector(handleMoved(_:)))
            handle.addGestureRecognizer(pan)
            panGestureRecognizer.require(toFail: pan)
        }
        addInteraction(menu)
        NotificationCenter.default.addObserver(
            self, selector: #selector(keyboardChanged(_:)), name: UIResponder.keyboardWillChangeFrameNotification,
            object: nil)
        addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped(_:))))
        let press = UILongPressGestureRecognizer(target: self, action: #selector(held(_:)))
        press.minimumPressDuration = 0.35
        addGestureRecognizer(press)
        addGestureRecognizer(CodePinch(size: { [unowned self] in textSize }, set: { [unowned self] in pinched(to: $0, done: $1) }))
        nudge.delegate = self
        nudge.maximumNumberOfTouches = 1
        addGestureRecognizer(nudge)
        panGestureRecognizer.require(toFail: nudge)
        isAccessibilityElement = true
        accessibilityIdentifier = "terminal.grid"
        accessibilityLabel = String(localized: "Terminal")
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (view: TerminalGridView, _) in
            let current = Self.kept(for: view.traitCollection)
            if view.textSize != current {
                view.textSize = current
                view.metrics = Self.metrics(current)
                view.measure()
            }
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    static func metrics(_ size: CGFloat) -> TerminalMetrics {
        func face(_ weight: UIFont.Weight, _ italic: Bool) -> CTFont {
            Faces.font(family: Faces.geist.mono, size: size, weight: weight, italic: italic) as CTFont
        }
        return TerminalMetrics(
            font: face(.regular, false), bold: face(.bold, false), italic: face(.regular, true),
            boldItalic: face(.bold, true))
    }

    // MARK: - What it shows

    func show(screen: TerminalScreen?, dark: Bool) {
        if self.screen !== screen {
            selection = nil
            following = true
        }
        self.screen = screen
        theme = .appearance(dark: dark)
        backgroundColor = UIColor(cgColor: theme.background.cgColor)
        indicatorStyle = dark ? .white : .black
        moved()
    }

    /// Full-screen programs scroll themselves.
    private var programScrolls: Bool { screen?.header.map { $0.altScreen || $0.mouse } ?? false }
    private var rows: Int { max(1, Int((bounds.height / metrics.cell.height).rounded(.down))) }

    /// The screen moved, or the room it has: the content is as tall as its
    /// history, and a view following it keeps to its foot.
    private func moved() {
        guard let screen, let header = screen.header, bounds.width > 1 else {
            canvas.setNeedsDisplay()
            syncCursor()
            return
        }
        screen.shown = rows
        let width = max(bounds.width, CGFloat(header.cols) * metrics.cell.width + Self.gutter * 2)
        if programScrolls {
            contentSize = CGSize(width: width, height: Self.wheelRoom)
            showsVerticalScrollIndicator = false
            if !isTracking, !isDecelerating { centre() }
        } else {
            let total = screen.scrollback + UInt64(screen.lines.count)
            contentSize = CGSize(width: width, height: max(bounds.height, CGFloat(total) * metrics.cell.height))
            showsVerticalScrollIndicator = true
            if following { contentOffset.y = followOffset }
        }
        placeHandles()
        canvas.setNeedsDisplay()
        syncCursor()
    }

    override var accessibilityValue: String? {
        get { screen?.text }
        set {}
    }

    /// What a touch on a command's line offers, for each command on the
    /// screen, the last first: its mark is only a place to touch. Then the
    /// screen's links, opened as a tap opens them.
    override var accessibilityCustomActions: [UIAccessibilityCustomAction]? {
        get {
            guard let screen else { return nil }
            let commands = screen.lines.reversed().compactMap(\.mark).flatMap { mark in
                [
                    UIAccessibilityCustomAction(name: String(localized: "Send “\(mark.command)” to Chat")) {
                        [weak self] _ in
                        self?.send(.command(row: mark.row))
                        return true
                    },
                    UIAccessibilityCustomAction(name: String(localized: "Copy the output of “\(mark.command)”")) {
                        [weak self] _ in
                        self?.take(.output(row: mark.row))
                        return true
                    },
                ]
            }
            let links = screen.links.map { link in
                UIAccessibilityCustomAction(name: String(localized: "Open “\(link.target)”")) { [weak self] _ in
                    self?.openLink(link)
                    return true
                }
            }
            return commands + links
        }
        set {}
    }

    private func take(_ of: TerminalCopyOf) {
        guard let surface else { return }
        Task {
            if let text = await surface.copyTerminal(of), !text.isEmpty { UIPasteboard.general.string = text }
        }
    }

    private var followOffset: CGFloat { CGFloat(screen?.followTop ?? 0) * metrics.cell.height }

    private func centre() {
        wheelAt = Self.wheelRoom / 2
        contentOffset.y = wheelAt
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if canvas.frame != bounds {
            let resized = canvas.bounds.size != bounds.size
            canvas.frame = bounds
            canvas.setNeedsDisplay()
            if resized, !pinching { measure() }
            syncCursor()
        }
    }

    private func measure() {
        guard bounds.width > 1, bounds.height > 1 else { return }
        let now = metrics.grid(fitting: bounds.size, gutter: Self.gutter)
        if grid == nil || grid! != now {
            grid = now
            sized(now.cols, now.rows)
        }
        moved()
    }

    /// The whole-history row at the top, and how far it is scrolled off.
    private var top: (row: UInt64, above: CGFloat) {
        guard let screen else { return (0, 0) }
        if programScrolls { return (screen.followTop, 0) }
        let offset = contentOffset.y
        guard offset > 0 else { return (0, offset) }
        let row = (offset / metrics.cell.height).rounded(.down)
        return (UInt64(row), offset - row * metrics.cell.height)
    }

    fileprivate func draw(on cg: CGContext, _ size: CGSize) {
        cg.setFillColor(theme.background.cgColor)
        cg.fill(CGRect(origin: .zero, size: size))
        guard let screen else { return }
        let (first, above) = top
        let last = screen.scrollback + UInt64(screen.lines.count)
        let count = min(UInt64(rows + 2), last > first ? last - first : 0)
        var picture = TerminalPicture(screen, from: first, rows: Int(count))
        picture.selection = selection
        picture.composing = composing
        picture.cursor = nil
        cg.translateBy(x: -contentOffset.x, y: -above)
        TerminalPainter(
            picture: picture, metrics: metrics, theme: theme, gutter: Self.gutter, focused: isFirstResponder, on: cg
        ).draw(CGSize(width: contentSize.width, height: size.height))
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil else {
            stopCursorBlink()
            return
        }
        // Set elsewhere since, as a file's page also does.
        let current = Self.kept(for: traitCollection)
        if textSize != current {
            textSize = current
            metrics = Self.metrics(current)
            measure()
        }
        syncCursor()
    }

    private func syncCursor(restartBlink: Bool = false) {
        guard let screen, bounds.width > 1, bounds.height > 1 else {
            cursorOverlay.isHidden = true
            stopCursorBlink()
            return
        }
        let (first, above) = top
        let last = screen.scrollback + UInt64(screen.lines.count)
        let count = min(UInt64(rows + 2), last > first ? last - first : 0)
        var picture = TerminalPicture(screen, from: first, rows: Int(count))
        picture.selection = selection
        picture.composing = composing
        guard let rect = TerminalPainter.cursorRect(picture: picture, metrics: metrics, gutter: Self.gutter) else {
            cursorOverlay.isHidden = true
            stopCursorBlink()
            return
        }
        let frame = rect.offsetBy(dx: -contentOffset.x, dy: -above)
        cursorOverlay.isHidden = false
        cursorOverlay.frame = frame
        cursorOverlay.configure(
            picture: picture, metrics: metrics, theme: theme,
            gutter: Self.gutter, focused: isFirstResponder, origin: rect.origin)

        let blinks = window != nil
            && isFirstResponder
            && screen.header?.cursor?.blinking == true
            && !AmuxEnvironment.current.photographed
        if blinks {
            if !cursorBlinkActive || restartBlink {
                startCursorBlink()
            }
        } else {
            stopCursorBlink()
        }
    }

    private func startCursorBlink() {
        cursorBlinkActive = true
        let anim = CAKeyframeAnimation(keyPath: "opacity")
        anim.values = [1.0, 0.0, 1.0]
        anim.keyTimes = [0.0, 0.5, 1.0]
        anim.calculationMode = .discrete
        anim.duration = 1.1
        anim.repeatCount = .infinity
        cursorOverlay.layer.removeAnimation(forKey: "amux.cursorBlink")
        cursorOverlay.layer.opacity = 1.0
        cursorOverlay.layer.add(anim, forKey: "amux.cursorBlink")
    }

    private func stopCursorBlink() {
        guard cursorBlinkActive else { return }
        cursorBlinkActive = false
        cursorOverlay.layer.removeAnimation(forKey: "amux.cursorBlink")
        cursorOverlay.layer.opacity = 1.0
    }

    // MARK: - Scrolling

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        if programScrolls {
            if isTracking || isDecelerating { turnWheel() }
        } else if isTracking || isDecelerating {
            following = contentOffset.y >= followOffset - metrics.cell.height / 2
        }
        placeHandles()
        canvas.setNeedsDisplay()
        syncCursor()
    }

    func scrollViewDidEndDecelerating(_ scrollView: UIScrollView) { if programScrolls { centre() } }

    func scrollViewDidEndDragging(_ scrollView: UIScrollView, willDecelerate: Bool) {
        if programScrolls, !willDecelerate { centre() }
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        wheelRest = 0
        menu.dismissMenu()
    }

    private func turnWheel() {
        guard let screen, let header = screen.header, let surface else { return }
        wheelRest += contentOffset.y - wheelAt
        wheelAt = contentOffset.y
        let lines = Int((wheelRest / metrics.cell.height).rounded(.towardZero))
        guard lines != 0 else { return }
        wheelRest -= CGFloat(lines) * metrics.cell.height
        let at = point(panGestureRecognizer.location(in: canvas))
        for _ in 0..<min(abs(lines), 20) {
            if header.mouse {
                surface.wheelTerminal(up: lines < 0, line: screen.screenLine(of: at.row) ?? 0, column: at.column)
            } else {
                // A pager reads the arrow keys.
                surface.pressTerminal(.named(lines < 0 ? .up : .down))
            }
        }
    }

    // MARK: - Fingers

    /// The cell under a place on the canvas.
    private func point(_ location: CGPoint) -> TerminalPoint {
        let (first, above) = top
        return TerminalCells.point(
            at: CGPoint(x: location.x + contentOffset.x, y: location.y + above), top: first, metrics: metrics,
            gutter: Self.gutter, cols: Int(screen?.header?.cols ?? 1), rows: rows + 2)
    }

    /// Where a cell is in the view's own coordinates.
    private func place(_ point: TerminalPoint) -> CGPoint {
        let (first, above) = top
        let line = CGFloat(Int64(point.row) - Int64(first)) * metrics.cell.height - above
        return CGPoint(
            x: Self.gutter + CGFloat(point.column) * metrics.cell.width, y: contentOffset.y + line)
    }

    @objc private func tapped(_ tap: UITapGestureRecognizer) {
        guard let screen else { return }
        menu.dismissMenu()
        if selection != nil { return select(nil) }
        let at = point(tap.location(in: canvas))
        if !programScrolls, let line = screen.screenLine(of: at.row),
           surface?.tapTerminal(line: line, column: at.column) == true {
            becomeFirstResponder()
        } else if let link = screen.link(at: at) {
            openLink(link.link)
        } else if !programScrolls, let mark = screen.line(at: at.row)?.mark, !mark.command.isEmpty {
            // A command's own line: what it wrote, as a piece.
            present(about: mark, at: tap.location(in: self))
        } else {
            becomeFirstResponder()
        }
    }

    private func pinched(to size: CGFloat, done: Bool) {
        select(nil)
        textSize = size
        metrics = Self.metrics(size)
        // The terminal is resized once, when the fingers lift.
        if done {
            CodePinch.keep(size)
            measure()
        } else {
            moved()
        }
    }

    private var pinching: Bool {
        gestureRecognizers?.contains { $0 is UIPinchGestureRecognizer && [.began, .changed].contains($0.state) } ?? false
    }

    /// Dragging along the line being typed nudges the cursor a cell at a
    /// time.
    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        guard recognizer === nudge else { return super.gestureRecognizerShouldBegin(recognizer) }
        guard isFirstResponder, !programScrolls, selection == nil, let screen, screen.header?.item.state == .prompt,
              let cursor = screen.header?.cursor
        else { return false }
        let speed = nudge.velocity(in: self)
        let row = point(nudge.location(in: canvas)).row
        let line = screen.scrollback + UInt64(cursor.line)
        return abs(speed.x) > abs(speed.y) * 1.5 && row + 1 >= line && row <= line + 1
    }

    @objc private func nudging(_ pan: UIPanGestureRecognizer) {
        if pan.state == .began { beginMoving() }
        moveCursor(to: pan.translation(in: self).x)
    }

    private func beginMoving() {
        nudged = 0
        // Asked once: the cursor answers the arrows some time after they go.
        let room = surface?.terminalCursorRoom()
        movable = room.map { -Int($0.before)...Int($0.after) }
        movedBy = 0
    }

    /// Moves the shell's cursor with a finger `distance` from where it went
    /// down, as far as the command reaches: past its end → would take the
    /// shell's grey suggestion.
    private func moveCursor(to distance: CGFloat) {
        let asked = Int(((distance - nudged) / metrics.cell.width).rounded(.towardZero))
        guard asked != 0 else { return }
        nudged += CGFloat(asked) * metrics.cell.width
        let reach = movedBy + asked
        let cells = (movable.map { min($0.upperBound, max($0.lowerBound, reach)) } ?? reach) - movedBy
        movedBy += cells
        for _ in 0..<abs(cells) { surface?.pressTerminal(.named(cells > 0 ? .right : .left)) }
    }

    // MARK: - Selecting

    /// A held finger selects the word under it, and more as it moves.
    @objc private func held(_ press: UILongPressGestureRecognizer) {
        let at = point(press.location(in: canvas))
        switch press.state {
        case .began:
            menu.dismissMenu()
            marked = nil
            guard let word = surface?.terminalWord(at: at) else {
                select(nil)
                present(at: press.location(in: self))
                return
            }
            UISelectionFeedbackGenerator().selectionChanged()
            anchor = word
            select(word)
            loupe = .begin(at: press.location(in: self), fromSelectionWidgetView: nil, in: self)
        case .changed:
            guard let anchor else { return }
            loupe?.move(to: press.location(in: self), withCaretRect: .null, trackingCaret: false)
            select(Self.covering(anchor, at))
        case .ended, .cancelled, .failed:
            endSelecting(at: press.location(in: self))
        default: break
        }
    }

    @objc private func handleMoved(_ pan: UIPanGestureRecognizer) {
        guard let handle = pan.view as? Handle, let selection else { return }
        let finger = pan.location(in: canvas)
        switch pan.state {
        case .began:
            menu.dismissMenu()
            let (start, end) = Self.ordered(selection)
            let fixed = handle.side == .start ? end : start
            anchor = TerminalSelection(start: fixed, end: fixed)
            loupe = .begin(at: pan.location(in: self), fromSelectionWidgetView: handle, in: self)
        case .changed:
            guard let anchor else { return }
            // The finger is on the knob, a line under the text it moves.
            let offset = handle.side == .start ? metrics.cell.height : -metrics.cell.height
            select(Self.covering(anchor, point(CGPoint(x: finger.x, y: finger.y + offset / 2))))
            loupe?.move(to: pan.location(in: self), withCaretRect: .null, trackingCaret: false)
        case .ended, .cancelled, .failed:
            endSelecting(at: pan.location(in: self))
        default: break
        }
    }

    private func endSelecting(at location: CGPoint) {
        loupe?.invalidate()
        loupe = nil
        guard anchor != nil else { return }
        anchor = nil
        placeHandles()
        if selection != nil { present(at: location) }
    }

    private func select(_ now: TerminalSelection?) {
        guard selection != now else { return }
        selection = now
        placeHandles()
        canvas.setNeedsDisplay()
    }

    private static func ordered(_ selection: TerminalSelection) -> (TerminalPoint, TerminalPoint) {
        before(selection.end, selection.start) ? (selection.end, selection.start) : (selection.start, selection.end)
    }

    private static func before(_ one: TerminalPoint, _ other: TerminalPoint) -> Bool {
        one.row < other.row || (one.row == other.row && one.column < other.column)
    }

    /// `held` grown to reach `point`.
    private static func covering(_ held: TerminalSelection, _ point: TerminalPoint) -> TerminalSelection {
        let (start, end) = ordered(held)
        return TerminalSelection(
            start: before(point, start) ? point : start, end: before(end, point) ? point : end)
    }

    private func placeHandles() {
        guard let selection else {
            handles.start.isHidden = true
            handles.end.isHidden = true
            return
        }
        let (start, end) = Self.ordered(selection)
        for handle in [handles.start, handles.end] {
            handle.isHidden = false
            handle.line = metrics.cell.height
        }
        let after = TerminalPoint(row: end.row, column: end.column + 1)
        handles.start.center = place(start).applying(.init(translationX: 0, y: metrics.cell.height / 2 - 5))
        handles.end.center = place(after).applying(.init(translationX: 0, y: metrics.cell.height / 2 + 5))
    }

    /// The knob at an end of a selection.
    private final class Handle: UIView {
        enum Side { case start, end }
        let side: Side
        var line: CGFloat = 16 {
            didSet {
                guard line != oldValue else { return }
                bounds.size = CGSize(width: 44, height: line + 34)
                setNeedsDisplay()
            }
        }

        init(_ side: Side) {
            self.side = side
            super.init(frame: CGRect(x: 0, y: 0, width: 44, height: 50))
            backgroundColor = .clear
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

        override func draw(_ rect: CGRect) {
            UIColor(cgColor: TerminalTheme.appearance(dark: traitCollection.userInterfaceStyle == .dark).selection.cgColor)
                .setFill()
            let knob: CGFloat = 10
            let stem = CGRect(x: bounds.midX - 1, y: (bounds.height - line - knob) / 2, width: 2, height: line + knob)
            UIRectFill(stem)
            UIBezierPath(
                ovalIn: CGRect(
                    x: bounds.midX - knob / 2, y: side == .start ? stem.minY - 1 : stem.maxY - knob + 1,
                    width: knob, height: knob)
            ).fill()
        }
    }

    // MARK: - The menu

    private func present(about mark: TerminalMarkView? = nil, at location: CGPoint) {
        marked = mark
        menu.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: location))
    }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        switch action {
        case #selector(copy(_:)): selection != nil
        case #selector(paste(_:)): marked == nil && screen?.header?.exited == false && UIPasteboard.general.hasStrings
        default: false
        }
    }

    override func copy(_ sender: Any?) {
        guard let selection else { return }
        take(.selection(selection: selection))
        select(nil)
    }

    override func paste(_ sender: Any?) {
        guard let text = UIPasteboard.general.string, !text.isEmpty else { return }
        typed()
        if text.trimmingCharacters(in: .newlines).contains(where: \.isNewline), screen?.header?.bracketedPaste != true {
            confirmPaste(text)
        } else {
            surface?.pasteTerminal(text)
        }
    }

    // MARK: - The keyboard

    /// A connected keyboard brings up at most a bar of shortcuts.
    @objc private func keyboardChanged(_ note: Notification) {
        guard let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect,
            let screen = window?.screen
        else { return }
        keyboardOnGlass(screen.bounds.maxY - frame.minY > 120)
    }

    override var canBecomeFirstResponder: Bool { true }

    @discardableResult
    override func becomeFirstResponder() -> Bool {
        guard screen?.header?.exited == false else { return false }
        let took = super.becomeFirstResponder()
        if took {
            surface?.focusTerminal(true)
            keyboardMoved(true)
            syncCursor(restartBlink: true)
        }
        return took
    }

    @discardableResult
    override func resignFirstResponder() -> Bool {
        let left = super.resignFirstResponder()
        if left {
            composing = ""
            surface?.focusTerminal(false)
            keyboardMoved(false)
            canvas.setNeedsDisplay()
            syncCursor()
        }
        return left
    }

    /// Typing goes to the screen: the view follows it, the selection goes.
    func typed() {
        select(nil)
        menu.dismissMenu()
        if !following, !programScrolls {
            following = true
            setContentOffset(CGPoint(x: contentOffset.x, y: followOffset), animated: false)
        }
        canvas.setNeedsDisplay()
        syncCursor(restartBlink: true)
    }

    private func press(_ press: TerminalKeyPress) {
        typed()
        surface?.pressTerminal(press)
    }

    /// A hardware keyboard's keys that type nothing, as key commands so a
    /// held one repeats.
    override var keyCommands: [UIKeyCommand]? { Self.commands }

    private static let named: [(String, TerminalNamedKey)] = [
        (UIKeyCommand.inputUpArrow, .up), (UIKeyCommand.inputDownArrow, .down), (UIKeyCommand.inputLeftArrow, .left),
        (UIKeyCommand.inputRightArrow, .right), (UIKeyCommand.inputEscape, .escape), ("\t", .tab),
        (UIKeyCommand.inputHome, .home), (UIKeyCommand.inputEnd, .end), (UIKeyCommand.inputPageUp, .pageUp),
        (UIKeyCommand.inputPageDown, .pageDown), (UIKeyCommand.inputDelete, .delete),
        (UIKeyCommand.f1, .f1), (UIKeyCommand.f2, .f2), (UIKeyCommand.f3, .f3), (UIKeyCommand.f4, .f4),
        (UIKeyCommand.f5, .f5), (UIKeyCommand.f6, .f6), (UIKeyCommand.f7, .f7), (UIKeyCommand.f8, .f8),
        (UIKeyCommand.f9, .f9), (UIKeyCommand.f10, .f10), (UIKeyCommand.f11, .f11), (UIKeyCommand.f12, .f12),
    ]

    private static let commands: [UIKeyCommand] = {
        func command(_ input: String, _ flags: UIKeyModifierFlags) -> UIKeyCommand {
            let command = UIKeyCommand(input: input, modifierFlags: flags, action: #selector(keyed(_:)))
            command.wantsPriorityOverSystemBehavior = true
            return command
        }
        let held: [UIKeyModifierFlags] = [[], .shift, .control, .alternate, [.shift, .control], [.shift, .alternate]]
        return named.flatMap { key in held.map { command(key.0, $0) } }
            + [command("\u{8}", .alternate)]
            + "abcdefghijklmnopqrstuvwxyz[]\\/ ".flatMap {
                [command(String($0), .control), command(String($0), [.control, .alternate])]
            }
    }()

    @objc private func keyed(_ command: UIKeyCommand) {
        guard let input = command.input else { return }
        let flags = command.modifierFlags
        let (shift, control, alt) = (flags.contains(.shift), flags.contains(.control), flags.contains(.alternate))
        if input == "\u{8}" {
            press(.named(key: .backspace, shift: shift, control: control, alt: alt, command: false))
        } else if let key = Self.named.first(where: { $0.0 == input })?.1 {
            press(.named(key: key, shift: shift, control: control, alt: alt, command: false))
        } else {
            press(.chord(character: input, shift: shift, control: control, alt: alt, command: false))
        }
    }

    // MARK: - Drawing

    /// The part on screen, drawn anew as it scrolls.
    private final class Canvas: UIView {
        weak var owner: TerminalGridView?

        override func draw(_ rect: CGRect) {
            guard let cg = UIGraphicsGetCurrentContext() else { return }
            owner?.draw(on: cg, bounds.size)
        }

        // Touches go to the scroll view.
        override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { nil }
    }

    /// Draws only the terminal cursor on its own layer so blinking runs on
    /// the compositor without redrawing the grid.
    private final class CursorOverlay: UIView {
        private var picture: TerminalPicture?
        private var metrics: TerminalMetrics?
        private var theme: TerminalTheme?
        private var gutter: CGFloat = 0
        private var cursorFocused = false
        private var origin: CGPoint = .zero

        func configure(
            picture: TerminalPicture,
            metrics: TerminalMetrics,
            theme: TerminalTheme,
            gutter: CGFloat,
            focused: Bool,
            origin: CGPoint
        ) {
            self.picture = picture
            self.metrics = metrics
            self.theme = theme
            self.gutter = gutter
            self.cursorFocused = focused
            self.origin = origin
            setNeedsDisplay()
        }

        override func draw(_ rect: CGRect) {
            guard let cg = UIGraphicsGetCurrentContext(),
                  let picture, let metrics, let theme
            else { return }
            cg.translateBy(x: -origin.x, y: -origin.y)
            TerminalPainter(
                picture: picture, metrics: metrics, theme: theme, gutter: gutter, focused: cursorFocused, on: cg
            ).drawCursorOnly()
        }
    }
}

extension TerminalKeyPress {
    /// A named key with nothing held.
    static func named(_ key: TerminalNamedKey) -> TerminalKeyPress {
        .named(key: key, shift: false, control: false, alt: false, command: false)
    }
}

extension TerminalGridView: @preconcurrency UIEditMenuInteractionDelegate {
    func editMenuInteraction(
        _ interaction: UIEditMenuInteraction, menuFor configuration: UIEditMenuConfiguration,
        suggestedActions: [UIMenuElement]
    ) -> UIMenu? {
        if let mark = marked {
            return UIMenu(children: [
                UIAction(title: String(localized: "Copy Command")) { _ in UIPasteboard.general.string = mark.command },
                UIAction(title: String(localized: "Copy Output")) { [weak self] _ in
                    self?.take(.output(row: mark.row))
                },
                UIAction(title: String(localized: "Send to Chat")) { [weak self] _ in
                    self?.send(.command(row: mark.row))
                },
            ])
        }
        // The system's own Copy and Paste: its Paste asks nobody's leave.
        guard let selection else { return UIMenu(children: suggestedActions) }
        let (start, end) = Self.ordered(selection)
        return UIMenu(children: suggestedActions + [
            UIAction(title: String(localized: "Send to Chat")) { [weak self] _ in
                self?.send(.rows(first: start.row, last: end.row))
            }
        ])
    }

    func editMenuInteraction(
        _ interaction: UIEditMenuInteraction, targetRectFor configuration: UIEditMenuConfiguration
    ) -> CGRect {
        guard marked == nil, let selection else { return CGRect(origin: configuration.sourcePoint, size: .zero) }
        let (start, end) = Self.ordered(selection)
        let (from, to) = (place(start), place(end))
        let one = start.row == end.row
        let rect = CGRect(
            x: one ? from.x : bounds.minX, y: from.y, width: one ? to.x + metrics.cell.width - from.x : bounds.width,
            height: to.y + metrics.cell.height - from.y)
        // A long selection's menu stays on screen.
        return rect.intersection(bounds.insetBy(dx: 0, dy: 60)).isNull ? bounds : rect.intersection(bounds)
    }
}

// MARK: - Text input

/// What the text system types into: only what an input method is composing,
/// since the line being edited is the shell's.
extension TerminalGridView: UITextInput {
    private final class Position: UITextPosition {
        let at: Int
        init(_ at: Int) { self.at = at }
    }

    private final class Span: UITextRange {
        let (from, to): (Int, Int)
        init(_ from: Int, _ to: Int) { (self.from, self.to) = (from, to) }
        override var start: UITextPosition { Position(from) }
        override var end: UITextPosition { Position(to) }
        override var isEmpty: Bool { from == to }
    }

    private var length: Int { composing.utf16.count }

    // A shell's words are not prose.
    var autocapitalizationType: UITextAutocapitalizationType { get { .none } set {} }
    var autocorrectionType: UITextAutocorrectionType { get { .no } set {} }
    var spellCheckingType: UITextSpellCheckingType { get { .no } set {} }
    var smartQuotesType: UITextSmartQuotesType { get { .no } set {} }
    var smartDashesType: UITextSmartDashesType { get { .no } set {} }
    var smartInsertDeleteType: UITextSmartInsertDeleteType { get { .no } set {} }
    var inlinePredictionType: UITextInlinePredictionType { get { .no } set {} }
    var writingToolsBehavior: UIWritingToolsBehavior { get { .none } set {} }
    var keyboardAppearance: UIKeyboardAppearance { get { .default } set {} }
    var returnKeyType: UIReturnKeyType { get { .default } set {} }

    /// There is always something to delete, as far as a keyboard knows.
    var hasText: Bool { true }

    func insertText(_ text: String) {
        composing = ""
        caret = 0
        switch text {
        case "\n", "\r": press(.named(.enter))
        case "\t": press(.named(.tab))
        default: press(.text(text: text))
        }
    }

    func deleteBackward() {
        if composing.isEmpty { return press(.named(.backspace)) }
        composing.removeLast()
        caret = length
        canvas.setNeedsDisplay()
        if composing.isEmpty { syncCursor() }
    }

    func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        composing = markedText ?? ""
        caret = min(length, selectedRange.location + selectedRange.length)
        typed()
    }

    func unmarkText() {
        guard !composing.isEmpty else { return }
        insertText(composing)
    }

    var markedTextRange: UITextRange? { composing.isEmpty ? nil : Span(0, length) }
    var selectedTextRange: UITextRange? {
        get { Span(caret, caret) }
        set {}
    }

    func text(in range: UITextRange) -> String? {
        guard let range = range as? Span else { return nil }
        let units = Array(composing.utf16)
        let (from, to) = (max(0, min(units.count, range.from)), max(0, min(units.count, range.to)))
        return from < to ? String(decoding: units[from..<to], as: UTF16.self) : ""
    }

    func replace(_ range: UITextRange, withText text: String) { insertText(text) }

    var beginningOfDocument: UITextPosition { Position(0) }
    var endOfDocument: UITextPosition { Position(length) }

    func textRange(from: UITextPosition, to: UITextPosition) -> UITextRange? {
        guard let from = from as? Position, let to = to as? Position else { return nil }
        return Span(min(from.at, to.at), max(from.at, to.at))
    }

    func position(from position: UITextPosition, offset: Int) -> UITextPosition? {
        guard let at = (position as? Position)?.at, (0...length).contains(at + offset) else { return nil }
        return Position(at + offset)
    }

    func position(from position: UITextPosition, in direction: UITextLayoutDirection, offset: Int) -> UITextPosition? {
        self.position(from: position, offset: direction == .left || direction == .up ? -offset : offset)
    }

    func compare(_ position: UITextPosition, to other: UITextPosition) -> ComparisonResult {
        let (one, two) = ((position as? Position)?.at ?? 0, (other as? Position)?.at ?? 0)
        return one == two ? .orderedSame : one < two ? .orderedAscending : .orderedDescending
    }

    func offset(from: UITextPosition, to: UITextPosition) -> Int {
        ((to as? Position)?.at ?? 0) - ((from as? Position)?.at ?? 0)
    }

    func position(within range: UITextRange, farthestIn direction: UITextLayoutDirection) -> UITextPosition? {
        direction == .left || direction == .up ? range.start : range.end
    }

    func characterRange(byExtending position: UITextPosition, in direction: UITextLayoutDirection) -> UITextRange? {
        let at = (position as? Position)?.at ?? 0
        return direction == .left || direction == .up ? Span(0, at) : Span(at, length)
    }

    func baseWritingDirection(
        for position: UITextPosition, in direction: UITextStorageDirection
    ) -> NSWritingDirection { .leftToRight }
    func setBaseWritingDirection(_ writingDirection: NSWritingDirection, for range: UITextRange) {}

    /// An input method's candidates stand at the shell's cursor.
    func caretRect(for position: UITextPosition) -> CGRect {
        guard let screen, let cursor = screen.header?.cursor else { return .zero }
        let at = place(TerminalPoint(row: screen.scrollback + UInt64(cursor.line), column: cursor.column))
        return CGRect(origin: at, size: metrics.cell)
    }

    func firstRect(for range: UITextRange) -> CGRect { caretRect(for: range.start) }
    func selectionRects(for range: UITextRange) -> [UITextSelectionRect] { [] }
    func closestPosition(to point: CGPoint) -> UITextPosition? { Position(caret) }
    func closestPosition(to point: CGPoint, within range: UITextRange) -> UITextPosition? { range.start }
    func characterRange(at point: CGPoint) -> UITextRange? { nil }

    /// Holding the space bar moves the cursor along the line being typed.
    func beginFloatingCursor(at point: CGPoint) {
        beginMoving()
        floatingFrom = point.x
    }

    func updateFloatingCursor(at point: CGPoint) {
        guard !programScrolls else { return }
        moveCursor(to: point.x - floatingFrom)
    }

    func endFloatingCursor() {}
}
