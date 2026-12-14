import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// The sizes the main window is laid out with, in one place so the frame,
/// the windows on it and their bars line up.
///
/// The window is a frame the system's buttons sit on, with the app's
/// content on it as rounded windows: the workspace (agents and chat) and,
/// beside it, the tools. Everything on the title row is centred on the
/// system buttons' centre line, and nothing moves them.
enum Metrics {
    /// The frame's left column, from the window's edge to the panel: an
    /// 8-point margin each side of a 36-point button.
    static let rail: CGFloat = 52
    /// A rail button's side.
    static let railButton: CGFloat = 36
    /// The frame showing at the panel's right and bottom edges.
    static let gap: CGFloat = 6
    /// The title row's height, which the window's title bar is made to
    /// match: the system's own is 28 points, which leaves the window's
    /// buttons and the row's against the window's top edge.
    static let titleRow: CGFloat = 48
    /// The window's buttons' first one, from the window's left edge: the
    /// same as the space above it, so the three sit evenly in the corner.
    static let windowButtonsInset: CGFloat = 17
    /// Where the title row's own buttons start: past the window's buttons,
    /// which end 71 points in.
    static let windowButtons: CGFloat = 80
    /// A bar across the top of a column inside the panel: the sidebar's
    /// search, a tool's own toolbar.
    static let bar: CGFloat = 44
    static let sidebar: CGFloat = 256
    static let sidebarRange: ClosedRange<CGFloat> = 220...420
    static let inspector: CGFloat = 520
    static let inspectorRange: ClosedRange<CGFloat> = 340...900
    /// The chat and composer's widest line: about 90 characters of body text,
    /// the most that still reads comfortably.
    static let reading: CGFloat = 736
    /// The room either side of a page's column.
    static let gutter: CGFloat = 32
    /// A small button's side: attach, a chip's height.
    static let control: CGFloat = 28
    /// The send and stop button's side: a chip's height, as desktop controls are
    /// sized for a pointer rather than a finger.
    static let send: CGFloat = 28
}

