import AmuxAppCore
import AmuxDeskScreens
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI
import XCTest

@testable import AmuxMacScreens

/// Daemon-free broken-native-wiring tests for the 8 Mac screen groups not
/// already exercised by `AmuxMacTests`: New Agent, Devices, Usage, Settings,
/// Asks, Files, Onboarding, and Tools/Browser.
///
/// Each test mounts the real SwiftUI screen from a core-generated `DeskScreens`
/// fixture inside an off-display AppKit `NSWindow`/`NSHostingView` with a
/// recording `DeskDoing`, dispatches real AppKit mouse clicks and text/field
/// actions with zero sleeps, and asserts that the expected `DeskIntent`s reach
/// the core.
@MainActor
final class DeskWiringTests: XCTestCase {
    override func setUp() async throws {
        NSApplication.shared.setActivationPolicy(.accessory)
    }

    // MARK: - 1. New Agent

    func testNewAgentControlsSendCoreIntents() throws {
        let mirror = DeskScreens.window("new-agent.claude")
        let page = try XCTUnwrap(mirror.shared.pages.newAgent)
        let host = HostWindow(size: CGSize(width: 960, height: 700))
        host.mount(NewAgentPart(mirror: mirror))

        // Typing into the real AppKit MessageTextView (`NewAgentField`).
        let textView = try XCTUnwrap(host.views().compactMap { $0 as? MessageTextView }.first)
        textView.insertText(" extra", replacementRange: NSRange(location: textView.string.utf16.count, length: 0))
        host.flush()
        XCTAssertTrue(
            host.sent.contains { intent in
                if case .act(.newAgent(page.profile, .write(.typed))) = intent { true } else { false }
            },
            "Typing in NewAgentField did not send .newAgent(.write(.typed)): \(host.sent)")

        // Click the shelf's folder chip (above the composer's bottom control bar)
        // and the Start round button (at the trailing edge of the composer),
        // skipping the leading Attach button which opens NSOpenPanel.
        let startIntent = try XCTUnwrap(page.start.ready.map(DeskIntent.act))
        let folderOffer = page.chooseFolderAnywhere.shown ? page.chooseFolderAnywhere : page.chooseFolder
        let folderIntent = try XCTUnwrap(folderOffer.ready.map(DeskIntent.act))
        host.sent.removeAll()
        let composerFrame = textView.convert(textView.bounds, to: nil)
        try host.clickInteractiveViews { rect in
            // Shelf controls sit above the text view; the Start button sits at the trailing side.
            rect.minY >= composerFrame.maxY - 2 || rect.minX >= composerFrame.maxX - 48
        }
        XCTAssertTrue(host.sent.contains(startIntent), "Start button did not send \(startIntent): \(host.sent)")
        XCTAssertTrue(host.sent.contains(folderIntent), "Folder chip did not send \(folderIntent): \(host.sent)")
    }

    // MARK: - 2. Devices (Sidebar, HostPage, Pairing)

