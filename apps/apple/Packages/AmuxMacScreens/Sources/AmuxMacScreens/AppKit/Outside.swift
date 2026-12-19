import AppKit

/// Everything the app opens outside itself: a web page, a file or folder in
/// another app, a file shown in Finder.
///
/// It opens nothing until the app, as it launches, says to open through the
/// system. Tests, the storybook and the benches drive the same screens and
/// press every button on them, and a page they open lands in the person's
/// browser; with every opening going through here, none can.
@MainActor
public struct Outside {
    public var open: (URL) -> Void
    public var openWith: (_ files: [URL], _ app: URL) -> Void
    public var reveal: (URL) -> Void

    public init(
        open: @escaping (URL) -> Void,
        openWith: @escaping (_ files: [URL], _ app: URL) -> Void = { _, _ in },
        reveal: @escaping (URL) -> Void = { _ in }
    ) {
        self.open = open
        self.openWith = openWith
        self.reveal = reveal
    }

    public static let system = Outside(
        open: { NSWorkspace.shared.open($0) },
        openWith: { NSWorkspace.shared.open($0, withApplicationAt: $1, configuration: NSWorkspace.OpenConfiguration()) },
        reveal: { NSWorkspace.shared.activateFileViewerSelecting([$0]) })

    public static let nowhere = Outside(open: { _ in })

    public static var current = Outside.nowhere
}