/// The window's colours: true black in dark (white in light), the way the
/// developer tools this app sits beside are drawn. No hue in the ground:
/// colour is kept for meaning.
///
/// - The frame (title row, rail, gutters) is a step off black; the panel on
///   it is black, its sidebar a step lighter than the chat and tools.
/// - What is lifted off the panel (the composer, cards, menus) is a dark
///   grey; what is set into it (code, a command's output) barely lighter
///   than black. The person's prompt sits on a lighter grey.
/// - Text has four tiers of our own, set at the window's root as the
///   primary, secondary and tertiary styles.
/// - Yellow is a limit nearly used up, and nothing else.
/// - Blue is amux at work and the send button. Amber is the person: an
///   approval or anything else that needs them. Indigo is a question. Red
///   is failure; orange a setting that acts without asking; green a turn
///   done and not yet seen. Green and red otherwise appear only in diffs.
/// - A repository's monogram takes one of eight tints that none of these
///   states use, so identity never reads as state.
/// - Code takes its tokens' colours (`syntax`) from One Dark Pro, and in
///   light One Light, the same the terminal draws its own in. A change's
///   green is cooler than a string's, so strings stand out on added lines.
enum Palette {
    /// The frame: the title row, the rail and the gutters.
    static let frame = Color(nsColor: dynamic(light: 0xF0F0F1, dark: 0x0E0E0E))
    /// The panel on the frame: the chat and the tools.
    static let content = Color(nsColor: dynamic(light: 0xFCFCFC, dark: 0x000000))
    /// The sidebar's ground, inside the panel.
    static let sidebar = Color(nsColor: dynamic(light: 0xF8F8F9, dark: 0x060606))
    /// The panel's edge against the frame, and a raised surface's.
    static let edge = Color(nsColor: dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.07)))
    /// The composer and menus: lifted off the panel.
    static let raised = Color(nsColor: dynamic(light: 0xFFFFFF, dark: 0x0E0E0E))
    /// A card over the panel: an ask, a floating summary.
    static let card = Color(nsColor: dynamic(light: 0xFFFFFF, dark: 0x131313))
    /// A fill on the panel: the prompt, a chip, a field.
    static let well = Color(nsColor: dynamic(light: 0xEBEBED, dark: 0x1E1E1E))
    /// Set into the panel: code, a command and its output, changed files.
    static let inset = Color(nsColor: dynamic(light: 0xF5F5F6, dark: 0x0A0A0A))
    /// A hairline inside the panel.
    static let line = Color(nsColor: dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.08)))
    /// A row or button under the pointer, pressed, and a row selected:
    /// neutral, so blue keeps meaning work.
    static let hover = Color(nsColor: dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.045, 0.06)))
    static let pressed = Color(nsColor: dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.1)))
    /// A selected row: lifted in dark, a white card in light, which takes
    /// `selectionRing` round it.
    /// In dark it is lifted further than hover and ringed, so the row open
    /// and the row under the pointer are not mistaken for each other.
    static let selection = Color(nsColor: dynamic(light: 0xFFFFFF, dark: 0xFFFFFF, alpha: (1, 0.12)))
    static let selectionRing = Color(nsColor: dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.08)))

    /// Text, from what is read to what is barely there.
    static let text = Color(nsColor: dynamic(light: 0x18181B, dark: 0xF5F5F5))
    static let textSecondary = Color(nsColor: dynamic(light: 0x71717B, dark: 0xA1A1A1))
    static let textTertiary = Color(nsColor: dynamic(light: 0xA1A1AA, dark: 0x737373))
    static let textQuaternary = Color(nsColor: dynamic(light: 0xC4C4CA, dark: 0x4A4A4A))
    /// The agent's prose: a touch under the text, so the person's own
    /// words and the headings stand out of it.
    static let prose = Color(nsColor: dynamic(light: 0x18181B, dark: 0xF5F5F5, alpha: (0.9, 0.9)))

    // One hue carries attention: blue is the person's turn (send, the
    // expected answer, an agent that needs them, the rail's count). Work
    // in progress is not news and stays neutral; red is for failure only,
    // orange for a permission that never asks. The tones are softened
    // from full saturation so they sit on the near-black ground without
    // glowing.
    /// Focus, links, a choice made, and the person's turn where it is a
    /// state rather than a button.
    static let accent = Color(nsColor: dynamic(light: 0x2563EB, dark: 0x3E7BEE))
    /// The action expected, and a control switched on: the text's ink, as
    /// the tools beside this app draw them, so a button never borrows a
    /// state's colour and blue keeps meaning the person's turn.
    static let primary = text
    /// What is drawn on `primary`: the panel's ground.
    static let onPrimary = content
    /// An agent at work: neutral, since work going on is not news.
    static let working = textSecondary
    /// The person: whatever needs them, as words and marks.
    static let you = Color(nsColor: dynamic(light: 0x2563EB, dark: 0x6EA8FE))
    /// A question waiting on the person: the person's colour, told apart
    /// by its glyph.
    static let question = you
    /// A turn finished and not yet looked at.
    static let done = Color(nsColor: dynamic(light: 0x15803D, dark: 0x4ADE80))
    static let failure = Color(nsColor: dynamic(light: 0xDC2626, dark: 0xF26B6B))
    /// A limit nearly used up, in words and as a level. Yellow light enough
    /// to read as yellow is too light for words on a light ground.
    static let nearlyOut = Color(nsColor: dynamic(light: 0x9A6700, dark: 0xF5B83D))
    static let nearlyOutFill = Color(nsColor: dynamic(light: 0xE0A20B, dark: 0xF5B83D))
    /// A setting that acts without asking.
    static let caution = Color(nsColor: dynamic(light: 0xC2410C, dark: 0xF08A4B))
    static let added = Color(nsColor: dynamic(light: 0x087F51, dark: 0x3DBE7E))
    static let removed = Color(nsColor: dynamic(light: 0xCB3544, dark: 0xE05561))

    /// The colour a kind of code token is drawn in, or nil for the text's
    /// own, and a block written as a diff in a change's green and red. Each
    /// is One Dark Pro's (One Light's in light), moved only as far as it
    /// needs to hold 4.5:1 on a code well and under an edit card's tints. A
    /// local name is the one exception: there it is red, as a field is, and
    /// here it reads in the ink around it, so that the two are told apart
    /// and a removed line is not red on red.
    static func syntax(_ kind: TokenKind) -> Color? {
        switch kind {
        case .plain, .variable: nil
        case .keyword: syntaxKeyword
        case .string: syntaxString
        case .number, .constant, .parameter, .attribute: syntaxNumber
        case .type, .module, .receiver: syntaxType
        case .function: syntaxFunction
        case .comment: syntaxComment
        case .property, .tag: syntaxProperty
        case .operator, .escape: syntaxOperator
        case .punctuation: syntaxPunctuation
        case .inserted: added
        case .deleted: removed
        }
    }

    static let nsContent = dynamic(light: 0xFCFCFC, dark: 0x000000)
    static let nsCard = dynamic(light: 0xFFFFFF, dark: 0x131313)
    static let nsWell = dynamic(light: 0xEBEBED, dark: 0x1E1E1E)
    static let nsInset = dynamic(light: 0xF5F5F6, dark: 0x0A0A0A)
    static let nsHover = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.045, 0.06))
    static let nsPressed = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.1))
    /// A chip among words, on the composer and on the person's message.
    static let nsChip = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.07, 0.11))
    static let nsLine = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.08, 0.08))
    /// A rule that carries structure, under a table's header: firmer than a
    /// line that only parts.
    static let nsRule = dynamic(light: 0x000000, dark: 0xFFFFFF, alpha: (0.16, 0.2))
    /// A message's mark in the chat's margin, and the one being read.
    static let nsMark = dynamic(light: 0x18181B, dark: 0xFFFFFF, alpha: (0.17, 0.17))
    static let nsMarkRead = dynamic(light: 0x18181B, dark: 0xFFFFFF, alpha: (0.6, 0.62))
    static let nsText = dynamic(light: 0x18181B, dark: 0xF5F5F5)
    static let nsTextSecondary = dynamic(light: 0x71717B, dark: 0xA1A1A1)
    static let nsTextTertiary = dynamic(light: 0xA1A1AA, dark: 0x737373)
    static let nsProse = dynamic(light: 0x18181B, dark: 0xF5F5F5, alpha: (0.9, 0.9))
    static let nsAccent = dynamic(light: 0x2563EB, dark: 0x3E7BEE)
    static let nsYou = dynamic(light: 0x2563EB, dark: 0x6EA8FE)
    static let nsFailure = dynamic(light: 0xDC2626, dark: 0xF26B6B)
    static let nsAdded = dynamic(light: 0x087F51, dark: 0x3DBE7E)
    static let nsRemoved = dynamic(light: 0xCB3544, dark: 0xE05561)

    static func nsSyntax(_ kind: TokenKind) -> NSColor? {
        switch kind {
        case .plain, .variable: nil
        case .keyword: nsSyntaxKeyword
        case .string: nsSyntaxString
        case .number, .constant, .parameter, .attribute: nsSyntaxNumber
        case .type, .module, .receiver: nsSyntaxType
        case .function: nsSyntaxFunction
        case .comment: nsSyntaxComment
        case .property, .tag: nsSyntaxProperty
        case .operator, .escape: nsSyntaxOperator
        case .punctuation: nsSyntaxPunctuation
        case .inserted: nsAdded
        case .deleted: nsRemoved
        }
    }

    private static let nsSyntaxKeyword = dynamic(light: 0xA626A4, dark: 0xC678DD)
    private static let nsSyntaxString = dynamic(light: 0x1F7220, dark: 0x98C379)
    private static let nsSyntaxNumber = dynamic(light: 0xAE3F00, dark: 0xD8905A)
    private static let nsSyntaxType = dynamic(light: 0x885A01, dark: 0xE5C07B)
    private static let nsSyntaxFunction = dynamic(light: 0x2859D7, dark: 0x61AFEF)
    private static let nsSyntaxComment = dynamic(light: 0x62626A, dark: 0x898E98)
    private static let nsSyntaxProperty = dynamic(light: 0xBB233E, dark: 0xE06C75)
    private static let nsSyntaxOperator = dynamic(light: 0x006A87, dark: 0x56B6C2)
    private static let nsSyntaxPunctuation = dynamic(light: 0x5E5E66, dark: 0xABB2BF)

    private static let syntaxKeyword = Color(nsColor: nsSyntaxKeyword)
    private static let syntaxString = Color(nsColor: nsSyntaxString)
    private static let syntaxNumber = Color(nsColor: nsSyntaxNumber)
    private static let syntaxType = Color(nsColor: nsSyntaxType)
    private static let syntaxFunction = Color(nsColor: nsSyntaxFunction)
    private static let syntaxComment = Color(nsColor: nsSyntaxComment)
    private static let syntaxProperty = Color(nsColor: nsSyntaxProperty)
    private static let syntaxOperator = Color(nsColor: nsSyntaxOperator)
    private static let syntaxPunctuation = Color(nsColor: nsSyntaxPunctuation)

    /// A repository's tile colour, as the runtime gives it so every client
    /// draws the same: lettered in white, in light and dark alike.
    static func tint(_ repository: Repository) -> Color {
        let hex = repository.colour
        return Color(
            .sRGB, red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255)
    }

    private static func dynamic(light: Int, dark: Int, alpha: (CGFloat, CGFloat) = (1, 1)) -> NSColor {
        NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let hex = isDark ? dark : light
            return NSColor(
                srgbRed: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
                blue: CGFloat(hex & 0xFF) / 255, alpha: isDark ? alpha.1 : alpha.0)
        }
    }
}