    func testDevicesHostAndPairingControlsSendCoreIntents() throws {
        // Ready-to-pair host + sidebar: Add Device, Pair, Ignore.
        do {
            let mirror = DeskScreens.window("hosts.ready")
            let devices = try XCTUnwrap(mirror.shared.pages.devices)
            let row = try XCTUnwrap(devices.rows.first { $0.place == .ready })
            let host = HostWindow(size: CGSize(width: 1000, height: 700))
            host.mount(
                HStack(spacing: 0) {
                    DevicesSidebarPart(mirror: mirror).frame(width: 260)
                    HostPage(row: row, now: Date())
                })

            try host.clickInteractiveViews()
            if let addIntent = devices.addDevice.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(addIntent), "Add device did not send \(addIntent): \(host.sent)")
            }
            let pairIntent = try XCTUnwrap(row.pair.ready.map(DeskIntent.act))
            XCTAssertTrue(host.sent.contains(pairIntent), "Pair button did not send \(pairIntent): \(host.sent)")
            if let ignoreIntent = row.ignore.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(ignoreIntent), "Ignore button did not send \(ignoreIntent): \(host.sent)")
            }
        }

        // Paired host: New Agent, Browse Files, Unpair.
        do {
            let mirror = DeskScreens.window("hosts.list")
            let devices = try XCTUnwrap(mirror.shared.pages.devices)
            let row = try XCTUnwrap(devices.rows.first { $0.place == .paired && $0.files.ready != nil })
            let host = HostWindow(size: CGSize(width: 800, height: 700))
            host.mount(HostPage(row: row, now: Date()))

            try host.clickInteractiveViews()
            if let newAgentIntent = row.newAgent.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(newAgentIntent), "New Agent did not send \(newAgentIntent): \(host.sent)")
            }
            let filesIntent = try XCTUnwrap(row.files.ready.map(DeskIntent.act))
            XCTAssertTrue(host.sent.contains(filesIntent), "Browse Files did not send \(filesIntent): \(host.sent)")
            if let unpairIntent = row.unpair.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(unpairIntent), "Unpair did not send \(unpairIntent): \(host.sent)")
            }
        }

        // Pairing compare stage: "They Match" (confirm) and "Cancel".
        do {
            let mirror = DeskScreens.window("pair.compare")
            let pairing = try XCTUnwrap(mirror.shared.pages.devices?.pairing)
            guard case .compare(_, _, let yes, let no) = pairing.stage else {
                return XCTFail("Expected .compare pairing stage, got \(pairing.stage)")
            }
            let host = HostWindow(size: CGSize(width: 800, height: 700))
            host.mount(DevicesPart(mirror: mirror))

            try host.clickInteractiveViews()
            let yesIntent = try XCTUnwrap(yes.ready.map(DeskIntent.act))
            let noIntent = try XCTUnwrap(no.ready.map(DeskIntent.act))
            XCTAssertTrue(host.sent.contains(yesIntent), "They Match did not send \(yesIntent): \(host.sent)")
            XCTAssertTrue(host.sent.contains(noIntent), "Cancel did not send \(noIntent): \(host.sent)")
        }
    }

    // MARK: - 3. Usage

    func testUsageControlsSendCoreIntents() throws {
        // Overview: open an account row + pick another range in the segmented control.
        do {
            let mirror = DeskScreens.window("usage.overview")
            let page = try XCTUnwrap(mirror.shared.pages.usage)
            let host = HostWindow(size: CGSize(width: 900, height: 900))
            host.mount(UsagePart(mirror: mirror))

            try host.clickInteractiveViews()
            let firstAccount = try XCTUnwrap(page.accounts.first { $0.account.signedIn && $0.open.ready != nil })
            let openIntent = try XCTUnwrap(firstAccount.open.ready.map(DeskIntent.act))
            XCTAssertTrue(host.sent.contains(openIntent), "Account row did not send \(openIntent): \(host.sent)")

            if let otherRange = page.ranges.first(where: { !$0.picked && $0.pick.ready != nil }),
               let otherIndex = page.ranges.firstIndex(where: { $0.range == otherRange.range })
            {
                host.sent.removeAll()
                let rangeIntent = try XCTUnwrap(otherRange.pick.ready.map(DeskIntent.act))
                if let segmented = host.views().compactMap({ $0 as? NSSegmentedControl }).first {
                    segmented.selectedSegment = otherIndex
                    segmented.sendAction(segmented.action, to: segmented.target)
                    host.flush()
                }
                XCTAssertTrue(host.sent.contains(rangeIntent), "Range picker did not send \(rangeIntent): \(host.sent)")
            }
        }

        // Open account: Redeem button (when ready) + sidebar Overview row tap.
        do {
            let mirror = DeskScreens.window("usage.account")
            let page = try XCTUnwrap(mirror.shared.pages.usage)
            let open = try XCTUnwrap(page.open)
            let host = HostWindow(size: CGSize(width: 1000, height: 900))
            host.mount(
                HStack(spacing: 0) {
                    UsageSidebarPart(mirror: mirror).frame(width: 260)
                    UsagePart(mirror: mirror)
                })

            try host.clickInteractiveViews()
            if let reset = open.resets.first(where: { $0.redeem.ready != nil }) {
                let redeemIntent = try XCTUnwrap(reset.redeem.ready.map(DeskIntent.act))
                XCTAssertTrue(host.sent.contains(redeemIntent), "Redeem did not send \(redeemIntent): \(host.sent)")
            }
            if let closeIntent = open.close.ready.map(DeskIntent.act) {
                host.sent.removeAll()
                // Overview row sits at the top of the 260 pt sidebar directly under the 38 pt WindowBar.
                try host.click(at: NSPoint(x: 130, y: 900 - 58))
                XCTAssertTrue(host.sent.contains(closeIntent), "Overview row did not send \(closeIntent): \(host.sent)")
            }
        }
    }

    // MARK: - 4. Settings

    func testSettingsSwitchesAndExportSendCoreIntents() throws {
        let mirror = DeskScreens.window("settings.machine")
        let page = try XCTUnwrap(mirror.shared.pages.settings)
        let settings = try XCTUnwrap(page.settings)
        let host = HostWindow(size: CGSize(width: 540, height: 1400))
        host.mount(SettingsPart(mirror: mirror))

        // AccentSwitch draws a 34×20 capsule with `.onTapGesture` at the trailing
        // edge of each SettingRow (x ≈ 540 - 24 - 14 - 17 = 485), while Buttons
        // like "Add Repository…" create KeyViewProxies. Click down the switch
        // column outside every KeyViewProxy so no NSOpenPanel is opened, then
        // click the bottom "Save…" KeyViewProxy.
        let buttonRects = host.views()
            .filter { String(describing: type(of: $0)).contains("KeyViewProxy") }
            .map { $0.convert($0.bounds, to: nil) }
        for y in stride(from: CGFloat(1350), through: 250, by: -20) {
            let point = NSPoint(x: 485, y: y)
            if buttonRects.contains(where: { $0.insetBy(dx: -4, dy: -4).contains(point) }) { continue }
            try host.click(at: point)
        }
        // Also click the compact bottom "Save…" export button (width < 80 avoids
        // the wider "Add Repository…" button which opens NSOpenPanel).
        try host.clickInteractiveViews { rect in rect.width < 80 }

        let switchCases: [(String, SwitchLine)] = [
            ("Keep this Mac awake", settings.keepAwake),
            ("Send usage counts", settings.telemetry),
            ("Send reports", settings.autoReports),
            ("Nightly builds", settings.nightly),
        ]
        for (label, line) in switchCases {
            guard let expected = line.flip.ready.map(DeskIntent.act) else { continue }
            XCTAssertTrue(host.sent.contains(expected), "Switch '\(label)' did not send \(expected): \(host.sent)")
        }

        if let export = mirror.shared.pages.export, let exportIntent = export.export.ready.map(DeskIntent.act) {
            XCTAssertTrue(host.sent.contains(exportIntent), "Save… did not send \(exportIntent): \(host.sent)")
        }
    }

    // MARK: - 5. Asks

    func testAskPermissionAndQuestionControlsSendCoreIntents() throws {
        // Permission ask: Allow (main) and Deny (refusal).
        do {
            let mirror = DeskScreens.window("chat.asking")
            let chat = try XCTUnwrap(mirror.chat)
            let asks = try XCTUnwrap(chat.parts.asks)
            let host = HostWindow(size: CGSize(width: 720, height: 600))
            host.mount(AskCardView(chat: chat.id, asks: asks, stop: chat.parts.composer.stop))

            // Skip the narrow 26pt trailing split-menu chevron so no modal NSMenu opens.
            try host.clickInteractiveViews { rect in rect.width > 34 }
            let mainIntent = try XCTUnwrap(asks.main?.press.ready.map(DeskIntent.act))
            let refusalIntent = try XCTUnwrap(asks.refusals.first?.press.ready.map(DeskIntent.act))
            XCTAssertTrue(host.sent.contains(mainIntent), "Primary ask button did not send \(mainIntent): \(host.sent)")
            XCTAssertTrue(host.sent.contains(refusalIntent), "Refusal button did not send \(refusalIntent): \(host.sent)")
        }

        // Question ask: Skip + first option.
        do {
            let mirror = DeskScreens.window("chat.question")
            let chat = try XCTUnwrap(mirror.chat)
            let asks = try XCTUnwrap(chat.parts.asks)
            let questions = try XCTUnwrap(asks.questions)
            let host = HostWindow(size: CGSize(width: 720, height: 640))
            host.mount(AskCardView(chat: chat.id, asks: asks, stop: chat.parts.composer.stop))

            try host.clickInteractiveViews()
            let skipIntent = try XCTUnwrap(questions.skipAll.ready.map(DeskIntent.act))
            XCTAssertTrue(host.sent.contains(skipIntent), "Skip did not send \(skipIntent): \(host.sent)")
            if let pickIntent = questions.each.first?.options.first?.pick.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(pickIntent), "First question option did not send \(pickIntent): \(host.sent)")
            }
        }
    }

    // MARK: - 6. Files

    func testFilesPaneAndQuickOpenSendCoreIntents() throws {
        // File page in FilesPane: Find in file, Refresh, Show in Review.
        do {
            let mirror = DeskScreens.window("file.page")
            let held = DeskScreens.held("file.page")
            let tools = try XCTUnwrap(mirror.frame.tools)
            let chat = try XCTUnwrap(mirror.shared.chats[tools.chat])
            let of = FilesOf.agent(chat.id)
            let files = try XCTUnwrap(mirror.shared.files[of])
            let file = try XCTUnwrap(files.parts.open.first)

            let host = HostWindow(size: CGSize(width: 900, height: 700), held: held)
            host.mount(ToolsPart(tools: tools, chat: chat, mirror: mirror))

            // Click every top-bar button (trailing-to-leading so CrumbPath's
            // showFolders() runs after the file action buttons).
            try host.clickInteractiveViews(reversed: true) { rect in rect.minY > 640 }

            if let findIntent = file.find.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(findIntent), "Find in file did not send \(findIntent): \(host.sent)")
            }
            if let refreshIntent = files.parts.refresh.press.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(refreshIntent), "Refresh did not send \(refreshIntent): \(host.sent)")
            }
            XCTAssertTrue(
                host.sent.contains { intent in
                    if case .act(.files(of, .folder)) = intent { true } else { false }
                },
                "Crumb bar did not send .files(.folder): \(host.sent)")
            XCTAssertTrue(
                host.sent.contains { intent in
                    if case .act(.files(of, .file(file.id, .save))) = intent { true } else { false }
                },
                "Save button did not send .files(.file(.save)): \(host.sent)")
        }

        // Quick-open overlay (`FilesSearch`): typing updates core search field.
        do {
            let mirror = DeskScreens.window("files.quick-open")
            let chat = try XCTUnwrap(mirror.chat)
            let of = FilesOf.agent(chat.id)
            let host = HostWindow(size: CGSize(width: 900, height: 700))
            host.mount(GoToFileOverlay(mirror: mirror))

            let field = try XCTUnwrap(host.views().compactMap { $0 as? NSTextField }.first { $0.isEditable })
            host.window.makeFirstResponder(field)
            field.stringValue = "link.rs"
            NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: field)
            host.flush()
            XCTAssertTrue(
                host.sent.contains { intent in
                    if case .act(.files(of, .find(.over, .typed))) = intent { true } else { false }
                },
                "Typing in FilesSearch did not send .files(.find(.over, .typed)): \(host.sent)")
        }
    }

    // MARK: - 7. Onboarding

    func testOnboardingControlsSendCoreIntents() throws {
        // Welcome step: "Get Started".
        do {
            let mirror = DeskScreens.window("onboarding.welcome")
            let setup = try XCTUnwrap(mirror.shared.pages.setup)
            let step = try XCTUnwrap(setup.step)
            let nextIntent = try XCTUnwrap(step.next.ready.map(DeskIntent.act))
            let host = HostWindow(size: SetupWindowSize.size)
            host.mount(SetupPart(setup: setup, pages: mirror.shared.pages))

            try host.clickInteractiveViews()
            XCTAssertTrue(host.sent.contains(nextIntent), "Get Started did not send \(nextIntent): \(host.sent)")
            XCTAssertFalse(host.openedURLs.isEmpty, "Welcome links should route through OpenURLAction, not NSWorkspace")
        }

        // Pair step: "Not now".
        do {
            let mirror = DeskScreens.window("onboarding.pair")
            let setup = try XCTUnwrap(mirror.shared.pages.setup)
            let step = try XCTUnwrap(setup.step)
            let laterIntent = try XCTUnwrap(step.later.ready.map(DeskIntent.act))
            let host = HostWindow(size: SetupWindowSize.size)
            host.mount(SetupPart(setup: setup, pages: mirror.shared.pages))

            try host.clickInteractiveViews()
            XCTAssertTrue(host.sent.contains(laterIntent), "Not now did not send \(laterIntent): \(host.sent)")
        }
    }

    // MARK: - 8. Tools & Browser

    func testToolsPickerAndBrowserControlsSendCoreIntents() throws {
        // ToolsPage: Review, Files, Terminal, Browser rows.
        do {
            let mirror = DeskScreens.window("tools.new-tab")
            let tools = try XCTUnwrap(mirror.frame.tools)
            let chat = try XCTUnwrap(mirror.shared.chats[tools.chat])
            let host = HostWindow(size: CGSize(width: 600, height: 700))
            host.mount(ToolsPart(tools: tools, chat: chat, mirror: mirror))

            try host.clickInteractiveViews()
            for (title, offer) in [("Review", tools.review), (FilesWords.files, tools.files), ("Browser", tools.previews)] {
                guard let expected = offer.ready else { continue }
                XCTAssertTrue(host.sent.contains(expected), "Tool row '\(title)' did not send \(expected): \(host.sent)")
            }
            if let termOffer = chat.parts.terminals?.open, let expected = termOffer.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(expected), "Tool row 'Terminal' did not send \(expected): \(host.sent)")
            }
        }

        // Browser / PreviewPane: Reload, Dismiss notice, and address field submit.
        do {
            let mirror = DeskScreens.window("browser.notice")
            let tools = try XCTUnwrap(mirror.frame.tools)
            let chat = try XCTUnwrap(mirror.shared.chats[tools.chat])
            let page = try XCTUnwrap(chat.parts.previews?.pages.first)
            let host = HostWindow(size: CGSize(width: 720, height: 700))
            host.mount(ToolsPart(tools: tools, chat: chat, mirror: mirror))

            try host.clickInteractiveViews()
            if let reloadIntent = page.reload.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(reloadIntent), "Reload did not send \(reloadIntent): \(host.sent)")
            }
            if let dismissIntent = page.dismiss.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(dismissIntent), "Notice dismiss did not send \(dismissIntent): \(host.sent)")
            }

            host.sent.removeAll()
            let addressField = try XCTUnwrap(host.views().compactMap { $0 as? NSTextField }.first { $0.isEditable })
            host.window.makeFirstResponder(addressField)
            addressField.stringValue = "5173"
            NotificationCenter.default.post(name: NSControl.textDidChangeNotification, object: addressField)
            host.flush()
            addressField.sendAction(addressField.action, to: addressField.target)
            host.flush()
            XCTAssertTrue(
                host.sent.contains(.act(.previews(chat.id, .go(page: page.id, typed: "5173")))),
                "Submitting address field did not send .previews(.go): \(host.sent)")
        }
    }

    // MARK: - 9. Picker Safe-Triangle & Chat Link Wiring

    func testHoverAimTriangleDefersDiagonalMoveAndAllowsVerticalOrLeftMove() {
        var aim = HoverAim()
        let targetX: CGFloat = 249
        let height: CGFloat = 400

        // Diagonal travel toward the right column stays inside the aiming triangle,
        // including 1pt vertical stairsteps from trackpad sampling.
        aim.record(CGPoint(x: 100, y: 120), at: 1.00)
        aim.record(CGPoint(x: 150, y: 145), at: 1.05)
        XCTAssertTrue(aim.isAimingRight(toward: targetX, height: height))
        aim.record(CGPoint(x: 150, y: 146), at: 1.06)
        XCTAssertTrue(aim.isAimingRight(toward: targetX, height: height))

        // Crossing into the target column ends aiming-right.
        aim.record(CGPoint(x: 260, y: 180), at: 1.10)
        XCTAssertFalse(aim.isAimingRight(toward: targetX, height: height))

        // Moving left back into the left column highlights immediately.
        aim.record(CGPoint(x: 200, y: 180), at: 1.15)
        XCTAssertFalse(aim.isAimingRight(toward: targetX, height: height))

        // Straight vertical travel down the column highlights immediately.
        aim.reset()
        aim.record(CGPoint(x: 120, y: 100), at: 2.00)
        aim.record(CGPoint(x: 120, y: 140), at: 2.05)
        XCTAssertFalse(aim.isAimingRight(toward: targetX, height: height))

        // Very steep vertical movement outside the triangle highlights immediately.
        aim.reset()
        aim.record(CGPoint(x: 100, y: 100), at: 3.00)
        aim.record(CGPoint(x: 102, y: 200), at: 3.05)
        XCTAssertFalse(aim.isAimingRight(toward: targetX, height: height))
    }

    func testChatPartFileAndPreviewLinksSendFilesAndPreviewsIntents() throws {
        let mirror = DeskScreens.window("files.quick-open")
        let chat = try XCTUnwrap(mirror.chat)
        let host = HostWindow(size: CGSize(width: 900, height: 700))
        host.mount(ChatPart(chat: chat, mirror: mirror))
        host.flush()

        let feedView = try XCTUnwrap(host.views().compactMap { $0 as? ChatFeedView }.first)
        let link = FileLink(path: "docs/index.html", line: nil, lastLine: nil)
        feedView.open(file: link)
        XCTAssertTrue(
            host.sent.contains(.act(.files(.agent(chat.id), .open(link: link, aside: false)))),
            "ChatPart.openFile did not send .files(.open): \(host.sent)")

        let url = try XCTUnwrap(URL(string: "http://localhost:5173"))
        feedView.openAsPreview(url)
        XCTAssertTrue(
            host.sent.contains(.act(.previews(chat.id, .asPreview(url: url.absoluteString)))),
            "ChatPart.openAsPreview did not send .previews(.asPreview): \(host.sent)")
    }
}

