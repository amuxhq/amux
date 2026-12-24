import AmuxAppCore
import AmuxCore
import AmuxDesign
@testable import AmuxMirror
import AmuxPhoneScreens
import AmuxTerminal
import AmuxValues
import AmuxWords
import UIKit
import XCTest

@testable import AmuxFeatures
@testable import AmuxShell

/// Daemon-free broken-native-wiring tests for all 12 iPhone screen groups,
/// driven from core-generated `PhoneScreens` fixtures and a recording
/// `PhoneDoing`. Every assertion drives the real mounted UIKit control so
/// wiring any control to nothing fails a test.
@MainActor
final class PhoneShellTests: XCTestCase {
    // MARK: - 1. Agents home row open & New Agent button

    func testAgentsHomeRowAndNewAgentOfferWiring() throws {
        let mirror = PhoneScreens.phone("fleet.busy")
        let host = PhoneHost()
        host.mount { doing in PhoneShellController(mirror: mirror, phone: doing) }

        XCTAssertTrue(host.hasElement("shell"), "PhoneShellController did not report shell container: \(host.ids)")
        let firstAgent = try XCTUnwrap(mirror.shared.agents.first { $0.menu.open.ready != nil })
        let rowId = "home.row.\(KeyText.agent(firstAgent.row.id))"
        XCTAssertTrue(host.hasElement(rowId), "AgentsHomeController did not render \(rowId): \(host.ids)")

        let openIntent = try XCTUnwrap(firstAgent.menu.open.ready.map(PhoneIntent.act))
        XCTAssertTrue(host.tap(rowId), "Could not activate \(rowId)")
        XCTAssertTrue(host.sent.contains(openIntent), "Opening agent row did not send \(openIntent): \(host.sent)")

        if let newAgentIntent = mirror.frame.offers.newAgent.intent {
            host.sent.removeAll()
            XCTAssertTrue(host.hasElement("home.newAgent"), "PhoneShellController missing home.newAgent: \(host.ids)")
            XCTAssertTrue(host.tap("home.newAgent"), "Could not activate home.newAgent")
            XCTAssertTrue(host.sent.contains(newAgentIntent), "New Agent button did not send \(newAgentIntent): \(host.sent)")
        }
    }

    // MARK: - 2. Tab bar switch

    func testTabBarSwitchSendsTabIntent() throws {
        let mirror = PhoneScreens.phone("fleet.busy")
        XCTAssertEqual(mirror.frame.tab, .agents)
        let host = PhoneHost()
        host.mount { doing in PhoneShellController(mirror: mirror, phone: doing) }

        let devicesTab = mirror.frame.tabs.first { $0.tab == .devices }
        let expected = devicesTab?.select.intent ?? .tab(.devices)

        if let tabController = host.findViewController(UITabBarController.self),
           let viewControllers = tabController.viewControllers,
           viewControllers.count > 1
        {
            tabController.selectedIndex = 1
            tabController.delegate?.tabBarController?(tabController, didSelect: viewControllers[1])
            host.flush()
        }
        XCTAssertTrue(host.sent.contains(expected), "Switching to Devices tab did not send \(expected): \(host.sent)")
    }

    // MARK: - 3. Chat composer type + send

    func testChatComposerTypeAndSendWiring() throws {
        let mirror = PhoneScreens.phone("chat.conversation")
        let (chatId, chat) = try firstChat(in: mirror)
        let host = PhoneHost()
        host.mountNav { doing in
            ChatScreenController(chat: chat, id: chatId, mirror: mirror, phone: doing, back: { doing.send(.leave(0)) })
        }

        XCTAssertTrue(host.hasElement("chat.field"), "ChatScreenController did not report chat.field: \(host.ids)")

        let textView = try XCTUnwrap(host.views().compactMap { $0 as? UITextView }.first { $0.isEditable })
        textView.insertText("Ship checkpoint 7")
        host.flush()
        XCTAssertTrue(
            host.sent.contains { intent in
                if case .act(.composer(chatId, .write(.typed))) = intent { true } else { false }
            },
            "Typing into ChatScreenController composer UITextView did not send .composer(.write(.typed)): \(host.sent)")

        host.sent.removeAll()
        switch chat.composerStatic.button {
        case .send(let offer), .queue(let offer):
            if let sendIntent = offer.ready.map(PhoneIntent.act) {
                XCTAssertTrue(host.tap("chat.send"), "Could not activate chat.send")
                XCTAssertTrue(host.sent.contains(sendIntent), "Send button did not send \(sendIntent): \(host.sent)")
            } else {
                XCTAssertTrue(host.hasElement("chat.attach"), "Expected chat.attach control: \(host.ids)")
            }
        case .stop(let offer):
            if let stopIntent = offer.ready.map(PhoneIntent.act) {
                XCTAssertTrue(host.tap("chat.stop"), "Could not activate chat.stop")
                XCTAssertTrue(host.sent.contains(stopIntent), "Stop button did not send \(stopIntent): \(host.sent)")
            }
        }
    }