extension View {
    /// Draws the window's content up into a title bar with no title or
    /// background of its own, as Mac apps with a sidebar draw theirs: the
    /// window's buttons sit on the sidebar, and each column's top bar is
    /// the title bar's height.
    /// `fullScreen` follows whether the window is in full screen.
    func windowChrome(fullScreen: Binding<Bool> = .constant(false)) -> some View {
        background(WindowChrome(fullScreen: fullScreen))
    }

    /// Names the window for the Window menu, the Dock and Mission Control,
    /// without drawing the name. SwiftUI's `navigationTitle` would do the
    /// naming by taking over the title bar: it brings back the system's
    /// title and its band over the app's own title row.
    public func windowTitle(_ title: String) -> some View {
        background(WindowTitle(title: title))
    }
}

private struct WindowTitle: NSViewRepresentable {
    let title: String

    func makeNSView(context: Context) -> NSView { TitleView() }

    func updateNSView(_ view: NSView, context: Context) {
        guard let view = view as? TitleView else { return }
        view.title = title
        view.apply()
    }

    final class TitleView: NSView {
        var title = ""

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            apply()
        }

        func apply() {
            guard let window, window.title != title else { return }
            window.title = title
        }
    }
}

private struct WindowChrome: NSViewRepresentable {
    let fullScreen: Binding<Bool>

