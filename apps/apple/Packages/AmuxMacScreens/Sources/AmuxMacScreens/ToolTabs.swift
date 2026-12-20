import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

/// A tab in the tool column's strip.
struct ToolTabItem: Identifiable {
    let id: UInt64
    /// None for a new tab, which is no tool yet.
    let symbol: AmuxIcon?
    let title: String
    /// What the tab's terminal does, or how its last command went.
    var standing = Standing.quiet
    let close: @MainActor () -> Void

    enum Standing: Equatable {
        case quiet, working
        case failed(Int32)

        init(_ item: AmuxAppCore.TerminalItem?) {
            self = switch item {
            case let item? where item.state == .running: .working
            case let item?: item.exitCode.map { $0 == 0 ? .quiet : .failed($0) } ?? .quiet
            case nil: .quiet
            }
        }
    }
}

/// Tabs side by side, each as wide as its title up to a limit. When they
/// don't fit, the widest give way first, to the narrowest a title reads at.
enum TabRow {
    static let gap: CGFloat = 4
    static let narrowest: CGFloat = 104
    static let widest: CGFloat = 200

    /// The room `count` tabs take at their narrowest.
    static func least(_ count: Int) -> CGFloat { max(0, CGFloat(count) * (narrowest + gap) - gap) }

    /// How far a strip of `count` tabs at their narrowest scrolls to have
    /// the one at `index` wholly in `room`: no further than it must from
    /// where it is, so a tab in view stays under the pointer that chose it.
    static func offset(showing index: Int, of count: Int, in room: CGFloat, from now: CGFloat) -> CGFloat {
        let start = CGFloat(index) * (narrowest + gap)
        let shown = min(max(now, start + narrowest - room), start)
        return max(0, min(shown, least(count) - room))
    }

    /// The tabs' widths in `room`, from the ones they would have.
    static func widths(_ ideal: [CGFloat], in room: CGFloat) -> [CGFloat] {
        let ideal = ideal.map { min($0, widest) }
        var left = room - gap * CGFloat(max(0, ideal.count - 1))
        guard ideal.reduce(0, +) > left else { return ideal }
        // Scrolling: all one width, so where each lies is known.
        guard least(ideal.count) < room else { return ideal.map { _ in narrowest } }
        // The narrowest first: each has an even share of what is left, and
        // what it doesn't need goes to the wider ones after it.
        var widths = ideal
        for (done, at) in ideal.indices.sorted(by: { ideal[$0] < ideal[$1] }).enumerated() {
            let share = left / CGFloat(ideal.count - done)
            widths[at] = min(ideal[at], max(share, narrowest))
            left -= widths[at]
        }
        return widths
    }
}

/// The tool column's tabs on the title row above it. Each is as wide as its
/// title, with the + for a new one straight after the last, as a browser
/// has it; what belongs to the whole column (`endView`) keeps to the far right.
/// Tabs that no longer fit narrow together, and past their narrowest the
/// strip scrolls, the + staying in view at its end.
final class ToolStripView: MacView {
    private let scrollView = TabStripClipView()
    private var tabsDocument: NSView { scrollView.tabs }
    private let plusButton: MacBarButton
    private var endView: NSView?

    private var tabs: [ToolTabItem] = []
    private var selected: UInt64?
    private var selectAction: @MainActor (UInt64) -> Void = { _ in }
    private var newTabAction: @MainActor () -> Void = {}
    private var tabViews: [ToolTabView] = []
    private var lastLayoutRoom: CGFloat = 0

    init(endView: NSView? = nil) {
        self.plusButton = MacBarButton(symbol: .plus, help: "New Tab", size: 15)
        self.endView = endView
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(height: 28)

        scrollView.translatesAutoresizingMaskIntoConstraints = true

        plusButton.translatesAutoresizingMaskIntoConstraints = true
        plusButton.onClick = { [weak self] in self?.newTabAction() }

        addSubview(scrollView)
        addSubview(plusButton)
        if let endView {
            endView.translatesAutoresizingMaskIntoConstraints = true
            addSubview(endView)
        }
    }