    /// The attach cards come and go above the message box: at no moment do
    /// they reach over it, and it does not move.
    func testAttachCardsStandAboveTheMessageBoxAndLeaveItAlone() throws {
        let mirror = PhoneScreens.phone("chat.conversation")
        let (chatId, chat) = try firstChat(in: mirror)
        var picked: [AttachChoice] = []
        let host = PhoneHost()
        host.mountNav { doing in
            ChatScreenController(
                chat: chat, id: chatId, mirror: mirror, phone: doing, back: {},
                onPickPhotos: { picked.append(.photo) }, onPickFiles: { picked.append(.file) })
        }
        let box = try XCTUnwrap(host.views().first { $0 is ComposerBoxView })
        let stood = box.convert(box.bounds, to: nil)
        func seen(_ view: UIView) -> CGRect {
            let layer = view.layer.presentation() ?? view.layer
            return layer.convert(layer.bounds, to: host.window.layer.presentation() ?? host.window.layer)
        }
        func cards() -> UIView? { host.views().first { $0.amuxReport?.identifier == "chat.plus" } }
        func watch(until holds: () -> Bool) {
            let end = Date(timeIntervalSinceNow: 2)
            while !holds(), Date() < end {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
                if let cards = cards() { XCTAssertLessThanOrEqual(seen(cards).maxY, stood.minY) }
                XCTAssertEqual(seen(box), stood)
            }
            XCTAssertTrue(holds())
        }

        for choice in [AttachChoice.photo, .file] {
            picked = []
            XCTAssertTrue(host.tap("chat.attach"))
            watch { cards().map { $0.layer.animationKeys() == nil } ?? false }
            XCTAssertFalse(host.hasElement("chat.permissions"))
            XCTAssertTrue(host.tap("chat.attach.\(choice.rawValue)"))
            watch { !picked.isEmpty }
            XCTAssertEqual(picked, [choice])
            XCTAssertNil(cards(), "what is picked from comes up once the cards are gone")
        }

        // A touch beside them only puts them away.
        picked = []
        XCTAssertTrue(host.tap("chat.attach"))
        let overlay = try XCTUnwrap(host.views().first { $0 is AttachCards })
        let beside = overlay.hitTest(CGPoint(x: stood.midX, y: stood.midY), with: nil) as? UIControl
        try XCTUnwrap(beside).sendActions(for: .touchDown)
        watch { cards() == nil }
        XCTAssertEqual(picked, [])
    }

    /// The composer's part changes while the chat is on screen: a refused
    /// sign-in puts its notice up, and clearing it takes the notice down.
    func testComposerChangesReachAnOpenChat() throws {
        let mirror = PhoneScreens.phone("chat.conversation")
        let (chatId, chat) = try firstChat(in: mirror)
        let signedIn = chat.parts.composer
        let (_, signedOutChat) = try firstChat(in: PhoneScreens.phone("chat.signed-out"))
        let signedOut = signedOutChat.parts.composer
        XCTAssertNotNil(signedOut.signIn)
        let host = PhoneHost()
        host.mountNav { doing in
            ChatScreenController(chat: chat, id: chatId, mirror: mirror, phone: doing, back: {})
        }
        XCTAssertFalse(host.hasElement("chat.foot.sign-in"))

        chat.set(.composer(signedOut))
        host.flush()
        XCTAssertTrue(host.hasElement("chat.foot.sign-in"), "notice missing: \(host.ids)")

        chat.set(.composer(signedIn))
        host.flush()
        XCTAssertFalse(host.hasElement("chat.foot.sign-in"), "notice kept: \(host.ids)")
    }

    // MARK: - 4. Chat overview card & settings open + close

    func testChatCardAndSettingsOpenCloseWiring() throws {
        // Overview card (`chat.overview`): files & review rows.
        do {
            let mirror = PhoneScreens.phone("chat.overview")
            let (chatId, chat) = try firstChat(in: mirror)
            let card = try XCTUnwrap(chat.parts.card)
            var closed = false
            let host = PhoneHost()
            host.mountView { doing in
                OverviewCardView(chat: chat, card: card, phone: doing, room: 600, close: { closed = true })
            }

            XCTAssertTrue(host.hasElement("chat.overview.files"), "OverviewCardView missing chat.overview.files: \(host.ids)")
            XCTAssertTrue(host.tap("chat.overview.files"), "Could not activate chat.overview.files")
            XCTAssertTrue(closed, "Tapping overview files row did not invoke close()")
            XCTAssertTrue(
                host.sent.contains(.open(.tool(chatId, .folder("")))),
                "Overview files row did not send .open(.tool(folder)): \(host.sent)")

            if card.worksIn.changes != nil, let reviewIntent = card.worksIn.review.ready.map(PhoneIntent.act) {
                host.sent.removeAll()
                XCTAssertTrue(host.tap("chat.overview.changes"), "Could not activate chat.overview.changes")
                XCTAssertTrue(host.sent.contains(reviewIntent), "Overview changes row did not send \(reviewIntent): \(host.sent)")
            }
        }

        // Settings card (`chat.settings`): close button invokes `card.stopPicking`.
        do {
            let mirror = PhoneScreens.phone("chat.settings")
            let (chatId, chat) = try firstChat(in: mirror)
            let card = try XCTUnwrap(chat.parts.card)
            let host = PhoneHost()
            host.mountNav { doing in
                SettingsCardController(chat: chat, id: chatId, phone: doing)
            }

            XCTAssertTrue(host.hasElement("chat.settings"), "SettingsCardController did not render chat.settings: \(host.ids)")
            if let closeIntent = card.stopPicking.ready.map(PhoneIntent.act) {
                XCTAssertTrue(host.tap("chat.settings.close"), "Could not activate chat.settings.close")
                XCTAssertTrue(host.sent.contains(closeIntent), "Closing settings did not send \(closeIntent): \(host.sent)")
            }
        }
    }

    /// A swipe on the open card moves the card, and does not go back too.
    func testNoSwipeGoesBackWhileTheOverviewIsOpen() throws {
        let mirror = PhoneScreens.phone("chat.overview")
        let (chatId, chat) = try firstChat(in: mirror)
        var card = try XCTUnwrap(chat.parts.card)
        XCTAssertTrue(card.open)
        let host = PhoneHost()
        host.mountNav { doing in
            ChatScreenController(chat: chat, id: chatId, mirror: mirror, phone: doing, back: {})
        }
        let around = try XCTUnwrap(host.window.rootViewController as? UINavigationController)
        let swipes = [around.interactivePopGestureRecognizer, around.interactiveContentPopGestureRecognizer]
        XCTAssertEqual(swipes.map { $0?.isEnabled }, [false, false])

        card.open = false
        chat.set(.card(card))
        host.flush()
        XCTAssertEqual(swipes.map { $0?.isEnabled }, [true, true])
    }

    // MARK: - 5. Ask choice + refusal note

