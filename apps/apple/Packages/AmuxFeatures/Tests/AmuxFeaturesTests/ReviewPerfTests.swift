import AmuxCore
import AmuxDesign
import AmuxWords
import CoreFoundation
import QuartzCore
import SwiftUI
import UIKit
import XCTest

@testable import AmuxFeatures

/// Performance benchmark for the iOS ReviewScreen on a large 120-file / ~19,200-row
/// diff (matching the Mac `ReviewPerf` workload) hosted in a real iPhone-sized
/// `UIWindow` on the iOS Simulator.
///
/// Runs only when `AMUX_IOS_REVIEW_PERF` is set (to an output file path or "1"):
///
///   SIMCTL_CHILD_AMUX_IOS_REVIEW_PERF=/tmp/review-ios-baseline.md \
///     scripts/buck2 test //apps/apple/Packages/AmuxFeatures:AmuxFeaturesTests -- --filter ReviewPerfTests
@MainActor
final class ReviewPerfTests: XCTestCase {
    private static let phoneSize = CGSize(width: 393, height: 852)

    func testLargeReviewPerformance() async throws {
        let env = ProcessInfo.processInfo.environment
        guard let target = env["AMUX_IOS_REVIEW_PERF"], !target.isEmpty else {
            throw XCTSkip("set AMUX_IOS_REVIEW_PERF to run the iOS review benchmark")
        }

        let workload = Self.buildWorkload(files: 120, foldedCount: 5)
        let source = PerfReviewSource(initialPage: workload.page, allFileRows: workload.fileRowsByPath)
        let model = ChatModel(source: source)
        let session = model.openReviewPage()
        source.onPatch = { [weak model] patch in
            model?.apply(ChatDelta(
                chat: 0,
                keys: .reload([]),
                rows: [],
                frame: nil,
                ask: nil,
                overview: nil,
                settings: nil,
                agents: nil,
                review: nil,
                reviewPatch: patch,
                keptDraft: nil))
        }

        var rows: [(String, String, Double, Double, String, Int)] = []

        func record(_ name: String, _ metric: String, _ values: [Double], _ unit: String) {
            guard !values.isEmpty else { return }
            let sorted = values.sorted()
            let med = sorted[sorted.count / 2]
            let mx = sorted.last ?? med
            rows.append((name, metric, med, mx, unit, values.count))
        }

        // 1. Initial render & layout of 120-file / 18.6k-row ReviewScreen.
        let openStart = CACurrentMediaTime()
        let window = UIWindow(frame: CGRect(origin: .zero, size: Self.phoneSize))
        let host = UIHostingController(
            rootView: NavigationStack {
                ReviewScreen(session: session, done: {})
            }
            .environment(\.design, .app))
        window.rootViewController = host
        window.makeKeyAndVisible()
        Self.flushFrame(window)
        let firstFrameMs = (CACurrentMediaTime() - openStart) * 1000
        defer {
            window.isHidden = true
            window.rootViewController = nil
        }

        record("initial render", "time to drawn", [firstFrameMs], "ms")

        let scroll = try XCTUnwrap(Self.findReviewScrollView(in: window), "could not locate review UIScrollView")
        let contentHeight = scroll.contentSize.height
        let viewportHeight = scroll.bounds.height

        // 2. Smooth scroll (40 steps x 350 pt).
        scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top), animated: false)
        Self.flushFrame(window)
        try await pumpFrames(2)

        var y = scroll.contentOffset.y
        let maxY = max(y, scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom)
        let steps = 40
        var scrollFrames: [Double] = []
        scrollFrames.reserveCapacity(steps)
        for _ in 0..<steps {
            y = min(maxY, y + 350)
            let t0 = CACurrentMediaTime()
            scroll.setContentOffset(CGPoint(x: 0, y: y), animated: false)
            scroll.delegate?.scrollViewDidScroll?(scroll)
            Self.flushFrame(window)
            scrollFrames.append((CACurrentMediaTime() - t0) * 1000)
        }
        let scrollTotalMs = scrollFrames.reduce(0, +)
        let scrollOver16 = scrollFrames.filter { $0 > 16.7 }.count
        let scrollHitches = scrollFrames.filter { $0 > 50.0 }.count
        let scrollMissed = scrollFrames.reduce(0.0) { $0 + max(0, $1 - 16.7) }

        record("smooth scroll (40 steps)", "per-frame time", scrollFrames, "ms")
        record("smooth scroll (40 steps)", "total main-thread work", [scrollTotalMs], "ms")
        record("smooth scroll (40 steps)", "missed frame time", [scrollMissed], "ms")
        record("smooth scroll (40 steps)", "frames over 16.7ms", [Double(scrollOver16)], "count")
        record("smooth scroll (40 steps)", "hitches (>50ms)", [Double(scrollHitches)], "count")

        // A finger's pace: two seconds of it at 60 frames a second.
        var steadyFrames: [Double] = []
        for _ in 0..<120 {
            y = min(maxY, y + 24)
            let t0 = CACurrentMediaTime()
            scroll.setContentOffset(CGPoint(x: 0, y: y), animated: false)
            scroll.delegate?.scrollViewDidScroll?(scroll)
            Self.flushFrame(window)
            steadyFrames.append((CACurrentMediaTime() - t0) * 1000)
        }
        record("steady scroll (120 steps)", "per-frame time", steadyFrames, "ms")
        record("steady scroll (120 steps)", "total main-thread work", [steadyFrames.reduce(0, +)], "ms")

        // 3. Large jumps (0% -> 50% -> 95% -> 10% -> 75% -> 0%).
        let fractions: [CGFloat] = [0.50, 0.95, 0.10, 0.75, 0.0]
        var jumpTimes: [Double] = []
        for frac in fractions {
            let minOff = -scroll.adjustedContentInset.top
            let maxOff = max(minOff, scroll.contentSize.height - scroll.bounds.height + scroll.adjustedContentInset.bottom)
            let targetY = minOff + (maxOff - minOff) * frac
            let t0 = CACurrentMediaTime()
            scroll.setContentOffset(CGPoint(x: 0, y: targetY), animated: false)
            scroll.delegate?.scrollViewDidScroll?(scroll)
            Self.flushFrame(window)
            jumpTimes.append((CACurrentMediaTime() - t0) * 1000)
        }
        let jumpHitches = jumpTimes.filter { $0 > 50.0 }.count
        record("large jump (5x)", "frame time", jumpTimes, "ms")
        record("large jump (5x)", "hitches (>50ms)", [Double(jumpHitches)], "count")

        // 4. Single-file fold / unfold (5x on file 0).
        scroll.setContentOffset(CGPoint(x: 0, y: -scroll.adjustedContentInset.top), animated: false)
        Self.flushFrame(window)

        let firstPath = workload.firstPath
        var foldTimes: [Double] = []
        for _ in 0..<5 {
            let t0 = CACurrentMediaTime()
            session.toggleFile(firstPath)
            Self.flushFrame(window)
            foldTimes.append((CACurrentMediaTime() - t0) * 1000)
        }
        // Leave file 0 unfolded for selection test.
        if source.folded.contains(firstPath) {
            session.toggleFile(firstPath)
            Self.flushFrame(window)
        }
        let foldHitches = foldTimes.filter { $0 > 50.0 }.count
        record("toggle file fold (5x)", "frame time", foldTimes, "ms")
        record("toggle file fold (5x)", "hitches (>50ms)", [Double(foldHitches)], "count")

        // 5. Selection tap & extend (20x on visible lines).
        var selTimes: [Double] = []
        for i in 0..<20 {
            let lineIdx = 2 + (i % 15)
            let t0 = CACurrentMediaTime()
            if i % 2 == 0 {
                session.select(lineIdx)
            } else {
                session.extend(to: lineIdx + 4)
            }
            Self.flushFrame(window)
            selTimes.append((CACurrentMediaTime() - t0) * 1000)
        }
        session.clearSelection()
        let selHitches = selTimes.filter { $0 > 50.0 }.count
        record("selection tap/extend (20x)", "frame time", selTimes, "ms")
        record("selection tap/extend (20x)", "hitches (>50ms)", [Double(selHitches)], "count")

        // 6. Files menu open + pick file jump (5x across the 120-file diff).
        let filesButton = try XCTUnwrap(
            Self.findControl(identifier: "review.files", in: window),
            "could not locate review.files menu button")
        let targetIndices = [60, 114, 12, 90, 0]
        var fileJumpTimes: [Double] = []
        var menuOpenTimes: [Double] = []
        var previousOffset = scroll.contentOffset.y
        for idx in targetIndices {
            let path = String(format: "crates/module_%02d/src/file_%03d.rs", idx / 6, idx)
            let tOpen = CACurrentMediaTime()
            let actions = Self.resolveMenuActions(from: filesButton)
            menuOpenTimes.append((CACurrentMediaTime() - tOpen) * 1000)

            let action = try XCTUnwrap(
                actions.first(where: { $0.title == path }),
                "missing menu item for \(path) (got \(actions.count) items)")
            let tJump = CACurrentMediaTime()
            action.performWithSender(nil, target: nil)
            Self.flushFrame(window)
            fileJumpTimes.append((CACurrentMediaTime() - tJump) * 1000)
            let nextOffset = scroll.contentOffset.y
            XCTAssertNotEqual(nextOffset, previousOffset, "expected scroll offset to jump for \(path)")
            previousOffset = nextOffset
        }
        let fileJumpHitches = fileJumpTimes.filter { $0 > 50.0 }.count
        record("files menu resolve (5x)", "build time", menuOpenTimes, "ms")
        record("file selector jump (5x)", "frame time", fileJumpTimes, "ms")
        record("file selector jump (5x)", "hitches (>50ms)", [Double(fileJumpHitches)], "count")

        // Render Markdown report.
        var md = """
        ### iOS Review UI Benchmark (`AmuxFeaturesTests` / Simulator)

        - **Workload**: 120 files (115 open, 5 folded), \(workload.page.rows.count) composed rows, iPhone \(Int(Self.phoneSize.width))×\(Int(Self.phoneSize.height))
        - **Scroll view**: content height \(Int(contentHeight)) pt (viewport \(Int(viewportHeight)) pt)

        | Case | Metric | Median | Max | Unit | Samples |
        | --- | --- | ---: | ---: | --- | ---: |

        """
        for (name, metric, med, mx, unit, count) in rows {
            let fmtMed = unit == "count" ? String(format: "%.0f", med) : String(format: "%.1f", med)
            let fmtMx = unit == "count" ? String(format: "%.0f", mx) : String(format: "%.1f", mx)
            md += "| `\(name)` | \(metric) | \(fmtMed) | \(fmtMx) | \(unit) | \(count) |\n"
        }

        print("\n\(md)")
        if target != "1" {
            let url = URL(filePath: target)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try md.write(to: url, atomically: true, encoding: .utf8)
        }
    }

    private static func flushFrame(_ window: UIWindow) {
        window.setNeedsLayout()
        window.layoutIfNeeded()
        CATransaction.flush()
        // Drain one main-runloop pass so SwiftUI's observation/ViewGraph commit
        // and any CoreAnimation layer display execute synchronously inside the
        // measured frame.
        CFRunLoopRunInMode(.defaultMode, 0.001, false)
        window.layoutIfNeeded()
        CATransaction.flush()
    }

    private func pumpFrames(_ count: Int) async throws {
        for _ in 0..<count {
            try await Task.sleep(for: .milliseconds(16))
        }
    }

    private static func findReviewScrollView(in root: UIView) -> UIScrollView? {
        var found: [UIScrollView] = []
        func walk(_ view: UIView) {
            if let sv = view as? UIScrollView, sv.contentSize.height > 1000 {
                found.append(sv)
            }
            for sub in view.subviews { walk(sub) }
        }
        walk(root)
        return found.max(by: { $0.contentSize.height < $1.contentSize.height })
    }

    private static func findControl(identifier: String, in root: UIView) -> UIButton? {
        if let btn = root as? UIButton, btn.accessibilityIdentifier == identifier {
            return btn
        }
        for sub in root.subviews {
            if let found = findControl(identifier: identifier, in: sub) {
                return found
            }
        }
        return nil
    }

    /// Resolves a `UIButton`'s menu actions, supporting both eager `UIAction`
    /// children and lazy `UIDeferredMenuElement` providers.
    private static func resolveMenuActions(from button: UIButton) -> [UIAction] {
        if let provider = button as? MenuPresentingButton, let elements = provider.resolveMenuElements?() {
            return elements.compactMap { $0 as? UIAction }
        }
        guard let menu = button.menu else { return [] }
        return menu.children.compactMap { $0 as? UIAction }
    }

    // MARK: - Deterministic 120-File Workload

    private struct Workload {
        let page: ReviewPage
        let fileRowsByPath: [String: [ReviewRow]]
        let firstPath: String
    }

    private static func buildWorkload(files: Int, foldedCount: Int) -> Workload {
        var allRows: [ReviewRow] = []
        var byPath: [String: [ReviewRow]] = [:]
        allRows.reserveCapacity(20_000)

        var totalAdded: UInt32 = 0
        var totalRemoved: UInt32 = 0
        let kinds: [TokenKind] = [
            .keyword, .variable, .operator, .function, .punctuation, .variable, .punctuation, .number, .comment,
        ]

        for f in 0..<files {
            let dir = String(format: "crates/module_%02d/src", f / 6)
            let path = "\(dir)/file_\(String(format: "%03d", f)).rs"
            let folded = f >= files - foldedCount
            let added: UInt32 = 110
            let removed: UInt32 = 32
            totalAdded += added
            totalRemoved += removed

            let headRow = ReviewRow(
                key: "f/\(path)",
                of: .file(ReviewFileHead(
                    path: path,
                    oldPath: nil,
                    status: f % 10 == 0 ? .added : .modified,
                    added: added,
                    removed: removed,
                    binary: false,
                    language: "rust",
                    flags: folded ? [.generated] : [],
                    folded: folded,
                    changedSinceLast: f % 4 == 0,
                    inChange: true,
                    comments: f % 20 == 0 ? 1 : 0,
                    outline: [])))

            var fileRows: [ReviewRow] = [headRow]
            fileRows.reserveCapacity(170)

            for h in 0..<3 {
                let start = UInt32(h * 60 + 1)
                fileRows.append(ReviewRow(
                    key: "h/\(path)/\(h)",
                    of: .hunk(ReviewHunkHead(
                        path: path,
                        oldCommit: "bbbb",
                        oldStart: start,
                        newStart: start,
                        scope: ["impl Engine\(f)", "fn process_batch_\(h)"]))))

                for l in 0..<52 {
                    let lineNo = start + UInt32(l)
                    let kind: LineKind
                    if l % 5 == 0 {
                        kind = .removed
                    } else if l % 5 == 4 {
                        kind = .context
                    } else {
                        kind = .added
                    }
                    let text = "    let value_\(l) = compute_review_metric(ctx, batch_\(h), \(f * 100 + l)); // token"
                    let len = UInt32(text.utf8.count)
                    var runs: [ReviewRun] = []
                    var pos: UInt32 = 0
                    var k = 0
                    while pos < len {
                        let step = min(6, len - pos)
                        runs.append(ReviewRun(
                            len: step,
                            kind: kinds[k % kinds.count],
                            changed: kind != .context && k == 3))
                        pos += step
                        k += 1
                    }
                    fileRows.append(ReviewRow(
                        key: "l/\(path)/\(h)/\(l)",
                        of: .line(ReviewCodeLine(
                            path: path,
                            kind: kind,
                            oldLine: kind == .added ? nil : lineNo,
                            newLine: kind == .removed ? nil : lineNo,
                            text: text,
                            runs: runs,
                            commented: f % 20 == 0 && h == 0 && l == 5,
                            extra: false))))
                }

                if h < 2 {
                    fileRows.append(ReviewRow(
                        key: "g/\(path)/\(h)",
                        of: .gap(ReviewGap(
                            path: path,
                            hidden: 24,
                            up: ReviewContextAsk(path: path, commit: "5555", start: start + 52, end: start + 60, definition: nil),
                            down: nil,
                            loading: false))))
                }
            }

            byPath[path] = fileRows
            if folded {
                allRows.append(headRow)
            } else {
                allRows.append(contentsOf: fileRows)
            }
        }

        let header = ReviewHeader(
            baseBranch: "main",
            baseCommit: "bbbb",
            snapshot: "5555",
            view: .all,
            comparedWith: "bbbb",
            comparedBase: "",
            views: [ReviewViewTab(view: .all, files: UInt32(files))],
            rounds: 0,
            files: UInt32(files),
            added: totalAdded,
            removed: totalRemoved,
            drafts: 0,
            sent: 0,
            discardDrafts: false,
            startOver: true)

        let page = ReviewPage(
            header: header,
            banners: [],
            rows: allRows,
            empty: nil,
            toFetch: [],
            opening: false)
        return Workload(page: page, fileRowsByPath: byPath, firstPath: "crates/module_00/src/file_000.rs")
    }
}

