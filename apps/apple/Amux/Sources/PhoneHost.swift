import AmuxAppCore
import AmuxBridge
import AmuxCore
import AmuxFeatures
import AmuxMirror
import AmuxPhone
import AmuxPush
import AmuxValues
import Foundation
import MetricKit
import Observation
import UIKit
import UserNotifications
import os

/// The iPhone app for the life of the process: its Rust core (`Phone`) started
/// over the embedded installation, and everything only iOS knows told to it
/// as it happens.
@MainActor
@Observable
final class PhoneHost {
    enum Phase {
        case starting
        case failed(String)
        case running(Phone)
    }

    private(set) var phase: Phase = .starting
    private(set) var failedMessage: String?
    /// The sheet the core's toolkit has something to be in. It can come from
    /// any page, so it is asked for with every change and followed as itself.
    private var drawnSheet: DrawnSheetNow?
    /// File currently presented in the full-screen attachment preview viewer.
    var previewURL: URL?

    @ObservationIgnored let mirror: PhoneMirror = .starting()
    @ObservationIgnored let platform: PhonePlatformImpl
    @ObservationIgnored let discovery: LocalDiscovery?
    @ObservationIgnored private let network = SystemNetworkWatch()
    @ObservationIgnored private let lifecycleQueue = DispatchQueue(label: "amux-lifecycle")
    @ObservationIgnored private var crashes: PhoneCrashes?
    @ObservationIgnored private var closed = false
    @ObservationIgnored private var foreground = false
    @ObservationIgnored private var pendingLifecycle: Lifecycle?
    @ObservationIgnored private var startGroup: DispatchGroup?
    @ObservationIgnored private var hadReport = false
    @ObservationIgnored private var markedStoreRead = false
    @ObservationIgnored private var markedReconciled = false
    var isForeground: Bool { foreground }
    @ObservationIgnored private var waitingLink: URL?
    @ObservationIgnored private var waitingPush: PushPayload.Subject?
    @ObservationIgnored private let supportDir: URL
    @ObservationIgnored private let startOptions: StartOptions

    private static let log = Logger(subsystem: "sh.amux.app", category: "host")
    nonisolated static let productionCloud = "https://amux.sh"

    struct StartOptions {
        var discoveryScope: String = ""
        var lan: Bool = true
        var lanBind: String? = nil
        var relayTcp: String? = nil
        var relayQuic: String? = nil
        var relayRoot: String? = nil
        var cloud: String = PhoneHost.productionCloud
        var discoverOnly: Set<HostId>? = nil
        var usesDiscovery: Bool = true
        var store: (any PhoneStoreClient)? = nil
        var signInOverride: (@MainActor (String?) async -> SignInWent)? = nil
    }

    init(supportDir: URL = PhoneHost.defaultSupportDir, options: StartOptions = StartOptions()) {
        self.supportDir = supportDir
        self.startOptions = options
        let box = PhoneBox()
        let discovery = options.usesDiscovery ? LocalDiscovery(only: options.discoverOnly) { found in
            box.phone?.discovered(found)
        } : nil
        self.discovery = discovery
        self.discoveryBox = box
        self.platform = PhonePlatformImpl(
            kept: supportDir.appending(path: "Kept", directoryHint: .isDirectory),
            cloud: options.cloud,
            discovery: discovery,
            store: options.store ?? AppStoreFront()
        )
        self.platform.signInOverride = options.signInOverride
        self.platform.onPreview = { [weak self] url in self?.previewURL = url }
        start()
    }

    @ObservationIgnored private let discoveryBox: PhoneBox

    var phone: Phone? {
        if case .running(let phone) = phase { phone } else { nil }
    }

    /// What the shell and screens tell the core through. Captures `self` weakly
    /// so `PhoneShell` can mount while `phoneStart` runs without rebuilding
    /// when `phase` transitions from `.starting` to `.running`.
    @ObservationIgnored lazy var doing: PhoneDoing = PhoneDoing(
        send: { [weak self] in self?.phone?.send($0) },
        host: { [weak self] in self?.phone?.host($0) },
        blob: { [weak self] in self?.phone?.blob($0) },
        file: { [weak self] key in self?.phone?.file(key).map(FileText.init) },
        picture: { [weak self] source in self?.platform.picture(source) },
        picked: platform.picked,
        copy: { UIPasteboard.general.string = $0 },
        beginReport: { [weak self] in self?.beginReport() },
        drawnPage: { [weak self] page, screen in
            PhoneHost.drawsPages ? self?.phone?.drawnPage(page, screen) : nil
        },
        drawnSheet: { [weak self] in
            guard PhoneHost.drawsPages, let self, self.phone != nil else { return nil }
            return .some(self.drawnSheet)
        }
    )

