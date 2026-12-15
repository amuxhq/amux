import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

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
    private let peek = MessagePeek()
    private var card: NSView?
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
    var shownCard: UInt64? { peek.order }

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
        peek.order = nil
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
        peek.order = nil
        slide(to: centred)
        light()
    }

    // MARK: - The card

    private func peek(at index: Int) {
        if card == nil {
            let card = PeekHost(rootView: MessagePeekView(peek: peek) { [weak self] in self?.chat?.messageCard($0) })
            card.sizingOptions = []
            card.frame = bounds
            card.autoresizingMask = [.width, .height]
            addSubview(card)
            self.card = card
        }
        let y = strike.minY + (CGFloat(index - from) + 0.5) * Self.pitch
        // It slides from mark to mark, and comes up where it is wanted.
        let slides = peek.order != nil && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        withAnimation(slides ? .easeOut(duration: 0.1) : nil) { peek.y = y }
        peek.order = orders[index]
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

/// Which message's card is up, and how far down the feed its mark is.
@MainActor
@Observable
private final class MessagePeek {
    var order: UInt64?
    var y: CGFloat = 0
}

/// The card's window onto the feed, which the mouse passes through.
private final class PeekHost: NSHostingView<MessagePeekView> {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// The card beside the mark pointed at: the message, when it was sent and
/// how its answer starts. A message not read yet has none until it is.
private struct MessagePeekView: View {
    let peek: MessagePeek
    let read: @MainActor (UInt64) -> MessageCard?

    var body: some View {
        let card = peek.order.flatMap(read)
        BesideMark(y: peek.y) {
            if let card {
                MessagePeekCard(card: card).transition(.opacity.combined(with: .offset(x: -3)))
            }
        }
        .animation(.easeOut(duration: 0.1), value: card == nil)
        .accessibilityHidden(true)
    }
}

/// Stands the card past the lit mark, level with it and whole in the feed.
private struct BesideMark: Layout {
    /// The middle of the mark.
    var y: CGFloat

    var animatableData: CGFloat {
        get { y }
        set { y = newValue }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let (left, inset): (CGFloat, CGFloat) = (36, 8)
        for card in subviews {
            let height = card.sizeThatFits(.unspecified).height
            let top = max(inset, min(bounds.height - height - inset, y - height / 2))
            card.place(at: CGPoint(x: bounds.minX + left, y: bounds.minY + top), proposal: .unspecified)
        }
    }
}

private struct MessagePeekCard: View {
    let card: MessageCard

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(card.text.isEmpty ? String(localized: "Attachment") : card.text)
                    .font(.ui(.body, weight: .medium)).foregroundStyle(Palette.text)
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(ChatWords.sent(Date(milliseconds: card.atMs), now: Date()))
                    .font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
                    .fixedSize()
            }
            if !card.answer.isEmpty {
                Text(card.answer).font(.ui(.meta)).foregroundStyle(Palette.textSecondary).lineLimit(2)
            }
        }
        .padding(EdgeInsets(top: 9, leading: 12, bottom: 10, trailing: 12))
        .frame(width: 300, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
        .elevation(.floating)
    }
}