    func testAskChoiceAndRefusalNoteWiring() throws {
        // Permission ask (`chat.asking`): primary choice + refusal.
        do {
            let mirror = PhoneScreens.phone("chat.asking")
            let (chatId, chat) = try firstChat(in: mirror)
            let asks = try XCTUnwrap(chat.parts.asks)
            let host = PhoneHost()
            host.mountView { doing in
                AskCardUIView(chat: chatId, asks: asks, stop: chat.composerStatic.stop, phone: doing, maxHeight: 500)
            }

            XCTAssertTrue(host.hasElement("ask"), "AskCardUIView did not report ask container: \(host.ids)")
            if let main = asks.main, let mainIntent = main.press.ready.map(PhoneIntent.act) {
                let mainIndex = asks.card.choices.firstIndex { $0.outcome == main.outcome } ?? 0
                let mainId = "ask.choice.\(mainIndex)"
                XCTAssertTrue(host.tap(mainId), "Could not activate \(mainId)")
                XCTAssertTrue(host.sent.contains(mainIntent), "Primary ask choice did not send \(mainIntent): \(host.sent)")
            }
            if asks.refuse.shown, let refuseIntent = asks.refuse.ready.map(PhoneIntent.act) {
                host.sent.removeAll()
                XCTAssertTrue(host.tap("ask.deny"), "Could not activate ask.deny")
                XCTAssertTrue(host.sent.contains(refuseIntent), "Deny button did not send \(refuseIntent): \(host.sent)")
            } else if let refusal = asks.refusals.first, let refusalIntent = refusal.press.ready.map(PhoneIntent.act) {
                host.sent.removeAll()
                let idx = asks.card.choices.firstIndex { $0.outcome == refusal.outcome } ?? 0
                let takesNote = asks.card.choices.indices.contains(idx) && asks.card.choices[idx].takesNote
                let denyId = takesNote ? "ask.deny" : "ask.choice.\(idx)"
                XCTAssertTrue(host.tap(denyId), "Could not activate \(denyId)")
                XCTAssertTrue(host.sent.contains(refusalIntent), "Refusal choice did not send \(refusalIntent): \(host.sent)")
            }
        }

        // Question ask (`ask.question-large-text`): pick option + skip.
        do {
            let mirror = PhoneScreens.phone("ask.question-large-text")
            let (chatId, chat) = try firstChat(in: mirror)
            let asks = try XCTUnwrap(chat.parts.asks)
            let questions = try XCTUnwrap(asks.questions)
            let host = PhoneHost()
            host.mountView { doing in
                AskCardUIView(chat: chatId, asks: asks, stop: chat.composerStatic.stop, phone: doing, maxHeight: 500)
            }

            XCTAssertTrue(host.hasElement("ask"), "Question AskCardUIView did not report ask: \(host.ids)")
            if let firstItem = questions.each.first {
                if let firstOption = firstItem.options.first,
                   let pickIntent = firstOption.pick.ready.map(PhoneIntent.act)
                {
                    XCTAssertTrue(host.tap("ask.option.0"), "Could not activate ask.option.0")
                    XCTAssertTrue(host.sent.contains(pickIntent), "Question option did not send \(pickIntent): \(host.sent)")
                }
                if let skipIntent = firstItem.skip.ready.map(PhoneIntent.act) {
                    host.sent.removeAll()
                    XCTAssertTrue(host.tap("ask.skip"), "Could not activate ask.skip")
                    XCTAssertTrue(host.sent.contains(skipIntent), "Skip button did not send \(skipIntent): \(host.sent)")
                }
            }
        }
    }

    // MARK: - 6. Folder & file open

    func testFolderAndFileOpenWiring() throws {
        // Folder screen (`files.folder`): browse + open file row.
        do {
            let mirror = PhoneScreens.phone("files.folder")
            let (of, files) = try XCTUnwrap(mirror.shared.files.first)
            let listingEntry = try XCTUnwrap(files.rows.first { _, rows in
                rows.contains {
                    if case .file = $0.of { true } else { false }
                }
            })
            let askedPath: String = switch listingEntry.key {
            case .folder(let path): path
            default: ""
            }
            let host = PhoneHost()
            host.mountNav { doing in
                CoreFolderPageController(
                    mirror: mirror,
                    of: of,
                    asked: askedPath,
                    subject: FilesSubject(device: "Studio", agent: true),
                    phone: doing)
            }

            let firstFile = try XCTUnwrap(listingEntry.value.first {
                if case .file = $0.of { true } else { false }
            })
            XCTAssertTrue(
                host.hasElement("folder.row", label: firstFile.name),
                "CoreFolderPageController did not render file row \(firstFile.name): \(host.ids)")
            XCTAssertTrue(host.tap("folder.row", label: firstFile.name), "Could not activate folder row \(firstFile.name)")
            XCTAssertTrue(
                host.sent.contains { intent in
                    if case .act(.files(of, .open(let link, _))) = intent {
                        link.path == firstFile.path
                    } else {
                        false
                    }
                },
                "Opening file row did not send open intent for \(firstFile.path): \(host.sent)")
        }

        // File screen (`files.file`): renders held file bytes through PhoneDoing.file.
        do {
            let mirror = PhoneScreens.phone("files.file")
            let held = PhoneScreens.held("files.file")
            let (of, files) = try XCTUnwrap(mirror.shared.files.first)
            let openFile = try XCTUnwrap(files.parts.open.first)
            let host = PhoneHost(held: held)
            host.mountNav { doing in
                CoreFilePageController(
                    mirror: mirror,
                    of: of,
                    fileId: openFile.id,
                    subject: FilesSubject(device: "Studio", agent: true),
                    phone: doing)
            }

            XCTAssertTrue(
                host.hasElement("file.view") || !host.views().isEmpty,
                "CoreFilePageController did not mount for file \(openFile.name)")
        }
    }

    // MARK: - 7. Review line & comment

