import AmuxAppCore
import AmuxDesign
@testable import AmuxMirror
import AmuxPhoneScreens
import AmuxValues
import UIKit
import XCTest

@testable import AmuxFeatures
@testable import AmuxShell

/// The frame around the drawn pages: the tabs, the stack and the sheets go
/// where the core says, and what a person does to them, or writes in a
/// system's field, reaches it. The pages stand in as empty scroll views; what
/// is on them is tested where it is drawn.
@MainActor
final class PhoneShellTests: XCTestCase {
    func testTheTabsAndNewAgentAskTheCore() throws {
        let mirror = PhoneScreens.phone("fleet.busy")
        XCTAssertEqual(mirror.frame.tab, .agents)
        let host = PhoneHost(mirror)
        let newAgent = try XCTUnwrap(mirror.frame.offers.newAgent.intent)
        let button = try XCTUnwrap(
            host.views().compactMap { $0 as? AmuxButton }.first { $0.accessibilityLabel == String(localized: "New Agent") })
        button.sendActions(for: .touchUpInside)
        XCTAssertEqual(host.sent, [newAgent])

        host.sent = []
        let tabs = try host.tabs()
        let devices = try XCTUnwrap(tabs.viewControllers?.last)
        XCTAssertEqual(tabs.delegate?.tabBarController?(tabs, shouldSelect: devices), true)
        XCTAssertEqual(host.sent, [mirror.frame.tabs.first { $0.tab == .devices }?.select.intent ?? .tab(.devices)])
    }

    /// Mounted before there is a core, as at launch, the tabs get their pages
    /// once there is one.
    func testTheTabsAreDrawnOnceThereIsACore() throws {
        let mirror = PhoneMirror.starting()
        let host = PhoneHost(mirror, drawn: false)
        let roots = { try host.tabs().viewControllers?.map { ($0 as? UINavigationController)?.viewControllers.first } }
        XCTAssertFalse(try XCTUnwrap(roots()).contains { $0 is DrawnPageScreen })
        host.draws = true
        mirror.adopt(PhoneScreens.visit("iphone").changes[0])
        host.flush()
        XCTAssertTrue(try XCTUnwrap(roots()).allSatisfy { $0 is DrawnPageScreen })
    }

    func testTheStackFollowsTheCoreAndSaysWhenThePersonGoesBack() throws {
        let mirror = PhoneScreens.phone("fleet.busy")
        let host = PhoneHost(mirror)
        let stack = try XCTUnwrap(host.shell.children.first as? UINavigationController)
        XCTAssertEqual(stack.viewControllers.count, 1)
        // Over the tabs its bar is only there to be there: touches are the
        // tab's own bar's.
        XCTAssertFalse(stack.isNavigationBarHidden)
        XCTAssertNil(stack.navigationBar.hitTest(CGPoint(x: 38, y: 20), with: nil))

        let chat = try firstChat(in: PhoneScreens.phone("chat.conversation")).0
        mirror.frame.set(\.stack, [StackPage(id: 7, page: .chat(chat))])
        host.flush()
        XCTAssertEqual(host.drew.last, .page(.chat(chat)))
        XCTAssertTrue(stack.topViewController is DrawnPageScreen)
        XCTAssertFalse(stack.isNavigationBarHidden)

        host.sent = []
        stack.popViewController(animated: false)
        host.flush()
        XCTAssertEqual(host.sent, [.leave(7)])

        // One the core closes goes by itself, and that is not said back.
        mirror.frame.set(\.stack, [StackPage(id: 8, page: .settled)])
        host.flush()
        host.sent = []
        mirror.frame.set(\.stack, [])
        host.flush()
        XCTAssertEqual(stack.viewControllers.count, 1)
        XCTAssertEqual(host.sent, [])
    }

    func testADevicesPageSlidesOverTheListAndGoesWithIt() throws {
        let mirror = PhoneScreens.phone("host.page")
        let host = PhoneHost(mirror)
        let list = try XCTUnwrap(host.tabs().viewControllers?.last as? UINavigationController)
        host.wait { list.viewControllers.count == 2 && list.transitionCoordinator == nil }
        XCTAssertEqual(list.viewControllers.count, 2)
        var devices = try XCTUnwrap(mirror.shared.pages.devices)
        devices.open = nil
        mirror.shared.pages.set(\.devices, devices)
        host.wait { list.viewControllers.count == 1 && list.transitionCoordinator == nil }
        XCTAssertEqual(list.viewControllers.count, 1)
    }

