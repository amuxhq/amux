import AmuxValues
import AmuxWords
import AppKit
import QuartzCore

/// A small mark in the chat's left margin for each message the person sent,
/// oldest at the top. One is lit: the message being read or, while the
/// person points, the one under the mouse, with a card beside it saying
/// what it says. Clicking goes to it.
///
/// It stands over the whole feed, so the card can reach past the margin,
/// and takes the mouse only in the margin itself. The feed owns it and
/// tells it the marks in the pass that places the rows, so the two are
/// never a frame apart.
@MainActor
final class MessageRuler: NSView {
    /// From one mark to the next.
    private static let pitch: CGFloat = 8
    private static let left: CGFloat = 10
    private static let thickness: CGFloat = 1.5
    private static let width: CGFloat = 7
    private static let litWidth: CGFloat = 12
    /// The most marks shown at once; a longer chat's ruler is a stretch of
    /// it, around the message being read.
    private static let most = 63
    /// Fewer messages than this are found without help.
    private static let fewest = 3
    /// The least between the ruler and the feed's top and bottom.
    private static let inset: CGFloat = 8
    /// How far an end with more past it fades.
    private static let fade: CGFloat = 28

    weak var chat: (any ChatSurface)?
    /// Takes the reader to a message, by its order.
    var go: (UInt64) -> Void = { _ in }

    private(set) var orders: [UInt64] = []
    private var reading: UInt64?
    /// The message under the mouse.
    private var pointed: UInt64?
    /// The message just clicked, whose card stays away until the mouse
    /// moves to another, so as not to cover what it went to.
    private var quiet: UInt64?
    /// The first mark shown.
    private var from = 0
    /// How far a wheel has turned towards the next mark.
    private var rolled: CGFloat = 0

    private let margin = CALayer()
    private let strip = CALayer()
    private var marks: [CALayer] = []
    private let fading = CAGradientLayer()
    /// The one mark lit.
    private(set) var lit: UInt64?
    private var peekOrder: UInt64?
    private var peekOverlay: MessagePeekOverlayView?
    private var elements: [MarkElement] = []

    nonisolated override var isFlipped: Bool { true }

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        margin.masksToBounds = true
        margin.addSublayer(strip)
        layer?.addSublayer(margin)
        setAccessibilityElement(true)
        setAccessibilityRole(.list)
        setAccessibilityLabel(String(localized: "Your messages"))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    // MARK: - What it shows

    /// Every message's order, oldest first, and the one being read.
    func show(_ orders: [UInt64], reading: UInt64?) {
        let moved = orders != self.orders
        guard moved || reading != self.reading else { return }
        self.reading = reading
        if moved {
            self.orders = orders
            if let pointed, index(of: pointed) == nil { self.pointed = nil }
            elements = []
            arrange()
        } else {
            slide(to: centred)
            light()
        }
    }

    /// How many marks are shown: none when there are too few messages to
    /// need them, or no room.
    private var shown: Int {
        let room = Int((bounds.height - 2 * Self.inset) / Self.pitch)
        let fits = min(orders.count, Self.most, room)
        return fits < Self.fewest ? 0 : fits
    }

    /// Where the marks are and the mouse is taken: the margin left of the
    /// rows, as tall as the marks shown.
    private var strike: CGRect {
        let height = CGFloat(shown) * Self.pitch
        return CGRect(
            x: 0, y: ((bounds.height - height) / 2).rounded(), width: Metrics.gutter, height: height)
    }

    /// The stretch around the message being read.
    private var centred: Int {
        (reading.flatMap(index(of:)) ?? orders.count - 1) - shown / 2
    }

    private func index(of order: UInt64) -> Int? {
        var (low, high) = (0, orders.count)
        while low < high {
            let middle = (low + high) / 2
            if orders[middle] < order { low = middle + 1 } else { high = middle }
        }
        return low < orders.count && orders[low] == order ? low : nil
    }