// MARK: - Off-display AppKit test host (zero sleeps)

@MainActor
private final class HostWindow {
    let window: NSWindow
    var sent: [DeskIntent] = []
    var openedURLs: [URL] = []
    private let held: Held?

    init(size: CGSize, held: Held? = nil) {
        self.held = held
        window = NSWindow(
            contentRect: CGRect(origin: .zero, size: size),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .aqua)
        window.setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
    }

    deinit {
        let w = window
        MainActor.assumeIsolated {
            w.contentView = nil
            w.orderOut(nil)
            w.close()
        }
    }

    func mount<V: View>(_ rootView: V) {
        let doing = DeskDoing(
            send: { [weak self] intent in self?.sent.append(intent) },
            blob: { [held] key in held?.pictures[key] ?? held?.files[key]?.bytes },
            file: { [held] key in
                held?.files[key].map { file in
                    FileText(
                        text: { file.text }, bytes: { file.bytes }, code: { file.code },
                        prose: { file.prose }, scopes: { file.scopes })
                }
            })
        let hosting = NSHostingView(
            rootView: rootView
                .frame(width: window.frame.width, height: window.frame.height)
                .environment(\.desk, doing)
                .environment(\.openURL, OpenURLAction { [weak self] url in
                    self?.openedURLs.append(url)
                    return .handled
                }))
        hosting.frame = CGRect(origin: .zero, size: window.frame.size)
        window.contentView = hosting
        window.orderBack(nil)
        flush()
    }