    func testASheetComesUpAndPullingItDownSaysSo() throws {
        let mirror = PhoneScreens.phone("fleet.busy")
        let host = PhoneHost(mirror)
        let up = { host.shell.children.first?.presentedViewController }
        host.sheet = DrawnSheetNow(id: 3, shuts: .leave(3), tall: false)
        host.shell.setNeedsUpdateProperties()
        host.wait { up() != nil }
        let sheet = try XCTUnwrap(up())
        XCTAssertEqual(host.drew.last, .sheet(3))
        XCTAssertFalse(sheet.isModalInPresentation)

        host.sent = []
        let around = try XCTUnwrap(sheet.presentationController)
        around.delegate?.presentationControllerDidDismiss?(around)
        XCTAssertEqual(host.sent, [.leave(3)])
    }

    /// One that only what is on it answers does not go by a pull.
    func testASheetThatWantsAnAnswerStays() throws {
        let host = PhoneHost(PhoneScreens.phone("fleet.busy"))
        host.sheet = DrawnSheetNow(id: 4, shuts: nil, tall: true)
        host.shell.setNeedsUpdateProperties()
        host.wait { host.shell.children.first?.presentedViewController != nil }
        XCTAssertEqual(host.shell.children.first?.presentedViewController?.isModalInPresentation, true)
    }

    // MARK: - A chat

    func testWhatIsWrittenInTheMessageFieldReachesTheCore() throws {
        let mirror = PhoneScreens.phone("chat.conversation")
        let (chatId, chat) = try firstChat(in: mirror)
        let host = PhoneHost(mirror)
        let screen = try XCTUnwrap(host.screen)
        screen.writes(in: [
            DrawnPageField(
                number: 1, field: .message(chatId), given: try XCTUnwrap(chat.composerStatic.field), hint: "Message",
                called: "Message", secret: false, hidesKeys: false, numeric: false)
        ])
        host.flush()
        let words = try XCTUnwrap(host.views().compactMap { $0 as? UITextView }.first)
        words.insertText("Ship it")
        XCTAssertTrue(
            host.sent.contains { if case .act(.composer(chatId, .write(.typed))) = $0 { true } else { false } },
            "\(host.sent)")
    }

    /// The attach cards come and go above the message box: at no moment do
    /// they reach over it.
    func testAttachCardsStandAboveTheMessageBox() throws {
        let stood = CGRect(x: 10, y: 700, width: 370, height: 48)
        var picked: [AttachChoice] = []
        let window = PhoneHost.window()
        let screen = UIViewController()
        window.rootViewController = screen
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        func seen(_ view: UIView) -> CGRect {
            let layer = view.layer.presentation() ?? view.layer
            return layer.convert(layer.bounds, to: window.layer.presentation() ?? window.layer)
        }
        func all(_ view: UIView) -> [UIView] { [view] + view.subviews.flatMap(all) }
        func cards() -> UIView? { all(window).first { $0 is AttachCards }?.subviews.last }
        func watch(until holds: () -> Bool) {
            let end = Date(timeIntervalSinceNow: 2)
            while !holds(), Date() < end {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
                if let cards = cards() { XCTAssertLessThanOrEqual(seen(cards).maxY, stood.minY) }
            }
            XCTAssertTrue(holds())
        }
        func show() -> AttachCards {
            let shown = AttachCards.show(over: screen.view, above: { stood }) { picked.append($0) }
            watch { cards().map { $0.layer.animationKeys() == nil } ?? false }
            return shown
        }

        for choice in [AttachChoice.photo, .file] {
            picked = []
            let tile = all(show()).first { $0.accessibilityLabel == (choice == .photo ? "Photo" : "File") }
            try XCTUnwrap(tile as? UIControl).sendActions(for: .touchUpInside)
            watch { !picked.isEmpty }
            XCTAssertEqual(picked, [choice])
            XCTAssertNil(cards(), "what is picked from comes up once the cards are gone")
        }

        // A touch beside them only puts them away.
        picked = []
        let beside = show().hitTest(CGPoint(x: stood.midX, y: stood.midY), with: nil) as? UIControl
        try XCTUnwrap(beside).sendActions(for: .touchDown)
        watch { cards() == nil }
        XCTAssertEqual(picked, [])
    }