    func setEndView(_ view: NSView?) {
        guard endView !== view else { return }
        endView?.removeFromSuperview()
        endView = view
        if let view {
            view.translatesAutoresizingMaskIntoConstraints = true
            addSubview(view)
        }
        needsLayout = true
    }

    func update(
        tabs: [ToolTabItem],
        selected: UInt64?,
        select: @escaping @MainActor (UInt64) -> Void,
        newTab: @escaping @MainActor () -> Void
    ) {
        let selectionChanged = self.selected != selected
        let countChanged = self.tabs.count != tabs.count
        self.tabs = tabs
        self.selected = selected
        self.selectAction = select
        self.newTabAction = newTab

        while tabViews.count < tabs.count {
            let tabView = ToolTabView()
            tabsDocument.addSubview(tabView)
            tabViews.append(tabView)
        }
        while tabViews.count > tabs.count {
            tabViews.removeLast().removeFromSuperview()
        }
        for (index, item) in tabs.enumerated() {
            let id = item.id
            tabViews[index].update(item: item, selected: id == selected) { [weak self] in
                self?.selectAction(id)
            }
        }
        plusButton.isHidden = tabs.isEmpty
        needsLayout = true
        if selectionChanged || countChanged {
            layoutSubtreeIfNeeded()
            revealSelected()
        }
    }

    override func layout() {
        super.layout()
        let leadingPad: CGFloat = 8
        let endGap: CGFloat = 4
        let height = bounds.height

        var endWidth: CGFloat = 0
        if let endView, !endView.isHidden {
            let fitting = endView.fittingSize
            endWidth = max(fitting.width, 0)
            let endHeight = min(height, fitting.height > 0 ? fitting.height : height)
            let target = CGRect(
                x: bounds.width - endWidth,
                y: ((height - endHeight) / 2).rounded(),
                width: endWidth,
                height: endHeight
            )
            if endView.frame != target { endView.frame = target }
        }

        let areaWidth = max(0, bounds.width - leadingPad - (endWidth > 0 ? endWidth + endGap : 0))
        let plusSpace: CGFloat = tabs.isEmpty ? 0 : 32
        let room = max(0, areaWidth - plusSpace)
        let least = TabRow.least(tabs.count)
        let ideals = tabViews.map { $0.idealWidth() }
        let widths = TabRow.widths(ideals, in: room)

        var x: CGFloat = 0
        for (tabView, width) in zip(tabViews, widths) {
            tabView.frame = CGRect(x: x, y: 0, width: width, height: 28)
            x += width + TabRow.gap
        }
        let contentWidth = max(0, x - (tabs.isEmpty ? 0 : TabRow.gap))
        let scrolls = least > room
        let scrollWidth = scrolls ? room : min(room, contentWidth)

        scrollView.frame = CGRect(x: leadingPad, y: ((height - 28) / 2).rounded(), width: scrollWidth, height: 28)
        scrollView.contentWidth = max(contentWidth, scrollWidth)

        if !tabs.isEmpty {
            plusButton.frame = CGRect(
                x: scrollView.frame.maxX + 4,
                y: ((height - 26) / 2).rounded(),
                width: 28,
                height: 26
            )
        }

        if scrolls {
            if abs(room - lastLayoutRoom) >= 0.5 {
                lastLayoutRoom = room
                revealSelected()
            }
        } else {
            lastLayoutRoom = room
            scrollView.offset = 0
        }
    }

    private func revealSelected() {
        let room = scrollView.bounds.width
        guard room > 0, TabRow.least(tabs.count) > room,
            let at = tabs.firstIndex(where: { $0.id == selected })
        else { return }
        let current = scrollView.offset
        let target = TabRow.offset(showing: at, of: tabs.count, in: room, from: current)
        if abs(target - current) >= 0.5 { scrollView.offset = target }
    }
}

