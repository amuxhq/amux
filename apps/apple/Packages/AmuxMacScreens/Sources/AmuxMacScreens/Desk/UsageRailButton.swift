import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// Usage at the foot of the rail: the way to the Usage part, and while the
/// pointer rests on it, every account signed in to and what is left of it,
/// beside it over the window.
public final class UsageRailButtonView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing

    private let iconView = MacIconView(.usage, size: 18, tint: Palette.nsTextSecondary, optical: false)
    private var isHovered = false
    private var isPressed = false
    private var isPopoverHovered = false
    private var isSelected = false
    private var signedInAccounts: [UsageAccount] = []
    private var trackingArea: NSTrackingArea?

    private var glanceTask: Task<Void, Never>?
    private var glanceWindow: GlancePanel?
    private var glancePopoverView: UsagePopoverView?
    private var clockTimer: Timer?

    public init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        constrainSize(width: Metrics.railButton, height: Metrics.railButton)
        layer?.cornerRadius = Radius.rail
        layer?.cornerCurve = .continuous

        addSubview(iconView)
        iconView.center(in: self)

        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }

    isolated deinit {
        glanceTask?.cancel()
        clockTimer?.invalidate()
        hideGlance(animated: false)
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            glanceTask?.cancel()
            clockTimer?.invalidate()
            clockTimer = nil
            hideGlance(animated: false)
        }
    }

    public override func updateTrackingAreas() {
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

    public override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        isHovered = true
        applyAppearance()
        scheduleGlance()
    }

    public override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        isHovered = false
        isPressed = false
        applyAppearance()
        scheduleGlance()
    }

    public override func mouseDown(with event: NSEvent) {
        isPressed = true
        applyAppearance()
    }

    public override func mouseUp(with event: NSEvent) {
        let wasPressed = isPressed
        isPressed = false
        applyAppearance()
        if wasPressed && bounds.contains(convert(event.locationInWindow, from: nil)) {
            openUsage()
        }
    }

    public override func accessibilityPerformPress() -> Bool {
        openUsage()
        return true
    }

    public override func applyAppearance() {
        super.applyAppearance()
        let fill: NSColor? =
            if isPressed {
                Palette.nsPressed
            } else if isSelected || isHovered {
                Palette.nsHover
            } else {
                nil
            }
        layer?.backgroundColor = fill.map { resolvedCGColor($0) }
    }

    public override func updateProperties() {
        let frame = mirror.frame
        let selected = frame.rail == .usage
        let accounts = frame.usage?.accounts.filter(\.signedIn) ?? []

        isSelected = selected
        signedInAccounts = accounts

        iconView.solid = selected
        iconView.tint = selected ? Palette.nsText : Palette.nsTextSecondary
        toolTip = accounts.isEmpty ? "Usage (⌘3)" : nil
        setAccessibilityLabel(UsageWords.glyph(frame.usage))
        setAccessibilitySelected(selected)
        applyAppearance()

        if selected || accounts.isEmpty {
            hideGlance(animated: false)
        } else if let glancePopoverView {
            glancePopoverView.update(accounts: accounts, now: Date())
            repositionGlance()
        }
    }

    private func openUsage() {
        hideGlance(animated: false)
        desk.press(mirror.frame.menu.usage)
    }

    private func openAccount(_ account: UsageAccount) {
        hideGlance(animated: false)
        if let at = mirror.frame.usageAt.first(where: { $0.account == account.key }) {
            desk.press(at.open)
        }
    }

    private func scheduleGlance() {
        let wantShown = (isHovered || isPopoverHovered) && !isSelected && !signedInAccounts.isEmpty
        let isShown = glanceWindow != nil
        glanceTask?.cancel()
        guard wantShown != isShown else { return }

        glanceTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(wantShown ? 250 : 180))
            guard !Task.isCancelled, let self else { return }
            if wantShown {
                self.showGlance()
            } else {
                self.hideGlance(animated: true)
            }
        }
    }

    private func showGlance() {
        guard glanceWindow == nil, let parent = window, !isSelected, !signedInAccounts.isEmpty else { return }

        let maxHeight = max(220, parent.frame.height - 120)
        let popover = UsagePopoverView(
            accounts: signedInAccounts,
            now: Date(),
            maxListHeight: maxHeight,
            open: { [weak self] in self?.openUsage() },
            openAt: { [weak self] account in self?.openAccount(account) }
        )

        let host = HoverTrackingHostView(content: popover) { [weak self] hovering in
            guard let self else { return }
            self.isPopoverHovered = hovering
            self.scheduleGlance()
        }

        let panel = GlancePanel(
            contentRect: NSRect(x: 0, y: 0, width: UsagePopoverView.width, height: 100),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.isReleasedWhenClosed = false
        panel.appearance = parent.effectiveAppearance
        panel.contentView = host
        panel.alphaValue = 0

        glancePopoverView = popover
        glanceWindow = panel
        repositionGlance()

        parent.addChildWindow(panel, ordered: .above)
        panel.orderFront(nil)
        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.12
            ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
            panel.animator().alphaValue = 1
        }

        clockTimer?.invalidate()
        clockTimer = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, let popover = self.glancePopoverView else { return }
                popover.update(accounts: self.signedInAccounts, now: Date())
                self.repositionGlance()
            }
        }
    }

    private func repositionGlance() {
        guard let parent = window, let panel = glanceWindow, let host = panel.contentView else { return }
        host.layoutSubtreeIfNeeded()
        let contentSize = host.fittingSize
        let buttonInWindow = convert(bounds, to: nil)
        let buttonInScreen = parent.convertToScreen(buttonInWindow)
        // Shadow margin around the card so Elevation.floating isn't clipped.
        let pad: CGFloat = 16
        let origin = NSPoint(
            x: buttonInScreen.maxX + 6 - pad,
            y: buttonInScreen.minY - pad
        )
        panel.setFrame(NSRect(origin: origin, size: contentSize), display: true)
    }

    private func hideGlance(animated: Bool) {
        clockTimer?.invalidate()
        clockTimer = nil
        isPopoverHovered = false
        guard let panel = glanceWindow else { return }
        glanceWindow = nil
        glancePopoverView = nil

        let finish: @MainActor () -> Void = {
            panel.parent?.removeChildWindow(panel)
            panel.orderOut(nil)
            panel.close()
        }
        if animated {
            NSAnimationContext.runAnimationGroup({ ctx in
                ctx.duration = 0.12
                ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
                panel.animator().alphaValue = 0
            }, completionHandler: {
                Task { @MainActor in finish() }
            })
        } else {
            finish()
        }
    }

    private final class GlancePanel: NSWindow {
        override var canBecomeKey: Bool { false }
        override var canBecomeMain: Bool { false }
    }

    private final class HoverTrackingHostView: MacView {
        private let onHoverChanged: @MainActor (Bool) -> Void
        private var trackingArea: NSTrackingArea?

        init(content: NSView, onHoverChanged: @escaping @MainActor (Bool) -> Void) {
            self.onHoverChanged = onHoverChanged
            super.init(frame: .zero)
            // Keep translatesAutoresizingMaskIntoConstraints = true because this
            // view is assigned directly as `GlancePanel.contentView`.
            // 16pt padding leaves room for Elevation.floating shadow without clipping.
            addPinnedSubview(content, inset: 16)
        }

        override func updateTrackingAreas() {
            super.updateTrackingAreas()
            if let trackingArea { removeTrackingArea(trackingArea) }
            let area = NSTrackingArea(
                rect: bounds,
                options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                owner: self,
                userInfo: nil
            )
            addTrackingArea(area)
            trackingArea = area
        }

        override func mouseEntered(with event: NSEvent) {
            super.mouseEntered(with: event)
            onHoverChanged(true)
        }

        override func mouseExited(with event: NSEvent) {
            super.mouseExited(with: event)
            onHoverChanged(false)
        }
    }
}
