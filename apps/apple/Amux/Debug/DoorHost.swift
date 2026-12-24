import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxFeatures
import AmuxMirror
import AmuxPhone
import AmuxShell
import AmuxValues
import Foundation
import Observation
import UIKit
import UserNotifications
import WebKit

/// What a driver reaches through the door: the running app itself (`PhoneHost`).
@MainActor
@Observable
final class DoorHost {
    static let shared = DoorHost()

    private init() {
        if let json = Self.said("amux-cloud-script"),
           let script = try? AmuxJSON.decoder.decode(CloudScript.self, from: Data(json.utf8)) {
            signIn.script = script
        }
    }

    /// The appearance the driver asked for, worn over whatever the app or
    /// the phone would choose; nothing until it asks.
    private(set) var appearance: AmuxDesign.Appearance?
    private(set) var typeSize: UIContentSizeCategory = .large
    private(set) var reduceMotion = false
    private(set) var reduceTransparency = false
    let store = ScriptedPhoneStore()
    let signIn = ScriptedSignIn()
    @ObservationIgnored private var pendingMismatchSubject: String?
    @ObservationIgnored private(set) weak var host: PhoneHost?
    @ObservationIgnored private weak var delegate: AppDelegate?
    @ObservationIgnored private var held: UIBackgroundTaskIdentifier = .invalid

    func adopt(_ delegate: AppDelegate) {
        self.delegate = delegate
        host = delegate.host
    }

    var phone: Phone? { host?.phone }
    var mirror: PhoneMirror? { host?.mirror }

    var worn: AmuxDesign.Appearance? {
        if let appearance { return appearance }
        switch mirror?.shared.pages.appearance?.wearing {
        case .light?: return .light
        case .dark?: return .dark
        case .system?, nil: return nil
        }
    }

    func launchOptions() -> PhoneHost.StartOptions {
        var options = PhoneHost.StartOptions()
        options.discoveryScope = Self.said(Door.discoveryScopeArgument) ?? ""
        options.lanBind = Self.said(Door.lanBindArgument)
        options.relayTcp = Self.said(Door.relayTCPArgument)
        options.relayQuic = Self.said(Door.relayQUICArgument)
        options.relayRoot = Self.said(Door.relayRootArgument)
        if let relay = Self.said(Door.relayArgument), !relay.isEmpty {
            options.cloud = relay
        }
        if let named = Self.said(Door.discoverOnlyArgument) {
            options.discoverOnly = Set(named.split(separator: ",").compactMap { HostId(String($0)) })
        }
        let scripted = ProcessInfo.processInfo.arguments.contains("-\(Door.scriptedCloudArgument)")
            || Self.said(Door.readyArgument) != nil
            || Self.said(Door.portArgument) != nil
        if scripted {
            let portFile = PhoneHost.defaultSupportDir.appending(path: "scripted-cloud-port")
            signIn.startProxy(portFile: portFile, fallbackRelayURL: Self.said(Door.relayArgument))
            if let proxyURL = signIn.proxyURL {
                options.cloud = proxyURL
            }
            options.store = store
            options.signInOverride = { [weak self] hint in
                guard let self else { return .cancelled }
                return await self.signIn.signIn(hint: hint) { mismatch in
                    self.pendingMismatchSubject = mismatch
                }
            }
        }
        return options
    }

    // MARK: - Requests