    func flush() {
        window.contentView?.layoutSubtreeIfNeeded()
        window.layoutIfNeeded()
        RunLoop.main.run(until: Date())
    }

    func views() -> [NSView] {
        guard let root = window.contentView else { return [] }
        var out: [NSView] = []
        func walk(_ v: NSView) {
            out.append(v)
            for child in v.subviews { walk(child) }
        }
        walk(root)
        return out
    }

    /// Dispatches a real AppKit leftMouseDown + leftMouseUp pair at `point`
    /// in window coordinates (zero sleeps).
    func click(at point: NSPoint) throws {
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(
                NSEvent.mouseEvent(
                    with: type, location: point, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1,
                    pressure: type == .leftMouseDown ? 1 : 0))
            window.sendEvent(event)
        }
        flush()
    }

    /// Clicks every laid-out SwiftUI interactive proxy (`KeyViewProxy`) in the
    /// mounted `NSHostingView` whose window-coordinate frame satisfies `predicate`,
    /// automatically skipping any proxy that overlaps a popup/menu button so no
    /// modal `NSMenu` loop can block the test runner.
    func clickInteractiveViews(reversed: Bool = false, where predicate: (NSRect) -> Bool = { _ in true }) throws {
        flush()
        let all = views()
        let menus = all.filter { view in
            let name = String(describing: type(of: view))
            return view is NSPopUpButton || name.contains("Popup") || name.contains("Menu")
        }.map { $0.convert($0.bounds, to: nil) }
        let found = all.filter { String(describing: type(of: $0)).contains("KeyViewProxy") }
        let proxies = reversed ? Array(found.reversed()) : found
        for proxy in proxies {
            let rect = proxy.convert(proxy.bounds, to: nil)
            guard rect.width > 0, rect.height > 0, predicate(rect) else { continue }
            guard !menus.contains(where: { $0.intersects(rect) }) else { continue }
            try click(at: NSPoint(x: rect.midX, y: rect.midY))
        }
    }
}