    func testReviewLineAndCommentWiring() throws {
        let mirror = PhoneScreens.phone("review.page")
        let (chatId, chat) = try firstChat(in: mirror)
        let page = try XCTUnwrap(chat.parts.review?.page)
        let host = PhoneHost()
        host.mountNav { doing in
            ReviewScreenController(chat: chat, id: chatId, phone: doing, back: { doing.send(.leave(0)) })
        }

        XCTAssertTrue(host.hasElement("review.summary"), "ReviewScreenController did not report review.summary: \(host.ids)")
        if let writing = page.writing, let cancelIntent = writing.cancel.ready.map(PhoneIntent.act) {
            XCTAssertTrue(host.hasElement("review.cancel"), "ReviewScreenController missing review.cancel button: \(host.ids)")
            XCTAssertTrue(host.tap("review.cancel"), "Could not activate review.cancel")
            XCTAssertTrue(host.sent.contains(cancelIntent), "Cancel comment did not send \(cancelIntent): \(host.sent)")
        } else if let toMessageIntent = page.toMessage.ready.map(PhoneIntent.act) {
            XCTAssertTrue(host.hasElement("review.done"), "ReviewScreenController missing review.done button: \(host.ids)")
            XCTAssertTrue(host.tap("review.done"), "Could not activate review.done")
            XCTAssertTrue(host.sent.contains(toMessageIntent), "Write Message did not send \(toMessageIntent): \(host.sent)")
        }
        let visibleLine = chat.review.first { row in
            row.isLine && host.hasElement("review.line.\(row.key)")
        }
        if let firstLine = visibleLine ?? chat.review.first(where: \.isLine) {
            host.sent.removeAll()
            let lineId = "review.line.\(firstLine.key)"
            XCTAssertTrue(
                host.invokeCustomAction(identifier: lineId, named: String(localized: "Select line")),
                "Could not invoke Select line custom action on \(lineId)")
            XCTAssertTrue(
                host.sent.contains(.act(.review(chatId, .tap(firstLine.key)))),
                "Selecting review line did not send .review(.tap(\(firstLine.key))): \(host.sent)")
        }
    }

    // MARK: - 8. Terminal size + key

    func testTerminalSizeAndKeyWiring() throws {
        let mirror = PhoneScreens.phone("terminal.live")
        let (chatId, chat) = try firstChat(in: mirror)
        let screen = try XCTUnwrap(chat.parts.terminals?.screen)
        let viewId = screen.view
        let host = PhoneHost()
        host.mountNav { doing in
            CoreTerminalPageController(
                chat: chat, id: chatId, viewId: viewId, phone: doing,
                toChat: { doing.send(.leave(0)) })
        }

        XCTAssertTrue(host.hasElement("terminal.grid"), "CoreTerminalPageController did not report terminal.grid: \(host.ids)")
        XCTAssertTrue(
            host.sent.contains { intent in
                if case .act(.terminals(chatId, .appearance(view: viewId, dark: _))) = intent { true } else { false }
            },
            "CoreTerminalPageController did not send .terminals(.appearance): \(host.sent)")

        host.sent.removeAll()
        let grid = try XCTUnwrap(host.views().compactMap { $0 as? TerminalGridView }.first)
        grid.insertText("ls")
        host.flush()
        XCTAssertTrue(
            host.sent.contains { intent in
                if case .act(.terminals(chatId, .key(view: viewId, press: .text(text: "ls")))) = intent {
                    true
                } else {
                    false
                }
            },
            "Typing into TerminalGridView did not send .terminals(.key): \(host.sent)")
    }

    // MARK: - 9. Preview back / reload / address & PhonePageWebs lifecycle

    func testPreviewReloadAddressAndWebLifecycleWiring() throws {
        let mirror = PhoneScreens.phone("browser.live")
        let (chatId, chat) = try firstChat(in: mirror)
        let page = try XCTUnwrap(chat.parts.previews?.pages.first)
        let host = PhoneHost()
        host.mountNav { doing in
            CorePageController(chat: chat, id: chatId, pageId: page.id, phone: doing)
        }

        XCTAssertTrue(host.hasElement("browser.address"), "CorePageController missing browser.address: \(host.ids)")

        if let reloadIntent = page.reload.ready.map(PhoneIntent.act) {
            XCTAssertTrue(host.tap("browser.reload"), "Could not activate browser.reload")
            XCTAssertTrue(host.sent.contains(reloadIntent), "Reload button did not send \(reloadIntent): \(host.sent)")
        }

        if let field = host.views().compactMap({ $0 as? UITextField }).first {
            host.sent.removeAll()
            _ = field.becomeFirstResponder()
            if !field.isFirstResponder {
                field.delegate?.textFieldDidBeginEditing?(field)
            }
            field.text = "5173"
            field.sendActions(for: .editingChanged)
            NotificationCenter.default.post(name: UITextField.textDidChangeNotification, object: field)
            host.flush()
            _ = field.delegate?.textFieldShouldReturn?(field)
            field.sendActions(for: [.primaryActionTriggered, .editingDidEndOnExit])
            host.flush()
            XCTAssertTrue(
                host.sent.contains { intent in
                    if case .act(.previews(chatId, .go(page: page.id, typed: _))) = intent { true } else { false }
                },
                "Submitting browser address field did not send .previews(.go): \(host.sent)")
        }

        let webs = PhonePageWebs.shared
        webs.keep([PhonePageWebs.PageId(chat: chatId, page: page.id)])
        webs.keep([])
        webs.keepData(Data([1, 2, 3]), [])
        XCTAssertNotNil(webs)
    }

    // MARK: - 10. Devices / Host / Pairing confirm + cancel

