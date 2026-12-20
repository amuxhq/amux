import AmuxMirror
import AppKit

/// Base `NSView` for amux Mac screens: flipped top-left coordinates
/// (`isFlipped = true`), layer-backed (`wantsLayer = true`), automatic
/// `CALayer` appearance refresh, and `@Observable` `Parts<Whole>` tracking via
/// `updateProperties()` — matching UIKit's iOS 26 lifecycle.
open class MacView: NSView {
    private lazy var observation = ObservationCycle(
        onInvalidate: { [weak self] in self?.needsLayout = true },
        run: { [weak self] in self?.updateProperties() }
    )

    public override init(frame frameRect: NSRect = .zero) {
        super.init(frame: frameRect)
        wantsLayer = true
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported; build views in code")
    }

    // AppKit asks this constantly while it lays out and draws; isolated, each
    // ask would pay a check that it is on the main actor.
    nonisolated open override var isFlipped: Bool { true }

    /// A press on a window behind another both brings it forward and does
    /// what it was aimed at, as in the system's own sidebars and title bars:
    /// clicking a chat row or a title-row button in the background window
    /// should not take a second click.
    open override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    open override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window != nil {
            applyAppearance()
            observation.mount()
        } else {
            observation.unmount()
        }
    }

    open override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyAppearance()
    }

    open override func layout() {
        observation.updateIfNeeded()
        super.layout()
    }

    /// Override to refresh `CGColor` layer backgrounds, borders, or shadows
    /// when macOS appearance (Light/Dark Aqua) changes.
    open func applyAppearance() {}

    /// Override to read `DeskMirror` / `Parts<Whole>` state and apply it
    /// idempotently to subviews. Runs inside `withObservationTracking`.
    open func updateProperties() {}

    public func setNeedsUpdateProperties() {
        observation.setNeedsUpdate()
    }

    public func updatePropertiesIfNeeded() {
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

/// Base `NSViewController` for amux Mac screens.
///
/// Screens build subviews once in `viewDidLoad()` and apply reactive state
/// idempotently in `updateProperties()`.
open class MacViewController: NSViewController {
    private lazy var observation = ObservationCycle(
        onInvalidate: { [weak self] in self?.viewIfLoaded?.needsLayout = true },
        run: { [weak self] in self?.updateProperties() }
    )

    public init() {
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported; build view controllers in code")
    }

    open override func loadView() {
        view = ControllerRootView { [weak self] attached in
            guard let self else { return }
            if attached {
                self.applyAppearance()
                self.observation.mount()
            } else {
                self.observation.unmount()
            }
        } onAppearance: { [weak self] in
            self?.applyAppearance()
        } onLayout: { [weak self] in
            self?.observation.updateIfNeeded()
        }
    }

    open func applyAppearance() {}

    open func updateProperties() {}

    public func setNeedsUpdateProperties() {
        observation.setNeedsUpdate()
    }

    public func updatePropertiesIfNeeded() {
        observation.updateIfNeeded()
    }

    private final class ControllerRootView: NSView {
        let onWindow: (Bool) -> Void
        let onAppearance: () -> Void
        let onLayout: () -> Void

        init(
            onWindow: @escaping (Bool) -> Void,
            onAppearance: @escaping () -> Void,
            onLayout: @escaping () -> Void
        ) {
            self.onWindow = onWindow
            self.onAppearance = onAppearance
            self.onLayout = onLayout
            super.init(frame: .zero)
            wantsLayer = true
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override var isFlipped: Bool { true }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            onWindow(window != nil)
        }

        override func viewDidChangeEffectiveAppearance() {
            super.viewDidChangeEffectiveAppearance()
            onAppearance()
        }

        override func layout() {
            onLayout()
            super.layout()
        }
    }
}