    func handle(_ request: DoorRequest) async -> DoorReply {
        switch request {
        case .cloud(let script):
            signIn.script = script
            return .ack
        case .store(let script):
            store.script = script
            return .ack
        case .calls:
            return .calls(cloud: signIn.calls, store: store.calls)
        case .accounts:
            return .accounts(accountsState())
        case .connect(let relay, let token, let user, _):
            return await connectAccount(user: user, relay: relay, token: token)
        case .addAccount(let user, let token):
            guard let relay = Self.said(Door.relayArgument) else {
                return .error("the launch named no relay to sign in to")
            }
            return await connectAccount(user: user, relay: relay, token: token)
        case .awaitReconciled(let seconds):
            return await until(seconds, "every machine to be read current") {
                self.mirror?.shared.pages.devicesAround.allCurrent == true
            }
        case .conversation(let agent):
            return reading(agent)
        case .signposts:
            return .signposts(Signposts.marks)
        case .condition:
            return .condition(DeviceCondition.now())
        case .measure(let seconds):
            return await measure(seconds)
        case .appearance(let appearance):
            await wear(appearance)
            return .ack
        case .dynamicType(let name):
            guard let size = UIContentSizeCategory(doorName: name) else {
                return .error("no type size named \(name)")
            }
            typeSize = size
            DoorWindow.wear(size)
            return .ack
        case .assist(let motion, let transparency):
            reduceMotion = motion
            reduceTransparency = transparency
            AmuxEnvironment.current.reducesMotionOverride = motion ? true : nil
            AmuxEnvironment.current.reducesTransparencyOverride = transparency ? true : nil
            return .ack
        case .geometry:
            return .ack
        case .screenshot:
            NotificationCenter.default.post(
                name: UIApplication.userDidTakeScreenshotNotification, object: nil)
            return .ack
        case .settle:
            await settle()
            return .ack
        case .query:
            return query()
        case .capture(let path):
            return await capture(to: path)
        case .tap(let identifier, let after):
            await still()
            await reveal(identifier)
            return await tap(identifier, after: after)
        case .choose(let label):
            await still()
            return choose(label)
        case .back:
            await still()
            return back()
        case .tapLink(let text):
            await still()
            guard let window = DoorWindow.current else { return .error("no window on screen") }
            guard VisibleTree.link(saying: text, in: window)?.accessibilityActivate() == true
            else { return .error("no link reads \(text)") }
            return .ack
        case .web(let script):
            return await web(script)
        case .perform(let identifier, let action):
            await still()
            return perform(action, on: identifier)
        case .type(let identifier, let text):
            await still()
            return type(text, into: identifier)
        case .clear(let identifier):
            await still()
            return clear(identifier)
        case .search(let text):
            await still()
            return search(text)
        case .scroll(let direction, let identifier):
            await still()
            return scroll(direction, holding: identifier)
        case .paste(let identifier, let text):
            await still()
            return paste(text, into: identifier)
        case .pair(let qr):
            return await pair(link: qr)
        case .localNetwork(let permission):
            guard let seen = Self.permission(permission) else {
                return .error("no local network permission named \(permission)")
            }
            guard case .ack = await until(30, "the account running", { self.phone != nil }),
                  let phone
            else { return .error("nothing is running") }
            // Detach live discovery callbacks AFTER `PhoneHost` finishes wiring
            // them up so an initial NWBrowser callback cannot race and overwrite
            // the simulated permission state.
            host?.discovery?.permissionChanged = nil
            phone.host(.localNetwork(seen))
            return .ack
        case .awaitAgent(let agent, let seconds):
            return await until(seconds, "\(agent) in the fleet") {
                self.findAgent(agent) != nil
            }
        case .shutdown:
            return .ack
        case .open(let screen, let subject):
            return open(screen, about: subject)
        case .attach(let agent, _, let name, let mime, let base64):
            guard let data = Data(base64Encoded: base64) else { return .error("not base64") }
            guard let host, let phone, let chatId = shownChatId(matching: agent) else {
                return .error("no agent named \(agent)")
            }
            let picked = host.platform.picked.bytes(data, name: name, mime: mime)
            phone.send(.act(.composer(chatId, .write(.attach(files: [picked], at: nil)))))
            return .ack
        case .holdBackground:
            return holdBackground()
        case .quietNotifications:
            let granted = (try? await UNUserNotificationCenter.current()
                .requestAuthorization(options: [.provisional, .alert, .sound, .badge])) ?? false
            host?.platform.refreshNotifications()
            return granted ? .ack : .error("iOS gave no provisional notification authorization")
        case .awaitBackground(let seconds):
            return await background(within: seconds)
        case .awaitSuspended(let seconds):
            guard held != .invalid else { return .error("nothing holds the app awake: holdBackground first") }
            let away = await background(within: seconds)
            guard case .ack = away else { return away }
            await host?.suspending()
            return .ack
        case .push(let path):
            return await push(from: path)
        case .bench(let action, let agent, let count, let seconds):
            return await bench(action, agent: agent, count: count, seconds: seconds)
        }
    }

    private func background(within seconds: Double) async -> DoorReply {
        await until(seconds, "the app in the background") {
            UIApplication.shared.applicationState == .background
                && self.host?.isForeground == false
        }
    }

