import AmuxAppCore
import AmuxDeskScreens
import AmuxMacScreens
import AmuxMirror
import AppKit
import Foundation

/// One named screen in one state, drawn with inert actions: no daemon, no
/// bridge and nothing of the person's. A screen past amux's own launch is
/// one the desk's core made (crates/desk-stories), drawn as the app draws
/// its window.
public struct Story: Identifiable, Sendable {
    /// The window the screen belongs in.
    public enum Window: Sendable {
        case main
        case settings
        /// A sheet, drawn alone at its own size.
        case sheet
        /// The main window while setting up, at its compact size.
        case setup
    }

    public let name: String
    public let window: Window
    /// A main window's height at every size, for a screen whose whole
    /// content is the point: a feed of everything prose can hold.
    public let height: CGFloat?
    /// The window's one size, for a screen whose width is the point.
    public let size: CGSize?
    /// Where to press once the screen is drawn, from the window's top left,
    /// for what only a press shows.
    public let press: CGPoint?
    /// What the app remembers of the person's choices, as the story has it.
    public let remembering: [String: any Sendable]
    private let build: @MainActor @Sendable () -> NSView

    public var id: String { name }

    /// What comes before the first dot: the stories of one screen.
    public var group: String { String(name.prefix { $0 != "." }) }

    /// The story's view, with what the app remembers set to the story's own
    /// and nothing else: read from nowhere the person's choices are kept.
    @MainActor public func view() -> NSView {
        UserDefaults.standard.setVolatileDomain(remembering, forName: UserDefaults.argumentDomain)
        return build()
    }

    init(
        _ name: String, window: Window = .main, height: CGFloat? = nil, size: CGSize? = nil, press: CGPoint? = nil,
        remembering: [String: any Sendable] = [:],
        _ build: @escaping @MainActor @Sendable () -> NSView
    ) {
        self.name = name
        self.window = window
        self.height = height
        self.size = size
        self.press = press
        self.remembering = remembering
        self.build = build
    }
}

/// A story as `tests/stories.json` lists it.
public struct ListedStory: Decodable, Sendable {
    public let name: String
    public let shows: String
    let clients: [String]
}

