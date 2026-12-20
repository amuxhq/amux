import AmuxMacStories
import AppKit

/// Where the storybook was left, kept between runs.
struct Place: Codable {
    var story: String?
    var appearance: BookAppearance = .system
    var size: StorySize = .regular
}

enum BookAppearance: String, CaseIterable, Codable {
    case system
    case dark
    case light

    var label: String { rawValue.capitalized }

    var appearance: NSAppearance? {
        switch self {
        case .system: nil
        case .dark: NSAppearance(named: .darkAqua)
        case .light: NSAppearance(named: .aqua)
        }
    }
}

/// The stories, which one is on the stage and how it is drawn.
@MainActor
final class Book {
    let stories = Stories.all
    let shows: [String: String]
    var query = ""
    /// What the rebuild last said; nil while the app on show is current.
    var status: String?
    var current: String { didSet { changed() } }
    var appearance: BookAppearance { didSet { changed() } }
    var size: StorySize { didSet { changed() } }
    var onChange: () -> Void = {}

    init(place: Place, opening: String?, listed: [ListedStory]) {
        shows = Dictionary(uniqueKeysWithValues: listed.map { ($0.name, $0.shows) })
        let names = Stories.all.map(\.name)
        current = [opening, place.story].compactMap(\.self).first(where: names.contains) ?? names[0]
        appearance = place.appearance
        size = place.size
    }

    var visible: [Story] {
        guard !query.isEmpty else { return stories }
        return stories.filter {
            $0.name.localizedCaseInsensitiveContains(query)
                || (shows[$0.name] ?? "").localizedCaseInsensitiveContains(query)
        }
    }

    var story: Story { stories.first { $0.name == current } ?? stories[0] }

    var place: Place { Place(story: current, appearance: appearance, size: size) }

    func step(by offset: Int) {
        let shown = visible
        guard let at = shown.firstIndex(where: { $0.name == current }) else {
            if let first = shown.first { current = first.name }
            return
        }
        current = shown[(at + offset + shown.count) % shown.count].name
    }

    func cycleAppearance() { appearance = next(after: appearance) }
    func cycleSize() { size = next(after: size) }

    private func next<T: CaseIterable & Equatable>(after value: T) -> T {
        let all = Array(T.allCases)
        return all[(all.firstIndex(of: value)! + 1) % all.count]
    }

    private func changed() { onChange() }
}

/// The window that picks what the stage shows: what the rebuild last said,
/// a filter, the stories by screen, what the one on show shows, and how it
/// is drawn.
@MainActor
final class BookPanel: NSViewController, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    private let book: Book
    private let status = NSTextField(wrappingLabelWithString: "")
    private let statusBox = NSBox()
    private let filter = NSSearchField()
    private let table = NSTableView()
    private let shows = NSTextField(wrappingLabelWithString: "")
    private let appearance = NSSegmentedControl(
        labels: BookAppearance.allCases.map(\.label), trackingMode: .selectOne, target: nil, action: nil)
    private let size = NSSegmentedControl(
        labels: StorySize.allCases.map { $0.rawValue.capitalized }, trackingMode: .selectOne, target: nil, action: nil)

    /// The list's rows: a screen's heading, then its stories.
    private enum Row {
        case group(String)
        case story(Story)
    }
    private var rows: [Row] = []

    init(book: Book) {
        self.book = book
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("built in code") }

    override func loadView() {
        status.isSelectable = true
        status.font = .preferredFont(forTextStyle: .callout)
        statusBox.boxType = .custom
        statusBox.borderWidth = 0
        statusBox.fillColor = NSColor.systemOrange.withAlphaComponent(0.25)
        statusBox.contentViewMargins = NSSize(width: 10, height: 10)
        statusBox.contentView = status
        filter.placeholderString = "Filter"
        filter.delegate = self

        let column = NSTableColumn(identifier: .init("story"))
        table.addTableColumn(column)
        table.headerView = nil
        table.style = .sourceList
        table.dataSource = self
        table.delegate = self
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false

        shows.font = .preferredFont(forTextStyle: .callout)
        shows.textColor = .secondaryLabelColor
        for control in [appearance, size] {
            control.target = self
            control.action = #selector(picked(_:))
            control.segmentDistribution = .fillEqually
        }
        let foot = NSStackView(views: [shows, appearance, size])
        foot.orientation = .vertical
        foot.alignment = .leading
        foot.spacing = 10
        foot.edgeInsets = NSEdgeInsets(top: 10, left: 10, bottom: 10, right: 10)
        let filterRow = NSStackView(views: [filter])
        filterRow.edgeInsets = NSEdgeInsets(top: 10, left: 10, bottom: 10, right: 10)

        let stack = NSStackView(views: [statusBox, filterRow, scroll, foot])
        stack.orientation = .vertical
        stack.alignment = .width
        stack.spacing = 0
        stack.setHuggingPriority(.defaultLow, for: .vertical)
        scroll.setContentHuggingPriority(.init(1), for: .vertical)
        for view in [appearance, size] {
            view.widthAnchor.constraint(equalTo: foot.widthAnchor, constant: -20).isActive = true
        }
        view = stack
        refresh()
    }

    /// Draws the panel as the book now has it.
    func refresh() {
        statusBox.isHidden = book.status == nil
        status.stringValue = book.status ?? ""
        var seen = Set<String>()
        let visible = book.visible
        rows = visible.map(\.group).filter { seen.insert($0).inserted }.flatMap { group in
            [Row.group(group)] + visible.filter { $0.group == group }.map(Row.story)
        }
        table.reloadData()
        if let at = rows.firstIndex(where: { if case .story(let story) = $0 { story.name == book.current } else { false } }) {
            table.selectRowIndexes([at], byExtendingSelection: false)
            table.scrollRowToVisible(at)
        }
        shows.stringValue = book.shows[book.current] ?? ""
        appearance.selectedSegment = BookAppearance.allCases.firstIndex(of: book.appearance) ?? 0
        size.selectedSegment = StorySize.allCases.firstIndex(of: book.size) ?? 0
    }

    @objc private func picked(_ sender: NSSegmentedControl) {
        if sender === appearance {
            book.appearance = BookAppearance.allCases[sender.selectedSegment]
        } else {
            book.size = StorySize.allCases[sender.selectedSegment]
        }
    }

    func controlTextDidChange(_ note: Notification) {
        book.query = filter.stringValue
        refresh()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, isGroupRow row: Int) -> Bool {
        if case .group = rows[row] { true } else { false }
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
        if case .story = rows[row] { true } else { false }
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let label = NSTextField(labelWithString: "")
        switch rows[row] {
        case .group(let group):
            label.stringValue = group
            label.font = .boldSystemFont(ofSize: NSFont.smallSystemFontSize)
            label.textColor = .secondaryLabelColor
        case .story(let story):
            label.stringValue = story.name
        }
        return label
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        let at = table.selectedRow
        guard rows.indices.contains(at), case .story(let story) = rows[at], story.name != book.current else { return }
        book.current = story.name
    }
}