    func findAgent(_ named: String) -> AgentRow? {
        mirror?.shared.agents.first { row in
            row.row.card.name == named
                || "\(row.row.card.agent)" == named
        }
    }

    var shownChat: (id: ChatId, mirror: ChatMirror)? {
        guard let mirror, let top = mirror.frame.stack.last?.page else { return nil }
        let chatId: ChatId? = switch top {
        case .chat(let id), .message(let id), .tool(let id, _): id
        default: nil
        }
        guard let chatId, let chat = mirror.chat(chatId) else { return nil }
        return (chatId, chat)
    }

    private func shownChatId(matching agent: String) -> ChatId? {
        if let shown = shownChat,
           let card = shown.mirror.parts.agent.card,
           card.name == agent || "\(card.agent)" == agent {
            return shown.id
        }
        guard let mirror else { return nil }
        for (id, chat) in mirror.shared.chats {
            if let card = chat.parts.agent.card,
               card.name == agent || "\(card.agent)" == agent {
                return id
            }
        }
        return nil
    }

    private func open(_ screen: String, about subject: String?) -> DoorReply {
        guard let phone, let mirror else { return .error("the app has not started") }
        switch screen {
        case "home":
            if let pairing = mirror.shared.pages.devices?.pairing, let act = pairing.putAway.ready {
                phone.send(.act(act))
            }
            if mirror.frame.tab != .agents { phone.send(.tab(.agents)) }
            phone.send(.tab(.agents))
        case "hosts":
            if let pairing = mirror.shared.pages.devices?.pairing, let act = pairing.putAway.ready {
                phone.send(.act(act))
            }
            if mirror.frame.tab != .devices { phone.send(.tab(.devices)) }
            phone.send(.tab(.devices))
        case "you", "settings":
            phone.send(.open(.settings))
        case "new-agent":
            phone.send(.open(.newAgent))
        case "paywall":
            phone.send(.open(.pro))
        case "conversation":
            guard let subject, let row = findAgent(subject), let act = row.menu.open.ready else {
                return .error("no agent named \(subject ?? "")")
            }
            phone.send(.act(act))
        default:
            return .error("the running app has no page named \(screen)")
        }
        return .ack
    }

    private func connectAccount(user: String, relay: String, token: String) async -> DoorReply {
        guard case .ack = await until(30, "the app started", { self.phone != nil }),
              let phone
        else { return .error("nothing to sign in with") }
        let email = user.contains("@") ? user : "\(user)@example.com"
        phone.host(.account(.signIn(.signedIn(SignedIn(
            service: relay,
            subject: user,
            email: email,
            sessionToken: token
        )))))
        _ = await until(15, "\(user) signed in") {
            guard let acct = self.mirror?.shared.pages.account?.account else { return false }
            return acct.email.caseInsensitiveCompare(email) == .orderedSame || acct.label == user
        }
        return .ack
    }

    private func pair(link: String) async -> DoorReply {
        guard case .ack = await until(30, "the account running", { self.host?.activeProfile != nil }),
              let phone, let profile = host?.activeProfile
        else { return .error("nothing is running") }
        phone.send(.act(.devices(profile, .pairByLink(link))))
        guard case .ack = await until(30, "the device's answer", {
            guard let stage = self.mirror?.shared.pages.devices?.pairing?.stage else { return false }
            switch stage {
            case .compare, .paired, .ended: return true
            default: return false
            }
        }) else {
            return .error("the device did not answer")
        }
        guard let pairing = mirror?.shared.pages.devices?.pairing else {
            return .error("the pairing sheet closed")
        }
        if case .compare(_, _, let yes, _) = pairing.stage {
            if let act = yes.ready { phone.send(.act(act)) }
            _ = await until(30, "the two pairing") {
                guard let stage = self.mirror?.shared.pages.devices?.pairing?.stage else { return false }
                switch stage {
                case .paired, .ended: return true
                default: return false
                }
            }
        }
        guard let done = mirror?.shared.pages.devices?.pairing,
              case .paired = done.stage
        else {
            return .error("the two did not pair: \(String(describing: mirror?.shared.pages.devices?.pairing?.stage))")
        }
        return .paired(host: done.name)
    }

