import AmuxCore
import AmuxMacScreens
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI
import XCTest

/// End-to-end performance benchmark for the Mac Review pane on a large diff
/// (~120 files, ~24k changed lines, or any local git repo named by
/// `AMUX_REVIEW_PERF_REPO` with optional `AMUX_REVIEW_PERF_BASE`).
///
/// Measures what a person actually feels in the optimised `AmuxMacBench` build
/// against a real release daemon:
/// 1. Cold open of the Review tab (summary, first lines, all files loaded, stalls)
/// 2. Warm reopen of the Review tab (close & reopen inspector)
/// 3. Smooth wheel scrolling down through the diff
/// 4. Scrollbar thumb scrubbing across the whole diff
/// 5. Large scrollbar jumps (0% -> 50% -> 95% -> 10%)
/// 6. Folding and unfolding a file once the full diff is loaded
/// 7. Opening a file of 20,000 lines, and scrolling and jumping through it
///
/// Runs only when `AMUX_REVIEW_PERF` names an output folder where `report.md`
/// and `samples.json` are written:
///
///   AMUX_REVIEW_PERF=target/bench/review-mac \
///     TESTNET_BINARIES=... \
///     xcrun xctest -XCTest AmuxMacBench.ReviewPerf target/mac/AmuxMacBench.xctest
@MainActor
final class ReviewPerf: XCTestCase {
    private var daemon: ScratchDaemon?
    private var samples: [BenchSample] = []

    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    override func tearDown() async throws {
        if ProcessInfo.processInfo.environment["AMUX_REVIEW_PERF_KEEP"] == nil { daemon?.stop() }
        daemon = nil
    }

    func testLargeReviewPerformance() async throws {
        let env = ProcessInfo.processInfo.environment
        guard let outPath = env["AMUX_REVIEW_PERF"], !outPath.isEmpty else {
            throw XCTSkip("set AMUX_REVIEW_PERF to an output folder to run the Mac review benchmark")
        }
        let out = URL(filePath: outPath)
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)

        // Either measure an existing local git repo or seed a deterministic ~120-file / ~24k-line repo.
        let repoDir: URL
        if let custom = env["AMUX_REVIEW_PERF_REPO"], !custom.isEmpty {
            repoDir = URL(filePath: custom)
        } else {
            repoDir = try ScratchDaemon.directory().appending(path: "review-repo")
            try FileManager.default.createDirectory(at: repoDir, withIntermediateDirectories: true)
            try Self.seedLargeReviewRepo(at: repoDir)
        }

        let script = try Self.agentScript()
        let daemon = try ScratchDaemon(
            extra: """
                [agents.reviewer]
                name = "Reviewer"
                command = "\(ScratchDaemon.fakeAcp.path)"
                args = ["acp"]
                env = { AMUX_FAKE_SCRIPT = "\(script.path)" }

                """)
        self.daemon = daemon
        setenv("AMUX_CONFIG", daemon.config.path, 1)
        defer { unsetenv("AMUX_CONFIG") }

        let agent = try await startAgent(in: repoDir)

        // Fresh AppModel so the first Review open is cold in this process.
        let model = AppModel()
        await model.start()
        try await until("the fleet lists the agent", within: 60) {
            model.stores?.fleet.loaded == true && model.row(agent) != nil
        }
        model.setup?.close()

        let stage = Stage(AppWindow(model: model), size: CGSize(width: 1440, height: 860))
        defer { stage.close() }
        stage.window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
        stage.window.appearance = NSAppearance(named: .aqua)
        stage.window.orderBack(nil)
        defer { stage.window.orderOut(nil) }

        let meter = MainThreadMeter()
        model.openChat(agent)
        try await until("the chat opens", within: 60) {
            model.chat?.frame?.agent == agent && model.chat?.ids.isEmpty == false
        }
        try await Task.sleep(for: .milliseconds(500))
        try await quiet(meter)

        // 1. Cold open of the Review tab.
        try await measureOpen(name: "open review (cold)", model: model, meter: meter, recordStats: true)

        let page = try XCTUnwrap(model.chat?.reviewPage?.page)
        let header = try XCTUnwrap(page.header)
        let totalRows = page.rows.count
        let firstPath = page.rows.compactMap { row -> String? in
            if case .file(let head) = row.of, !head.folded { return head.path }
            return nil
        }.first