    private func arrange() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let shows = shown > 0
        margin.isHidden = !shows
        margin.frame = strike
        while marks.count > orders.count { marks.removeLast().removeFromSuperlayer() }
        while marks.count < orders.count {
            let mark = CALayer()
            mark.cornerRadius = Self.thickness / 2
            mark.frame = CGRect(
                x: Self.left, y: CGFloat(marks.count) * Self.pitch + 3, width: Self.width, height: Self.thickness)
            strip.addSublayer(mark)
            marks.append(mark)
        }
        fading.frame = CGRect(origin: .zero, size: strike.size)
        slide(to: pointed == nil ? centred : from)
        paint()
        CATransaction.commit()
        if !shows { leave() }
        updateTrackingAreas()
    }

    override func setFrameSize(_ size: NSSize) {
        let was = frame.size
        super.setFrameSize(size)
        if was != size { arrange() }
    }

    private func slide(to wanted: Int) {
        if pointed != nil, wanted != from, !pointing { return }
        let first = max(0, min(orders.count - shown, wanted))
        from = first
        let place = CGPoint(x: 0, y: -CGFloat(first) * Self.pitch)
        if strip.position != place {
            CATransaction.begin()
            CATransaction.setAnimationDuration(0.18)
            CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(name: .easeOut))
            strip.position = place
            CATransaction.commit()
        }
        fadeEnds()
    }

    /// An end with more marks past it fades; one with none is whole.
    private func fadeEnds() {
        let above = from > 0
        let below = from + shown < orders.count
        guard above || below, strike.height > 0 else {
            margin.mask = nil
            return
        }
        let ends = NSNumber(value: Self.fade / strike.height)
        let clear = CGColor(gray: 0, alpha: 0)
        let whole = CGColor(gray: 0, alpha: 1)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        fading.colors = [above ? clear : whole, whole, whole, below ? clear : whole]
        fading.locations = [0, ends, NSNumber(value: 1 - ends.doubleValue), 1]
        margin.mask = fading
        CATransaction.commit()
    }

    // MARK: - The lit mark

    /// Moves the light to the message under the mouse, else the one being
    /// read. Only the two marks it leaves and reaches change.
    private func light() {
        let now = pointed ?? reading
        CATransaction.begin()
        CATransaction.setAnimationDuration(0.12)
        CATransaction.setAnimationTimingFunction(CAMediaTimingFunction(name: .easeOut))
        effectiveAppearance.performAsCurrentDrawingAppearance {
            for order in Set([lit, now].compactMap { $0 }) {
                guard let index = index(of: order) else { continue }
                paint(marks[index], lit: order == now)
            }
        }
        CATransaction.commit()
        lit = now
    }

    private func paint() {
        lit = pointed ?? reading
        effectiveAppearance.performAsCurrentDrawingAppearance {
            for (mark, order) in zip(marks, orders) { paint(mark, lit: order == lit) }
        }
    }

    private func paint(_ mark: CALayer, lit: Bool) {
        mark.frame.size.width = lit ? Self.litWidth : Self.width
        mark.backgroundColor =
            (lit ? (pointed == nil ? Palette.nsMarkRead : Palette.nsText) : Palette.nsMark).cgColor
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        paint()
        CATransaction.commit()
    }

    // MARK: - The mouse

    /// The whole margin beside the marks; everything else is the chat's.
    override func hitTest(_ point: NSPoint) -> NSView? {
        shown > 0 && strike.contains(convert(point, from: superview)) ? self : nil
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        guard shown > 0 else { return }
        addTrackingArea(
            NSTrackingArea(
                rect: strike, options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow], owner: self))
    }

    override func mouseEntered(with event: NSEvent) { point(at: convert(event.locationInWindow, from: nil)) }
    override func mouseMoved(with event: NSEvent) { point(at: convert(event.locationInWindow, from: nil)) }
    override func mouseExited(with event: NSEvent) { leave() }

    override func mouseDown(with event: NSEvent) { pick(at: convert(event.locationInWindow, from: nil)) }

    /// A wheel over a chat with more marks than fit turns the ruler; over
    /// any other it scrolls the chat, as anywhere else.
    override func scrollWheel(with event: NSEvent) {
        guard shown < orders.count else { return super.scrollWheel(with: event) }
        let lines = event.hasPreciseScrollingDeltas ? 1 : Self.pitch
        rolled -= event.scrollingDeltaY * lines / Self.pitch
        let marks = rolled.rounded(.towardZero)
        guard marks != 0 else { return }
        rolled -= marks
        turn(by: Int(marks), at: convert(event.locationInWindow, from: nil))
    }

    override func viewDidHide() {
        super.viewDidHide()
        leave()
    }

    /// The mouse is at `place`: the nearest mark lights and its message
    /// shows beside it.
    func point(at place: CGPoint) {
        guard shown > 0 else { return }
        let within = Int(((place.y - strike.minY) / Self.pitch).rounded(.down))
        let index = from + max(0, min(shown - 1, within))
        let order = orders[index]
        guard order != quiet else { return }
        quiet = nil
        let entering = pointed == nil
        pointed = order
        chat?.readCards(around: index, again: entering)
        light()
        peek(at: index)
    }

    /// The message whose card is up, or will be once it is read.
    var shownCard: UInt64? { peekOrder }

    /// The middle of a message's mark, while the ruler shows it.
    func middle(of order: UInt64) -> CGPoint? {
        guard let index = index(of: order), (from..<(from + shown)).contains(index) else { return nil }
        return CGPoint(x: strike.midX, y: strike.minY + (CGFloat(index - from) + 0.5) * Self.pitch)
    }

    /// Goes to the message at `place`.
    func pick(at place: CGPoint) {
        quiet = nil
        point(at: place)
        guard let pointed else { return }
        quiet = pointed
        peekOrder = nil
        peekOverlay?.hide()
        go(pointed)
    }

    func turn(by marks: Int, at place: CGPoint) {
        pointing = true
        slide(to: from + marks)
        pointing = false
        quiet = nil
        point(at: place)
    }

    /// The ruler is being turned under the mouse.
    private var pointing = false

    func leave() {
        guard pointed != nil else { return }
        pointed = nil
        quiet = nil
        rolled = 0
        peekOrder = nil
        peekOverlay?.hide()
        slide(to: centred)
        light()
    }

    // MARK: - The card

    private func peek(at index: Int) {
        let overlay: MessagePeekOverlayView
        if let existing = peekOverlay {
            overlay = existing
        } else {
            overlay = MessagePeekOverlayView { [weak self] in self?.chat?.messageCard($0) }
            overlay.frame = bounds
            overlay.autoresizingMask = [.width, .height]
            addSubview(overlay)
            peekOverlay = overlay
        }
        let y = strike.minY + (CGFloat(index - from) + 0.5) * Self.pitch
        // It slides from mark to mark, and comes up where it is wanted.
        let slides = peekOrder != nil && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        let order = orders[index]
        peekOrder = order
        overlay.show(order: order, y: y, animate: slides)
    }

    // MARK: - VoiceOver

    override func isAccessibilityElement() -> Bool { shown > 0 }

    /// Every message, the ones past the ends of the ruler too.
    override func accessibilityChildren() -> [Any]? {
        guard shown > 0 else { return [] }
        if elements.isEmpty {
            elements = orders.indices.map { MarkElement(ruler: self, index: $0, order: orders[$0]) }
        }
        return elements
    }

    /// What a mark is called: its message, once read, and until then which
    /// of them it is.
    fileprivate func name(of order: UInt64, at index: Int) -> String {
        if let words = chat?.messageCard(order)?.text, !words.isEmpty { return words }
        chat?.readCards(around: index, again: false)
        return String(localized: "Message \(index + 1) of \(orders.count)")
    }

    /// Where a mark is on screen: at the ruler's end, for one past it.
    fileprivate func place(of index: Int) -> NSRect {
        let row = min(max(index - from, 0), max(0, shown - 1))
        let rect = CGRect(
            x: 0, y: strike.minY + CGFloat(row) * Self.pitch, width: Metrics.gutter, height: Self.pitch)
        return window?.convertToScreen(convert(rect, to: nil)) ?? .zero
    }
}