    private func until(
        _ seconds: Double, _ what: String, _ check: @MainActor () -> Bool
    ) async -> DoorReply {
        let deadline = Date().addingTimeInterval(seconds)
        while !check() {
            guard Date() < deadline else { return .error("never saw \(what)") }
            try? await Task.sleep(for: .milliseconds(50))
        }
        return .ack
    }

    private func measure(_ seconds: Double) async -> DoorReply {
        let watch = FrameWatch()
        let cpu = CPUWatch()
        let idleTicks = Signposts.count(.idleTick)
        let commits = Signposts.count(.transcriptCommit)
        watch.start()
        try? await Task.sleep(for: .seconds(seconds))
        let hitch = watch.stop()
        return .measurement(Measurement(
            seconds: seconds, frames: watch.frames, hitchMsPerS: hitch,
            mainThreadCpuPercent: cpu.percent(), footprintMB: Footprint.megabytes(),
            idleTicks: Signposts.count(.idleTick) - idleTicks,
            transcriptCommits: Signposts.count(.transcriptCommit) - commits))
    }

    private func reading(_ agent: String) -> DoorReply {
        guard let chatId = shownChatId(matching: agent),
              let chat = mirror?.chat(chatId)
        else { return .error("no agent named \(agent)") }
        return .conversation(ConversationReading(
            agent: agent,
            frame: nil,
            rows: chat.rows,
            ask: chat.parts.asks?.card
        ))
    }

    private func holdBackground() -> DoorReply {
        let application = UIApplication.shared
        if held != .invalid { application.endBackgroundTask(held) }
        held = application.beginBackgroundTask(withName: "door push") { [weak self] in
            self?.release()
        }
        return held == .invalid ? .error("the system gave no background time") : .ack
    }

    private func release() {
        guard held != .invalid else { return }
        UIApplication.shared.endBackgroundTask(held)
        held = .invalid
    }

    private func push(from path: String) async -> DoorReply {
        defer { release() }
        guard let delegate else { return .error("the app has no delegate to hand a push to") }
        guard let data = FileManager.default.contents(atPath: path),
              let payload = try? JSONSerialization.jsonObject(with: data) as? [AnyHashable: Any]
        else { return .error("no push payload at \(path)") }
        let application = UIApplication.shared
        let reached = await until(10, "the app in the background") {
            application.applicationState == .background
        }
        guard case .ack = reached else { return reached }
        _ = await delegate.application(application, didReceiveRemoteNotification: payload)
        return .ack
    }

    private func accountsState() -> AccountsState {
        let accounts = mirror?.shared.pages.accounts?.accounts ?? []
        let selected = accounts.first(where: { $0.inFront })?.label
        return AccountsState(
            selected: selected,
            accounts: accounts.map { acct in
                AccountsState.Known(
                    id: acct.label,
                    email: acct.email,
                    signedIn: acct.standing != .noAccount && acct.standing != .signedOut,
                    entitlement: Self.named(acct.standing),
                    hosts: acct.seen.map { Int($0.devices) },
                    attention: acct.seen.map { Int($0.needYou) }
                )
            },
            dropped: 0
        )
    }

    private static func named(_ standing: Standing) -> String {
        switch standing {
        case .pro: "active"
        case .free, .noAccount, .signedOut, .connecting, .retrying, .signInAgain, .needsUpdate: "none"
        }
    }

    private static func permission(_ named: String) -> LocalNetwork? {
        switch named {
        case "granted": .allowed
        case "denied": .denied
        case "unknown": .unasked
        default: nil
        }
    }

    nonisolated static func said(_ name: String) -> String? {
        let arguments = ProcessInfo.processInfo.arguments
        guard let flag = arguments.firstIndex(of: "-\(name)"),
              arguments.index(after: flag) < arguments.endIndex
        else { return nil }
        return arguments[arguments.index(after: flag)]
    }

    static var linkAsLaunchAsks: URL? {
        said(Door.linkArgument).flatMap(URL.init(string:))
    }

    // MARK: - Reading and driving what is drawn

    func applyAppearance() {
        let style = worn?.uiInterfaceStyle ?? .unspecified
        for scene in UIApplication.shared.connectedScenes.compactMap({ $0 as? UIWindowScene }) {
            for window in scene.windows {
                window.overrideUserInterfaceStyle = style
            }
        }
    }