        // 2. Warm reopen (close & reopen its tab, 3 samples).
        let warmRuns = Int(env["AMUX_REVIEW_PERF_SAMPLES"] ?? "") ?? 3
        for _ in 0..<warmRuns {
            model.place.close(.review)
            model.chat?.closeReviewPage()
            try await until("review closed") { model.chat?.reviewPage == nil }
            try await quiet(meter)
            try await measureOpen(name: "open review (warm)", model: model, meter: meter, recordStats: false)
        }

        // Expand the Review pane to full width so the file selector column is
        // visible beside the diff (the normal wide-review layout).
        model.place.toolsWide = true
        try await Task.sleep(for: .milliseconds(350))
        try await quiet(meter)

        // Locate the Review pane's NSScrollView (not the chat feed).
        let reviewScroll = try XCTUnwrap(
            Self.findReviewScrollView(in: stage.window, excluding: model.feed),
            "could not find the review pane's NSScrollView"
        )
        let docHeight = reviewScroll.documentView?.bounds.height ?? 0
        let viewHeight = reviewScroll.contentView.bounds.height
        add("workload", "files", "count", Double(header.files))
        add("workload", "changed lines", "count", Double(header.added + header.removed))
        add("workload", "composed rows", "count", Double(totalRows))
        add("workload", "document height", "pt", Double(docHeight))

        // 3. Smooth wheel scrolling down through the diff.
        try await measureSmoothScroll(reviewScroll, meter: meter, ticks: 40, step: 350)

        // 4. Scrollbar thumb scrubbing rapidly across the entire diff.
        try await measureScrub(reviewScroll, meter: meter)

        // 5. Big instant scrollbar jumps (0% -> 50% -> 95% -> 10% -> 75%).
        try await measureJumps(reviewScroll, meter: meter)

        // 6. Clicking files in the file selector sidebar (verifying instant jumps).
        if let fileListScroll = Self.findFileListScrollView(
            in: stage.window, excluding: [model.feed, reviewScroll].compactMap { $0 }
        ) {
            try await measureFileSelectorJumps(
                window: stage.window, reviewScroll: reviewScroll, fileListScroll: fileListScroll, meter: meter)
        } else {
            XCTFail("could not find the review file selector's NSScrollView")
        }

        // 7. Folding and unfolding a file with the full diff loaded.
        if let firstPath {
            try await measureToggleFold(firstPath, model: model, meter: meter, repeats: 5)
        }

        // 8. A file of 20,000 lines, read whole.
        try await measureLongFile(
            repoDir.deletingLastPathComponent().appending(path: "long.rs"), model: model, window: stage.window,
            meter: meter)