public enum Stories {
    /// Every story, in the list's order.
    public static let all: [Story] = [
        Story("app.installing") { LaunchScreenView(state: .installing) },
        Story("app.connecting") { LaunchScreenView(state: .attaching) },
        Story("app.not-running") {
            LaunchScreenView(state: .failed("Could not reach the amux daemon at ~/.amux/amux.sock."))
        },
        desk("onboarding.welcome", window: .setup),
        desk("onboarding.welcome-rename", window: .setup),
        desk("onboarding.pair", window: .setup),
        desk("onboarding.pair-help", window: .setup),
        desk("onboarding.pair-through-account", window: .setup),
        desk("onboarding.pairing", window: .setup),
        desk("onboarding.pair-asked", window: .setup),
        desk("onboarding.pair-answered", window: .setup),
        desk("onboarding.paired-phone", window: .setup),
        desk("onboarding.paired", window: .setup),
        desk("onboarding.sign-in", window: .setup),
        desk("onboarding.sign-in-account-first", window: .setup),
        desk("onboarding.sign-in-waiting", window: .setup),
        desk("onboarding.sign-in-offer", window: .setup),
        desk("onboarding.sign-in-phone", window: .setup),
        desk("onboarding.repositories", window: .setup),
        desk("onboarding.home-cards"),
        desk("onboarding.trial"),
        desk("fleet.no-agents"),
        desk("fleet.busy"),
        deleting("fleet.delete-changes"),
        deleting("fleet.delete-clean"),
        deleting("fleet.delete-checking"),
        desk("fleet.finish-setup"),
        desk("fleet.working"),
        desk("fleet.settled"),
        desk("fleet.unsent"),
        desk("hosts.list"),
        desk("hosts.ready"),
        desk("hosts.ignored"),
        desk("hosts.unpaired"),
        desk("hosts.unpair"),
        desk("hosts.unpair-failed"),
        desk("hosts.empty"),
        desk("add.machine"),
        desk("add.question"),
        desk("add.steps"),
        desk("add.failed"),
        desk("add.done"),
        desk("usage.overview", height: 1_180),
        desk("usage.account", height: 1_180),
        desk("usage.today"),
        desk("usage.no-limits"),
        desk("usage.glance"),
        desk("usage.blocked"),
        desk("pair.connecting"),
        desk("pair.compare"),
        desk("pair.waiting"),
        desk("pair.name-taken"),
        desk("pair.nobody"),
        desk("pair.nobody-over-ssh"),
        desk("pair.asked"),
        desk("pair.asked-open"),
        desk("pair.asked-other-profile"),
        desk("pair.add"),
        desk("pair.add-closed"),
        desk("pair.add-no-code"),
        desk("new-agent.claude"),
        desk("new-agent.attachments"),
        desk("new-agent.draft"),
        desk("new-agent.picker"),
        desk("new-agent.browsing"),
        desk("new-agent.path"),
        desk("chat.loading"),
        desk("chat.working"),
        desk("chat.conversation"),
        desk("chat.reply"),
        desk("chat.markdown", height: 7_600),
        desk("chat.attachments"),
        desk("chat.picture-answer"),
        desk("chat.between-steps"),
        desk("chat.asking"),
        desk("chat.question"),
        desk("chat.subagents"),
        desk("chat.subagent"),
        desk("chat.subagent-stopping"),
        desk("chat.overview"),
        desk("card.wide", size: CGSize(width: 1840, height: 900)),
        desk("card.laptop", size: CGSize(width: 1512, height: 820)),
        desk("card.first-size", size: CGSize(width: 1280, height: 820)),
        desk("card.no-room", size: CGSize(width: 1240, height: 820)),
        desk("card.folded", size: CGSize(width: 1280, height: 820)),
        desk("card.folded-all", size: CGSize(width: 1280, height: 820)),
        desk("card.trouble", size: CGSize(width: 1280, height: 820)),
        desk("card.same-command", size: CGSize(width: 1280, height: 820)),
        desk("card.subagent", size: CGSize(width: 1280, height: 820)),
        desk("card.empty", size: CGSize(width: 1280, height: 820)),
        desk("card.base-branch", size: CGSize(width: 1280, height: 820)),
        desk("card.outside-git", size: CGSize(width: 1280, height: 820)),
        desk("card.elsewhere", size: CGSize(width: 1280, height: 820)),
        desk("card.elsewhere-outside-git", size: CGSize(width: 1280, height: 820)),
        desk("card.elsewhere-section", size: CGSize(width: 1280, height: 820)),
        desk("chat.turns-folded"),
        desk("chat.turns-turn-opened"),
        desk("chat.turns-run-opened"),
        desk("chat.turns-live-run"),
        desk("chat.turns-steer"),
        desk("chat.turns-background-running"),
        desk("chat.turns-background-turn"),
        desk("chat.turns-empty"),
        desk("chat.turns-live-mid-way"),
        desk("chat.turns-earlier-opened"),
        desk("chat.turns-fleet-row-command"),
        composer,
        desk("review.page"),
        desk("review.picked"),
        desk("review.since-last"),
        desk("review.drafts-stale"),
        desk("review.empty"),
        desk("review.loading"),
        desk("review.offline"),
        desk("review.round"),
        desk("review.search"),
        desk("files.tree", size: MainWindowSize.first),
        desk("files.full", size: MainWindowSize.first),
        desk("files.offline", size: MainWindowSize.first),
        desk("files.refused", size: MainWindowSize.first),
        desk("file.page", size: MainWindowSize.first),
        desk("files.floating", size: MainWindowSize.first),
        desk("files.markdown", size: MainWindowSize.first),
        desk("files.large-text", size: MainWindowSize.first),
        desk("files.search", size: MainWindowSize.first),
        desk("files.nothing-found", size: MainWindowSize.first),
        desk("files.not-text", size: MainWindowSize.first),
        desk("files.gone", size: MainWindowSize.first),
        desk("files.loading", size: MainWindowSize.first),
        desk("files.empty", size: MainWindowSize.first),
        desk("files.quick-open", size: MainWindowSize.first),
        desk("files.quick-open-recent", size: MainWindowSize.first),
        desk("device.files", size: MainWindowSize.first),
        desk("device.files-offline", size: MainWindowSize.first),
        desk("review.files", size: MainWindowSize.first),
        desk("review.files-hidden", size: MainWindowSize.first, remembering: ["reviewFileColumn": false]),
        desk("review.files-floating", size: MainWindowSize.first, press: CGPoint(x: 1218, y: 70)),
        desk("browser.page"),
        desk("browser.file"),
        desk("browser.notice"),
        desk("browser.nothing-listening"),
        desk("browser.unreachable"),
        desk("browser.plan-lapsed"),
        desk("browser.not-the-device"),
        desk("browser.failed"),
        desk("browser.blank"),
        desk("tools.page"),
        desk("tools.new-tab"),
        desk("tools.tabs-crowded"),
        desk("tools.wide-needs-you"),
        desk("terminal.idle"),
        desk("terminal.running"),
        desk("terminal.failed"),
        desk("terminal.sent"),
        desk("terminal.exited"),
        desk("terminal.sized-elsewhere"),
        desk("terminal.reconnecting"),
        desk("terminal.full-screen"),
        desk("terminal.powerline"),
        desk("terminal.palette"),
        desk("terminal.unavailable"),
        desk("settings.machine", window: .settings),
        desk("settings.machine-signed-out", window: .settings),
        desk("settings.nightly", window: .settings),
    ]

