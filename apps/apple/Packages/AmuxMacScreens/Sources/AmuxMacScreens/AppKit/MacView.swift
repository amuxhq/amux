import AmuxMirror
import AppKit

/// Implemented by non-`MacView` views (such as `NSScrollView` or `NSTextView`
/// subclasses) that need to pause timers, observation, focus, or editability
/// when their enclosing kept surface moves behind the active surface.
@MainActor
public protocol SurfaceActiveAware: AnyObject {
    func setSurfaceActive(_ active: Bool)
}

/// Base `NSView` for amux Mac screens: flipped top-left coordinates
/// (`isFlipped = true`), layer-backed (`wantsLayer = true`) with 8-bit
/// `RGBA8Uint` backing layers, automatic `CALayer` appearance refresh,
/// kept-surface active gating, and `@Observable` `Parts<Whole>` tracking via
/// `updateProperties()` — matching UIKit's iOS 26 lifecycle.
open class MacView: NSView, SurfaceActiveAware {
    private lazy var observation = ObservationCycle(
        run: { [weak self] in self?.updateProperties() }
    )

    /// Whether this view's enclosing surface is currently active in front.
    /// Inactive surfaces stay mounted, hidden, so their views are as they
    /// were left, while observation, timers and focus pause.
    public private(set) var isSurfaceActive: Bool = true

    /// The shadow the view casts. AppKit clears a shadow set on the layer
    /// itself when the view joins a window, so it is put on again then.
    var elevation: Elevation? {
        didSet { elevation?.apply(to: layer) }
    }

    public override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        wantsLayer = true
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported; build views in code")
    }

    open override func makeBackingLayer() -> CALayer {
        let layer = super.makeBackingLayer()
        layer.contentsFormat = .RGBA8Uint
        return layer
    }

    // AppKit asks this constantly while it lays out and draws; isolated, each
    // ask would pay a check that it is on the main actor.
    nonisolated open override var isFlipped: Bool { true }

    /// A press on a window behind another both brings it forward and does
    /// what it was aimed at, as in the system's own sidebars and title bars:
    /// clicking a chat row or a title-row button in the background window
    /// should not take a second click.
    open override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    open override func hitTest(_ point: NSPoint) -> NSView? {
        guard isSurfaceActive else { return nil }
        return super.hitTest(point)
    }

    open override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            let active = inheritedSurfaceActive()
            if isSurfaceActive != active {
                isSurfaceActive = active
                didChangeSurfaceActive(active)
                propagateSurfaceActive(active)
            }
            applyAppearance()
            elevation?.apply(to: layer)
            if isSurfaceActive {
                observation.mount()
            } else {
                observation.unmount()
            }
        } else {
            observation.unmount()
        }
    }

    open override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyAppearance()
    }

    open override func layoutSubtreeIfNeeded() {
        ObservationCycle.flushPending()
        super.layoutSubtreeIfNeeded()
    }

    open override func layout() {
        if isSurfaceActive {
            observation.updateIfNeeded()
        }
        super.layout()
    }

    /// Updates active state for this view and all descendants.
    open func setSurfaceActive(_ active: Bool) {
        guard isSurfaceActive != active else { return }
        isSurfaceActive = active
        if window != nil {
            if active {
                observation.mount()
            } else {
                observation.unmount()
            }
        }
        didChangeSurfaceActive(active)
        propagateSurfaceActive(active)
    }

    /// Override to pause/resume timers, dismiss popovers/sheets, or mount/unmount
    /// focus targets when this view's enclosing surface becomes active or inactive.
    open func didChangeSurfaceActive(_ active: Bool) {}

    /// Override in containers that cache inactive subviews so activating the
    /// container only activates its currently visible child.
    open func propagateSurfaceActive(_ active: Bool) {
        propagateSurfaceActive(active, in: self)
    }

    private func inheritedSurfaceActive() -> Bool {
        var view = superview
        while let current = view {
            if let mac = current as? MacView {
                return mac.isSurfaceActive
            }
            view = current.superview
        }
        return true
    }

    private func propagateSurfaceActive(_ active: Bool, in root: NSView) {
        for child in root.subviews {
            if let aware = child as? any SurfaceActiveAware {
                aware.setSurfaceActive(active)
            } else {
                propagateSurfaceActive(active, in: child)
            }
        }
    }

    /// Override to refresh `CGColor` layer backgrounds, borders, or shadows
    /// when macOS appearance (Light/Dark Aqua) changes.
    open func applyAppearance() {}

    /// Override to read `DeskMirror` / `Parts<Whole>` state and apply it
    /// idempotently to subviews. Runs inside `withObservationTracking`.
    open func updateProperties() {}

    public func setNeedsUpdateProperties() {
        needsLayout = true
        observation.setNeedsUpdate()
    }

    public func updatePropertiesIfNeeded() {
        guard isSurfaceActive else { return }
        observation.updateIfNeeded()
    }

    /// Resolves a dynamic `NSColor` against this view's current
    /// `effectiveAppearance` to produce a `CGColor` for Core Animation layers.
    public func resolvedCGColor(_ color: NSColor) -> CGColor {
        var resolved: CGColor = color.cgColor
        effectiveAppearance.performAsCurrentDrawingAppearance {
            resolved = color.cgColor
        }
        return resolved
    }
}

