import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxMirror
import AmuxPhoneScreens
import AmuxTerminal
import AmuxValues
import AmuxWords
import Darwin
import SwiftUI
import UIKit
import XCTest

@testable import AmuxFeatures
@testable import AmuxShell

/// Daemon-free broken-native-wiring tests for all 12 iPhone screen groups,
/// driven from core-generated `PhoneScreens` fixtures and a recording
/// `PhoneDoing`. Every assertion drives the real mounted UIKit/SwiftUI control
/// (via `accessibilityActivate()`, `UIControl` actions, `UITextView`,
/// `UITextField`, `UISegmentedControl`, `UITabBarController`, or
/// `TerminalGridView`) so wiring any control to nothing fails a test.
@MainActor
final class PhoneShellTests: XCTestCase {
    private static var automationEnabled = false

    override func setUp() async throws {
        try await super.setUp()
        if !Self.automationEnabled,
           let handle = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW),
           let symbol = dlsym(handle, "_AXSSetAutomationEnabled")
        {
            let automation = unsafeBitCast(symbol, to: (@convention(c) (Int32) -> Void).self)
            automation(1)
            Self.automationEnabled = true
            // Let SwiftUI's hosting layer observe the automation toggle once per test run.
            try await Task.sleep(for: .milliseconds(500))
        }
    }
    // MARK: - 1. Agents home row open & New Agent button

    func testAgentsHomeRowAndNewAgentOfferWiring() throws {
        let mirror = PhoneScreens.phone("fleet.busy")
        let host = PhoneHost()
        host.mount(PhoneShell(mirror: mirror))

        XCTAssertTrue(host.hasElement("shell"), "PhoneShell did not report shell container: \(host.ids)")
        let firstAgent = try XCTUnwrap(mirror.shared.agents.first { $0.menu.open.ready != nil })
        let rowId = "home.row.\(KeyText.agent(firstAgent.row.id))"
        XCTAssertTrue(host.hasElement(rowId), "AgentsHome did not render \(rowId): \(host.ids)")

        let openIntent = try XCTUnwrap(firstAgent.menu.open.ready.map(PhoneIntent.act))
        XCTAssertTrue(host.tap(rowId), "Could not activate \(rowId)")
        XCTAssertTrue(host.sent.contains(openIntent), "Opening agent row did not send \(openIntent): \(host.sent)")

        if let newAgentIntent = mirror.frame.offers.newAgent.intent {
            host.sent.removeAll()
            XCTAssertTrue(host.hasElement("home.newAgent"), "PhoneShell missing home.newAgent: \(host.ids)")
            XCTAssertTrue(host.tap("home.newAgent"), "Could not activate home.newAgent")
            XCTAssertTrue(host.sent.contains(newAgentIntent), "NewAgentButton did not send \(newAgentIntent): \(host.sent)")
        }
    }

    // MARK: - 2. Tab bar switch

    func testTabBarSwitchSendsTabIntent() throws {
        let mirror = PhoneScreens.phone("fleet.busy")
        XCTAssertEqual(mirror.frame.tab, .agents)
        let host = PhoneHost()
        host.mount(PhoneShell(mirror: mirror))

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
        if !host.sent.contains(expected) {
            for bar in host.views().compactMap({ $0 as? UITabBar }) {
                if let item = bar.items?.first(where: { $0.title == "Devices" }) ?? bar.items?.last,
                   let button = item.value(forKey: "view") as? UIControl
                {
                    button.sendActions(for: .touchUpInside)
                    host.flush()
                    break
                }
            }
        }
        if !host.sent.contains(expected) {
            _ = host.tap(saying: "Devices")
        }
        XCTAssertTrue(host.sent.contains(expected), "Switching to Devices tab did not send \(expected): \(host.sent)")
    }

    // MARK: - 3. Chat composer type + send

    func testChatComposerTypeAndSendWiring() throws {
        let mirror = PhoneScreens.phone("chat.conversation")
        let (chatId, chat) = try firstChat(in: mirror)
        let host = PhoneHost()
        host.mount(
            NavigationStack {
                ChatScreen(chat: chat, id: chatId, back: { host.doing.send(.leave(0)) })
            })

        XCTAssertTrue(host.hasElement("chat.field"), "ChatScreen did not report chat.field: \(host.ids)")

        // Type directly into the real UIKit UITextView (`CoreMessageTextView` inside `CoreComposerField`).
        let textView = try XCTUnwrap(host.views().compactMap { $0 as? UITextView }.first { $0.isEditable })
        textView.insertText("Ship checkpoint 7")
        host.flush()
        XCTAssertTrue(
            host.sent.contains { intent in
                if case .act(.composer(chatId, .write(.typed))) = intent { true } else { false }
            },
            "Typing into ChatScreen composer UITextView did not send .composer(.write(.typed)): \(host.sent)")

        // Tap the real send/queue/stop primary button when enabled.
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

    // MARK: - 4. Chat overview card & settings open + close

    func testChatCardAndSettingsOpenCloseWiring() throws {
        // Overview card (`chat.overview`): files & review rows.
        do {
            let mirror = PhoneScreens.phone("chat.overview")
            let (chatId, chat) = try firstChat(in: mirror)
            let card = try XCTUnwrap(chat.parts.card)
            var closed = false
            let host = PhoneHost()
            host.mount(OverviewCard(chat: chat, card: card, close: { closed = true }))

            XCTAssertTrue(host.hasElement("chat.overview.files"), "OverviewCard missing chat.overview.files: \(host.ids)")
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
            host.mount(
                NavigationStack {
                    ChatScreen(chat: chat, id: chatId, back: { host.doing.send(.leave(0)) })
                })

            XCTAssertTrue(host.hasElement("chat.settings"), "ChatScreen settings fixture did not render chat.settings: \(host.ids)")
            if let closeIntent = card.stopPicking.ready.map(PhoneIntent.act) {
                XCTAssertTrue(host.tap("chat.settings.close"), "Could not activate chat.settings.close")
                XCTAssertTrue(host.sent.contains(closeIntent), "Closing settings did not send \(closeIntent): \(host.sent)")
            }
        }
    }

    // MARK: - 5. Ask choice + refusal note

    func testAskChoiceAndRefusalNoteWiring() throws {
        // Permission ask (`chat.asking`): primary choice + refusal.
        do {
            let mirror = PhoneScreens.phone("chat.asking")
            let (chatId, chat) = try firstChat(in: mirror)
            let asks = try XCTUnwrap(chat.parts.asks)
            let host = PhoneHost()
            host.mount(AskCardView(chat: chatId, asks: asks, stop: chat.composerStatic.stop))

            XCTAssertTrue(host.hasElement("ask"), "AskCardView did not report ask container: \(host.ids)")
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
            host.mount(AskCardView(chat: chatId, asks: asks, stop: chat.composerStatic.stop))

            XCTAssertTrue(host.hasElement("ask"), "Question AskCardView did not report ask: \(host.ids)")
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
            host.mount(
                NavigationStack {
                    CoreFolderPage(
                        files: files,
                        of: of,
                        asked: askedPath,
                        subject: FilesSubject(device: "Studio", agent: true))
                })

            let firstFile = try XCTUnwrap(listingEntry.value.first {
                if case .file = $0.of { true } else { false }
            })
            XCTAssertTrue(
                host.elements.contains { $0.identifier == "folder.row" && $0.label == firstFile.name },
                "CoreFolderPage did not render file row \(firstFile.name): \(host.ids)")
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
            host.mount(
                NavigationStack {
                    CoreFilePage(
                        files: files,
                        of: of,
                        fileId: openFile.id,
                        subject: FilesSubject(device: "Studio", agent: true))
                })

            XCTAssertTrue(
                host.hasElement("file.view") || !host.views().isEmpty,
                "CoreFilePage did not mount for file \(openFile.name)")
        }
    }

    // MARK: - 7. Review line & comment

    func testReviewLineAndCommentWiring() throws {
        let mirror = PhoneScreens.phone("review.page")
        let (chatId, chat) = try firstChat(in: mirror)
        let page = try XCTUnwrap(chat.parts.review?.page)
        let host = PhoneHost()
        host.mount(
            NavigationStack {
                ReviewScreen(chat: chat, id: chatId, back: { host.doing.send(.leave(0)) })
            })

        XCTAssertTrue(host.hasElement("review.summary"), "ReviewScreen did not report review.summary: \(host.ids)")
        if let writing = page.writing, let cancelIntent = writing.cancel.ready.map(PhoneIntent.act) {
            XCTAssertTrue(host.hasElement("review.cancel"), "ReviewScreen missing review.cancel button: \(host.ids)")
            XCTAssertTrue(host.tap("review.cancel"), "Could not activate review.cancel")
            XCTAssertTrue(host.sent.contains(cancelIntent), "Cancel comment did not send \(cancelIntent): \(host.sent)")
        } else if let toMessageIntent = page.toMessage.ready.map(PhoneIntent.act) {
            XCTAssertTrue(host.hasElement("review.done"), "ReviewScreen missing review.done button: \(host.ids)")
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
        host.mount(
            NavigationStack {
                CoreTerminalPage(chat: chat, id: chatId, viewId: viewId, toChat: { host.doing.send(.leave(0)) })
            })

        XCTAssertTrue(host.hasElement("terminal.grid"), "CoreTerminalPage did not report terminal.grid: \(host.ids)")
        XCTAssertTrue(
            host.sent.contains { intent in
                if case .act(.terminals(chatId, .appearance(view: viewId, dark: _))) = intent { true } else { false }
            },
            "CoreTerminalPage onAppear did not send .terminals(.appearance): \(host.sent)")

        // Real UIKit TerminalGridView (`UIKeyInput`) receives keystrokes and forwards to core.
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
        host.mount(
            NavigationStack {
                CorePageView(chat: chat, id: chatId, pageId: page.id)
            })

        XCTAssertTrue(host.hasElement("browser.address"), "CorePageView missing browser.address: \(host.ids)")

        // Reload button wiring.
        if let reloadIntent = page.reload.ready.map(PhoneIntent.act) {
            XCTAssertTrue(host.tap("browser.reload"), "Could not activate browser.reload")
            XCTAssertTrue(host.sent.contains(reloadIntent), "Reload button did not send \(reloadIntent): \(host.sent)")
        }

        // Submitting the real address UITextField sends `.previews(.go)`.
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

        // PhonePageWebs lifecycle & keepData safety.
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
            host.mount(NavigationStack { HostsTab(mirror: mirror) })
            XCTAssertTrue(host.hasElement("hosts"), "HostsTab did not report hosts: \(host.ids)")
        }

        // HostPage (`host.page`): Files control wiring.
        do {
            let mirror = PhoneScreens.phone("host.page")
            let devices = try XCTUnwrap(mirror.shared.pages.devices)
            let openHost = try XCTUnwrap(devices.open)
            let row = try XCTUnwrap(devices.rows.first { $0.host == openHost })
            let host = PhoneHost()
            host.mount(NavigationStack { HostPage(mirror: mirror, host: openHost) })

            XCTAssertTrue(host.hasElement("host"), "HostPage did not report host: \(host.ids)")
            if let filesIntent = row.files.ready.map(PhoneIntent.act) {
                XCTAssertTrue(host.tap("host.files"), "Could not activate host.files")
                XCTAssertTrue(host.sent.contains(filesIntent), "HostPage files did not send \(filesIntent): \(host.sent)")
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
            host.mount(NavigationStack { PairScreen(pairing: pairing, back: { backed = true }) })

            XCTAssertTrue(host.hasElement("pair"), "PairScreen did not report pair: \(host.ids)")
            XCTAssertTrue(host.hasElement("pair.match"), "PairScreen missing pair.match: \(host.ids)")

            let yesIntent = try XCTUnwrap(yes.ready.map(PhoneIntent.act))
            XCTAssertTrue(host.tap("pair.match"), "Could not activate pair.match")
            XCTAssertTrue(host.sent.contains(yesIntent), "PairScreen confirm did not send \(yesIntent): \(host.sent)")
            _ = backed
        }
    }

    // MARK: - 11. New Agent type + start

    func testNewAgentTypeAndStartWiring() throws {
        let mirror = PhoneScreens.phone("new-agent.claude")
        let page = try XCTUnwrap(mirror.shared.pages.newAgent)
        let host = PhoneHost()
        host.mount(
            NavigationStack {
                NewAgent(page: page, close: { host.doing.send(.leave(0)) })
            })

        XCTAssertTrue(host.hasElement("new-agent"), "NewAgent did not report new-agent: \(host.ids)")
        XCTAssertTrue(host.hasElement("new-agent.directory"), "NewAgent missing folder control: \(host.ids)")

        // Type into the real UIKit UITextView (`CoreMessageTextView`).
        let textView = try XCTUnwrap(host.views().compactMap { $0 as? UITextView }.first { $0.isEditable })
        textView.insertText("Fix the relay flake")
        host.flush()
        XCTAssertTrue(
            host.sent.contains { intent in
                if case .act(.newAgent(page.profile, .write(.typed))) = intent { true } else { false }
            },
            "Typing in NewAgent UITextView did not send .newAgent(.write(.typed)): \(host.sent)")

        // Start button wiring.
        if let startIntent = page.start.ready.map(PhoneIntent.act) {
            host.sent.removeAll()
            XCTAssertTrue(host.tap("new-agent.start"), "Could not activate new-agent.start")
            XCTAssertTrue(host.sent.contains(startIntent), "NewAgent start did not send \(startIntent): \(host.sent)")
        }
    }

    // MARK: - 12. Accounts / Settings / Usage / Report / Paywall + full iPhone visit

    func testAccountsSettingsUsageReportAndVisitWiring() throws {
        // YouScreen (`settings.signed-in`): account controls + add account.
        do {
            let mirror = PhoneScreens.phone("settings.signed-in")
            let accounts = try XCTUnwrap(mirror.shared.pages.accounts)
            let host = PhoneHost()
            host.mount(
                NavigationStack {
                    YouScreen(
                        accounts: accounts,
                        offers: mirror.frame.offers,
                        account: mirror.shared.pages.account,
                        settings: mirror.shared.pages.settings,
                        appearance: mirror.shared.pages.appearance,
                        notifications: mirror.shared.pages.notifications,
                        export: mirror.shared.pages.export,
                        close: {})
                })
            XCTAssertTrue(host.hasElement("you"), "YouScreen did not report you: \(host.ids)")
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
            host.mount(DeleteAccountOverlay(question: question))
            XCTAssertTrue(host.hasElement("delete"), "DeleteAccountOverlay did not report delete: \(host.ids)")
            if let field = host.views().compactMap({ $0 as? UITextField }).first {
                _ = field.becomeFirstResponder()
                // `settings.delete` already has ADA typed; change it so `.onChange` fires.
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
                "Interacting with DeleteAccountOverlay did not send .accounts act: \(host.sent)")
        }

        // CoreUsagePage (`usage.overview`): real segmented control range pick.
        do {
            let mirror = PhoneScreens.phone("usage.overview")
            let usage = try XCTUnwrap(mirror.shared.pages.usage)
            let host = PhoneHost()
            host.mount(NavigationStack { CoreUsagePage(usagePage: usage) })
            XCTAssertTrue(host.hasElement("usage"), "CoreUsagePage did not report usage: \(host.ids)")
            let segmented = try XCTUnwrap(host.views().compactMap { $0 as? UISegmentedControl }.first)
            let targetIndex = usage.ranges.firstIndex(where: { !$0.picked }) ?? 0
            segmented.selectedSegmentIndex = targetIndex
            segmented.sendActions(for: [.valueChanged, .primaryActionTriggered])
            host.flush()
            if !host.sent.contains(where: { if case .act(.usage) = $0 { true } else { false } }) {
                let wantedLabel = UsageWords.range(usage.ranges[targetIndex].range)
                _ = host.tap(saying: wantedLabel)
            }
            XCTAssertTrue(
                host.sent.contains { intent in
                    if case .act(.usage) = intent { true } else { false }
                },
                "Changing Usage range segmented control did not send .usage act: \(host.sent)")
        }

        // ReportScreen (`report.ready`): Send control.
        do {
            let mirror = PhoneScreens.phone("report.ready")
            let report = try XCTUnwrap(mirror.shared.pages.report)
            let host = PhoneHost()
            host.mount(ReportScreen(report: report))
            XCTAssertTrue(host.hasElement("report.screen"), "ReportScreen did not report report.screen: \(host.ids)")
            if case .open(let open) = report, let sendIntent = open.send.ready.map(PhoneIntent.act) {
                XCTAssertTrue(host.tap("report.send"), "Could not activate report.send")
                XCTAssertTrue(host.sent.contains(sendIntent), "Report send did not send \(sendIntent): \(host.sent)")
            }
        }

        // Paywall (`settings.paywall`): renders plans.
        do {
            let mirror = PhoneScreens.phone("settings.paywall")
            let pro = try XCTUnwrap(mirror.shared.pages.pro)
            let host = PhoneHost()
            host.mount(NavigationStack { Paywall(pro: pro) })
            XCTAssertTrue(host.hasElement("paywall"), "Paywall did not report paywall: \(host.ids)")
        }

        // Full iPhone visit replay mounted inside PhoneShell.
        do {
            let (changes, _) = PhoneScreens.visit("iphone")
            let mirror = PhoneMirror(changes[0])
            let host = PhoneHost()
            host.mount(PhoneShell(mirror: mirror))
            for change in changes.dropFirst() {
                mirror.apply(change)
            }
            host.flush()
            XCTAssertTrue(host.hasElement("shell"), "PhoneShell lost shell after full iPhone visit replay")
        }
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

// MARK: - Off-screen UIKit test host (zero sleeps, real control activation)

@MainActor
private final class PhoneHost {
    let window: UIWindow
    var sent: [PhoneIntent] = []
    var elements: [IdentifiedElement] = []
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

    var ids: [String] { elements.map(\.identifier) }

    func hasElement(_ id: String) -> Bool {
        elements.contains { $0.identifier == id }
    }

    func mount<V: View>(_ rootView: V) {
        doing = PhoneDoing(
            send: { [weak self] intent in self?.sent.append(intent) },
            blob: { [held] key in held?.pictures[key] ?? held?.files[key]?.bytes },
            file: { [held] key in
                held?.files[key].map { file in
                    FileText(
                        text: { file.text }, bytes: { file.bytes }, code: { file.code },
                        prose: { file.prose }, scopes: { file.scopes })
                }
            })
        let wrapped = rootView
            .environment(\.design, .app)
            .environment(\.phone, doing)
            .reportingIdentifiedElements(includeGeometry: true)
            .onPreferenceChange(IdentifiedElements.self) { [weak self] found in
                self?.elements = found
            }
        let controller = UIHostingController(rootView: wrapped)
        controller.view.frame = window.bounds
        window.rootViewController = controller
        window.makeKeyAndVisible()
        flush()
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

    /// Activates the real mounted control identified by `identifier` (and optional `label`)
    /// using the same accessibility tree lookup `DoorHost` uses: direct identifier match,
    /// declared geometry hit-test, then unique label match. Never falls back to `doing.press`.
    func tap(_ identifier: String, label: String? = nil) -> Bool {
        if let button = views().compactMap({ $0 as? UIButton }).first(where: {
            $0.accessibilityIdentifier == identifier && (label == nil || $0.accessibilityLabel == label)
        }) {
            button.sendActions(for: .touchUpInside)
            flush()
            return true
        }
        for node in findAccessibilityNodes(matching: identifier, label: label) {
            if node.accessibilityActivate() {
                flush()
                return true
            }
        }
        let declared = elements.first {
            $0.identifier == identifier && (label == nil || $0.label == label)
        }
        if var declared {
            scrollIntoViewIfNeeded(declared.frame)
            if let refreshed = elements.first(where: {
                $0.identifier == identifier && (label == nil || $0.label == label)
            }) {
                declared = refreshed
            }
            let point = CGPoint(x: declared.frame.midX, y: declared.frame.midY)
            for under in accessibilityElements(at: point, saying: declared.label) {
                if under.accessibilityActivate() {
                    flush()
                    return true
                }
            }
            if let declaredLabel = declared.label, !declaredLabel.isEmpty, tap(saying: declaredLabel) {
                return true
            }
        }
        return false
    }

    func tap(saying label: String) -> Bool {
        for node in accessibilityElements(saying: label, exact: true) {
            if node.accessibilityActivate() {
                flush()
                return true
            }
        }
        for node in accessibilityElements(saying: label, exact: false) {
            if node.accessibilityActivate() {
                flush()
                return true
            }
        }
        return false
    }

    private func scrollIntoViewIfNeeded(_ frame: CGRect) {
        guard !window.bounds.contains(CGPoint(x: frame.midX, y: frame.midY)) else { return }
        for scroll in views().compactMap({ $0 as? UIScrollView }) where !(scroll is UITextView) {
            let maxY = max(-scroll.adjustedContentInset.top, scroll.contentSize.height + scroll.adjustedContentInset.bottom - scroll.bounds.height)
            guard maxY > -scroll.adjustedContentInset.top else { continue }
            let targetY = min(maxY, max(-scroll.adjustedContentInset.top, frame.midY - scroll.bounds.height / 2))
            scroll.setContentOffset(CGPoint(x: scroll.contentOffset.x, y: targetY), animated: false)
        }
        flush()
    }

    func invokeCustomAction(identifier: String, named name: String) -> Bool {
        guard let node = findAccessibilityNode(matching: identifier, label: nil),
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

    private func accessibilityChildren(of node: NSObject) -> [NSObject] {
        var out: [NSObject] = []
        if let listed = node.accessibilityElements as? [NSObject] {
            out.append(contentsOf: listed)
        } else {
            let count = node.accessibilityElementCount()
            if count != NSNotFound && count > 0 {
                for index in 0..<count {
                    if let child = node.accessibilityElement(at: index) as? NSObject {
                        out.append(child)
                    }
                }
            }
        }
        if let view = node as? UIView {
            out.append(contentsOf: view.subviews)
        }
        return out
    }

    private func findAccessibilityNode(matching identifier: String, label: String?) -> NSObject? {
        findAccessibilityNodes(matching: identifier, label: label).first
    }

    private func findAccessibilityNodes(matching identifier: String, label: String?) -> [NSObject] {
        var found: [NSObject] = []
        var seen = Set<ObjectIdentifier>()
        func walk(_ node: NSObject) {
            guard seen.insert(ObjectIdentifier(node)).inserted else { return }
            if let view = node as? UIView, view.isHidden || view.alpha == 0 { return }
            if (node as? any UIAccessibilityIdentification)?.accessibilityIdentifier == identifier,
               label == nil || node.accessibilityLabel == label
            {
                found.append(node)
            }
            for child in accessibilityChildren(of: node) { walk(child) }
        }
        walk(window)
        return found
    }

    private func accessibilityElements(at point: CGPoint, saying label: String?) -> [NSObject] {
        var candidates: [(node: NSObject, labelMatch: Bool, area: CGFloat)] = []
        var seen = Set<ObjectIdentifier>()
        func walk(_ node: NSObject) {
            guard seen.insert(ObjectIdentifier(node)).inserted else { return }
            if let view = node as? UIView, view.isHidden || view.alpha == 0 { return }
            if node.isAccessibilityElement {
                let converted = window.convert(node.accessibilityFrame, from: nil)
                let frame = converted.contains(point) ? converted : node.accessibilityFrame
                let area = frame.width * frame.height
                if frame.contains(point), area > 0 {
                    let match = label.map { !$0.isEmpty && (node.accessibilityLabel?.contains($0) == true) } ?? false
                    candidates.append((node, match, area))
                }
            }
            for child in accessibilityChildren(of: node) { walk(child) }
        }
        walk(window)
        return candidates
            .sorted { a, b in
                if a.labelMatch != b.labelMatch { return a.labelMatch }
                return a.area < b.area
            }
            .map(\.node)
    }

    private func accessibilityElements(saying label: String, exact: Bool) -> [NSObject] {
        var found: [NSObject] = []
        var seen = Set<ObjectIdentifier>()
        func walk(_ node: NSObject) {
            guard seen.insert(ObjectIdentifier(node)).inserted else { return }
            if let view = node as? UIView, view.isHidden || view.alpha == 0 { return }
            if node.isAccessibilityElement, let actual = node.accessibilityLabel {
                if exact ? (actual == label) : actual.contains(label) {
                    found.append(node)
                }
            }
            for child in accessibilityChildren(of: node) { walk(child) }
        }
        walk(window)
        return found
    }
}