/// One message's mark, as VoiceOver reads and presses it. AppKit asks on
/// the main thread, which its class does not say.
private final class MarkElement: NSAccessibilityElement {
    weak var ruler: MessageRuler?
    let index: Int
    let order: UInt64

    init(ruler: MessageRuler, index: Int, order: UInt64) {
        self.ruler = ruler
        self.index = index
        self.order = order
        super.init()
        setAccessibilityRole(.button)
        setAccessibilityParent(ruler)
    }

    override func accessibilityLabel() -> String? {
        MainActor.assumeIsolated { [ruler, index, order] in ruler?.name(of: order, at: index) }
    }

    override func accessibilityFrame() -> NSRect {
        MainActor.assumeIsolated { [ruler, index] in ruler?.place(of: index) ?? .zero }
    }

    override func accessibilityPerformPress() -> Bool {
        MainActor.assumeIsolated { [ruler, order] in ruler?.go(order) }
        return true
    }
}

/// Pure-AppKit overlay that hosts the hover peek card beside the lit mark,
/// passing all mouse events through and observing `chat?.messageCard(_:)`
/// through `MacView`'s `ObservationCycle`.
@MainActor
private final class MessagePeekOverlayView: MacView {
    private static let cardWidth: CGFloat = 300
    private static let leftInset: CGFloat = 36
    private static let verticalInset: CGFloat = 8