    private func takeSheet() {
        guard PhoneHost.drawsPages, let phone else { return }
        let now = phone.drawnSheet()
        if now != drawnSheet { drawnSheet = now }
    }

    /// `-drawnPages YES` at launch, or a build that says so in its Info.plist
    /// because it is opened from the Home Screen.
    private static let drawsPages: Bool =
        UserDefaults.standard.bool(forKey: "drawnPages")
        || Bundle.main.object(forInfoDictionaryKey: "DrawnPages") as? Bool == true

    func start() {
        phase = .starting
        failedMessage = nil
        let dir = supportDir
        let opts = startOptions
        let deviceName = UIDevice.current.name
        let installationDir = dir.appending(path: "installation", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: installationDir, withIntermediateDirectories: true)
        let config = StartConfig(
            dataDir: installationDir.path,
            deviceName: deviceName,
            logPath: installationDir.appending(path: "runtime.log").path,
            discoveryScope: opts.discoveryScope,
            lan: opts.lan,
            lanBind: opts.lanBind,
            relayTcp: opts.relayTcp,
            relayQuic: opts.relayQuic,
            relayRoot: opts.relayRoot,
            telemetry: false,
            autoReports: false
        )
        let shape = PhoneConfig(newAgent: .sheet, settings: .sheet, systemBack: false)
        let queue = lifecycleQueue
        let group = DispatchGroup()
        group.enter()
        startGroup = group
        queue.async { [weak self] in
            Signposts.emit(.storeReadBegan)
            let started = Result { try phoneStart(config: config, phone: shape) }
            Signposts.emit(.nodeStarted)
            DispatchQueue.main.async {
                defer { group.leave() }
                guard let self, !self.closed else {
                    if case .success(let app) = started { app.stop() }
                    return
                }
                switch started {
                case .success(let app):
                    self.running(app)
                case .failure(let error):
                    self.phase = .failed(error.localizedDescription)
                    self.failedMessage = error.localizedDescription
                }
            }
        }
    }

    private func running(_ app: PhoneApp) {
        Signposts.emit(.fleetOpenBegan)
        let phone = Phone(app, mirror: mirror, platform: platform) { [weak self] changes in
            self?.recordSignposts(changes)
            self?.takeSheet()
        }
        discoveryBox.phone = phone
        platform.phone = phone
        phase = .running(phone)
        takeSheet()
        if !markedStoreRead, !mirror.shared.agents.isEmpty {
            markedStoreRead = true
            Signposts.emit(.storeReadEnded)
            Signposts.emitWhenPresented(.firstCachedFrame)
        }

        // Wire discovery hand-over and permission changes to the live core.
        if let discovery {
            discovery.permissionChanged = { [weak phone] permission in
                let news: LocalNetwork = switch permission {
                case .unknown: .unasked
                case .granted: .allowed
                case .denied: .denied
                }
                phone?.host(.localNetwork(news))
            }
            // Start from current permission state.
            let initial: LocalNetwork = switch discovery.permission {
            case .unknown: .unasked
            case .granted: .allowed
            case .denied: .denied
            }
            phone.host(.localNetwork(initial))
        } else {
            phone.host(.localNetwork(.allowed))
        }

        phone.host(.version(Self.version))
        phone.host(.zone(TimeZone.current.identifier))
        phone.host(.active(UIApplication.shared.applicationState == .active))
        phone.host(.foreground(UIApplication.shared.applicationState != .background))
        platform.refreshNotifications()
        platform.startStoreWatch()
        followReport(phone.mirror)
        if let pending = pendingLifecycle {
            pendingLifecycle = nil
            feed(pending)
        } else if foreground {
            feed(.foreground)
        }

        crashes = PhoneCrashes { [weak phone] payload in phone?.host(.crashed(payload)) }
        deliverPendingCrashes(to: phone)

        network.start { [weak self] in
            Task { @MainActor [weak self] in self?.feed(.networkChanged) }
        }

        NotificationCenter.default.addObserver(
            forName: .NSSystemTimeZoneDidChange, object: nil, queue: .main
        ) { [weak phone] _ in
            MainActor.assumeIsolated { phone?.host(.zone(TimeZone.current.identifier)) }
        }

        NotificationCenter.default.addObserver(
            forName: UIApplication.userDidTakeScreenshotNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.beginReport(offer: true) }
        }