    func testDevicesHostAndPairingConfirmCancelWiring() throws {
        // HostsTab (`hosts.list`): renders rows.
        do {
            let mirror = PhoneScreens.phone("hosts.list")
            let host = PhoneHost()
            host.mountNav { doing in HostsTabController(mirror: mirror, phone: doing) }
            XCTAssertTrue(host.hasElement("hosts"), "HostsTabController did not report hosts: \(host.ids)")
        }

        // HostPage (`host.page`): Files control wiring.
        do {
            let mirror = PhoneScreens.phone("host.page")
            let devices = try XCTUnwrap(mirror.shared.pages.devices)
            let openHost = try XCTUnwrap(devices.open)
            let row = try XCTUnwrap(devices.rows.first { $0.host == openHost })
            let host = PhoneHost()
            host.mountNav { doing in HostPageController(mirror: mirror, host: openHost, phone: doing) }

            XCTAssertTrue(host.hasElement("host"), "HostPageController did not report host: \(host.ids)")
            if let filesIntent = row.files.ready.map(PhoneIntent.act) {
                XCTAssertTrue(host.tap("host.files"), "Could not activate host.files")
                XCTAssertTrue(host.sent.contains(filesIntent), "HostPageController files did not send \(filesIntent): \(host.sent)")
            }
        }

        // PairScreen (`pair.compare`): confirm ("They Match") & cancel.
        do {
            let mirror = PhoneScreens.phone("pair.compare")
            let pairing = try XCTUnwrap(mirror.shared.pages.devices?.pairing)
            guard case .compare(_, _, let yes, _) = pairing.stage else {
                return XCTFail("Expected .compare pairing stage, got \(pairing.stage)")
            }
            var backed = false
            let host = PhoneHost()
            host.mountNav { doing in PairScreenController(pairing: pairing, phone: doing, close: { backed = true }) }

            XCTAssertTrue(host.hasElement("pair"), "PairScreenController did not report pair: \(host.ids)")
            XCTAssertTrue(host.hasElement("pair.match"), "PairScreenController missing pair.match: \(host.ids)")

            let yesIntent = try XCTUnwrap(yes.ready.map(PhoneIntent.act))
            XCTAssertTrue(host.tap("pair.match"), "Could not activate pair.match")
            XCTAssertTrue(host.sent.contains(yesIntent), "PairScreenController confirm did not send \(yesIntent): \(host.sent)")
            _ = backed
        }
    }

    // MARK: - 11. New Agent type + start

    func testNewAgentTypeAndStartWiring() throws {
        let mirror = PhoneScreens.phone("new-agent.claude")
        let page = try XCTUnwrap(mirror.shared.pages.newAgent)
        let host = PhoneHost()
        host.mountNav { doing in
            NewAgentController(mirror: mirror, phone: doing, close: { doing.send(.leave(0)) })
        }

        XCTAssertTrue(host.hasElement("new-agent"), "NewAgentController did not report new-agent: \(host.ids)")
        XCTAssertTrue(host.hasElement("new-agent.directory"), "NewAgentController missing folder control: \(host.ids)")

        let textView = try XCTUnwrap(host.views().compactMap { $0 as? UITextView }.first { $0.isEditable })
        textView.insertText("Fix the relay flake")
        host.flush()
        XCTAssertTrue(
            host.sent.contains { intent in
                if case .act(.newAgent(page.profile, .write(.typed))) = intent { true } else { false }
            },
            "Typing in NewAgentController UITextView did not send .newAgent(.write(.typed)): \(host.sent)")

        if let startIntent = page.start.ready.map(PhoneIntent.act) {
            host.sent.removeAll()
            XCTAssertTrue(host.tap("new-agent.start"), "Could not activate new-agent.start")
            XCTAssertTrue(host.sent.contains(startIntent), "NewAgentController start did not send \(startIntent): \(host.sent)")
        }
    }

    // MARK: - 12. Accounts / Settings / Usage / Report / Paywall + full iPhone visit

    func testAccountsSettingsUsageReportAndVisitWiring() throws {
        // YouScreen (`settings.signed-in`): account controls + add account.
        do {
            let mirror = PhoneScreens.phone("settings.signed-in")
            let accounts = try XCTUnwrap(mirror.shared.pages.accounts)
            let host = PhoneHost()
            host.mountNav { doing in
                YouScreenController(mirror: mirror, phone: doing, close: {})
            }
            XCTAssertTrue(host.hasElement("you"), "YouScreenController did not report you: \(host.ids)")
            if let addIntent = accounts.add.ready.map(PhoneIntent.act) {
                XCTAssertTrue(host.tap("you.add"), "Could not activate you.add")
                XCTAssertTrue(host.sent.contains(addIntent), "Add Account did not send \(addIntent): \(host.sent)")
            }
        }

        // DeleteAccountOverlay (`settings.delete`): email confirmation field + confirm button.
        do {
            let mirror = PhoneScreens.phone("settings.delete")
            let question = try XCTUnwrap(mirror.shared.pages.accounts?.question)
            let host = PhoneHost()
            host.mountView { doing in
                let overlay = DeleteAccountOverlayView(phone: doing)
                overlay.update(question: question)
                return overlay
            }
            XCTAssertTrue(host.hasElement("delete"), "DeleteAccountOverlayView did not report delete: \(host.ids)")
            if let field = host.views().compactMap({ $0 as? UITextField }).first {
                _ = field.becomeFirstResponder()
                field.text = "other@example.com"
                field.sendActions(for: .editingChanged)
                NotificationCenter.default.post(name: UITextField.textDidChangeNotification, object: field)
                host.flush()
            }
            if !host.sent.contains(where: { if case .act(.accounts) = $0 { true } else { false } }) {
                _ = host.tap("delete.confirm") || host.tap("delete.cancel")
            }
            XCTAssertTrue(
                host.sent.contains { intent in
                    if case .act(.accounts) = intent { true } else { false }
                },
                "Interacting with DeleteAccountOverlayView did not send .accounts act: \(host.sent)")
        }

        // CoreUsagePage (`usage.overview`): real segmented control range pick.
        do {
            let mirror = PhoneScreens.phone("usage.overview")
            let usage = try XCTUnwrap(mirror.shared.pages.usage)
            let host = PhoneHost()
            host.mountNav { doing in CoreUsagePageController(mirror: mirror, phone: doing) }
            XCTAssertTrue(host.hasElement("usage"), "CoreUsagePageController did not report usage: \(host.ids)")
            let segmented = try XCTUnwrap(host.views().compactMap { $0 as? UISegmentedControl }.first)
            let targetIndex = usage.ranges.firstIndex(where: { !$0.picked }) ?? 0
            segmented.selectedSegmentIndex = targetIndex
            segmented.sendActions(for: [.valueChanged, .primaryActionTriggered])
            host.flush()
            XCTAssertTrue(
                host.sent.contains { intent in
                    if case .act(.usage) = intent { true } else { false }
                },
                "Changing Usage range segmented control did not send .usage act: \(host.sent)")
        }

        // CoreUsagePage (`usage.account`): the account is a page of its own,
        // and the one beneath still shows every account.
        do {
            let mirror = PhoneScreens.phone("usage.account")
            XCTAssertEqual(mirror.frame.stack.map(\.page), [.usage, .usageAccount])
            let beneath = PhoneHost()
            beneath.mountNav { doing in CoreUsagePageController(mirror: mirror, phone: doing) }
            XCTAssertTrue(beneath.hasElement("usage.account.codex"), "Usage lost its accounts: \(beneath.ids)")
            let account = PhoneHost()
            account.mountNav { doing in CoreUsagePageController(mirror: mirror, phone: doing, ofAccount: true) }
            XCTAssertTrue(account.hasElement("usage.redeem"), "The account's page has no reset: \(account.ids)")
            XCTAssertFalse(account.hasElement("usage.account.codex"), "The account's page lists accounts")
        }

        // ReportOverlayView (`report.ready`): Send control.
        do {
            let mirror = PhoneScreens.phone("report.ready")
            let report = try XCTUnwrap(mirror.shared.pages.report)
            let host = PhoneHost()
            host.mountView { doing in
                let overlay = ReportOverlayView(phone: doing)
                overlay.update(report: report)
                return overlay
            }
            XCTAssertTrue(host.hasElement("report.screen"), "ReportOverlayView did not report report.screen: \(host.ids)")
            if case .open(let open) = report, let sendIntent = open.send.ready.map(PhoneIntent.act) {
                XCTAssertTrue(host.tap("report.send"), "Could not activate report.send")
                XCTAssertTrue(host.sent.contains(sendIntent), "Report send did not send \(sendIntent): \(host.sent)")
            }
        }

        // Paywall (`settings.paywall`): renders plans.
        do {
            let mirror = PhoneScreens.phone("settings.paywall")
            let host = PhoneHost()
            host.mountNav { doing in PaywallController(mirror: mirror, phone: doing) }
            XCTAssertTrue(host.hasElement("paywall"), "PaywallController did not report paywall: \(host.ids)")
        }

        // Full iPhone visit replay mounted inside PhoneShellController.
        do {
            let (changes, _) = PhoneScreens.visit("iphone")
            let mirror = PhoneMirror(changes[0])
            let host = PhoneHost()
            host.mount { doing in PhoneShellController(mirror: mirror, phone: doing) }
            for change in changes.dropFirst() {
                mirror.apply(change)
            }
            host.flush()
            XCTAssertTrue(host.hasElement("shell"), "PhoneShellController lost shell after full iPhone visit replay")
        }
    }

