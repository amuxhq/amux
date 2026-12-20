import AmuxMacStories
import AppKit
import Foundation

/// Draws stories to PNG files with nothing on the desktop, each in a window
/// past the edge of every display.
@MainActor
enum Capture {
    private static let appearances: [(name: String, appearance: NSAppearance.Name)] = [
        ("dark", .darkAqua), ("light", .aqua),
    ]

    /// How many pixels a story must differ by from an empty window.
    private static let drawnPixels = 200

    /// Draws every story whose name holds `only` into `out`, with an
    /// `index.md` saying what each shows. Answers the process's exit code.
    static func run(out: URL, only: String?, listed: [ListedStory]) async -> Int32 {
        NSApplication.shared.setActivationPolicy(.prohibited)
        try? FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        let stories = Stories.all.filter { story in only.map { story.name.contains($0) } ?? true }
        guard !stories.isEmpty else {
            print("no story's name contains \(only ?? "")")
            return 1
        }
        var failed: [String] = []
        var index = "# Mac storybook\n\n"
        var empty: [String: CGImage] = [:]
        for story in stories {
            let shows = listed.first { $0.name == story.name }?.shows ?? ""
            index += "## \(story.name)\n\n\(shows)\n\n"
            // One with a size of its own is drawn at that.
            let single = story.window != .main || story.size != nil
            let sizes: [StorySize] = single ? [.regular] : StorySize.allCases
            for size in sizes {
                for (name, appearance) in appearances {
                    let file = single
                        ? "\(story.name).\(name).png" : "\(story.name).\(size.rawValue).\(name).png"
                    let key = "\(story.window)-\(size)-\(story.size ?? .zero)-\(name)"
                    if empty[key] == nil {
                        empty[key] = await photograph(nil, story: story, size: size, appearance: appearance)
                    }
                    var ambiguous: [String] = []
                    guard
                        let image = await photograph(
                            story, story: story, size: size, appearance: appearance, ambiguous: &ambiguous)
                    else {
                        failed.append("\(file): no picture of the window")
                        continue
                    }
                    if let blank = empty[key], differing(image, blank) < drawnPixels {
                        failed.append("\(file): the window is empty")
                    }
                    // A view Auto Layout cannot place one way only lands
                    // wherever the solver leaves it, and moves between runs.
                    if !ambiguous.isEmpty {
                        failed.append("\(file): ambiguous layout in \(ambiguous.joined(separator: ", "))")
                    }
                    try? image.write(to: out.appending(path: file))
                    index += "![\(file)](\(file))\n\n"
                }
            }
            print("drew \(story.name)")
        }
        try? index.write(to: out.appending(path: "index.md"), atomically: true, encoding: .utf8)
        for failure in failed { print("FAILED \(failure)") }
        return failed.isEmpty ? 0 : 1
    }

    /// A photograph of `drawn` in its window once it has stopped changing,
    /// or of an empty window of `story`'s style when `drawn` is nil.
    private static func photograph(
        _ drawn: Story?, story: Story, size: StorySize, appearance: NSAppearance.Name
    ) async -> CGImage? {
        var ambiguous: [String] = []
        return await photograph(drawn, story: story, size: size, appearance: appearance, ambiguous: &ambiguous)
    }

    /// The same, saying which kinds of view in it Auto Layout could not
    /// place one way only.
    private static func photograph(
        _ drawn: Story?, story: Story, size: StorySize, appearance: NSAppearance.Name,
        ambiguous: inout [String]
    ) async -> CGImage? {
        let stage = OffDisplayWindow()
        defer { stage.dismiss() }
        stage.appearance = NSAppearance(named: appearance)
        if let drawn {
            stage.draw(drawn, size: size)
        } else {
            stage.draw(story, size: size)
            stage.contentViewController = nil
            stage.contentView = NSView()
        }
        stage.appear()
        if let press = drawn?.press {
            try? await Task.sleep(for: .milliseconds(400))
            await stage.press(press)
        }
        let image = await stage.settled()
        // An ambiguous view leaves everything inside it ambiguous too, so
        // each is named by the outermost one, with the views it stands in.
        // AppKit's text views place their insides by frame and report them
        // ambiguous all the same.
        // A hidden view may be left unplaced until it is shown.
        let found = (stage.contentView?.ambiguousLayoutDescendants() ?? []).filter { view in
            !view.isHiddenOrHasHiddenAncestor && !sequence(first: view, next: \.superview).contains { $0 is NSText || $0 is NSTextField }
                && !"\(type(of: view))".hasPrefix("NSTextIndicator") && !"\(type(of: view))".hasPrefix("NSTextInsertion")
        }
        let kinds = found.filter { view in !(view.superview?.hasAmbiguousLayout ?? false) }.map { view in
            sequence(first: view, next: \.superview).prefix(4).map { "\(type(of: $0))" }.joined(separator: " < ")
        }
        ambiguous = Array(Set(kinds)).sorted()
        return image
    }

    private static func differing(_ one: CGImage, _ other: CGImage) -> Int {
        guard one.width == other.width, one.height == other.height, one.bytesPerRow == other.bytesPerRow,
            let a = one.dataProvider?.data as Data?, let b = other.dataProvider?.data as Data?, a.count == b.count
        else { return Int.max }
        let step = one.bitsPerPixel / 8
        return stride(from: 0, to: a.count - step, by: step).reduce(0) { count, at in
            count + (a[at..<(at + step)] == b[at..<(at + step)] ? 0 : 1)
        }
    }
}
