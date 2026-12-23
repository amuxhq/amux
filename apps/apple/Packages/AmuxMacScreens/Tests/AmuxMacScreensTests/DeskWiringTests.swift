import AmuxAppCore
import AmuxDeskScreens
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit
import XCTest

@testable import AmuxMacScreens

/// Daemon-free broken-native-wiring tests for the 8 Mac screen groups not
/// already exercised by `AmuxMacTests`: New Agent, Devices, Usage, Settings,
/// Asks, Files, Onboarding, and Tools/Browser.
///
/// Each test mounts the real AppKit screen from a core-generated `DeskScreens`
/// fixture inside an off-display `NSWindow` with a recording `DeskDoing`,
/// dispatches real mouse events and text/field actions with zero sleeps, and
/// asserts that the expected `DeskIntent`s reach the core.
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
        host.mount { NewAgentPartView(mirror: mirror, desk: $0) }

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
                sidebar: { DevicesSidebarPartView(mirror: mirror, desk: $0) },
                detail: { HostPageView(row: row, now: Date(), desk: $0) })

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
            host.mount { HostPageView(row: row, now: Date(), desk: $0) }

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
            host.mount { DevicesPartView(mirror: mirror, desk: $0) }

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
            host.mount { UsagePartView(mirror: mirror, desk: $0) }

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
                sidebar: { UsageSidebarPartView(mirror: mirror, desk: $0) },
                detail: { UsagePartView(mirror: mirror, desk: $0) })

            try host.clickInteractiveViews()
            if let reset = open.resets.first(where: { $0.redeem.ready != nil }) {
                let redeemIntent = try XCTUnwrap(reset.redeem.ready.map(DeskIntent.act))
                XCTAssertTrue(host.sent.contains(redeemIntent), "Redeem did not send \(redeemIntent): \(host.sent)")
            }
            if let closeIntent = open.close.ready.map(DeskIntent.act) {
                host.sent.removeAll()
                let overview = try XCTUnwrap(host.views().first { $0.accessibilityLabel() == "Overview" }, "no Overview row")
                let rect = overview.convert(overview.bounds, to: nil)
                try host.click(at: NSPoint(x: rect.midX, y: rect.midY))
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
        // Adding a repository opens a folder panel, whose modal loop would
        // stall the runner; the screen hands that choice to its caller.
        var addedFolders = 0
        host.mount { SettingsPartView(mirror: mirror, desk: $0, onAddFolders: { addedFolders += 1 }) }
        try host.clickInteractiveViews()
        XCTAssertEqual(addedFolders, 1, "Add Repository did not ask for folders")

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

    func testAChangeThatDidNotTakeIsInSightInAWindowShorterThanThePage() throws {
        let mirror = DeskScreens.window("settings.machine")
        var page = try XCTUnwrap(mirror.shared.pages.settings)
        let putAway = page.settings?.telemetry.flip ?? .hidden
        page.problem = SettingProblem(setting: .switch(.telemetry), why: .notRunning, putAway: putAway)
        let host = HostWindow(size: CGSize(width: 540, height: 500))
        var screen: SettingsScreenView?
        let show = { screen?.update(page: page, accounts: nil, account: nil, export: nil) }
        host.mount {
            let made = SettingsScreenView(page: page, accounts: nil, account: nil, export: nil, desk: $0)
            screen = made
            return made
        }
        let root = try XCTUnwrap(host.window.contentView)
        let form = try XCTUnwrap(host.views().compactMap { $0 as? NSScrollView }.first)
        let said = "The setting wasn’t changed: amux isn’t running."
        let line = try XCTUnwrap(host.views().first { ($0 as? NSTextField)?.stringValue == said })
        let shown = line.convert(line.bounds, to: nil)
        XCTAssertGreaterThan(try XCTUnwrap(form.documentView).frame.height, root.bounds.height)
        XCTAssertTrue(root.convert(root.bounds, to: nil).contains(shown), "\(shown)")
        XCTAssertFalse(form.convert(form.bounds, to: nil).intersects(shown), "\(shown)")

        page.problem = nil
        show()
        host.flush()
        XCTAssertTrue(line.isHiddenOrHasHiddenAncestor)
        XCTAssertEqual(form.frame.height, root.bounds.height)
    }

    // MARK: - 5. Asks

    func testAskPermissionAndQuestionControlsSendCoreIntents() throws {
        // Permission ask: Allow (main) and Deny (refusal).
        do {
            let mirror = DeskScreens.window("chat.asking")
            let chat = try XCTUnwrap(mirror.chat)
            let asks = try XCTUnwrap(chat.parts.asks)
            let host = HostWindow(size: CGSize(width: 720, height: 600))
            host.mount { AskCardView(chat: chat.id, asks: asks, stop: chat.parts.composer.stop, desk: $0) }

            try host.clickInteractiveViews()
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
            host.mount { AskCardView(chat: chat.id, asks: asks, stop: chat.parts.composer.stop, desk: $0) }

            try host.clickInteractiveViews()
            let skipIntent = try XCTUnwrap(questions.skipAll.ready.map(DeskIntent.act))
            XCTAssertTrue(host.sent.contains(skipIntent), "Skip did not send \(skipIntent): \(host.sent)")
            if let pickIntent = questions.each.first?.options.first?.pick.ready.map(DeskIntent.act) {
                XCTAssertTrue(host.sent.contains(pickIntent), "First question option did not send \(pickIntent): \(host.sent)")
            }
        }
    }

    func testStoppingASubagentAsksByNameWhereItsCardHasNoRoom() throws {
        let mirror = DeskScreens.window("chat.subagent-stopping")
        let chat = try XCTUnwrap(mirror.chat)
        let host = HostWindow(size: CGSize(width: 480, height: 600))
        host.mount { ChatPartView(chat: chat, mirror: mirror, desk: $0) }
        let sheet = try XCTUnwrap(host.window.attachedSheet, "it asks with the card out of sight")
        defer { host.window.endSheet(sheet) }
        var said: [String] = []
        func read(_ view: NSView) {
            if let field = view as? NSTextField { said.append(field.stringValue) }
            view.subviews.forEach(read)
        }
        sheet.contentView.map(read)
        XCTAssertTrue(said.contains("Stop \(chat.parts.agent.name)?"), "\(said)")
    }

    func testAnAnswerThatMayNotHaveArrivedTakesNoMoreWords() throws {
        let chat = try XCTUnwrap(DeskScreens.window("chat.question").chat)
        let open = try XCTUnwrap(chat.parts.asks)
        var unsure = open
        unsure.card.state = .notConfirmed
        let stop = chat.parts.composer.stop
        let host = HostWindow(size: CGSize(width: 720, height: 640))
        var made: AskCardView?
        host.mount {
            let card = AskCardView(chat: chat.id, asks: open, stop: stop, desk: $0)
            made = card
            return card
        }
        let card = try XCTUnwrap(made)
        let field = try XCTUnwrap(host.views().compactMap { $0 as? GivenFieldView }.first)
        XCTAssertTrue(host.window.makeFirstResponder(field))

        card.update(chat: chat.id, asks: unsure, stop: stop)
        XCTAssertFalse(field.isEnabled)
        XCTAssertNil(field.currentEditor())

        card.update(chat: chat.id, asks: open, stop: stop)
        XCTAssertTrue(field.isEnabled)
    }

    // MARK: - Pictures

    func testAPictureDrawnAsksForItsBytes() throws {
        let chat = try XCTUnwrap(DeskScreens.window("chat.picture-answer").chat)
        let host = HostWindow(size: CGSize(width: 480, height: 360))
        let new = BlobRef(
            hash: Array("never asked for".utf8), name: "shot.png", mime: "image/png", size: 3, width: 600, height: 400)
        let large = BlobRef(hash: Array("too large".utf8), name: "raw.png", mime: "image/png", size: Thumbnails.limit + 1)
        let asked = try XCTUnwrap(chat.parts.bytes.first)
        var core: CoreChat?
        host.mount {
            let chat = CoreChat(chat, desk: $0)
            core = chat
            return MacPictureView(
                new, box: NSSize(width: 280, height: 200), fills: false, links: MessageLinks(bytes: chat.bytes))
        }
        let picture = try XCTUnwrap(host.views().compactMap { $0 as? MacPictureView }.first)
        host.sent.removeAll()
        picture.display()
        host.flush()
        let fetch = DeskIntent.act(.feed(chat.id, .fetch(new.hash)))
        XCTAssertFalse(host.sent.isEmpty)
        XCTAssertTrue(host.sent.allSatisfy { $0 == fetch }, "\(host.sent)")

        // One already asked for, or too large to draw, is left alone.
        host.sent.removeAll()
        _ = core?.bytes(of: BlobRef(hash: asked.key, name: "asked.png", mime: "image/png", size: 3))
        _ = core?.bytes(of: large)
        host.flush()
        XCTAssertEqual(host.sent, [])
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
            host.mount { ToolsPartView(tools: tools, chat: chat, mirror: mirror, desk: $0) }

            // Click every top-bar button, trailing to leading, so the crumb
            // path's jump to the folder list comes after the file's own buttons.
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
            host.mount { GoToFileOverlayView(mirror: mirror, desk: $0) }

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
            Outside.current = Outside(open: { [host] in host.openedURLs.append($0) })
            defer { Outside.current = .nowhere }
            host.mount { SetupPartView(setup: setup, pages: mirror.shared.pages, desk: $0) }

            try host.clickInteractiveViews()
            XCTAssertTrue(host.sent.contains(nextIntent), "Get Started did not send \(nextIntent): \(host.sent)")
            XCTAssertFalse(host.openedURLs.isEmpty, "Welcome links should open through Outside, not NSWorkspace")
        }

        // Pair step: "Not now".
        do {
            let mirror = DeskScreens.window("onboarding.pair")
            let setup = try XCTUnwrap(mirror.shared.pages.setup)
            let step = try XCTUnwrap(setup.step)
            let laterIntent = try XCTUnwrap(step.later.ready.map(DeskIntent.act))
            let host = HostWindow(size: SetupWindowSize.size)
            host.mount { SetupPartView(setup: setup, pages: mirror.shared.pages, desk: $0) }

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
            host.mount { ToolsPartView(tools: tools, chat: chat, mirror: mirror, desk: $0) }

            try host.clickInteractiveViews()
            for (title, offer) in [("Review", tools.review), (FilesWords.files, tools.files), ("Browser", tools.previews)] {
                guard let expected = offer.ready else { continue }
                XCTAssertTrue(host.sent.contains(expected), "Tool row '\(title)' did not send \(expected): \(host.sent)")
            }
            if let termOffer = chat.parts.terminals?.new, let expected = termOffer.ready.map(DeskIntent.act) {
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
            host.mount { ToolsPartView(tools: tools, chat: chat, mirror: mirror, desk: $0) }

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
        host.mount { ChatPartView(chat: chat, mirror: mirror, desk: $0) }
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

    private var doing: DeskDoing {
        DeskDoing(
            send: { [weak self] intent in self?.sent.append(intent) },
            blob: { [held] key in held?.pictures[key] ?? held?.files[key]?.bytes },
            file: { [held] key in
                held?.files[key].map { file in
                    FileText(
                        text: { file.text }, bytes: { file.bytes }, code: { file.code },
                        prose: { file.prose }, scopes: { file.scopes })
                }
            })
    }

    /// Fills the window with one screen.
    func mount(_ make: (DeskDoing) -> NSView) {
        let root = make(doing)
        root.translatesAutoresizingMaskIntoConstraints = true
        root.autoresizingMask = [.width, .height]
        show(root, frame: CGRect(origin: .zero, size: window.frame.size))
    }

    /// A 260 pt sidebar beside a detail pane, as the desk lays them out.
    func mount(sidebar: (DeskDoing) -> NSView, detail: (DeskDoing) -> NSView) {
        let size = window.frame.size
        let root = NSView(frame: CGRect(origin: .zero, size: size))
        let left = sidebar(doing)
        let right = detail(doing)
        for (view, frame) in [
            (left, CGRect(x: 0, y: 0, width: 260, height: size.height)),
            (right, CGRect(x: 260, y: 0, width: size.width - 260, height: size.height)),
        ] {
            view.translatesAutoresizingMaskIntoConstraints = true
            view.frame = frame
            root.addSubview(view)
        }
        show(root, frame: root.frame)
    }

    private func show(_ root: NSView, frame: CGRect) {
        root.frame = frame
        window.contentView = root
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

    /// Clicks every control the screen draws whose window-coordinate frame
    /// satisfies `predicate`: an `NSButton` by `performClick`, and any of
    /// this kit's views that handle the mouse themselves by a real press and
    /// release at its centre. Menu buttons, and anything overlapping one, are
    /// skipped, as are text and the window's own drag ground, so no modal
    /// tracking loop can stall the runner.
    func clickInteractiveViews(reversed: Bool = false, where predicate: (NSRect) -> Bool = { _ in true }) throws {
        flush()
        let all = views()
        let menus = all.filter { $0 is NSPopUpButton || $0 is MacMenuButton }.map { $0.convert($0.bounds, to: nil) }
        let found = all.filter { view in
            if view is NSButton { return !(view is NSPopUpButton) }
            guard view is MacView, !(view is MacWindowGroundView), !(view is MacMenuButton),
                  !(view is MacColumnEdge)
            else { return false }
            return Self.handlesMouse(type(of: view))
        }
        for view in reversed ? Array(found.reversed()) : found {
            guard view.window != nil, !view.isHiddenOrHasHiddenAncestor else { continue }
            let rect = view.convert(view.bounds, to: nil)
            guard rect.width > 0, rect.height > 0, predicate(rect) else { continue }
            guard !menus.contains(where: { $0.intersects(rect) }) else { continue }
            if let button = view as? NSButton {
                button.performClick(nil)
                flush()
            } else {
                try click(at: NSPoint(x: rect.midX, y: rect.midY))
            }
        }
    }

    /// Whether a view class answers the mouse itself rather than leaving it
    /// to `NSView`.
    private static func handlesMouse(_ type: AnyClass) -> Bool {
        let base: AnyClass = NSView.self
        return [#selector(NSView.mouseDown(with:)), #selector(NSView.mouseUp(with:))].contains { selector in
            class_getMethodImplementation(type, selector) != class_getMethodImplementation(base, selector)
        }
    }
}