    /// A swipe on the open card moves the card, and does not go back too.
    func testNoSwipeGoesBackWhileTheOverviewIsOpen() throws {
        let mirror = PhoneScreens.phone("chat.overview")
        let (_, chat) = try firstChat(in: mirror)
        var card = try XCTUnwrap(chat.parts.card)
        XCTAssertTrue(card.open)
        let host = PhoneHost(mirror)
        let around = try XCTUnwrap(host.screen?.navigationController)
        let swipes = [around.interactivePopGestureRecognizer, around.interactiveContentPopGestureRecognizer]
        XCTAssertEqual(swipes.map { $0?.isEnabled }, [false, false])

        card.open = false
        chat.set(.card(card))
        host.flush()
        XCTAssertEqual(swipes.map { $0?.isEnabled }, [true, true])
    }

    private func firstChat(in mirror: PhoneMirror) throws -> (ChatId, ChatMirror) {
        let chat = try XCTUnwrap(mirror.shared.chats.first)
        return (chat.key, chat.value)
    }
}

/// The shell in a window, over a core that only listens.
@MainActor
private final class PhoneHost {
    let shell: PhoneShellController
    let window = PhoneHost.window()
    var sent: [PhoneIntent] {
        get { core.sent }
        set { core.sent = newValue }
    }
    var sheet: DrawnSheetNow? {
        get { core.sheet }
        set { core.sheet = newValue }
    }
    var draws: Bool {
        get { core.draws }
        set { core.draws = newValue }
    }
    /// The places it was asked to draw, in order.
    var drew: [PhonePlace] { core.drew }
    /// The drawn page on top of the stack.
    var screen: DrawnPageScreen? { (shell.children.first as? UINavigationController)?.topViewController as? DrawnPageScreen }

    private final class Core {
        var sent: [PhoneIntent] = []
        var sheet: DrawnSheetNow?
        var draws = true
        var drew: [PhonePlace] = []
    }
    private let core: Core

    init(_ mirror: PhoneMirror, drawn: Bool = true) {
        let core = Core()
        core.draws = drawn
        self.core = core
        shell = PhoneShellController(mirror: mirror, phone: PhoneDoing(
            send: { core.sent.append($0) },
            drawnPage: { place, _ in
                guard core.draws else { return nil }
                core.drew.append(place)
                return Self.page()
            },
            drawnSheet: { core.sheet }))
        window.rootViewController = shell
        window.makeKeyAndVisible()
        flush()
    }

    deinit {
        let window = window
        MainActor.assumeIsolated {
            window.isHidden = true
            window.rootViewController = nil
        }
    }

    static func window() -> UIWindow {
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        let window = scene.map(UIWindow.init(windowScene:)) ?? UIWindow()
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        return window
    }

    private static func page() -> DrawnPage {
        let view = UIScrollView()
        let place = UIView(frame: CGRect(x: 0, y: 700, width: 390, height: 60))
        let edge = UIView(frame: CGRect(x: 0, y: 600, width: 390, height: 60))
        view.addSubview(edge)
        view.addSubview(place)
        return DrawnPage(
            view: view, froze: { _ in }, onScreen: { _ in }, fieldPlace: { _ in place }, fieldGone: { _ in },
            overviewPlace: { edge }, messageBox: { nil }, attachClosed: {}, barTried: { _ in }, underBar: { _ in },
            hosts: { nil }, webStands: { _ in }, attached: { _ in }, pinched: nil, fieldTall: { _, _ in }, fieldHasKeyboard: { _, _ in })
    }

    func tabs() throws -> UITabBarController {
        let stack = try XCTUnwrap(shell.children.first as? UINavigationController)
        return try XCTUnwrap(stack.viewControllers.first as? UITabBarController)
    }

    func views() -> [UIView] {
        func all(_ view: UIView) -> [UIView] { [view] + view.subviews.flatMap(all) }
        return all(window)
    }

    /// Runs the app until this holds, or for two seconds.
    func wait(until holds: () -> Bool) {
        let end = Date(timeIntervalSinceNow: 2)
        flush()
        while !holds(), Date() < end { flush() }
    }

    func flush() {
        window.layoutIfNeeded()
        CATransaction.flush()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        window.layoutIfNeeded()
    }
}