    func makeNSView(context: Context) -> NSView {
        let view = ChromeView()
        view.fullScreen = fullScreen
        return view
    }

    func updateNSView(_ view: NSView, context: Context) {
        (view as? ChromeView)?.fullScreen = fullScreen
    }

    final class ChromeView: NSView {
        var fullScreen: Binding<Bool>?
        private var watching: [NSObjectProtocol] = []

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            watching.forEach(NotificationCenter.default.removeObserver)
            watching = []
            guard let window else { return }
            let center = NotificationCenter.default
            for (name, on) in [(NSWindow.didEnterFullScreenNotification, true), (NSWindow.willExitFullScreenNotification, false)] {
                watching.append(
                    center.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                        MainActor.assumeIsolated { self?.fullScreen?.wrappedValue = on }
                    })
            }
            for name in [
                NSWindow.didResizeNotification, NSWindow.didEndLiveResizeNotification,
                NSWindow.didExitFullScreenNotification, NSWindow.didBecomeKeyNotification,
                NSWindow.didResignKeyNotification,
            ] {
                watching.append(
                    center.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                        MainActor.assumeIsolated { self?.placeButtons() }
                    })
            }
            fullScreen?.wrappedValue = window.styleMask.contains(.fullScreen)
            window.titlebarAppearsTransparent = true
            window.titleVisibility = .hidden
            window.titlebarSeparatorStyle = .none
            window.styleMask.insert(.fullSizeContentView)
            // No toolbar, not even an empty one to make the title bar taller:
            // the window treats a press anywhere over a toolbar as its own,
            // so the title row's buttons would light up and do nothing, and
            // on macOS 26 it lays its glass over the row.
            window.toolbar = nil
            placeButtons()
        }

        override func layout() {
            super.layout()
            placeButtons()
        }

        /// Makes the title bar the title row's height and centres the
        /// window's buttons in it, as an app drawing its own title row does
        /// (Electron's traffic-light position). Only a toolbar makes the
        /// system's title bar taller, and a toolbar takes every press over
        /// it. The system lays the buttons out again on a resize, a change
        /// of key window and leaving full screen, so they are placed again
        /// after each. In full screen the system shows them its own way.
        func placeButtons() {
            guard let window, !window.styleMask.contains(.fullScreen),
                let close = window.standardWindowButton(.closeButton),
                let titleBar = close.superview, let container = titleBar.superview,
                let frame = container.superview
            else { return }
            let height = Metrics.titleRow
            let placed = NSRect(x: 0, y: frame.bounds.height - height, width: frame.bounds.width, height: height)
            if container.frame != placed { container.frame = placed }
            if titleBar.frame != container.bounds { titleBar.frame = container.bounds }
            let kinds: [NSWindow.ButtonType] = [.closeButton, .miniaturizeButton, .zoomButton]
            for (index, kind) in kinds.enumerated() {
                guard let button = window.standardWindowButton(kind) else { continue }
                let origin = NSPoint(
                    x: Metrics.windowButtonsInset + CGFloat(index) * 20,
                    y: ((height - button.frame.height) / 2).rounded())
                if button.frame.origin != origin { button.setFrameOrigin(origin) }
            }
        }
    }
}

