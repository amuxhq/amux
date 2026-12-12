import AppKit

/// A real window past the edge of every display, drawn as the window in
/// front and photographed by the window server. Drawing a view into a bitmap
/// leaves its glass and sidebars blank, so only the window server's picture
/// shows the window as it really is.
@MainActor
final class OffDisplayWindow: NSWindow {
    convenience init() {
        self.init(
            contentRect: .zero, styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: false)
        isReleasedWhenClosed = false
    }

    /// Orders the window in where nobody sees it.
    func appear() {
        setFrameOrigin(NSPoint(x: -20000, y: -20000))
        orderBack(nil)
    }

    func dismiss() {
        contentViewController = nil
        orderOut(nil)
        close()
    }

    // AppKit otherwise pulls a titled window back onto a display.
    override func constrainFrameRect(_ frame: NSRect, to screen: NSScreen?) -> NSRect { frame }

    // The app drawing it is never in front, so AppKit would draw the window
    // as one in the background: grey buttons, muted selection. These are what
    // it asks before drawing one as active; the last three have no public
    // name. Only tools that take pictures link this.
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
    @objc(hasKeyAppearance) func hasKeyAppearance() -> Bool { true }
    @objc(_hasActiveAppearance) func hasActiveAppearance() -> Bool { true }
    @objc(_hasActiveControls) func hasActiveControls() -> Bool { true }

    private typealias WindowImage = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?

    /// The deprecated window photograph, looked up at run time because the
    /// SDK hides it from Swift. It takes this process's own windows without
    /// any permission prompt, which an unattended run needs.
    private static let windowImage: WindowImage = unsafeBitCast(
        dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"), to: WindowImage.self)

    private static let includingWindow: UInt32 = 1 << 3
    private static let ignoringFraming: UInt32 = 1 << 0
    private static let bestResolution: UInt32 = 1 << 3

    /// The window as it stands, its shadow left out.
    var photograph: CGImage? {
        Self.windowImage(
            .null, Self.includingWindow, UInt32(windowNumber), Self.ignoringFraming | Self.bestResolution)?
            .takeRetainedValue()
    }

    /// A photograph once the window has stopped changing. Glass finishes on
    /// the window server's schedule, so a picture counts once it has held for
    /// half a second. A spinner never holds, and takes whatever three seconds
    /// leave. A window redrawing every frame is sometimes caught between
    /// frames with no picture at all, so the last picture taken stands.
    func settled() async -> CGImage? {
        try? await Task.sleep(for: .milliseconds(400))
        Self.rest(contentView)
        let deadline = ContinuousClock.now + .seconds(3)
        var last = photograph
        var held = 0
        while held < 5, ContinuousClock.now < deadline {
            try? await Task.sleep(for: .milliseconds(100))
            Self.rest(contentView)
            guard let now = photograph else { continue }
            held = Self.same(last, now) ? held + 1 : 0
            last = now
        }
        return last
    }

    /// Scroll bars as a trackpad Mac at rest draws them, which is not at
    /// all, whatever the machine taking the pictures has plugged in, so
    /// pictures from different machines compare. Overlay scrollers alone
    /// still flash as a view first appears. Nor a caret, which would blink
    /// on in one picture and off in the next.
    private static func rest(_ view: NSView?) {
        guard let view else { return }
        if let scroll = view as? NSScrollView {
            scroll.scrollerStyle = .overlay
            scroll.verticalScroller?.alphaValue = 0
            scroll.horizontalScroller?.alphaValue = 0
        }
        if let text = view as? NSTextView { text.insertionPointColor = .clear }
        view.subviews.forEach(rest)
    }

    private static func same(_ one: CGImage?, _ other: CGImage?) -> Bool {
        guard let one, let other, let a = one.dataProvider?.data, let b = other.dataProvider?.data else {
            return false
        }
        return one.width == other.width && one.height == other.height && a as Data == b as Data
    }
}

extension CGImage {
    /// As a PNG in sRGB, so the pictures are the same colours whatever
    /// display the Mac drawing them has.
    func write(to url: URL) throws {
        let picture = NSBitmapImageRep(cgImage: self)
        try (picture.converting(to: .sRGB, renderingIntent: .default) ?? picture)
            .representation(using: .png, properties: [:])?.write(to: url)
    }
}