    private func wear(_ appearance: AmuxDesign.Appearance) async {
        self.appearance = appearance
        applyAppearance()
        for _ in 0..<2 { await DoorFrames.next() }
    }

    private func settle() async {
        await still()
        guard let window = DoorWindow.current else { return }
        _ = await steady(window)
    }

    private func still() async {
        for _ in 0..<2 { await DoorFrames.next() }
        let started = Date()
        while DoorWindow.animating, Date().timeIntervalSince(started) < 2 {
            await DoorFrames.next()
        }
        for _ in 0..<2 { await DoorFrames.next() }
    }

    private func frame(of node: NSObject, in window: UIWindow) -> CGRect {
        if let view = node as? UIView {
            return view.convert(view.bounds, to: window)
        }
        return window.convert(node.accessibilityFrame, from: nil)
    }

    private func currentScreenName() -> String {
        guard let mirror else { return "none" }
        if mirror.shared.pages.devices?.pairing != nil { return "pair" }
        if let sheet = mirror.frame.sheet {
            switch sheet.kind {
            case .newAgent: return "new-agent"
            case .settings, .accounts: return "you"
            }
        }
        if let top = mirror.frame.stack.last?.page {
            switch top {
            case .chat, .message: return "conversation"
            case .tool(_, let tool):
                switch tool {
                case .card: return "conversation"
                case .review: return "review"
                case .files, .folder: return "folder"
                case .file: return "file"
                case .terminal: return "terminal"
                case .page: return "browser"
                }
            case .deviceFiles: return "folder"
            case .settled: return "settled"
            case .settings: return "you"
            case .usage, .usageAccount: return "usage"
            case .newAgent: return "new-agent"
            case .pro: return "paywall"
            }
        }
        switch mirror.frame.tab {
        case .agents: return "agents"
        case .devices: return "hosts"
        }
    }