/// The frame's ground, standing in for the title bar the window draws none
/// of: a press on it drags the window, and a double-click does what the
/// person chose for a title bar's in System Settings (zoom, minimise or
/// nothing). An AppKit view rather than a gesture, so the press starts the
/// system's own window drag, and takes the window even from behind another
/// app.
struct WindowGround: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { GroundView() }
    func updateNSView(_ view: NSView, context: Context) {}

    final class GroundView: NSView {
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

        override func mouseDown(with event: NSEvent) {
            guard let window else { return }
            if event.clickCount == 2 {
                WindowGround.doubleClick(window)
            } else {
                window.performDrag(with: event)
            }
        }
    }

    /// A title bar's double-click, as Desktop & Dock sets it. "Fill" has no
    /// public counterpart; zooming, which grows the window to the screen, is
    /// the nearest.
    @MainActor
    static func doubleClick(_ window: NSWindow) {
        switch UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") {
        case "Minimize": window.performMiniaturize(nil)
        case "None": break
        default: window.performZoom(nil)
        }
    }
}

/// A window's bar across its top: one height in every window, its content
/// centred in it, a hairline under it. The window is not dragged from it:
/// the frame around the windows is the window's to drag.
struct WindowBar<Content: View>: View {
    var leading: CGFloat = 12
    var rule = true
    @ViewBuilder let content: Content

    var body: some View {
        HStack(spacing: 6) { content }
            .padding(.leading, leading)
            .padding(.trailing, 8)
            .frame(height: Metrics.bar)
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay(alignment: .bottom) {
                if rule { Rectangle().fill(Palette.line).frame(height: 1) }
            }
    }
}

extension View {
    /// Sets what it holds on the frame as one of the window's rounded
    /// windows: its own ground, clipped to the window's corner, with an
    /// edge where it meets the frame.
    func onFrame() -> some View {
        background(Palette.content)
            .clipShape(RoundedRectangle(cornerRadius: Radius.window, style: .continuous))
            .overlay(
                // Straddling the edge, so it reads on the frame's side too.
                RoundedRectangle(cornerRadius: Radius.window, style: .continuous)
                    .stroke(Palette.edge, lineWidth: 1))
    }

    /// The window's text tiers as the primary, secondary and tertiary
    /// styles, so `.secondary` and `.tertiary` below read at our contrast.
    func textTiers() -> some View {
        foregroundStyle(Palette.text, Palette.textSecondary, Palette.textTertiary)
    }
}

/// A borderless icon button in a bar: 28 points wide, its glyph drawn at
/// `size`. One that is on shows it in the glyph's colour, not with a fill
/// that would read as the pointer resting on it.
struct BarButton: View {
    let symbol: AmuxIcon
    let help: String
    var active = false
    var size: CGFloat = 16
    var disabled = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Icon(symbol, size: size, optical: false)
                .foregroundStyle(active ? AnyShapeStyle(.primary) : AnyShapeStyle(Palette.textSecondary))
                .opacity(disabled ? 0.4 : 1)
                .frame(width: 28, height: 26)
                .contentShape(Rectangle())
        }
        .disabled(disabled)
        .buttonStyle(HoverButtonStyle())
        .help(help)
        .accessibilityLabel(help)
    }
}

/// Lights up under the pointer and while pressed, as toolbar buttons do.
struct HoverButtonStyle: ButtonStyle {
    var active = false
    var radius = Radius.row
    @State private var hovering = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    .fill(
                        configuration.isPressed
                            ? Palette.pressed : (hovering || active ? Palette.hover : .clear)))
            .onHover { hovering = $0 }
    }
}