// MARK: - Benchmark Support

@MainActor
private final class IOSMainThreadMeter {
    struct Span {
        let longest: Double
        let allBusy: Double
        let missed: Double
        let over16: Int
        let hitches: Int
    }

    static var now: Double { CACurrentMediaTime() }

    private var observer: CFRunLoopObserver?
    private var active = false
    private var turnStart: Double?
    private var longest: Double = 0
    private var allBusy: Double = 0
    private var missed: Double = 0
    private var over16 = 0
    private var hitches = 0

    func start() {
        longest = 0
        allBusy = 0
        missed = 0
        over16 = 0
        hitches = 0
        active = true
        turnStart = Self.now
        if observer == nil {
            let activities: CFRunLoopActivity = [.beforeWaiting, .afterWaiting, .entry]
            let obs = CFRunLoopObserverCreateWithHandler(kCFAllocatorDefault, activities.rawValue, true, 0) {
                [weak self] _, activity in
                guard let self, self.active else { return }
                let t = Self.now
                if activity == .beforeWaiting {
                    if let s = self.turnStart {
                        let dur = max(0, t - s)
                        self.allBusy += dur
                        if dur > self.longest { self.longest = dur }
                        if dur > 0.0167 {
                            self.over16 += 1
                            self.missed += dur - 0.0167
                        }
                        if dur > 0.050 {
                            self.hitches += 1
                        }
                        self.turnStart = nil
                    }
                } else {
                    self.turnStart = t
                }
            }
            observer = obs
            if let obs { CFRunLoopAddObserver(CFRunLoopGetMain(), obs, .commonModes) }
        }
    }