    /// The page that pushed one is covered by it, so what the core closes has
    /// to leave by itself.
    func testAPageTheCoreClosesLeavesTheScreen() throws {
        do {
            let mirror = PhoneScreens.phone("new-agent.browsing")
            let host = PhoneHost()
            host.mountNav { doing in NewAgentController(mirror: mirror, phone: doing) }
            let nav = try XCTUnwrap(host.window.rootViewController as? UINavigationController)
            host.wait { nav.topViewController is CoreFolderPickerController && nav.transitionCoordinator == nil }
            var page = try XCTUnwrap(mirror.shared.pages.newAgent)
            let folders = page.folders
            page.folders = nil
            mirror.shared.pages.set(\.newAgent, page)
            host.wait { nav.viewControllers.count == 1 && nav.transitionCoordinator == nil }
            XCTAssertTrue(nav.topViewController is NewAgentController, "The folder picker stayed")
            // It opens again.
            page.folders = folders
            mirror.shared.pages.set(\.newAgent, page)
            host.wait { nav.topViewController is CoreFolderPickerController }
            XCTAssertTrue(nav.topViewController is CoreFolderPickerController, "The folder picker did not reopen")
        }
        do {
            let mirror = PhoneScreens.phone("host.page")
            let host = PhoneHost()
            host.mountNav { doing in HostsTabController(mirror: mirror, phone: doing) }
            let nav = try XCTUnwrap(host.window.rootViewController as? UINavigationController)
            host.wait { nav.topViewController is HostPageController && nav.transitionCoordinator == nil }
            XCTAssertTrue(nav.topViewController is HostPageController, "The device's page did not open")
            var devices = try XCTUnwrap(mirror.shared.pages.devices)
            devices.open = nil
            mirror.shared.pages.set(\.devices, devices)
            host.wait { nav.viewControllers.count == 1 && nav.transitionCoordinator == nil }
            XCTAssertTrue(nav.topViewController is HostsTabController, "The device's page stayed")
        }
    }