    /// The list's Mac stories, in its order.
    public static func listed(in list: Data) throws -> [ListedStory] {
        struct List: Decodable { let stories: [ListedStory] }
        return try JSONDecoder().decode(List.self, from: list).stories
            .filter { $0.clients.contains("mac") }
    }

    /// How the catalogue differs from the list's Mac stories: nothing when
    /// they are the same stories in the same order.
    public static func differences(from listed: [ListedStory]) -> [String] {
        let ours = all.map(\.name)
        let theirs = listed.map(\.name)
        var found: [String] = []
        let missing = theirs.filter { !ours.contains($0) }
        let unlisted = ours.filter { !theirs.contains($0) }
        if !missing.isEmpty { found.append("listed for the Mac but not drawn: \(missing)") }
        if !unlisted.isEmpty { found.append("drawn but not listed for the Mac: \(unlisted)") }
        if found.isEmpty, let at = ours.indices.first(where: { ours[$0] != theirs[$0] }) {
            found.append("story \(at + 1) is \(ours[at]) here but \(theirs[at]) in the list")
        }
        if Set(ours).count != ours.count { found.append("a story is named twice") }
        return found
    }

    /// The window as the core made it for the story of this name.
    private static func desk(
        _ name: String, window: Story.Window = .main, height: CGFloat? = nil, size: CGSize? = nil,
        press: CGPoint? = nil, remembering: [String: any Sendable] = [:]
    ) -> Story {
        Story(name, window: window, height: height, size: size, press: press, remembering: remembering) {
            let mirror = DeskScreens.window(name)
            let doing = DeskDoing(holding: DeskScreens.held(name))
            switch window {
            case .settings: return SettingsPartView(mirror: mirror, desk: doing)
            case .main, .setup, .sheet: return DeskWindowView(mirror: mirror, desk: doing)
            }
        }
    }

    /// The question asked before an agent is deleted, alone as the sheet it
    /// is.
    private static func deleting(_ name: String) -> Story {
        Story(name, window: .sheet) {
            guard case .delete(let card, let warning, let delete, let cancel)? =
                DeskScreens.window(name).shared.pages.agents?.question
            else { return NSView() }
            return DeleteSheetView(card: card, warning: warning, delete: delete, cancel: cancel, desk: DeskDoing())
        }
    }
}

extension DeskDoing {
    /// Doing nothing, and giving the files and pictures a screen held.
    @MainActor init(holding held: Held) {
        self.init(
            blob: { held.pictures[$0] ?? held.files[$0]?.bytes },
            file: { key in
                held.files[key].map { file in
                    FileText(
                        text: { file.text }, bytes: { file.bytes }, code: { file.code }, prose: { file.prose },
                        scopes: { file.scopes })
                }
            })
    }
}