    func stop() -> Span {
        if active, let s = turnStart {
            let dur = max(0, Self.now - s)
            allBusy += dur
            if dur > longest { longest = dur }
            if dur > 0.0167 {
                over16 += 1
                missed += dur - 0.0167
            }
            if dur > 0.050 { hitches += 1 }
        }
        active = false
        turnStart = nil
        if let obs = observer {
            CFRunLoopRemoveObserver(CFRunLoopGetMain(), obs, .commonModes)
            observer = nil
        }
        return Span(longest: longest, allBusy: allBusy, missed: missed, over16: over16, hitches: hitches)
    }
}

final class PerfReviewSource: ChatSource, @unchecked Sendable {
    var page: ReviewPage
    let allFileRows: [String: [ReviewRow]]
    var folded: Set<String> = []
    var onPatch: ((ReviewPagePatch) -> Void)?

    init(initialPage: ReviewPage, allFileRows: [String: [ReviewRow]]) {
        self.page = initialPage
        self.allFileRows = allFileRows
        for row in initialPage.rows {
            if case .file(let head) = row.of, head.folded {
                folded.insert(head.path)
            }
        }
    }

    func reviewPage() -> ReviewPage? { page }

    func chooseInReview(_ choice: ReviewChoice) {
        guard case .toggleFile(let path) = choice, let full = allFileRows[path], let first = full.first,
              case .file(var head) = first.of
        else { return }
        let nowFolded: Bool
        if folded.contains(path) {
            folded.remove(path)
            nowFolded = false
        } else {
            folded.insert(path)
            nowFolded = true
        }
        head = ReviewFileHead(
            path: head.path, oldPath: head.oldPath, status: head.status, added: head.added, removed: head.removed,
            binary: head.binary, language: head.language, flags: head.flags, folded: nowFolded,
            changedSinceLast: head.changedSinceLast, inChange: head.inChange, comments: head.comments,
            outline: head.outline)
        let newHead = ReviewRow(key: first.key, of: .file(head))
        let rows = nowFolded ? [newHead] : ([newHead] + Array(full.dropFirst()))
        let patch = ReviewPagePatch(
            header: page.header,
            banners: page.banners,
            empty: page.empty,
            toFetch: page.toFetch,
            opening: false,
            files: [ReviewFilePatch(path: path, rows: rows)])
        onPatch?(patch)
    }