        // Report + JSON output.
        let reportText = Self.formatReport(samples: samples, header: header, rows: totalRows, docHeight: docHeight, viewHeight: viewHeight)
        print("\n" + reportText)
        try reportText.write(to: out.appending(path: "report.md"), atomically: true, encoding: .utf8)
        let json = try JSONEncoder().encode(samples)
        try json.write(to: out.appending(path: "samples.json"))
    }

    // MARK: - Measured Cases

    private func measureOpen(
        name: String, model: AppModel, meter: MainThreadMeter, recordStats: Bool
    ) async throws {
        try await quiet(meter)
        let bytesBefore = Bridge.bytesReceived
        let memBefore = Footprint.megabytes()

        let summaryFrame = FirstFrame { model.chat?.reviewPage?.page.header != nil }
        let firstLinesFrame = FirstFrame {
            guard let rows = model.chat?.reviewPage?.page.rows else { return false }
            return rows.contains { if case .line = $0.of { return true } else { return false } }
        }
        let allLoadedFrame = FirstFrame {
            guard let page = model.chat?.reviewPage?.page, page.header != nil else { return false }
            if !page.toFetch.isEmpty { return false }
            return !page.rows.contains { if case .loading = $0.of { return true } else { return false } }
        }

        meter.start()
        let began = MainThreadMeter.now
        model.place.show(.review)

        try await until("\(name) all files loaded", within: 120) { allLoadedFrame.at != nil }
        try await quiet(meter)
        let span = meter.stop()
        summaryFrame.stop()
        firstLinesFrame.stop()
        allLoadedFrame.stop()

        let toSummary = ((summaryFrame.at ?? began) - began) * 1000
        let toFirstLines = ((firstLinesFrame.at ?? began) - began) * 1000
        let toAllLoaded = ((allLoadedFrame.at ?? began) - began) * 1000

        add(name, "time to summary", "ms", toSummary)
        add(name, "time to first lines", "ms", toFirstLines)
        add(name, "time to all loaded", "ms", toAllLoaded)
        add(name, "settled", "ms", span.settled * 1000)
        add(name, "longest main-thread stretch", "ms", span.longest * 1000)
        add(name, "main-thread busy", "ms", span.allBusy * 1000)
        add(name, "missed frame time", "ms", span.missed * 1000)
        add(name, "frames over 16.7ms", "count", Double(span.over))
        add(name, "hitches (>50ms)", "count", Double(span.hitches))
        if recordStats {
            add(name, "bytes received", "bytes", Double(Bridge.bytesReceived - bytesBefore))
            add(name, "memory growth", "MiB", Footprint.megabytes() - memBefore)
            add(name, "memory footprint", "MiB", Footprint.megabytes())
        }
    }

    private func measureSmoothScroll(
        _ scroll: NSScrollView, meter: MainThreadMeter, ticks: Int, step: CGFloat
    ) async throws {
        Self.scrollTo(scroll, fraction: 0)
        try await quiet(meter)
        let docHeight = scroll.documentView?.bounds.height ?? 0
        let viewHeight = scroll.contentView.bounds.height
        let maxY = max(0, docHeight - viewHeight)
        let isFlipped = scroll.documentView?.isFlipped ?? true
        let startY = scroll.contentView.bounds.origin.y
        var y = startY
        meter.start()
        let began = MainThreadMeter.now
        for _ in 0..<ticks {
            // Step smoothly down the document at ~60 Hz (like continuous trackpad/wheel scrolling).
            y = isFlipped ? min(maxY, y + step) : max(0, y - step)
            scroll.contentView.scroll(to: NSPoint(x: 0, y: y))
            scroll.reflectScrolledClipView(scroll.contentView)
            try await Task.sleep(for: .milliseconds(16))
        }
        try await quiet(meter)
        let span = meter.stop()
        let elapsed = max(MainThreadMeter.now - began, 0.001)
        let moved = abs(scroll.contentView.bounds.origin.y - startY)
        XCTAssertGreaterThan(moved, 1000, "smooth scroll should advance through the diff")
        let name = "smooth scroll (60Hz)"
        add(name, "longest main-thread stretch", "ms", span.longest * 1000)
        add(name, "main-thread busy", "ms/s", span.allBusy / elapsed * 1000)
        add(name, "main-thread CPU", "%", span.cpuSeconds / elapsed * 100)
        add(name, "missed frame time", "ms", span.missed * 1000)
        add(name, "frames over 16.7ms", "count", Double(span.over))
        add(name, "hitches (>50ms)", "count", Double(span.hitches))
        add(name, "distance scrolled", "pt", Double(moved))
    }

    private func measureLongFile(
        _ url: URL, model: AppModel, window: NSWindow, meter: MainThreadMeter
    ) async throws {
        let text = (0..<2500).map { at in
            """
            /// Adds what worker \(at) counted to what came before it.
            pub fn step_\(at)(input: usize, label: &'static str) -> usize {
                let base = input.saturating_add(\(at));
                if label.is_empty() {
                    return base;
                }
                base.wrapping_mul(31)
            }
            """
        }.joined(separator: "\n")
        try text.write(to: url, atomically: true, encoding: .utf8)
        func shown() -> NSScrollView? {
            guard let scroll = Self.findReviewScrollView(in: window, excluding: model.feed),
                let words = scroll.documentView as? NSTextView, words.string.utf16.count > 400_000
            else { return nil }
            return scroll
        }
        try await quiet(meter)
        let drawn = FirstFrame { shown() != nil }
        meter.start()
        let began = MainThreadMeter.now
        let link = FileLink(path: url.path, line: nil, lastLine: nil)
        model.openFile(link)
        try await until("the long file", within: 60) { drawn.at != nil }
        try await quiet(meter)
        let span = meter.stop()
        drawn.stop()
        let name = "long file: open"
        add(name, "time to text", "ms", ((drawn.at ?? began) - began) * 1000)
        add(name, "longest main-thread stretch", "ms", span.longest * 1000)
        add(name, "main-thread busy", "ms", span.allBusy * 1000)
        let scroll = try XCTUnwrap(shown())
        let before = samples.count
        try await measureSmoothScroll(scroll, meter: meter, ticks: 120, step: 350)
        try await measureJumps(scroll, meter: meter)
        samples = samples.prefix(before) + samples.dropFirst(before).map {
            BenchSample(case: "long file: \($0.case)", metric: $0.metric, unit: $0.unit, value: $0.value)
        }
    }

    private func measureScrub(_ scroll: NSScrollView, meter: MainThreadMeter) async throws {
        Self.scrollTo(scroll, fraction: 0)
        try await quiet(meter)
        let stops: [CGFloat] = [
            0.05, 0.12, 0.22, 0.35, 0.50, 0.65, 0.80, 0.92, 0.99,
            0.82, 0.60, 0.38, 0.18, 0.02, 0.45, 0.78, 0.95,
        ]
        meter.start()
        let began = MainThreadMeter.now
        for fraction in stops {
            Self.scrollTo(scroll, fraction: fraction)
            try await Task.sleep(for: .milliseconds(32))
        }
        try await quiet(meter)
        let span = meter.stop()
        let elapsed = max(MainThreadMeter.now - began, 0.001)
        let name = "scrollbar scrub"
        add(name, "longest main-thread stretch", "ms", span.longest * 1000)
        add(name, "main-thread busy", "ms", span.allBusy * 1000)
        add(name, "main-thread busy rate", "ms/s", span.allBusy / elapsed * 1000)
        add(name, "missed frame time", "ms", span.missed * 1000)
        add(name, "frames over 16.7ms", "count", Double(span.over))
        add(name, "hitches (>50ms)", "count", Double(span.hitches))
        add(name, "settled", "ms", span.settled * 1000)
    }

    private func measureJumps(_ scroll: NSScrollView, meter: MainThreadMeter) async throws {
        let targets: [CGFloat] = [0.50, 0.95, 0.10, 0.75, 0.0]
        Self.scrollTo(scroll, fraction: 0)
        try await quiet(meter)
        for target in targets {
            meter.start()
            Self.scrollTo(scroll, fraction: target)
            try await Task.sleep(for: .milliseconds(32))
            try await quiet(meter)
            let span = meter.stop()
            let name = "scrollbar jump"
            add(name, "settled", "ms", span.settled * 1000)
            add(name, "longest main-thread stretch", "ms", span.longest * 1000)
            add(name, "main-thread busy", "ms", span.allBusy * 1000)
            add(name, "missed frame time", "ms", span.missed * 1000)
            add(name, "hitches (>50ms)", "count", Double(span.hitches))
        }
    }

    private func measureFileSelectorJumps(
        window: NSWindow, reviewScroll: NSScrollView, fileListScroll: NSScrollView, meter: MainThreadMeter
    ) async throws {
        Self.scrollTo(reviewScroll, fraction: 0)
        try await quiet(meter)
        // Pick 5 distant regions across the 120-file selector column.
        let targets: [CGFloat] = [0.50, 0.90, 0.15, 0.72, 0.0]
        var jumps = 0
        for target in targets {
            Self.scrollTo(fileListScroll, fraction: target)
            try await Task.sleep(for: .milliseconds(60))
            try await quiet(meter)

            let rectInWindow = fileListScroll.convert(fileListScroll.bounds, to: nil)
            let clickX = rectInWindow.midX
            let beforeY = reviewScroll.documentVisibleRect.minY

            // Try offsets near midY (if a folder heading sits right at midY, step by 14 pt).
            var jumped = false
            for dy in [CGFloat(0), -14, 14, -28, 28] {
                let clickPt = NSPoint(x: clickX, y: rectInWindow.midY + dy)
                let moved = FirstFrame { abs(reviewScroll.documentVisibleRect.minY - beforeY) > 500 }
                meter.start()
                let began = MainThreadMeter.now
                for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                    if let event = NSEvent.mouseEvent(
                        with: type, location: clickPt, modifierFlags: [],
                        timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: window.windowNumber, context: nil,
                        eventNumber: 0, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)
                    {
                        window.sendEvent(event)
                    }
                    try await Task.sleep(for: .milliseconds(10))
                }
                try await Task.sleep(for: .milliseconds(60))
                if moved.at != nil {
                    try await quiet(meter)
                    let span = meter.stop()
                    moved.stop()
                    let name = "file selector jump"
                    add(name, "time to jumped frame", "ms", ((moved.at ?? began) - began) * 1000)
                    add(name, "settled", "ms", span.settled * 1000)
                    add(name, "longest main-thread stretch", "ms", span.longest * 1000)
                    add(name, "main-thread busy", "ms", span.allBusy * 1000)
                    add(name, "missed frame time", "ms", span.missed * 1000)
                    add(name, "hitches (>50ms)", "count", Double(span.hitches))
                    jumps += 1
                    jumped = true
                    break
                } else {
                    _ = meter.stop()
                    moved.stop()
                }
            }
            XCTAssertTrue(jumped, "clicking file selector at fraction \(target) should jump the diff")
        }
        XCTAssertEqual(jumps, targets.count)
    }

    private func measureToggleFold(
        _ path: String, model: AppModel, meter: MainThreadMeter, repeats: Int
    ) async throws {
        let review = try XCTUnwrap(model.chat?.reviewPage)
        for _ in 0..<repeats {
            try await quiet(meter)
            let beforeCount = review.page.rows.count
            let drawn = FirstFrame { review.page.rows.count != beforeCount }
            meter.start()
            let began = MainThreadMeter.now
            review.fold(path, true)
            try await until("fold toggled", within: 30) { drawn.at != nil }
            try await quiet(meter)
            let span = meter.stop()
            drawn.stop()
            let name = "toggle file fold"
            add(name, "time to drawn frame", "ms", ((drawn.at ?? began) - began) * 1000)
            add(name, "settled", "ms", span.settled * 1000)
            add(name, "longest main-thread stretch", "ms", span.longest * 1000)
            add(name, "main-thread busy", "ms", span.allBusy * 1000)
            // Restore state before next sample.
            let restoreCount = review.page.rows.count
            review.fold(path, false)
            try await until("fold restored", within: 30) { review.page.rows.count != restoreCount }
            try await quiet(meter)
        }
    }

    // MARK: - ScrollView Helpers

    private static func findReviewScrollView(in window: NSWindow, excluding feed: NSScrollView?) -> NSScrollView? {
        guard let root = window.contentView else { return nil }
        var found: [NSScrollView] = []
        func walk(_ view: NSView) {
            if let sv = view as? NSScrollView, sv !== feed {
                found.append(sv)
            }
            for child in view.subviews { walk(child) }
        }
        walk(root)
        // Prefer the scroll view in the inspector (right side) with the tallest document.
        return found
            .filter { $0.bounds.width > 200 && $0.bounds.height > 200 }
            .max { ($0.documentView?.bounds.height ?? 0) < ($1.documentView?.bounds.height ?? 0) }
    }

    private static func findFileListScrollView(in window: NSWindow, excluding: [NSScrollView]) -> NSScrollView? {
        guard let root = window.contentView else { return nil }
        var found: [NSScrollView] = []
        func walk(_ view: NSView) {
            if let sv = view as? NSScrollView, !excluding.contains(where: { $0 === sv }) {
                found.append(sv)
            }
            for child in view.subviews { walk(child) }
        }
        walk(root)
        // The file selector column is ~247 pt wide on the trailing edge of the Review pane.
        return found
            .filter { $0.bounds.width >= 180 && $0.bounds.width <= 320 && $0.bounds.height > 200 }
            .max { $0.convert($0.bounds, to: nil).maxX < $1.convert($1.bounds, to: nil).maxX }
    }

    private static func scrollTo(_ scroll: NSScrollView, fraction: CGFloat) {
        guard let doc = scroll.documentView else { return }
        let maxY = max(0, doc.bounds.height - scroll.contentView.bounds.height)
        let f = doc.isFlipped ? fraction : (1 - fraction)
        let y = min(maxY, max(0, maxY * f))
        scroll.contentView.scroll(to: NSPoint(x: 0, y: y))
        scroll.reflectScrolledClipView(scroll.contentView)
    }

    // MARK: - Agent & Repo Seeding

    private func startAgent(in folder: URL) async throws -> AgentKey {
        let builder = AppModel()
        await builder.start()
        try await until("setting up") { builder.setup?.step != nil }
        while builder.setup?.step != nil { builder.setup?.later() }
        builder.setup?.close()
        let stores = try XCTUnwrap(builder.stores)
        try await until("this Mac lists reviewer") {
            let offered = stores.hosts.local?.providers.map(\.provider) ?? []
            return offered.contains("reviewer")
        }
        builder.newAgent()
        let starting = try XCTUnwrap(builder.starting)
        try await until("New Agent lists reviewer") { starting.agents.contains { $0.provider == "reviewer" } }
        starting.choose(provider: "reviewer")
        starting.choose(directory: folder.path, on: try XCTUnwrap(starting.machine))
        try await until("reviewer offered") { starting.offer == .offered }
        starting.message = Draft(words: "Ready", attachments: [])
        starting.start()
        let agent = try XCTUnwrap(builder.place.agent)
        try await until("reviewer started", within: 60) { builder.row(agent) != nil }
        try await until("turn ended", within: 60) {
            guard let chat = builder.chat, chat.frame?.composer.activity == nil, chat.frame?.caughtUp == true
            else { return false }
            return chat.ids.suffix(6).contains { id in
                if case .prose(let text, _, _)? = chat.row(id)?.kind {
                    return ChatWords.text(of: text).contains("Ready for review")
                }
                return false
            }
        }
        builder.runtime?.stop()
        return agent
    }

    private static func agentScript() throws -> URL {
        let dir = try ScratchDaemon.directory()
        let file = dir.appending(path: "reviewer.json")
        let script: [String: Any] = [
            "steps": [
                ["text": ["chunks": ["Ready for review."]]],
                "turn_end",
            ]
        ]
        try JSONSerialization.data(withJSONObject: script, options: [.sortedKeys]).write(to: file)
        return file
    }

    /// Deterministic ~120-file, ~24k-changed-line multi-language git repo
    /// matching `measure_large_review_pipeline` in Rust.
    private static func seedLargeReviewRepo(at work: URL) throws {
        func writeFile(_ rel: String, _ content: String) throws {
            let url = work.appending(path: rel)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try content.write(to: url, atomically: true, encoding: .utf8)
        }
        func git(_ args: [String]) throws {
            let process = Process()
            process.executableURL = URL(filePath: "/usr/bin/git")
            process.currentDirectoryURL = work
            process.arguments = [
                "-c", "user.name=amux",
                "-c", "user.email=amux@example.invalid",
                "-c", "commit.gpgsign=false",
                "-c", "core.fsmonitor=false",
            ] + args
            process.standardOutput = Pipe()
            process.standardError = Pipe()
            try process.run()
            process.waitUntilExit()
            XCTAssertEqual(process.terminationStatus, 0, "git \(args.joined(separator: " ")) failed")
        }
        func rustFile(_ idx: Int, blocks: Int, edited: Bool) -> String {
            var s = "//! Module m\(String(format: "%03d", idx)) for review benchmarking.\n\n"
            s.reserveCapacity(blocks * 180)
            for b in 0..<blocks {
                let hit = edited && b % 8 == 3
                let val = hit ? b * 3 + 7 : b * 2 + 1
                let name = hit ? "compute_fast" : "compute_value"
                s += """
                    pub struct Worker\(idx)_\(b) {
                        pub count: usize,
                        pub label: &'static str,
                    }
                    impl Worker\(idx)_\(b) {
                        pub fn \(name)(&self, input: usize) -> usize {
                            let base = self.count + input;
                            base.saturating_add(\(val))
                        }
                    }

                    """
                if hit {
                    s += "    // Extra explanation line added by agent in block \(b) of file \(idx).\n"
                    s += "pub fn helper_\(idx)_\(b)(x: usize) -> usize { x.wrapping_mul(31).wrapping_add(\(b)) }\n"
                }
            }
            return s
        }
        func swiftFile(_ idx: Int, blocks: Int, edited: Bool) -> String {
            var s = "import Foundation\n\n"
            s.reserveCapacity(blocks * 150)
            for b in 0..<blocks {
                let hit = edited && b % 7 == 2
                let fnName = hit ? "renderFast" : "renderRow"
                s += """
                    public struct Panel\(idx)_\(b): Sendable {
                        public let id: Int = \(b)
                        public func \(fnName)(offset: Int) -> Int {
                            return id + offset + \(hit ? 42 : 1)
                        }
                    }

                    """
            }
            return s
        }
        func tsFile(_ idx: Int, blocks: Int, edited: Bool) -> String {
            var s = ""
            s.reserveCapacity(blocks * 130)
            for b in 0..<blocks {
                let hit = edited && b % 6 == 1
                let op = hit ? "normalizeRecord" : "formatRecord"
                s += """
                    export function \(op)_\(idx)_\(b)(value: number, tag: string): string {
                      const scaled = value * \(hit ? 10 : 2);
                      return `${tag}:${scaled}`;
                    }

                    """
            }
            return s
        }
        func pyFile(_ idx: Int, blocks: Int, edited: Bool) -> String {
            var s = ""
            for b in 0..<blocks {
                let hit = edited && b % 6 == 2
                let k = hit ? "scaled_total" : "raw_total"
                s += "def step_\(idx)_\(b)(items: list[int]) -> int:\n    \(k) = sum(items) + \(b)\n    return \(k)\n\n"
            }
            return s
        }

        try git(["init", "-q", "-b", "main"])
        for i in 0..<50 { try writeFile(String(format: "crates/core/src/mod_%02d.rs", i), rustFile(i, blocks: 45, edited: false)) }
        for i in 0..<15 { try writeFile(String(format: "apps/apple/Sources/View_%02d.swift", i), swiftFile(i, blocks: 45, edited: false)) }
        for i in 0..<10 { try writeFile(String(format: "js/web/src/comp_%02d.ts", i), tsFile(i, blocks: 50, edited: false)) }
        for i in 0..<5 { try writeFile(String(format: "scripts/tool_%02d.py", i), pyFile(i, blocks: 50, edited: false)) }
        for i in 0..<5 { try writeFile(String(format: "crates/legacy/src/old_%02d.rs", i), rustFile(200 + i, blocks: 25, edited: false)) }
        for i in 0..<5 { try writeFile(String(format: "crates/rename/src/before_%02d.rs", i), rustFile(300 + i, blocks: 30, edited: false)) }
        try writeFile("Cargo.lock", (0..<400).map { "[[package]]\nname = \"dep-\($0)\"\nversion = \"1.0.0\"\n" }.joined())
        for i in 0..<2 {
            let g = "// @generated by codegen — DO NOT EDIT\n" + (0..<300).map { "pub const GEN_\(i)_\($0): u32 = \($0);\n" }.joined()
            try writeFile("crates/gen/src/gen_\(i).rs", g)
        }
        try writeFile("vendor/third_party.js", (0..<300).map { "var v\($0) = \($0);\n" }.joined())
        try git(["add", "."])
        try git(["commit", "-q", "-m", "base"])
        try git(["switch", "-q", "-c", "feature"])

        for i in 0..<50 { try writeFile(String(format: "crates/core/src/mod_%02d.rs", i), rustFile(i, blocks: 45, edited: true)) }
        for i in 0..<15 { try writeFile(String(format: "apps/apple/Sources/View_%02d.swift", i), swiftFile(i, blocks: 45, edited: true)) }
        for i in 0..<10 { try writeFile(String(format: "js/web/src/comp_%02d.ts", i), tsFile(i, blocks: 50, edited: true)) }
        for i in 0..<5 { try writeFile(String(format: "scripts/tool_%02d.py", i), pyFile(i, blocks: 50, edited: true)) }
        for i in 0..<15 { try writeFile(String(format: "crates/feature/src/new_%02d.rs", i), rustFile(400 + i, blocks: 45, edited: false)) }
        for i in 0..<5 { try writeFile(String(format: "apps/apple/Sources/NewView_%02d.swift", i), swiftFile(400 + i, blocks: 50, edited: false)) }
        for i in 0..<5 { try writeFile(String(format: "js/web/src/new_comp_%02d.ts", i), tsFile(400 + i, blocks: 60, edited: false)) }
        for i in 0..<5 {
            try? FileManager.default.removeItem(at: work.appending(path: String(format: "crates/rename/src/before_%02d.rs", i)))
            try writeFile(String(format: "crates/rename/src/after_%02d.rs", i), rustFile(300 + i, blocks: 30, edited: true))
        }
        for i in 0..<5 {
            try? FileManager.default.removeItem(at: work.appending(path: String(format: "crates/legacy/src/old_%02d.rs", i)))
        }
        try writeFile("Cargo.lock", (0..<420).map { "[[package]]\nname = \"dep-\($0)\"\nversion = \"1.0.1\"\n" }.joined())
        for i in 0..<2 {
            let g = "// @generated by codegen — DO NOT EDIT\n" + (0..<320).map { "pub const GEN_\(i)_\($0): u32 = \($0 + 1);\n" }.joined()
            try writeFile("crates/gen/src/gen_\(i).rs", g)
        }
        try writeFile("vendor/third_party.js", (0..<310).map { "var v\($0) = \($0 + 1);\n" }.joined())
        let bin = work.appending(path: "assets/preview.png")
        try FileManager.default.createDirectory(at: bin.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data([0x89, 0x50, 0x4E, 0x47, 0, 0, 1, 2, 3, 4]).write(to: bin)

        try git(["add", "crates/core", "crates/legacy", "crates/rename", "Cargo.lock", "crates/gen"])
        try git(["commit", "-q", "-m", "agent checkpoint"])
    }

    // MARK: - Samples & Formatting

    private func add(_ name: String, _ metric: String, _ unit: String, _ value: Double) {
        samples.append(BenchSample(case: name, metric: metric, unit: unit, value: value))
    }

    private static func formatReport(
        samples: [BenchSample], header: ReviewHeader, rows: Int, docHeight: CGFloat, viewHeight: CGFloat
    ) -> String {
        var lines = [
            "### Mac Review UI Benchmark (`AmuxMacBench` / Measured)",
            "",
            "- **Workload**: \(header.files) files, +\(header.added) / −\(header.removed) lines (\(header.added + header.removed) changed), \(rows) composed rows",
            String(format: "- **Scroll view**: document height %.0f pt (viewport %.0f pt)", docHeight, viewHeight),
            "",
            "| Case | Metric | Median | Max | Unit | Samples |",
            "| --- | --- | ---: | ---: | --- | ---: |",
        ]
        var seen: [(String, String)] = []
        for s in samples where !seen.contains(where: { $0.0 == s.case && $0.1 == s.metric }) {
            seen.append((s.case, s.metric))
        }
        for (c, m) in seen where c != "workload" {
            let group = samples.filter { $0.case == c && $0.metric == m }
            let vals = group.map(\.value).sorted()
            let med = vals.count % 2 == 1 ? vals[vals.count / 2] : (vals[vals.count / 2 - 1] + vals[vals.count / 2]) / 2
            let hi = vals.last ?? 0
            let unit = group.first?.unit ?? ""
            let fmt: (Double) -> String = unit == "count" || unit == "bytes"
                ? { String(format: "%.0f", $0) }
                : { String(format: "%.1f", $0) }
            lines.append("| `\(c)` | \(m) | \(fmt(med)) | \(fmt(hi)) | \(unit) | \(vals.count) |")
        }
        return lines.joined(separator: "\n") + "\n"
    }

    // MARK: - Waiting

    private func quiet(_ meter: MainThreadMeter) async throws {
        let deadline = Date().addingTimeInterval(30)
        while Date() < deadline {
            try await Task.sleep(for: .milliseconds(50))
            if meter.quietFor >= 0.35 { return }
        }
        XCTFail("the main thread never went quiet")
        throw Waited(what: "the main thread going quiet")
    }

    private func until(_ what: String, within seconds: TimeInterval = 30, _ check: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while !check() {
            if Date() > deadline {
                XCTFail("never saw \(what)")
                throw Waited(what: what)
            }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    private struct Waited: LocalizedError {
        let what: String
        var errorDescription: String? { "never saw \(what)" }
    }
}