/// Runs the two windows: the stage, drawn as the app's own window is, and
/// the panel beside it, so nothing of the storybook is in the story's window.
@MainActor
final class Viewer: NSObject, NSApplicationDelegate {
    private let book: Book
    private let placeFile: URL
    private let statusFile: URL
    private let background: Bool
    private let stage = NSWindow()
    private var panel: NSWindow?
    private var bookPanel: BookPanel?
    private var poll: Timer?

    init(book: Book, placeFile: URL, statusFile: URL, background: Bool) {
        self.book = book
        self.placeFile = placeFile
        self.statusFile = statusFile
        self.background = background
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        menu()
        let panel = NSWindow(
            contentRect: CGRect(x: 0, y: 0, width: 300, height: 640),
            styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        panel.title = "Stories"
        panel.isReleasedWhenClosed = false
        // Left to size itself, the window grows to hold every row rather than
        // letting the list scroll.
        let bookPanel = BookPanel(book: book)
        panel.contentViewController = bookPanel
        self.bookPanel = bookPanel
        panel.setContentSize(CGSize(width: 300, height: 640))
        panel.contentMinSize = CGSize(width: 260, height: 320)
        panel.contentMaxSize = CGSize(width: 420, height: 640)
        place(panel, name: "Stories")
        self.panel = panel
        stage.isReleasedWhenClosed = false
        stage.draw(book.story, size: book.size)
        place(stage, name: "Stage")
        book.onChange = { [weak self] in self?.draw() }
        draw()
        for window in [stage, panel] {
            // A rebuild comes back without covering what the person is
            // working in.
            if background { window.orderBack(nil) } else { window.orderFront(nil) }
        }
        poll = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.readStatus() }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    private func place(_ window: NSWindow, name: String) {
        if !window.setFrameUsingName(name) { window.center() }
        window.setFrameAutosaveName(name)
        keepWithinLimits(window)
    }

    /// Setting a frame does not apply a window's limits, and a saved frame can
    /// be from before them or from a larger display.
    private func keepWithinLimits(_ window: NSWindow) {
        let content = window.contentRect(forFrameRect: window.frame).size
        let width = min(max(content.width, window.contentMinSize.width), window.contentMaxSize.width)
        let height = min(max(content.height, window.contentMinSize.height), window.contentMaxSize.height)
        let top = window.frame.maxY
        window.setContentSize(CGSize(width: width, height: height))
        var left = window.frame.minX
        if let display = window.screen ?? NSScreen.main {
            left = min(left, display.visibleFrame.maxX - window.frame.width)
        }
        window.setFrameTopLeftPoint(NSPoint(x: left, y: top))
    }

    private func draw() {
        bookPanel?.refresh()
        stage.appearance = book.appearance.appearance
        stage.draw(book.story, size: book.size)
        if let data = try? JSONEncoder().encode(book.place) { try? data.write(to: placeFile) }
    }

    private func readStatus() {
        let text = (try? String(contentsOf: statusFile, encoding: .utf8))?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let status = text.isEmpty ? nil : text
        if status != book.status {
            book.status = status
            bookPanel?.refresh()
        }
    }

    private func menu() {
        let main = NSMenu()
        let app = NSMenuItem()
        app.submenu = NSMenu()
        app.submenu?.addItem(withTitle: "Quit Storybook", action: #selector(NSApplication.terminate), keyEquivalent: "q")
        main.addItem(app)
        let view = NSMenuItem()
        let items = NSMenu(title: "Stories")
        for (title, action, key) in [
            ("Previous Story", #selector(previous), "["), ("Next Story", #selector(next), "]"),
            ("Cycle Appearance", #selector(cycleAppearance), "t"), ("Cycle Size", #selector(cycleSize), "s"),
        ] as [(String, Selector, String)] {
            items.addItem(withTitle: title, action: action, keyEquivalent: key).target = self
        }
        view.submenu = items
        main.addItem(view)
        NSApp.mainMenu = main
    }

    @objc private func previous() { book.step(by: -1) }
    @objc private func next() { book.step(by: 1) }
    @objc private func cycleAppearance() { book.cycleAppearance() }
    @objc private func cycleSize() { book.cycleSize() }
}