    private let read: @MainActor (UInt64) -> MessageCard?
    private let cardView = MessagePeekCardView()
    private var order: UInt64?
    private var markY: CGFloat = 0
    private var pendingSlide = false
    private var shown = false

    init(read: @escaping @MainActor (UInt64) -> MessageCard?) {
        self.read = read
        super.init(frame: .zero)
        cardView.isHidden = true
        addSubview(cardView)
    }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func isAccessibilityElement() -> Bool { false }
    override func accessibilityChildren() -> [Any]? { [] }

    func show(order: UInt64, y: CGFloat, animate: Bool) {
        self.order = order
        self.markY = y
        self.pendingSlide = animate
        setNeedsUpdateProperties()
        updatePropertiesIfNeeded()
    }

    func hide() {
        order = nil
        pendingSlide = false
        leave()
        setNeedsUpdateProperties()
    }

    /// The card goes the way it came.
    private func leave() {
        guard shown else { return }
        shown = false
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
            cardView.isHidden = true
            return
        }
        NSAnimationContext.runAnimationGroup { context in
            context.duration = 0.1
            context.timingFunction = CAMediaTimingFunction(name: .easeOut)
            cardView.animator().frame = cardView.frame.offsetBy(dx: -3, dy: 0)
            cardView.animator().alphaValue = 0
        } completionHandler: { [weak self] in
            MainActor.assumeIsolated {
                guard let self, !self.shown else { return }
                self.cardView.isHidden = true
            }
        }
    }

    override func updateProperties() {
        super.updateProperties()
        guard let order, let card = read(order) else {
            leave()
            return
        }
        cardView.configure(card)
        let target = cardFrame(forHeight: cardView.preferredHeight(forWidth: Self.cardWidth))
        let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        if !shown {
            shown = true
            cardView.isHidden = false
            if reduceMotion {
                cardView.frame = target
                cardView.alphaValue = 1
            } else {
                // Through the animator, which would otherwise go on taking
                // the last card away.
                NSAnimationContext.runAnimationGroup { context in
                    context.duration = 0
                    cardView.animator().frame = target.offsetBy(dx: -3, dy: 0)
                    cardView.animator().alphaValue = 0
                }
                NSAnimationContext.runAnimationGroup { context in
                    context.duration = 0.1
                    context.timingFunction = CAMediaTimingFunction(name: .easeOut)
                    cardView.animator().frame = target
                    cardView.animator().alphaValue = 1
                }
            }
        } else if pendingSlide && !reduceMotion {
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0.1
                context.timingFunction = CAMediaTimingFunction(name: .easeOut)
                cardView.animator().frame = target
            }
        } else {
            cardView.frame = target
        }
        pendingSlide = false
    }

    override func layout() {
        super.layout()
        guard shown, !cardView.isHidden else { return }
        cardView.frame = cardFrame(forHeight: cardView.preferredHeight(forWidth: Self.cardWidth))
    }

    private func cardFrame(forHeight height: CGFloat) -> NSRect {
        let top = max(Self.verticalInset, min(bounds.height - height - Self.verticalInset, markY - height / 2))
        return NSRect(x: Self.leftInset, y: top, width: Self.cardWidth, height: height)
    }
}