    func reviewAnchor(from: Int, to: Int) -> ReviewAnchor? {
        ReviewAnchor(commit: "5555", path: "crates/module_00/src/file_000.rs", start: UInt32(max(1, from)), end: UInt32(max(1, to)))
    }

    func openReview(baseBranch: String?, refresh: Bool) async -> ReviewOutcome? { .done }
    func reviewFiles(_ paths: [String]) async -> ReviewOutcome? { .done }
    func reviewContext(_ ask: ReviewContextAsk) async -> ReviewOutcome? { .done }
    func editReview(_ changes: [ReviewChange]) async -> ReviewOutcome? { .done }
    func closeReview() {}
    func openTerminal(_ id: String?, new: Bool, cols: Int, rows: Int, dark: Bool) async -> TerminalOutcome? { nil }
    func opening() -> ChatDelta {
        ChatDelta(chat: 0, keys: .reload([]), rows: [], frame: nil, ask: nil, overview: nil, settings: nil, agents: nil, review: page, keptDraft: nil)
    }
    func follow(_ following: Bool) {}
    func rows(for keys: [String]) -> [Row] { [] }
    func send(_ draft: Draft) async -> Result<SendOutcome, RuntimeFailure> {
        .success(SendOutcome(inputId: [1], state: .sent))
    }
    func answer(_ ask: String, choice: Int, note: String?) async -> ActOutcome? { .done }
    func answer(_ ask: String, responses: [QuestionResponse]) async -> ActOutcome? { .done }
    func replyInstead(_ ask: String, text: String, soFar: [QuestionResponse]) async -> ActOutcome? { .done }
    func toggleRun(_ member: String) {}
    func toggleGroup(_ member: String) {}
    func toggleTurn(_ turn: UInt64) {}
    func answerForm(_ ask: String, values: [FormValue]) async -> ActOutcome? { .done }
    func withdraw(_ input: [UInt8]) async -> ActOutcome? { .done }
    func draft(of input: [UInt8]) -> Draft? { nil }
    func sendNow(_ input: [UInt8]) async -> ActOutcome? { .done }
    func resend(_ input: [UInt8]) async -> SendOutcome? { nil }
    func discard(_ input: [UInt8]) {}
    func interrupt() async -> ActOutcome? { .done }
    func stopJob(_ key: String) async -> ActOutcome? { .done }
    func change(_ setting: SettingChange) async -> ActOutcome? { .done }
    func resume(with draft: Draft) async -> ActOutcome? { .done }
    func pageOlder() async -> PageOutcome? { .arrived(0) }
    func attachmentRefusal(name: String, mime: String, size: Int) -> String? { nil }
    func putBlob(_ data: Data, name: String, mime: String) async -> Result<BlobRef, RuntimeFailure> {
        .failure(RuntimeFailure("no blobs"))
    }
    func blob(_ hash: [UInt8]) -> Data? { nil }
    func readFile(_ link: FileLink) async -> Result<FilePage, RuntimeFailure> { .failure(RuntimeFailure("no")) }
}
