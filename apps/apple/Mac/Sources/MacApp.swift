import AmuxAppCore
import AmuxBridge
import AmuxDesk
import AmuxMacScreens
import AmuxMirror
import AmuxValues
import AppKit
import Observation
import os

/// The Mac app as it runs: amux installing or being reached, then the desk's
/// core with the window drawn from its screen.
///
/// What the app does is the core's. This holds the core, tells it what only
/// the Mac knows (the keys, the windows, the clock, a newer app), and starts
/// again as the newer app when the core says to.
@MainActor
@Observable
final class MacApp {
    enum Phase {
        case installing
        case attaching
        case failed(String)
        case running(Desk)
    }

    private(set) var phase: Phase = .installing
    /// The keyboard as the core wants it and as the window has it.
    @ObservationIgnored private(set) lazy var keys = FocusFollower<KeysTarget> { [weak self] at, asked in
        self?.desk?.host(.keys(at: at, asked: asked))
    }
    @ObservationIgnored let platform: MacPlatform
    /// The chats' feeds shown lately, kept laid out.
    @ObservationIgnored let feeds = Feeds()
    /// How the app opens its windows.
    @ObservationIgnored var open: Opening?
    /// The system notifications for the asks the core lists.
    @ObservationIgnored let notices = AskNotices()
    @ObservationIgnored private var crashes: MacCrashes?
    private var update: AppUpdate?
    @ObservationIgnored private var checking: Task<Void, Never>?
    @ObservationIgnored private var touched = ContinuousClock.now
    @ObservationIgnored private var watching = false
    /// Where the restart this app makes leaves the staged app to put in
    /// place of this one, as it quits.
    @ObservationIgnored private static var staged: AppUpdate?
    private static let log = Logger(subsystem: "sh.amux.desktop", category: "app")

    init() {
        platform = MacPlatform(kept: Self.keptFolder)
        platform.notices = notices
    }

    var desk: Desk? {
        if case .running(let desk) = phase { desk } else { nil }
    }

    var mirror: DeskMirror? { desk?.mirror }

    /// Whether a newer app is staged and ready to replace this one on restart.
    var updateReady: Bool { update != nil }

    /// What the window's views tell the core through.
    var doing: DeskDoing {
        guard let desk else { return DeskDoing() }
        return DeskDoing(
            send: { desk.send($0) }, host: { desk.host($0) }, blob: { desk.blob($0) },
            file: { key in desk.file(key).map(FileText.init) }, picked: platform.picked)
    }

    /// Installs amux when this Mac has none, and reaches it.
    func start() async {
        guard desk == nil else { return }
        watch()
        // Before anything that can fail: an app that cannot install or
        // reach the amux it finds may be the one a newer app fixes.
        checkForUpdates()
        phase = .installing
        do {
            // An installation `AMUX_CONFIG` names is a checkout's or a
            // test's, run by its own build: the app reaches it or says it is
            // down, and never installs the default amux for it.
            if Self.config == nil {
                let installed = try await Task.detached { try AmuxBridge.install(options: InstallOptions(config: nil)) }
                    .value
                Self.log.notice("amux: \(String(describing: installed), privacy: .public)")
            }
            phase = .attaching
            let config = AttachConfig(config: Self.config)
            let forAsk = Self.openedForAsk
            let app = try await Task.detached { try deskStart(config: config, openedForAsk: forAsk) }.value
            let desk = Desk(app, platform: platform)
            platform.desk = desk
            phase = .running(desk)
            tellFacts(desk)
            followWindows(desk.mirror)
            notices.follow(desk.mirror.frame, doing: doing)
        } catch {
            let reason = String(describing: error)
            Self.log.error("attach failed: \(reason, privacy: .public)")
            // Opened with no window only to post an ask, the app has nothing
            // to show the failure in, and the core never started to say so.
            if Self.openedForAsk { NSApplication.shared.terminate(nil) }
            phase = .failed(reason)
        }
    }

    /// What the core is told once, as it starts.
    private func tellFacts(_ desk: Desk) {
        desk.host(.version(Self.version))
        desk.host(.zone(TimeZone.current.identifier))
        tellActive(desk)
        if let update { desk.host(.update(update.version)) }
        crashes = MacCrashes { [weak self] crash in self?.desk?.host(.crashed(crash)) }
    }

    // MARK: - What only the Mac knows