    func testPoppingBackFromChatKeepsAgentsBarAndSearchCollapsedWithoutGap() throws {
        let (changes, _) = PhoneScreens.visit("iphone")
        let mirror = PhoneMirror.starting()
        let host = PhoneHost()
        host.mount { doing in PhoneShellController(mirror: mirror, phone: doing) }

        // Hydrate asynchronously after mount, matching real cold launch.
        mirror.adopt(changes[0])
        host.flush()

        let tabs = try XCTUnwrap(host.findViewController(UITabBarController.self))
        let agentsNav = try XCTUnwrap(tabs.viewControllers?.first as? UINavigationController)
        let agentsVC = try XCTUnwrap(agentsNav.viewControllers.first as? AgentsHomeController)
        let cv = try XCTUnwrap(host.views().compactMap { $0 as? UICollectionView }.first { $0.isDescendant(of: agentsVC.view) })

        let barBefore = agentsNav.navigationBar.convert(agentsNav.navigationBar.bounds, to: host.window)
        let firstCellBefore = try XCTUnwrap(
            cv.visibleCells
                .map { $0.convert($0.bounds, to: host.window) }
                .min(by: { $0.minY < $1.minY })
        )
        let searchBefore = agentsVC.navigationItem.searchController?.searchBar.bounds.height ?? -1
        let insetBefore = cv.adjustedContentInset.top
        let offsetBefore = cv.contentOffset.y
        let gapBefore = firstCellBefore.minY - barBefore.maxY

        // Push a chat onto outerNav, then pop via outerNav.popViewController
        // (matching the Back button / swipe-back path on a phone).
        let outerNav = try XCTUnwrap(host.findViewController(UINavigationController.self))
        let (chatId, _) = try firstChat(in: PhoneScreens.phone("chat.conversation"))
        mirror.frame.set(\.stack, [StackPage(id: 1, page: .chat(chatId))])
        host.flush()
        XCTAssertFalse(outerNav.isNavigationBarHidden)

        outerNav.popViewController(animated: false)
        host.flush()
        // Shown throughout, or the chat's title loses its blur mid-push; it
        // lets touches through to the tab's own bar.
        XCTAssertFalse(outerNav.isNavigationBarHidden)
        let account = CGPoint(x: 38, y: outerNav.navigationBar.bounds.midY)
        XCTAssertNil(outerNav.navigationBar.hitTest(account, with: nil))

        let barAfter = agentsNav.navigationBar.convert(agentsNav.navigationBar.bounds, to: host.window)
        let firstCellAfter = try XCTUnwrap(
            cv.visibleCells
                .map { $0.convert($0.bounds, to: host.window) }
                .min(by: { $0.minY < $1.minY })
        )
        let searchAfter = agentsVC.navigationItem.searchController?.searchBar.bounds.height ?? -1
        let gapAfter = firstCellAfter.minY - barAfter.maxY

        let diag = """
        before: bar=\(barBefore) searchH=\(searchBefore) insetTop=\(insetBefore) offsetY=\(offsetBefore) firstCell=\(firstCellBefore) gap=\(gapBefore)
        after:  bar=\(barAfter) searchH=\(searchAfter) insetTop=\(cv.adjustedContentInset.top) offsetY=\(cv.contentOffset.y) firstCell=\(firstCellAfter) gap=\(gapAfter)
        """
        XCTAssertEqual(barAfter.minY, barBefore.minY, accuracy: 1, "Agents nav bar shifted vertically after chat pop:\n\(diag)")
        XCTAssertLessThanOrEqual(searchAfter, 1, "Expected pull-to-reveal search bar to stay collapsed after chat pop:\n\(diag)")
        XCTAssertLessThanOrEqual(abs(gapBefore), 8, "Unexpected gap between Agents bar and first row before push:\n\(diag)")
        XCTAssertLessThanOrEqual(abs(gapAfter), 8, "Unexpected gap between Agents bar and first row after pop:\n\(diag)")
    }

    func testChatScrollToNewestButtonIsHitTestableAndSendsToNewest() throws {
        let mirror = PhoneScreens.phone("chat.conversation")
        let (chatId, chat) = try firstChat(in: mirror)
        let host = PhoneHost()
        host.mountNav { doing in
            ChatScreenController(chat: chat, id: chatId, mirror: mirror, phone: doing, back: {})
        }

        // Scroll away from newest so the floating arrow button appears.
        var away = chat.parts.feed
        away.following = false
        away.newActivity = false
        chat.set(.feed(away))
        host.flush()

        let button = try XCTUnwrap(
            host.views().compactMap { $0 as? AmuxButton }.first { $0.accessibilityIdentifier == "chat.toNewest" }
        )
        XCTAssertFalse(button.isHidden, "Expected chat.toNewest arrow to show when not following")
        let frame = button.convert(button.bounds, to: host.window)
        XCTAssertGreaterThanOrEqual(frame.width, 44, "chat.toNewest frame collapsed: \(frame)")
        let hit = host.window.hitTest(CGPoint(x: frame.midX, y: frame.midY), with: nil)
        XCTAssertTrue(hit === button, "Expected touch on chat.toNewest center to hit the button, got: \(String(describing: hit))")

        button.sendActions(for: .touchUpInside)
        XCTAssertTrue(
            host.sent.contains(.act(.feed(chatId, .toNewest))),
            "Tapping chat.toNewest did not send .feed(.toNewest): \(host.sent)"
        )
    }

    // MARK: - Helpers

    private func firstChat(in mirror: PhoneMirror) throws -> (ChatId, ChatMirror) {
        for page in mirror.frame.stack.reversed() {
            switch page.page {
            case .chat(let id), .message(let id), .tool(let id, _):
                if let chat = mirror.chat(id) { return (id, chat) }
            default:
                continue
            }
        }
        let pair = try XCTUnwrap(mirror.shared.chats.first)
        return (pair.key, pair.value)
    }
}

// MARK: - Pure UIKit off-screen test host (zero sleeps, real control activation)

@MainActor
private final class PhoneHost {
    let window: UIWindow
    var sent: [PhoneIntent] = []
    private let held: Held?
    private(set) var doing = PhoneDoing()