        flushPending()

        Signposts.emit(.compositionBuilt)
    }

    private func followReport(_ mirror: PhoneMirror) {
        guard !closed else { return }
        let hasReport = withObservationTracking { mirror.shared.pages.report != nil } onChange: { [weak self] in
            Task { @MainActor [weak self] in self?.followReport(mirror) }
        }
        if hadReport, !hasReport {
            platform.clearPictures()
        }
        hadReport = hasReport
    }

    /// Delivers any deep-link or notification tap that arrived before the
    /// core reported its active profile.
    func markReconciled() {
        guard !markedReconciled else { return }
        markedReconciled = true
        Signposts.emitWhenPresented(.reconciled)
    }

    private func recordSignposts(_ changes: PhoneChanges) {
        if !markedStoreRead, !mirror.shared.agents.isEmpty {
            markedStoreRead = true
            Signposts.emit(.storeReadEnded)
            Signposts.emitWhenPresented(.firstCachedFrame)
        }
        for one in changes.shared {
            if case .rows(_, let moved) = one,
               !moved.removed.isEmpty || !moved.inserted.isEmpty || !moved.changed.isEmpty {
                Signposts.emit(.transcriptCommit)
            }
        }
    }

    func flushPending() {
        guard activeProfile != nil else { return }
        if let link = waitingLink {
            waitingLink = nil
            open(url: link)
        }
        if let push = waitingPush {
            waitingPush = nil
            openPushed(push)
        }
    }

    func setSceneState(foreground isForeground: Bool, active isActive: Bool) {
        phone?.host(.active(isActive))
        phone?.host(.foreground(isForeground))
        if isForeground != foreground {
            foreground = isForeground
            feed(isForeground ? .foreground : .background)
        }
        if isActive {
            platform.refreshNotifications()
            clearSettledNotifications()
        }
    }

    private static let previewGrace = Duration.seconds(25)

    private func waitForStart() async {
        guard let group = startGroup else { return }
        await withCheckedContinuation { done in
            group.notify(queue: .main) { done.resume() }
        }
    }

    func suspending() async {
        let until = ContinuousClock.now + Self.previewGrace
        while previewsLive(), ContinuousClock.now < until {
            try? await Task.sleep(for: .milliseconds(250))
            if foreground { return }
        }
        if phone == nil { await waitForStart() }
        if foreground { return }
        let running = phone
        await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
            lifecycleQueue.async {
                try? running?.lifecycle(.suspending)
                done.resume()
            }
        }
    }

    func feed(_ input: Lifecycle) {
        guard let running = phone else {
            pendingLifecycle = input
            return
        }
        lifecycleQueue.async {
            try? running.lifecycle(input)
        }
    }

    func warmForPush(agent: AgentKey, inBackground: Bool) async -> UIBackgroundFetchResult {
        if phone == nil { await waitForStart() }
        guard let running = phone, let host = agent.hostId else { return .noData }
        let caughtUp = await withCheckedContinuation { (done: CheckedContinuation<Bool, Never>) in
            lifecycleQueue.async {
                let ok = running.warm(
                    host: host.bytes,
                    agent: agent.agent,
                    inBackground: inBackground,
                    timeoutMs: 25_000
                )
                done.resume(returning: ok)
            }
        }
        if !foreground {
            await suspending()
        }
        return caughtUp ? .newData : .failed
    }

    private func deliverPendingCrashes(to phone: Phone) {
        let dir = supportDir.appending(path: "Crashes", directoryHint: .isDirectory)
        guard let files = try? FileManager.default.contentsOfDirectory(
            at: dir, includingPropertiesForKeys: nil
        ) else { return }
        for file in files.sorted(by: { $0.lastPathComponent < $1.lastPathComponent })
            where file.pathExtension == "json"
        {
            if let data = try? Data(contentsOf: file), !data.isEmpty {
                phone.host(.crashed(data))
            }
            try? FileManager.default.removeItem(at: file)
        }
    }

    var activeProfile: ByteKey? {
        mirror.shared.pages.account?.account.profile
            ?? mirror.shared.pages.fleet?.profile
            ?? mirror.shared.pages.devices?.profile
            ?? mirror.shared.pages.agents?.profile
    }

    func open(url: URL) {
        guard let phone, let profile = activeProfile else {
            waitingLink = url
            return
        }
        phone.send(.act(.devices(profile, .pairByLink(url.absoluteString))))
    }

    func openPushed(_ subject: PushPayload.Subject?) {
        guard let subject else {
            phone?.send(.tab(.agents))
            return
        }
        guard let phone, let profile = activeProfile else {
            waitingPush = subject
            return
        }
        phone.send(.act(.fleet(profile, .notice(agent: subject.agent, terminal: subject.terminal))))
    }

    func isViewingChat(_ subject: PushPayload.Subject) -> Bool {
        guard subject.terminal == nil,
              let reading = mirror.shared.pages.agents?.notices.reading
        else { return false }
        return reading.agent == subject.agent
    }

    func clearSettledNotifications() {
        guard let answered = mirror.shared.pages.agents?.notices.answered, !answered.isEmpty else { return }
        let keys = Set(answered)
        UNUserNotificationCenter.current().getDeliveredNotifications { delivered in
            let pairs = delivered.map { ($0.request.identifier, $0.request.content.userInfo) }
            let stale = PushPayload.stale(pairs, settled: keys)
            if !stale.isEmpty {
                UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: stale)
            }
        }
    }

    /// Photographs the foreground window and opens (or offers) a report on it.
    func beginReport(offer: Bool = false) {
        guard let phone else { return }
        guard let window = Self.foregroundWindow, let shot = Self.photograph(window) else { return }
        let source = platform.holdPicture(shot.png, scale: shot.scale)
        let frozen = Frozen(
            size: .points(width: shot.points.width, height: shot.points.height, scale: UInt32(max(1, Int(shot.scale.rounded())))),
            pictures: [Picture(name: "frame.png", source: source)],
            detail: nil,
            build: Self.version,
            gitSha: ""
        )
        phone.send(.act(.reports(offer ? .offer(frozen) : .begin(frozen))))
    }

    func close() {
        closed = true
        discovery?.stop()
        network.stop()
        platform.stop()
        phone?.stop()
    }

    static var defaultSupportDir: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        let dir = base.appending(path: "amux", directoryHint: .isDirectory)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    private static var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.0.0"
    }

    private static var foregroundWindow: UIWindow? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive || $0.activationState == .foregroundInactive }?
            .windows.first { $0.isKeyWindow }
    }

    private static func photograph(_ window: UIWindow) -> (png: Data, points: CGSize, scale: CGFloat)? {
        let bounds = window.bounds
        guard bounds.width > 0, bounds.height > 0 else { return nil }
        let format = UIGraphicsImageRendererFormat()
        format.scale = window.screen.scale
        format.opaque = true
        let image = UIGraphicsImageRenderer(bounds: bounds, format: format).image { _ in
            window.drawHierarchy(in: bounds, afterScreenUpdates: false)
        }
        guard let png = image.pngData() else { return nil }
        return (png, bounds.size, format.scale)
    }
}

private final class PhoneBox {
    weak var phone: Phone?
}

private final class PhoneCrashes: NSObject, MXMetricManagerSubscriber {
    private let told: @MainActor (Data) -> Void

    init(told: @escaping @MainActor (Data) -> Void) {
        self.told = told
        super.init()
        MXMetricManager.shared.add(self)
    }

    func didReceive(_ payloads: [MXDiagnosticPayload]) {
        let crashes = payloads.flatMap { $0.crashDiagnostics ?? [] }.map { $0.jsonRepresentation() }
        Task { @MainActor [told] in crashes.forEach(told) }
    }
}

private extension FileText {
    init(_ read: ReadFile) {
        self.init(
            text: { read.text() },
            bytes: { read.bytes() },
            code: { read.code() },
            prose: { read.prose() },
            scopes: { read.scopes() },
            find: { read.find(words: $0) }
        )
    }
}

private extension UUID {
    var bytes: Data {
        withUnsafeBytes(of: uuid) { Data($0) }
    }

    init?(bytes: Data) {
        guard bytes.count == 16 else { return nil }
        let b = [UInt8](bytes)
        self.init(uuid: (b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]))
    }
}