    private func query() -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        let windows = [window] + DoorWindow.others
        let elements = windows.flatMap(VisibleTree.elements(of:)) + windows.flatMap(TabSource.tabs(in:))
        return .state(VisibleState(
            screen: currentScreenName(),
            typeSize: typeSize.doorName,
            voiceOver: UIAccessibility.isVoiceOverRunning,
            elements: elements,
            reconciled: mirror?.shared.pages.fleet != nil,
            unconfirmed: 0))
    }

    private func capture(to path: String) async -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        guard let (image, data) = await steady(window) else {
            return .error("capture failed: the window would not draw")
        }
        return DoorCapture.write(image, data, to: path)
    }

    private func steady(_ window: UIWindow) async -> (UIImage, Data)? {
        var previous: Data?
        var last: (UIImage, Data)?
        for _ in 0..<30 {
            guard let image = DoorCapture.render(of: window), let data = image.pngData()
            else { return last }
            last = (image, data)
            if data == previous { return last }
            previous = data
            await DoorFrames.next()
        }
        return last
    }

    private func reveal(_ identifier: String) async {
        guard let window = DoorWindow.current, let node = element(named: identifier, in: window) else { return }
        let rect = frame(of: node, in: window)
        let middle = CGPoint(x: rect.midX, y: rect.midY)
        guard let list = VisibleTree.scroller(holding: middle, in: window) else { return }
        let clear = list.bounds.inset(by: list.adjustedContentInset)
        let wanted = list.convert(rect, from: window)
        guard !clear.contains(wanted) else { return }
        let inset = list.adjustedContentInset
        func moved(_ at: CGFloat, low: CGFloat, high: CGFloat, from: CGFloat, to: CGFloat,
                   least: CGFloat, most: CGFloat) -> CGFloat {
            var at = at
            if high > to { at += high - to } else if low < from { at -= from - low }
            return min(max(at, least), most)
        }
        let offset = CGPoint(
            x: moved(list.contentOffset.x, low: wanted.minX, high: wanted.maxX, from: clear.minX, to: clear.maxX,
                     least: -inset.left, most: max(-inset.left, list.contentSize.width + inset.right - list.bounds.width)),
            y: moved(list.contentOffset.y, low: wanted.minY, high: wanted.maxY, from: clear.minY, to: clear.maxY,
                     least: -inset.top, most: max(-inset.top, list.contentSize.height + inset.bottom - list.bounds.height)))
        list.setContentOffset(offset, animated: false)
        for _ in 0..<3 { await DoorFrames.next() }
    }

    private func tap(_ identifier: String, after: Double? = nil) async -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        let target = element(named: identifier, in: window)
        let barItem = barButtonItem(named: identifier, in: window)
        guard target != nil || barItem != nil else {
            return .error("no element named \(identifier)")
        }
        if let after { try? await Task.sleep(for: .seconds(after)) }
        if let barItem, barItem.menu != nil, barItem.isEnabled, presentMenu(of: barItem) { return .ack }
        if target?.accessibilityActivate() == true { return .ack }
        if let barItem, activateBarItem(barItem) { return .ack }
        if let view = target as? UIView, activateView(view, in: window) { return .ack }
        if let target {
            let rect = frame(of: target, in: window)
            let mid = CGPoint(x: rect.midX, y: rect.midY)
            if let under = VisibleTree.element(at: mid, in: window, saying: target.accessibilityLabel),
               under.accessibilityActivate() {
                return .ack
            }
            if let hit = window.hitTest(mid, with: nil), activateView(hit, in: window) {
                return .ack
            }
            let hitDesc = window.hitTest(mid, with: nil).map { view in
                sequence(first: view, next: \.superview).prefix(6)
                    .map { String(describing: Swift.type(of: $0)) }.joined(separator: " in ")
            }
            return .error("\(identifier) did not activate (aimed at \(Int(mid.x)),\(Int(mid.y)), which reaches \(hitDesc ?? "nothing"))")
        }
        return .error("\(identifier) did not activate")
    }

    /// Opens a bar button's menu as a finger on it does. Activating the
    /// button's view reports success without presenting the menu, so the
    /// menu is presented through the context-menu interaction the bar
    /// gives the button.
    private func presentMenu(of item: UIBarButtonItem) -> Bool {
        let selector = NSSelectorFromString("_presentMenuAtLocation:")
        guard let menu = MenuSource.interaction(of: item), let owner = menu.view, menu.responds(to: selector) else {
            return false
        }
        typealias Present = @convention(c) (AnyObject, Selector, CGPoint) -> Void
        let present = unsafeBitCast(menu.method(for: selector), to: Present.self)
        present(menu, selector, CGPoint(x: owner.bounds.midX, y: owner.bounds.midY))
        return true
    }

    private func activateBarItem(_ item: UIBarButtonItem) -> Bool {
        guard item.isEnabled else { return false }
        if let custom = item.customView {
            if custom.accessibilityActivate() { return true }
            if let button = custom as? UIButton {
                if button.showsMenuAsPrimaryAction, button.menu != nil {
                    button.performPrimaryAction()
                    return true
                }
                button.sendActions(for: .touchUpInside)
                return true
            }
        }
        if item.menu != nil {
            if let view = item.value(forKey: "view") as? UIControl {
                view.performPrimaryAction()
                return true
            }
            return true
        }
        if let action = item.primaryAction {
            MenuSource.run(action, from: item)
            return true
        }
        if let target = item.target, let sel = item.action {
            _ = target.perform(sel, with: item)
            return true
        }
        return false
    }

    private func activateView(_ view: UIView, in window: UIWindow) -> Bool {
        if let control = sequence(first: view, next: \.superview).lazy
            .compactMap({ $0 as? UIControl }).first {
            guard control.isEnabled else { return false }
            if let sw = control as? UISwitch {
                sw.setOn(!sw.isOn, animated: true)
                sw.sendActions(for: .valueChanged)
                return true
            }
            if let seg = control as? UISegmentedControl {
                seg.sendActions(for: .valueChanged)
                return true
            }
            if let button = control as? UIButton, button.showsMenuAsPrimaryAction, button.menu != nil {
                button.performPrimaryAction()
                return true
            }
            control.sendActions(for: .touchUpInside)
            return true
        }
        if let cell = sequence(first: view, next: \.superview).lazy
            .compactMap({ $0 as? UICollectionViewCell }).first,
           let parent = cell.superview,
           let collection = sequence(first: parent, next: \.superview).lazy
            .compactMap({ $0 as? UICollectionView }).first,
           let indexPath = collection.indexPath(for: cell) {
            collection.delegate?.collectionView?(collection, didSelectItemAt: indexPath)
            return true
        }
        return false
    }

    private func barButtonItem(named identifier: String, in window: UIWindow) -> UIBarButtonItem? {
        var queue: [UIView] = [window] + DoorWindow.others
        while let view = queue.popLast() {
            if view.isHidden || view.alpha == 0 { continue }
            if let navBar = view as? UINavigationBar, let top = navBar.topItem {
                let items = (top.leftBarButtonItems ?? []) + (top.rightBarButtonItems ?? [])
                    + (top.leadingItemGroups + top.centerItemGroups + top.trailingItemGroups)
                        .flatMap(\.barButtonItems)
                if let found = items.first(where: {
                    $0.accessibilityIdentifier == identifier
                        || $0.customView?.accessibilityIdentifier == identifier
                }) {
                    return found
                }
            }
            queue.append(contentsOf: view.subviews)
        }
        return nil
    }

    private func web(_ script: String) async -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        var queue: [UIView] = [window]
        var found: WKWebView?
        while let view = queue.popLast() {
            if let web = view as? WKWebView, web.window != nil { found = web; break }
            queue.append(contentsOf: view.subviews)
        }
        guard let web = found else { return .error("no page on screen") }
        do {
            let value = try await web.callAsyncJavaScript(
                "return JSON.stringify(\(script));", arguments: [:], in: nil, contentWorld: .page)
            return .web(value: value as? String ?? "null", url: web.url?.absoluteString ?? "")
        } catch {
            return .error("the page's script failed: \(error.localizedDescription)")
        }
    }

    private func back() -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        if let button = VisibleTree.find("BackButton", in: window),
           let control = sequence(first: button as? UIView, next: { $0?.superview }).lazy
            .compactMap({ $0 as? UIControl }).first {
            control.sendActions(for: .touchUpInside)
            return .ack
        }
        // On a phone the bar does not always report its back button (the
        // simulator does); a person's swipe back needs no button either.
        guard let stack = Self.deepestStack(from: window.rootViewController) else {
            return .error("no back button on screen and no page pushed")
        }
        stack.popViewController(animated: true)
        return .ack
    }

    private static func deepestStack(from controller: UIViewController?) -> UINavigationController? {
        guard let controller else { return nil }
        if let presented = controller.presentedViewController, let found = deepestStack(from: presented) {
            return found
        }
        let children: [UIViewController] = switch controller {
        case let tabs as UITabBarController: [tabs.selectedViewController].compactMap { $0 }
        case let stack as UINavigationController: [stack.topViewController].compactMap { $0 }
        default: controller.children
        }
        for child in children.reversed() {
            if let found = deepestStack(from: child) { return found }
        }
        if let stack = controller as? UINavigationController, stack.viewControllers.count > 1 {
            return stack
        }
        return nil
    }

    private func choose(_ label: String) -> DoorReply {
        let windows = [DoorWindow.current].compactMap { $0 } + DoorWindow.others
        for window in windows {
            guard let dialog = DialogSource.shown(in: window) else { continue }
            if DialogSource.press(label, in: dialog) {
                if label == "Cancel", pendingMismatchSubject != nil {
                    pendingMismatchSubject = nil
                }
                return .ack
            }
            return .error("the dialog on screen offers no \(label)")
        }
        for window in windows where TabSource.press(label, in: window) {
            return .ack
        }
        for window in windows {
            guard let (sender, action) = MenuSource.item(label, in: window) else { continue }
            MenuSource.run(action, from: sender)
            return .ack
        }
        return .error("no dialog, tab or menu offers \(label)")
    }

    private func perform(_ action: String, on identifier: String) -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        var candidates = [element(named: identifier, in: window)].compactMap { $0 }
        if let first = candidates.first {
            let rect = frame(of: first, in: window)
            if let under = VisibleTree.element(
                at: CGPoint(x: rect.midX, y: rect.midY), in: window,
                saying: first.accessibilityLabel) {
                candidates.append(under)
            }
        }
        for candidate in candidates {
            guard let custom = candidate.accessibilityCustomActions?
                .first(where: { $0.name == action }) else { continue }
            if let handler = custom.actionHandler {
                if handler(custom) { return .ack }
            } else if let target = custom.target as? NSObject {
                _ = target.perform(custom.selector, with: custom)
                return .ack
            }
        }
        return .error("\(identifier) offers no action named \(action)")
    }

    private func type(_ text: String, into identifier: String) -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        guard let element = element(named: identifier, in: window) else {
            return .error("no element named \(identifier)")
        }
        if let input = writable(named: identifier, in: window) {
            if !input.isFirstResponder { _ = input.becomeFirstResponder() }
            input.insertText(text)
            return .ack
        }
        guard let input = element as? UIKeyInput else {
            return .error("\(identifier) does not take text")
        }
        input.insertText(text)
        return .ack
    }

    private func scroll(_ direction: String, holding identifier: String?) -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        let found: UIScrollView?
        if let identifier {
            guard let node = element(named: identifier, in: window) else {
                return .error("no element named \(identifier)")
            }
            let rect = frame(of: node, in: window)
            found = VisibleTree.list(holding: CGPoint(x: rect.midX, y: rect.midY), in: window)
        } else {
            found = VisibleTree.list(in: window)
        }
        guard let list = found else { return .error("nothing scrolls there") }
        let inset = list.adjustedContentInset
        let top = -inset.top
        let bottom = max(top, list.contentSize.height + inset.bottom - list.bounds.height)
        let page = list.bounds.height * 0.8
        let y: CGFloat
        switch direction {
        case "up": y = max(top, list.contentOffset.y - page)
        case "down": y = min(bottom, list.contentOffset.y + page)
        case "top": y = top
        case "bottom": y = bottom
        default: return .error("scroll goes up, down, top or bottom, not \(direction)")
        }
        if y < list.contentOffset.y, let shown = shownChat {
            phone?.send(.act(.feed(shown.id, .reading(newest: false, at: nil))))
        }
        list.setContentOffset(CGPoint(x: list.contentOffset.x, y: y), animated: true)
        return .ack
    }

    private func clear(_ identifier: String) -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        guard element(named: identifier, in: window) != nil else {
            return .error("no element named \(identifier)")
        }
        guard let input = writable(named: identifier, in: window) as? (any UITextInput & UIResponder)
        else { return .error("\(identifier) does not take text") }
        if !input.isFirstResponder { _ = input.becomeFirstResponder() }
        if input.hasText {
            guard let all = input.textRange(
                from: input.beginningOfDocument, to: input.endOfDocument)
            else { return .error("\(identifier) could not select its text") }
            input.selectedTextRange = all
            input.deleteBackward()
        }
        guard !input.hasText else { return .error("\(identifier) would not empty") }
        return .ack
    }

    private func search(_ text: String) -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        guard let field = DoorWindow.searchField(in: window) else {
            return .error("no search field on screen")
        }
        if !field.isFirstResponder { _ = field.becomeFirstResponder() }
        if field.hasText,
           let all = field.textRange(from: field.beginningOfDocument, to: field.endOfDocument) {
            field.selectedTextRange = all
            field.deleteBackward()
        }
        if !text.isEmpty { field.insertText(text) }
        return .ack
    }

    private func paste(_ text: String, into identifier: String) -> DoorReply {
        guard let window = DoorWindow.current else { return .error("no window on screen") }
        guard element(named: identifier, in: window) != nil else {
            return .error("no element named \(identifier)")
        }
        guard let input = writable(named: identifier, in: window) else {
            return .error("\(identifier) does not take a paste")
        }
        if !input.isFirstResponder { _ = input.becomeFirstResponder() }
        UIPasteboard.general.string = text
        input.paste(nil)
        return .ack
    }

    private func writable(
        named identifier: String, in window: UIWindow
    ) -> (any UIKeyInput & UIResponder)? {
        if let view = element(named: identifier, in: window) as? UIView,
           let input = DoorWindow.textInput(in: view) {
            return input
        }
        if let focused = DoorWindow.focused(in: window) { return focused }
        let inputs = DoorWindow.allTextViews(in: window)
        if inputs.count == 1, let sole = inputs.first as? (any UIKeyInput & UIResponder) {
            return sole
        }
        return nil
    }

    private func element(named identifier: String, in window: UIWindow) -> NSObject? {
        if let found = VisibleTree.find(identifier, in: window) { return found }
        for other in DoorWindow.others {
            if let found = VisibleTree.find(identifier, in: other) { return found }
        }
        return nil
    }
}

private extension UUID {
    init?(bytes: Data) {
        guard bytes.count == 16 else { return nil }
        let b = [UInt8](bytes)
        self.init(uuid: (b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]))
    }
}