/// The tabs, clipped to the room they have and scrolled sideways when they
/// need more. Not an `NSScrollView`: the strip sits in the window's title
/// bar, where the system gives a scroll view its title-bar edge treatment and
/// hides what it holds.
private final class TabStripClipView: MacView {
    let tabs = MacView()

    /// How wide the tabs are laid out, past the room when they scroll.
    var contentWidth: CGFloat = 0 {
        didSet { place() }
    }

    /// How far the tabs are scrolled, from the first.
    var offset: CGFloat = 0 {
        didSet { place() }
    }

    override init(frame: NSRect = .zero) {
        super.init(frame: frame)
        layer?.masksToBounds = true
        tabs.translatesAutoresizingMaskIntoConstraints = true
        addSubview(tabs)
    }

    override func layout() {
        super.layout()
        place()
    }

    private var furthest: CGFloat { max(0, contentWidth - bounds.width) }

    private func place() {
        let x = -min(max(0, offset), furthest)
        let frame = CGRect(x: x, y: 0, width: contentWidth, height: bounds.height)
        if tabs.frame != frame { tabs.frame = frame }
    }

    override func scrollWheel(with event: NSEvent) {
        guard furthest > 0 else { return super.scrollWheel(with: event) }
        let delta = abs(event.scrollingDeltaX) >= abs(event.scrollingDeltaY)
            ? event.scrollingDeltaX : event.scrollingDeltaY
        let scale: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 20
        offset = min(furthest, max(0, offset - delta * scale))
    }
}

/// One of the tool column's tabs. The one showing is raised off the frame
/// as the sidebar's open row is; the others are words, and fill under the
/// pointer. Every tab keeps its close button in view, so none is hunted for
/// and no title moves as the pointer passes.
final class ToolTabView: MacView {
    private var item = ToolTabItem(id: 0, symbol: nil, title: "", close: {})
    private var selected = false
    private var selectAction: @MainActor () -> Void = {}
    private var hovered = false
    private var trackingArea: NSTrackingArea?

    private var spinner: NSProgressIndicator?
    private let iconView = MacIconView(.review, size: 14, tint: Palette.nsTextSecondary)
    private let titleLabel = MacLabel("", size: .body, color: Palette.nsTextSecondary, lines: 1)
    private let failedLabel = MacLabel("", size: .meta, color: Palette.nsFailure, lines: 1)
    private let closeIcon = MacIconView(.x, size: 12, tint: Palette.nsTextTertiary, optical: false)
    private let closeButton: MacButton

    init() {
        let closeHolder = NSView()
        closeHolder.translatesAutoresizingMaskIntoConstraints = false
        closeHolder.addSubview(closeIcon)
        closeIcon.center(in: closeHolder)
        self.closeButton = MacButton(label: "Close Tab", help: "Close Tab", cornerRadius: Radius.tag, content: closeHolder)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = true
        layer?.cornerRadius = Radius.control
        layer?.cornerCurve = .continuous

        iconView.translatesAutoresizingMaskIntoConstraints = true
        titleLabel.translatesAutoresizingMaskIntoConstraints = true
        failedLabel.translatesAutoresizingMaskIntoConstraints = true
        closeButton.translatesAutoresizingMaskIntoConstraints = true
        closeButton.onClick = { [weak self] in self?.item.close() }

        addSubview(iconView)
        addSubview(titleLabel)
        addSubview(failedLabel)
        addSubview(closeButton)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }

    func update(item: ToolTabItem, selected: Bool, select: @escaping @MainActor () -> Void) {
        self.item = item
        self.selected = selected
        self.selectAction = select

        if item.standing == .working {
            if spinner == nil {
                let s = NSProgressIndicator()
                s.style = .spinning
                s.controlSize = .mini
                s.startAnimation(nil)
                addSubview(s)
                spinner = s
            }
            iconView.isHidden = true
        } else {
            spinner?.stopAnimation(nil)
            spinner?.removeFromSuperview()
            spinner = nil
            if let symbol = item.symbol {
                iconView.glyph = .icon(symbol)
                iconView.isHidden = false
            } else {
                iconView.isHidden = true
            }
        }

        titleLabel.stringValue = item.title
        if case .failed(let code) = item.standing {
            failedLabel.stringValue = "exit \(code)"
            failedLabel.isHidden = false
        } else {
            failedLabel.isHidden = true
        }
        closeButton.setAccessibilityLabel("Close \(item.title)")
        setAccessibilityLabel(item.title)
        setAccessibilityValue(selected ? "selected" : nil)

        applyStyle()
        needsLayout = true
    }

    func idealWidth() -> CGFloat {
        var width: CGFloat = 10 + 5 + 18 // leading + trailing + close button
        if spinner != nil || !iconView.isHidden {
            width += 14 + 6
        }
        // What the labels' cells draw in, padding included; a single-line
        // label's intrinsic width comes out a few points short of it, and
        // the title would be cut.
        width += Self.drawn(titleLabel) + 6
        if !failedLabel.isHidden {
            width += Self.drawn(failedLabel) + 6
        }
        return width
    }

    private static func drawn(_ label: NSTextField) -> CGFloat {
        ceil(label.cell?.cellSize.width ?? label.intrinsicContentSize.width)
    }

    override func layout() {
        super.layout()
        let h = bounds.height
        var x: CGFloat = 10

        if let spinner {
            spinner.frame = CGRect(x: x, y: ((h - 14) / 2).rounded(), width: 14, height: 14)
            x += 14 + 6
        } else if !iconView.isHidden {
            iconView.frame = CGRect(x: x, y: ((h - 14) / 2).rounded(), width: 14, height: 14)
            x += 14 + 6
        }

        var right = bounds.width - 5
        closeButton.frame = CGRect(x: right - 18, y: ((h - 18) / 2).rounded(), width: 18, height: 18)
        right -= 18 + 6

        if !failedLabel.isHidden {
            let fw = Self.drawn(failedLabel)
            let fh = ceil(failedLabel.intrinsicContentSize.height)
            failedLabel.frame = CGRect(x: right - fw, y: ((h - fh) / 2).rounded(), width: fw, height: fh)
            right -= fw + 6
        }

        let th = ceil(titleLabel.intrinsicContentSize.height)
        titleLabel.frame = CGRect(x: x, y: ((h - th) / 2).rounded(), width: max(0, right - x), height: th)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        hovered = true
        applyStyle()
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        hovered = false
        applyStyle()
    }

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        guard !closeButton.frame.contains(point) else { return }
        selectAction()
    }

    override func accessibilityPerformPress() -> Bool {
        selectAction()
        return true
    }

    override func applyAppearance() {
        super.applyAppearance()
        applyStyle()
    }

    private func applyStyle() {
        iconView.tint = selected ? Palette.nsText : Palette.nsTextSecondary
        titleLabel.textColor = selected ? Palette.nsText : Palette.nsTextSecondary
        closeIcon.tint = selected || hovered ? Palette.nsTextSecondary : Palette.nsTextTertiary
        if selected {
            layer?.backgroundColor = resolvedCGColor(Palette.nsSelection)
            layer?.borderColor = resolvedCGColor(Palette.nsSelectionRing)
            layer?.borderWidth = 0.5
        } else if hovered {
            layer?.backgroundColor = resolvedCGColor(Palette.nsHover)
            layer?.borderColor = nil
            layer?.borderWidth = 0
        } else {
            layer?.backgroundColor = nil
            layer?.borderColor = nil
            layer?.borderWidth = 0
        }
    }
}