/// Hosts keyed surfaces, the active one showing and the rest hidden, so
/// switching back to a visited surface finds its views laid out and as they
/// were left, while observation, timers and focus pause on the others.
@MainActor
final class MacSurfaceDeck<Key: Hashable>: MacView {
    private let ground: NSColor
    private var entries: [Key: (wrapper: MacSurfaceView, content: NSView)] = [:]
    private(set) var activeKey: Key?

    init(ground: NSColor) {
        self.ground = ground
        super.init(frame: .zero)
        layer?.masksToBounds = true
        applyAppearance()
    }

    var activeContent: NSView? {
        activeKey.flatMap { entries[$0]?.content }
    }

    func content(for key: Key) -> NSView? {
        entries[key]?.content
    }

    @discardableResult
    func show(_ key: Key, make: () -> NSView) -> NSView {
        let entry: (wrapper: MacSurfaceView, content: NSView)
        if let existing = entries[key] {
            entry = existing
        } else {
            let content = make()
            let wrapper = MacSurfaceView(fill: ground, clipsToBounds: true)
            wrapper.translatesAutoresizingMaskIntoConstraints = true
            wrapper.frame = bounds
            wrapper.addPinnedSubview(content)
            addSubview(wrapper)
            entry = (wrapper, content)
            entries[key] = entry
        }

        if entry.wrapper.frame != bounds {
            entry.wrapper.frame = bounds
        }
        if activeKey != key {
            if let oldKey = activeKey, let old = entries[oldKey] {
                deactivate(old.wrapper)
            }
            activeKey = key
        }
        for (otherKey, other) in entries where otherKey != key {
            deactivate(other.wrapper)
        }
        activate(entry.wrapper)
        return entry.content
    }

    func deactivateAll() {
        activeKey = nil
        for (_, entry) in entries {
            deactivate(entry.wrapper)
        }
    }

    func prune(keeping predicate: (Key) -> Bool) {
        for (key, entry) in entries where !predicate(key) {
            deactivate(entry.wrapper)
            entry.wrapper.removeFromSuperview()
            entries.removeValue(forKey: key)
            if activeKey == key { activeKey = nil }
        }
    }

    override func layout() {
        super.layout()
        if let activeKey, let entry = entries[activeKey], entry.wrapper.frame != bounds {
            entry.wrapper.frame = bounds
        }
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = resolvedCGColor(ground)
    }

    override func propagateSurfaceActive(_ active: Bool) {
        for (key, entry) in entries {
            if active && key == activeKey {
                activate(entry.wrapper)
            } else {
                deactivate(entry.wrapper)
            }
        }
    }

    private func activate(_ wrapper: MacSurfaceView) {
        if wrapper.isHidden { wrapper.isHidden = false }
        if wrapper.layer?.zPosition != 1 { wrapper.layer?.zPosition = 1 }
        if wrapper.isAccessibilityHidden() { wrapper.setAccessibilityHidden(false) }
        wrapper.setSurfaceActive(isSurfaceActive)
    }

    private func deactivate(_ wrapper: MacSurfaceView) {
        if let responder = window?.firstResponder as? NSView, responder.isDescendant(of: wrapper) {
            window?.makeFirstResponder(nil)
        }
        if wrapper.layer?.zPosition != 0 { wrapper.layer?.zPosition = 0 }
        // Tooltips and pointer tracking go by a view's place, not by what
        // covers it: a page left showing behind would answer for this one.
        wrapper.isHidden = true
        if !wrapper.isAccessibilityHidden() { wrapper.setAccessibilityHidden(true) }
        wrapper.setSurfaceActive(false)
    }
}