/// A draggable edge between two columns, changing `width` by the drag:
/// a hairline inside a window, or the frame's gap between two windows.
struct ColumnEdge: View {
    @Binding var width: CGFloat
    let range: ClosedRange<CGFloat>
    /// The column grows when the edge moves left: it is on the right.
    var trailing = false
    /// The frame's gap between two windows rather than a hairline.
    var gap = false
    @State private var start: CGFloat?

    var body: some View {
        Rectangle()
            .fill(gap ? Color.clear : Palette.line)
            .frame(width: gap ? Metrics.gap : 1)
            .overlay {
                Color.clear
                    .frame(width: 8)
                    .contentShape(Rectangle())
                    .pointerStyle(.columnResize)
                    .gesture(
                        DragGesture(minimumDistance: 1, coordinateSpace: .global)
                            .onChanged { drag in
                                let from = start ?? width
                                if start == nil { start = width }
                                let moved = trailing ? -drag.translation.width : drag.translation.width
                                width = min(max(from + moved, range.lowerBound), range.upperBound)
                            }
                            .onEnded { _ in start = nil })
            }
    }
}

/// A plain row in a sidebar: an icon and words, lit under the pointer,
/// as a Mac sidebar's commands are. Its icon centres on the
/// rows' status column and its words start where their names do.
struct SidebarAction: View {
    let symbol: AmuxIcon
    let title: String
    var shortcut: String?
    var count: Int?
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Icon(symbol, size: 16)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 14)
                Text(title).font(.ui(.body))
                Spacer(minLength: 4)
                if let count {
                    Text("\(count)").font(.ui(.caption)).foregroundStyle(Palette.textTertiary).monospacedDigit()
                }
                if let shortcut, hovering {
                    Text(shortcut).font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
                }
            }
            .padding(.leading, 6)
            .padding(.trailing, 8)
            .frame(height: 30)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .onHover { hovering = $0 }
    }
}

/// A heading over a group of rows in a sidebar: small and quiet, so it
/// reads as a label for the rows rather than as one of them, starting on
/// the rows' status column.
struct SectionTitle: View {
    let text: String
    var first = false

    var body: some View {
        Text(text)
            .font(.ui(.caption, weight: .semibold))
            .foregroundStyle(Palette.textTertiary)
            .padding(.leading, 6)
            .padding(.top, first ? 8 : 16)
            .padding(.bottom, 4)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// Work under way: a blue dot that breathes, in a slot the size of a
/// glyph. Every one on screen breathes from one clock, so a list of working
/// rows pulses together rather than out of step, and the frames are
/// stepped (15 a second) rather than redrawn at the display's rate. Under
/// Reduce Motion it fades without swelling: a still dot would say nothing is
/// happening.
struct Working: View {
    var size: CGFloat = 14
    @Environment(\.accessibilityReduceMotion) private var reducesMotion

    var body: some View {
        TimelineView(.periodic(from: .distantPast, by: 1.0 / 15)) { context in
            dot(Self.level(at: context.date))
        }
        .frame(width: size, height: size)
        .accessibilityLabel("Working")
    }

    private func dot(_ level: Double) -> some View {
        Circle()
            .fill(Palette.working)
            .frame(width: 6, height: 6)
            .opacity(0.35 + 0.65 * level)
            .scaleEffect(reducesMotion ? 1 : 0.85 + 0.15 * level)
    }

    /// Where the breath is, from 0 to 1, on a 1.4-second cycle every dot
    /// shares.
    static func level(at date: Date) -> Double {
        let phase = date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.4) / 1.4
        return 0.5 + 0.5 * cos(phase * 2 * .pi)
    }
}

extension View {
    /// A tooltip only where there are words for one: an empty `help`
    /// still hangs an empty tooltip on the view.
    @ViewBuilder func help(_ words: String?) -> some View {
        if let words { help(Text(words)) } else { self }
    }