/// The card beside the mark pointed at: the message, when it was sent, and
/// how its answer starts.
@MainActor
private final class MessagePeekCardView: MacView {
    private let titleLabel = MacLabel(
        "", size: .body, weight: .medium, color: Palette.nsText, lines: 2, lineBreakMode: .byTruncatingTail)
    private let timeLabel = MacLabel("", size: .caption, color: Palette.nsTextTertiary, lines: 1)
    private let answerLabel = MacLabel(
        "", size: .meta, color: Palette.nsTextSecondary, lines: 2, lineBreakMode: .byTruncatingTail)

    override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        layer?.cornerRadius = Radius.card
        layer?.cornerCurve = .continuous
        layer?.borderWidth = 1
        elevation = .floating

        titleLabel.cell?.wraps = true
        titleLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        timeLabel.setContentHuggingPriority(.required, for: .horizontal)
        timeLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
        answerLabel.cell?.wraps = true
        answerLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let head = MacHStackView(
            spacing: 12,
            alignment: .firstBaseline,
            arrangedSubviews: [titleLabel, timeLabel]
        )
        let stack = MacVStackView(
            spacing: 3,
            alignment: .leading,
            insets: NSEdgeInsets(top: 9, left: 12, bottom: 10, right: 12),
            arrangedSubviews: [head, answerLabel]
        )
        addPinnedSubview(stack)
        NSLayoutConstraint.activate([
            head.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -24),
            answerLabel.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -24),
        ])
        applyAppearance()
    }

    func configure(_ card: MessageCard) {
        titleLabel.stringValue = card.text.isEmpty ? String(localized: "Attachment") : card.text
        timeLabel.stringValue = ChatWords.sent(Date(milliseconds: card.atMs), now: Date())
        answerLabel.stringValue = card.answer
        answerLabel.isHidden = card.answer.isEmpty
    }

    func preferredHeight(forWidth width: CGFloat) -> CGFloat {
        let inner = max(1, width - 24)
        let timeWidth = timeLabel.intrinsicContentSize.width
        let titleWidth = max(1, inner - timeWidth - 12)
        let titleHeight = measuredHeight(of: titleLabel, width: titleWidth)
        let timeHeight = timeLabel.intrinsicContentSize.height
        var total = 9 + max(titleHeight, timeHeight) + 10
        if !answerLabel.isHidden {
            total += 3 + measuredHeight(of: answerLabel, width: inner)
        }
        return ceil(total)
    }

    private func measuredHeight(of label: NSTextField, width: CGFloat) -> CGFloat {
        guard let cell = label.cell else { return 0 }
        let single = cell.cellSize(forBounds: NSRect(x: 0, y: 0, width: CGFloat.greatestFiniteMagnitude, height: 1000)).height
        let full = cell.cellSize(forBounds: NSRect(x: 0, y: 0, width: width, height: 1000)).height
        let cap = label.maximumNumberOfLines > 0 ? single * CGFloat(label.maximumNumberOfLines) : full
        return min(full, cap)
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(Palette.nsCard)
        layer?.borderColor = resolvedCGColor(Palette.nsLine)
    }
}