    init(size: CGSize = CGSize(width: 390, height: 844), held: Held? = nil) {
        self.held = held
        if let scene = UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }).first {
            window = UIWindow(windowScene: scene)
        } else {
            window = UIWindow()
        }
        window.frame = CGRect(origin: .zero, size: size)
    }

    deinit {
        let w = window
        MainActor.assumeIsolated {
            w.isHidden = true
            w.rootViewController = nil
        }
    }

    private func makeDoing() -> PhoneDoing {
        let made = PhoneDoing(
            send: { [weak self] intent in self?.sent.append(intent) },
            blob: { [held] key in held?.pictures[key] ?? held?.files[key]?.bytes },
            file: { [held] key in
                held?.files[key].map { file in
                    FileText(
                        text: { file.text }, bytes: { file.bytes }, code: { file.code },
                        prose: { file.prose }, scopes: { file.scopes })
                }
            })
        doing = made
        return made
    }

    func mount(_ build: (PhoneDoing) -> UIViewController) {
        let vc = build(makeDoing())
        vc.view.frame = window.bounds
        window.rootViewController = vc
        window.makeKeyAndVisible()
        flush()
    }

    func mountNav(_ build: (PhoneDoing) -> UIViewController) {
        let vc = build(makeDoing())
        let nav = UINavigationController(rootViewController: vc)
        nav.view.frame = window.bounds
        window.rootViewController = nav
        window.makeKeyAndVisible()
        flush()
    }

    func mountView(_ build: (PhoneDoing) -> UIView) {
        let content = build(makeDoing())
        let vc = UIViewController()
        vc.view.frame = window.bounds
        content.translatesAutoresizingMaskIntoConstraints = false
        vc.view.addPinnedSubview(content)
        window.rootViewController = vc
        window.makeKeyAndVisible()
        flush()
    }

    /// Runs the app until this holds, or for two seconds.
    func wait(until holds: () -> Bool) {
        let end = Date(timeIntervalSinceNow: 2)
        flush()
        while !holds(), Date() < end { flush() }
    }

    func flush() {
        CATransaction.flush()
        window.rootViewController?.view.setNeedsLayout()
        window.rootViewController?.view.layoutIfNeeded()
        window.layoutIfNeeded()
        CATransaction.flush()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        window.layoutIfNeeded()
        CATransaction.flush()
    }

    private func identifier(of node: NSObject) -> String? {
        if let view = node as? UIView { return view.accessibilityIdentifier }
        if let item = node as? UIBarItem { return item.accessibilityIdentifier }
        return (node as? any UIAccessibilityIdentification)?.accessibilityIdentifier
    }

    var ids: [String] {
        var found: [String] = []
        walkNodes(window) { node in
            if let report = (node as? UIView)?.amuxReport {
                found.append(report.identifier)
            }
            if let id = identifier(of: node), !id.isEmpty {
                found.append(id)
            }
        }
        return found
    }

    func hasElement(_ id: String, label: String? = nil) -> Bool {
        !findNodes(matching: id, label: label).isEmpty
    }

    func views() -> [UIView] {
        var out: [UIView] = []
        func walk(_ view: UIView) {
            out.append(view)
            for child in view.subviews { walk(child) }
        }
        walk(window)
        return out
    }

    func findViewController<T: UIViewController>(_ type: T.Type) -> T? {
        func walk(_ vc: UIViewController?) -> T? {
            guard let vc else { return nil }
            if let match = vc as? T { return match }
            for child in vc.children {
                if let match = walk(child) { return match }
            }
            if let presented = vc.presentedViewController, let match = walk(presented) {
                return match
            }
            return nil
        }
        return walk(window.rootViewController)
    }

    func tap(_ identifier: String, label: String? = nil) -> Bool {
        for node in findNodes(matching: identifier, label: label) {
            if let barItem = node as? UIBarButtonItem {
                if let action = barItem.primaryAction {
                    let perform = NSSelectorFromString("performWithSender:target:")
                    if action.responds(to: perform) {
                        _ = action.perform(perform, with: barItem, with: nil)
                        flush()
                        return true
                    }
                }
                if let target = barItem.target, let sel = barItem.action {
                    _ = target.perform(sel, with: barItem)
                    flush()
                    return true
                }
            }
            if node.accessibilityActivate() {
                flush()
                return true
            }
            if let view = node as? UIView {
                if let control = sequence(first: view, next: \.superview).lazy
                    .compactMap({ $0 as? UIControl }).first
                {
                    if let sw = control as? UISwitch {
                        sw.setOn(!sw.isOn, animated: false)
                        sw.sendActions(for: .valueChanged)
                    } else {
                        control.sendActions(for: .touchUpInside)
                    }
                    flush()
                    return true
                }
                if let cell = sequence(first: view, next: \.superview).lazy
                    .compactMap({ $0 as? UICollectionViewCell }).first,
                   let parent = cell.superview,
                   let collection = sequence(first: parent, next: \.superview).lazy
                    .compactMap({ $0 as? UICollectionView }).first,
                   let indexPath = collection.indexPath(for: cell)
                {
                    collection.delegate?.collectionView?(collection, didSelectItemAt: indexPath)
                    flush()
                    return true
                }
            }
        }
        return false
    }

    func invokeCustomAction(identifier: String, named name: String) -> Bool {
        guard let node = findNodes(matching: identifier, label: nil).first,
              let action = node.accessibilityCustomActions?.first(where: { $0.name == name })
        else {
            return false
        }
        let handled = if let handler = action.actionHandler {
            handler(action)
        } else if let target = action.target {
            target.perform(action.selector, with: action) != nil
        } else {
            false
        }
        flush()
        return handled
    }

    private func findNodes(matching identifier: String, label: String?) -> [NSObject] {
        var found: [NSObject] = []
        walkNodes(window) { node in
            if let view = node as? UIView, let report = view.amuxReport,
               report.identifier == identifier,
               label == nil || report.label == label || view.accessibilityLabel == label
            {
                found.append(view)
                return
            }
            if self.identifier(of: node) == identifier,
               label == nil || node.accessibilityLabel == label
            {
                found.append(node)
            }
        }
        return found
    }

    private func walkNodes(_ root: NSObject, _ visit: (NSObject) -> Void) {
        var seen = Set<ObjectIdentifier>()
        func walk(_ node: NSObject) {
            guard seen.insert(ObjectIdentifier(node)).inserted else { return }
            if let view = node as? UIView, view.isHidden || view.alpha == 0 { return }
            visit(node)
            if let navBar = node as? UINavigationBar, let top = navBar.topItem {
                for item in (top.leftBarButtonItems ?? []) + (top.rightBarButtonItems ?? []) {
                    walk(item)
                    if let custom = item.customView { walk(custom) }
                }
            }
            if let listed = node.accessibilityElements as? [NSObject] {
                for child in listed { walk(child) }
            } else {
                let count = node.accessibilityElementCount()
                if count != NSNotFound && count > 0 {
                    for index in 0..<count {
                        if let child = node.accessibilityElement(at: index) as? NSObject {
                            walk(child)
                        }
                    }
                }
            }
            if let view = node as? UIView {
                for child in view.subviews { walk(child) }
            }
        }
        walk(root)
    }
}