    /// Sits the view's middle on the lowercase middle of words at
    /// `size`, in a row aligned on its first baseline. A dot reads as a
    /// bullet, which belongs there whatever the line's height.
    func onLowercaseMiddle(_ size: TextSize) -> some View {
        alignmentGuide(.firstTextBaseline) {
            $0[VerticalAlignment.center] + Faces.ui(size).xHeight / 2
        }
    }
}

/// What an icon shows: one of the app's own icons (`AmuxIcon`, drawn from
/// `apps/icons`; see docs/ICONS.md), or the mark of an agent program.
enum Glyph: Hashable {
    case icon(AmuxIcon)
    case provider(String)
}

/// One of the app's icons, drawn from its paths at whatever size it is
/// shown and tinted like text.
struct Icon: View {
    let glyph: Glyph
    var size: CGFloat = 14
    /// A provider's mark in its own colour, where the provider is being
    /// chosen or named; elsewhere it takes the text's.
    var brand = false
    /// Drawn beside words, so set a little low. Centring a glyph on a line
    /// puts it on the capitals' middle, which reads high beside lowercase
    /// words; it sits halfway down to the lowercase middle instead. An
    /// icon alone in a button is centred in it.
    var optical = true
    /// Its filled form, where it has one: the place you are on.
    var solid = false

    init(_ icon: AmuxIcon, size: CGFloat = 14, optical: Bool = true, solid: Bool = false) {
        self.init(.icon(icon), size: size, optical: optical, solid: solid)
    }

    init(_ glyph: Glyph, size: CGFloat = 14, brand: Bool = false, optical: Bool = true, solid: Bool = false) {
        self.glyph = glyph
        self.size = size
        self.brand = brand
        self.optical = optical
        self.solid = solid
    }

    /// The colour a branded provider mark keeps, as 0xRRGGBB in sRGB.
    private var brandColour: Color? {
        guard brand, case .provider(let provider) = glyph, let rgb = ProviderMarks.brand(provider) else { return nil }
        return Color(
            .sRGB, red: Double((rgb >> 16) & 0xFF) / 255, green: Double((rgb >> 8) & 0xFF) / 255,
            blue: Double(rgb & 0xFF) / 255)
    }

    /// Half the distance from the capitals' middle to the lowercase
    /// middle at the text size an icon of `size` sits beside.
    private var drop: CGFloat {
        guard optical else { return 0 }
        if size <= 14 { return max(0, (size - 10) * 0.25) }
        return size <= 16 ? 1 : 0
    }

    var body: some View {
        switch glyph {
        case .icon(let icon):
            Image(nsImage: Icons.image(icon, solid: solid))
                .renderingMode(.template)
                .resizable()
                .interpolation(.high)
                .frame(width: size, height: size)
                .offset(y: drop)
                .accessibilityHidden(true)
        case .provider(let provider) where brand && ProviderMarks.spotted(provider):
            // A mark painted in its own colours keeps them where it is
            // branded (Antigravity's).
            Image(nsImage: Icons.mark(provider, coloured: true))
                .resizable()
                .interpolation(.high)
                .frame(width: size, height: size)
                .offset(y: drop)
                .accessibilityHidden(true)
        case .provider(let provider):
            // A mark keeps the colour people know it by where it is
            // branded, as the providers' pickers draw it (Claude's
            // terracotta); one without is drawn in ink.
            Image(nsImage: Icons.mark(provider))
                .renderingMode(.template)
                .resizable()
                .interpolation(.high)
                .frame(width: size, height: size)
                .offset(y: drop)
                .foregroundStyle(brandColour.map { AnyShapeStyle($0) } ?? AnyShapeStyle(.foreground))
                .accessibilityHidden(true)
        }
    }
}

/// The marks of the agent programs the apps carry one for, by the id its
/// host lists it by (`ProviderMarks`, shared with the phone). Any other
/// agent, a person's own among them, is named in its mark's place.
@MainActor
enum ProviderMark {
    /// `provider`'s mark; nil when the apps carry none.
    static func glyph(_ provider: String) -> Glyph? {
        ProviderMarks.has(provider) ? .provider(provider) : nil
    }
}

/// The icons and marks as template images, drawn from their paths at
/// whatever size and scale they are shown and kept once made, so a row asks
/// after its icon for free.
@MainActor
enum Icons {
    private static var images: [String: NSImage] = [:]

    /// `icon` in a 24-point square, its filled form when `solid`.
    static func image(_ icon: AmuxIcon, solid: Bool = false) -> NSImage {
        kept("\(icon.rawValue)|\(solid)") {
            NSImage(size: NSSize(width: AmuxIcon.side, height: AmuxIcon.side), flipped: true) { rect in
                guard let context = NSGraphicsContext.current?.cgContext else { return false }
                icon.draw(in: context, side: rect.width, ink: NSColor.black.cgColor, solid: solid)
                return true
            }
        }
    }