    /// The person's presses, clicks and scrolls, the app coming to the
    /// front or going behind, the screen locking and the clock's zone.
    private func watch() {
        guard !watching else { return }
        watching = true
        _ = NSEvent.addLocalMonitorForEvents(
            matching: [.keyDown, .leftMouseDown, .rightMouseDown, .otherMouseDown, .scrollWheel]
        ) { [weak self] event in
            MainActor.assumeIsolated { self?.touch() }
            return event
        }
        let center = NotificationCenter.default
        for name in [
            NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification,
            NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification,
        ] {
            _ = center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    // An editor may have come or gone while the app was away.
                    if name == NSApplication.didBecomeActiveNotification { FolderAppChoice.shared.lookAgain() }
                    if let self, let desk = self.desk { self.tellActive(desk) }
                }
            }
        }
        _ = center.addObserver(forName: .NSSystemTimeZoneDidChange, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.desk?.host(.zone(TimeZone.current.identifier)) }
        }
        let screen = DistributedNotificationCenter.default()
        for (name, locked) in [("com.apple.screenIsLocked", true), ("com.apple.screenIsUnlocked", false)] {
            _ = screen.addObserver(forName: .init(name), object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.desk?.host(.locked(locked)) }
            }
        }
        for (name, becomes) in [
            (NSWindow.didBecomeKeyNotification, true), (NSWindow.willCloseNotification, false),
        ] {
            _ = center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                let window = note.object as? NSWindow
                MainActor.assumeIsolated {
                    guard let window else { return }
                    self?.window(window, becomesKey: becomes)
                }
            }
        }
    }

    /// Whether the person is at the app. The system keeps an app in front
    /// whose every window is in the Dock, where nobody reads a chat.
    private func tellActive(_ desk: Desk) {
        let windows = NSApplication.shared.windows.filter { Self.which($0) != nil }
        let away = windows.contains(where: \.isMiniaturized) && !windows.contains(where: \.isVisible)
        desk.host(.active(NSApplication.shared.isActive && !away))
    }

    /// Said now and then while the person goes on, not at every key.
    private func touch() {
        let now = ContinuousClock.now
        guard now - touched > .seconds(1) else { return }
        touched = now
        desk?.host(.touched)
    }

    /// The window the person put in front, or closed.
    private func window(_ window: NSWindow, becomesKey: Bool) {
        guard let desk, let which = Self.which(window) else { return }
        let windows = desk.mirror.frame.windows
        if becomesKey {
            desk.send(.window(.front(which)))
        } else if which == .main, windows.main {
            desk.send(.window(.close))
        } else if which == .settings, windows.settings {
            desk.send(.window(.closeSettings))
        }
    }

    private static func which(_ window: NSWindow) -> AmuxAppCore.Window? {
        switch window.identifier?.rawValue {
        case MacApp.mainWindow?: .main
        case MacApp.settingsWindow?: .settings
        default: nil
        }
    }

    static func isMain(_ window: NSWindow?) -> Bool { window.flatMap(which) == .main }

    static let mainWindow = "main"
    static let settingsWindow = "settings"

    /// Opens and closes the windows as the core says they are.
    private func followWindows(_ mirror: DeskMirror) {
        let windows = withObservationTracking { mirror.frame.windows } onChange: { [weak self] in
            Task { @MainActor in self?.followWindows(mirror) }
        }
        let open = NSApplication.shared.windows.filter(\.isVisible).compactMap(Self.which)
        if windows.main, !open.contains(.main) { self.open?.main() }
        if !windows.main, open.contains(.main) { Self.close(.main) }
        if windows.settings, !open.contains(.settings) { self.open?.settings() }
        if !windows.settings, open.contains(.settings) { Self.close(.settings) }
    }

    private static func close(_ which: AmuxAppCore.Window) {
        NSApplication.shared.windows.first { Self.which($0) == which }?.close()
    }

    // MARK: - A newer app

    /// How often the app looks for a newer version of itself, as often as
    /// amux's supervisor looks for one of amux.
    private static let updateInterval: Duration = .seconds(60 * 60)

    /// Looks for a newer app now and every hour after, while there is
    /// nothing staged. An app that could not replace its own bundle (opened
    /// from its disk image, or moved by Gatekeeper's App Translocation)
    /// looks for none.
    private func checkForUpdates() {
        guard checking == nil, Self.replaceable else { return }
        let check = UpdateCheck(config: Self.config, current: Self.version, dir: Self.updates.path)
        checking = Task { [weak self] in
            while !Task.isCancelled {
                do {
                    let found = try await Task.detached { try checkForUpdate(check: check) }.value
                    if let found {
                        Self.log.notice("update staged: \(found.version, privacy: .public)")
                        self?.update = found
                        Self.staged = found
                        self?.desk?.host(.update(found.version))
                        return
                    }
                } catch {
                    Self.log.error("update check failed: \(String(describing: error), privacy: .public)")
                }
                try? await Task.sleep(for: Self.updateInterval)
            }
        }
    }

    /// Quits and opens this app again once it has gone, the staged app put
    /// in its place as it quits. `quietly`, it opens behind the app in
    /// front. What was on screen the core kept, and opens on.
    static func restart(quietly: Bool) {
        // The new app opens on the installation and account service this one
        // was given, so a checkout's app opens on the checkout's daemon.
        let carried = ["AMUX_CONFIG", "AMUX_CLOUD"].compactMap { name in
            environment(name).map { ["--env", "\(name)=\($0)"] }
        }.flatMap(\.self)
        let relaunch = Process()
        relaunch.executableURL = URL(filePath: "/bin/sh")
        relaunch.arguments =
            [
                "-c",
                #"pid=$1; app=$2; shift 2; while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open "$@" "$app""#,
                "relaunch", String(ProcessInfo.processInfo.processIdentifier), Bundle.main.bundleURL.path,
            ] + carried + (quietly ? ["-g"] : [])
        do {
            try relaunch.run()
        } catch {
            log.error("relaunch failed: \(error.localizedDescription, privacy: .public)")
        }
        NSApplication.shared.terminate(nil)
    }

    /// Puts the staged app in place of this one, which keeps running from
    /// the files it has open until it exits. Called as the app quits.
    static func applyUpdate() {
        guard let staged else { return }
        do {
            _ = try FileManager.default.replaceItemAt(Bundle.main.bundleURL, withItemAt: URL(filePath: staged.app))
            log.notice("updated to \(staged.version, privacy: .public)")
        } catch {
            log.error("update failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    // MARK: - Where things are

    /// The installation's config file: the default one unless `AMUX_CONFIG`
    /// names another, as it does for every amux command.
    static var config: String? { environment("AMUX_CONFIG") }

    /// Whether amux opened the app only to tell of a device asking to pair:
    /// read once, and taken out of the environment so nothing the app starts
    /// inherits it.
    static let openedForAsk: Bool = {
        let opened = environment("AMUX_OPENED_FOR_ASK") == "1"
        unsetenv("AMUX_OPENED_FOR_ASK")
        return opened
    }()

    /// The account service: the real one unless `AMUX_CLOUD` points a
    /// development build at another.
    static var cloud: String { environment("AMUX_CLOUD") ?? "https://amux.sh" }

    private static func environment(_ name: String) -> String? {
        ProcessInfo.processInfo.environment[name].flatMap { $0.isEmpty ? nil : $0 }
    }

    /// The running app's version, as its bundle carries it.
    private static var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.0.0"
    }

    /// What the core keeps between runs: beside the config of an
    /// installation `AMUX_CONFIG` names, so a checkout's or a test's stays
    /// apart from the person's own.
    private static var keptFolder: URL {
        guard let config else { return URL.applicationSupportDirectory.appending(path: "sh.amux.desktop/Kept") }
        return URL(filePath: config).deletingLastPathComponent().appending(path: "mac-kept")
    }

    /// Where updates are staged.
    private static var updates: URL {
        URL.applicationSupportDirectory.appending(path: "sh.amux.desktop/Updates")
    }

    /// Whether this app can replace its own bundle.
    private static var replaceable: Bool {
        let bundle = Bundle.main.bundleURL
        return !bundle.path.contains("/AppTranslocation/")
            && FileManager.default.isWritableFile(atPath: bundle.deletingLastPathComponent().path)
    }
}

extension FileText {
    /// A file the core read, its code and prose worked out on the first
    /// look.
    init(_ read: ReadFile) {
        self.init(
            text: { read.text() }, bytes: { read.bytes() }, code: { read.code() }, prose: { read.prose() },
            scopes: { read.scopes() }, find: { read.find(words: $0) })
    }
}

/// How the app opens its windows, which its delegate holds.
struct Opening {
    let main: @MainActor () -> Void
    let settings: @MainActor () -> Void
}