    /// `icon` in a `size`-point square, for the AppKit cells that draw it
    /// with `draw(_:in:tint:)`.
    static func nsImage(_ icon: AmuxIcon, size: CGFloat) -> NSImage {
        kept("\(icon.rawValue)@\(Int((size * 10).rounded()))") {
            NSImage(size: NSSize(width: size, height: size), flipped: true) { rect in
                guard let context = NSGraphicsContext.current?.cgContext else { return false }
                icon.draw(in: context, side: rect.width, ink: NSColor.black.cgColor)
                return true
            }
        }
    }

    /// A provider's mark, empty for a provider with none. `coloured` draws
    /// a mark painted in its own colours in them, not as a template.
    static func mark(_ provider: String, coloured: Bool = false) -> NSImage {
        let image = kept("provider-\(provider)|\(coloured)") {
            ProviderMarks.has(provider)
                ? NSImage(size: NSSize(width: ProviderMarks.side, height: ProviderMarks.side), flipped: true) { _ in
                    guard let context = NSGraphicsContext.current?.cgContext else { return false }
                    return ProviderMarks.draw(
                        provider, in: context, side: ProviderMarks.side, ink: NSColor.black.cgColor)
                } : NSImage()
        }
        image.isTemplate = !coloured
        return image
    }

    private static func kept(_ key: String, _ make: () -> NSImage) -> NSImage {
        if let image = images[key] { return image }
        let image = make()
        image.isTemplate = true
        images[key] = image
        return image
    }

    /// Draws an icon in a flipped view in `tint`, centred in its box at the
    /// size it was made for and shrunk evenly where it would not fit.
    static func draw(_ image: NSImage, in box: NSRect, tint: NSColor) {
        let size = image.size
        guard let context = NSGraphicsContext.current?.cgContext, size.width > 0, size.height > 0 else { return }
        let scale = min(1, box.width / size.width, box.height / size.height)
        let drawn = NSSize(width: size.width * scale, height: size.height * scale)
        var rect = NSRect(
            x: box.midX - drawn.width / 2, y: box.midY - drawn.height / 2, width: drawn.width, height: drawn.height)
        guard rect.width > 0, rect.height > 0,
            let mask = image.cgImage(forProposedRect: &rect, context: NSGraphicsContext.current, hints: nil)
        else { return }
        context.saveGState()
        defer { context.restoreGState() }
        // A mask is drawn upright only in a context that is not flipped.
        context.translateBy(x: 0, y: rect.minY + rect.maxY)
        context.scaleBy(x: 1, y: -1)
        context.clip(to: rect, mask: mask)
        tint.setFill()
        context.fill(rect)
    }
}

/// The window's one button: a pill, the action expected filled in ink as
/// the send button is, whether or not the window is in front
/// (the system's prominent style goes grey there); the others quiet fills;
/// a destructive one red words on the quiet fill, or filled red when it is
/// the expected one.
struct PillButtonStyle: ButtonStyle {
    var prominent = false
    var destructive = false
    var small = false
    /// Its trailing corners square, for a menu joined on its right.
    var joined = false
    @Environment(\.isEnabled) private var enabled
    @State private var hovering = false

    func makeBody(configuration: Configuration) -> some View {
        let radius = small ? Radius.row : Radius.control
        let shape = UnevenRoundedRectangle(
            topLeadingRadius: radius, bottomLeadingRadius: radius, bottomTrailingRadius: joined ? 0 : radius,
            topTrailingRadius: joined ? 0 : radius, style: .continuous)
        configuration.label
            .font(.ui(small ? .meta : .body, weight: prominent ? .medium : .regular))
            .lineLimit(1)
            .foregroundStyle(
                prominent ? (destructive ? Color.white : Palette.onPrimary) : (destructive ? Palette.failure : Color.primary))
            .padding(.horizontal, small ? 10 : 12)
            .frame(height: small ? 24 : 28)
            .background(shape.fill(fill))
            .opacity(configuration.isPressed ? 0.75 : (enabled ? 1 : 0.45))
            .contentShape(shape)
            .onHover { hovering = $0 }
    }

    private var fill: Color {
        if prominent {
            return (destructive ? Palette.failure : Palette.primary).opacity(hovering && enabled ? 0.85 : 1)
        }
        return Color.primary.opacity(hovering && enabled ? 0.1 : 0.065)
    }
}
