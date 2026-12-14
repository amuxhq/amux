import AppKit
import AmuxCore
import AmuxMacScreens
import AmuxPreview
import AmuxValues
import AmuxWords
import SwiftUI

/// The app's window: amux installing or attaching, then setting up while
/// it is under way, then the profiles and their agents. The screens are
/// drawn from what the model holds and report back to it.
struct AppWindow: View {
    static let id = "main"

    @Bindable var model: AppModel

    var body: some View {
        switch model.phase {
        case .installing: launch(.installing)
        case .attaching: launch(.attaching)
        case .failed(let reason): launch(.failed(reason))
        case .attached:
            if let setup = model.setup, let content = setup.content {
                SetupHost(setup: setup, content: content)
            } else {
                MainScreen(content: main, place: $model.place, actions: actions) {
                    // Only as an agent starts does one screen give way to
                    // another in view: the page it was written on fades
                    // over its chat.
                    ZStack { detail }
                        .animation(sending ? .easeOut(duration: 0.22) : nil, value: model.place.agent)
                } inspector: {
                    tools
                }
                // A chat opens as the person sends its first message; a
                // refusal brings them back to the page, which says why.
                .onChange(of: model.stores?.newAgent.refused) { _, refused in
                    if let refused { model.startFailed(refused) }
                }
                .alert(
                    settlingTitle, isPresented: settling, presenting: model.settling
                ) { agent in
                    Button("Cancel", role: .cancel) { model.settling = nil }
                    Button("Settle", role: .destructive) {
                        model.settling = nil
                        Task { await model.act(.close, on: agent) }
                    }
                } message: { agent in
                    Text(model.settleQuestion(agent) ?? "")
                }
            }
        }
    }

    /// The chat open is of the agent the New Agent page just started.
    private var sending: Bool { model.place.agent != nil && model.place.agent == model.justSent }

    /// A settle that cuts work short or cannot be undone, asked about first.
    private var settling: Binding<Bool> {
        Binding(get: { model.settling != nil }, set: { if !$0 { model.settling = nil } })
    }

    private var settlingTitle: String {
        model.settling.flatMap { model.row($0)?.name }.map { "Settle \($0)?" } ?? "Settle?"
    }

    /// The centre: the open agent's chat, the new-agent page, or a host.
    @ViewBuilder private var detail: some View {
        if model.place.surface == .agents, let chat = model.chat, let agent = model.place.agent {
            let row = model.row(agent)
            // One pane for every chat, so switching keeps the window's
            // layout and the kept feeds; what is the chat's own (the
            // composer, the ask) is made anew per chat inside it.
            ChatPane(
                chat: chat, row: row, feed: model.feed, actions: agentActions(agent), card: model.card(agent),
                apps: model.folderApps, cardActions: cardActions(agent))
        } else if model.place.surface == .agents, model.place.agent == nil {
            newAgentPage
        } else if model.place.surface == .hosts {
            DevicesCentre(content: main, place: model.place, actions: actions)
        } else if model.place.surface == .usage {
            UsagePane(page: model.usage, account: model.place.account, actions: usageActions)
        } else {
            EmptyCentre(surface: model.place.surface) { model.newAgent() }
        }
    }

    private func cardActions(_ agent: AgentKey) -> ChatCardActions {
        ChatCardActions(
            openReview: { model.place.show(.review) },
            openAgent: { model.openChat($0) },
            stopJob: { model.chat?.stopJob($0) },
            openTerminal: { model.openTerminal($0) },
            openPreview: { model.place.show(.browser($0)) })
    }

    private var usageActions: UsageActions {
        let usage = model.stores?.usage
        return UsageActions(
            range: { usage?.range = $0 },
            shown: { if $0 { usage?.opened() } else { usage?.closed() } },
            openAccount: { model.place.account = $0 },
            opens: { model.row($0) != nil },
            openAgent: { model.openChat($0) },
            redeem: { reset, account in
                switch await usage?.redeem(reset, of: account) {
                case .success(let outcome): UsageWords.redeemed(outcome)
                case .failure(let failure): failure.description
                case nil: ""
                }
            })
    }

    @ViewBuilder private var newAgentPage: some View {
        if let starting = model.starting {
            NewAgentPage(surface: starting).transition(.opacity)
        }
    }

    @ViewBuilder private var tools: some View {
        if let chat = model.chat, let agent = model.place.agent, model.place.showsTools {
            switch model.place.tab {
            case .review:
                ChangesPane(chat: chat, wholeFile: openWhole, writeMessage: backToMessage)
            case .files(let id):
                if let tab = chat.filesTabs[id] {
                    FilesPane(tab: tab, context: looking(at: chat, of: agent))
                        .id(id)
                }
            case .browser(let id):
                if let page = model.pages[id] {
                    // Each tab keeps its own web view as the tabs switch.
                    PreviewPane(page: page).id(id)
                }
            case .terminal(let id):
                TerminalPane(
                    surface: chat.model, terminal: chat.terminalTabs[id]?.terminal,
                    new: chat.terminalTabs[id]?.new == true, focus: focus(of: .terminal(id)),
                    opened: { chat.opened($0, in: id) }, another: { model.openTerminal() },
                    openLink: { link in
                        switch link.kind {
                        case .url: if let url = URL(string: link.target) { model.openWeb(url, from: agent) }
                        case .path: agentActions(agent).openFile(FileLink(path: link.target, line: link.line))
                        }
                    }, close: { model.closeTerminal(id) }
                )
                .id(id)
            case .newTab, nil:
                ToolsPage(
                    folder: model.row(agent)?.native != true, terminals: chat.model.terminals,
                    untabbed: chat.untabbedTerminals, device: model.previewDevice(agent),
                    openReview: { model.place.show(.review) }, openFiles: { model.openFiles() },
                    openTerminal: { model.openTerminal($0) },
                    openBrowser: { model.openBrowser(for: agent) })
            }
        }
    }

    /// The keyboard asked for by one terminal's tab: the one it takes the
    /// place of is drawn once more as it goes, and would take it.
    private func focus(of tab: Tool) -> Binding<Bool> {
        Binding(
            get: { model.place.focusingTerminal && model.place.tab == tab },
            set: { model.place.focusingTerminal = $0 })
    }

    /// A file of the review read whole, at the line the review was at.
    private func openWhole(_ path: String, line: UInt32?) {
        model.openFile(FileLink(path: path, line: nil, lastLine: nil), fromTop: true, top: line)
    }

    /// Out of the way of the message, when the tool fills the window.
    private var backToMessage: (@MainActor () -> Void)? {
        guard model.place.showsToolsWide else { return nil }
        let model = model
        return { model.place.toolsWide = false }
    }

    private func looking(at chat: MacChat, of agent: AgentKey) -> FilesContext {
        let model = model
        var context = FilesContext(device: model.row(agent).map { PlaceNames.host($0.hostName) } ?? "")
        context.openAside = { model.openFile($0, aside: true) }
        if chat.takesReplies { context.addToMessage = { model.addToMessage($0, $1) } }
        context.showInReview = { model.showInReview($0) }
        if model.isLocal(agent) { context.here = here }
        return context
    }

    private var here: FilesContext.Here {
        FilesContext.Here(edit: { model.openInEditor($0) }, reveal: { model.reveal($0) })
    }

    /// What the card and the chat can do about the open agent.
    private func agentActions(_ agent: AgentKey) -> AgentActions {
        let model = model
        // A provider subagent has no folder, so no changes pane to open:
        // the choice would only carry over to the next agent opened.
        return AgentActions(
            openChanges: { if model.row(agent)?.native != true { model.place.show(.review) } },
            openAgent: { model.openChat($0) },
            openFile: { link in
                if opensAsPage(link: link) {
                    Task { await model.openPage(link, from: agent) }
                    return
                }
                model.openFile(link, aside: NSApp.currentEvent?.modifierFlags.contains(.command) == true)
            },
            closeFiles: { model.closeFiles($0) },
            openFound: { model.openFile($0, aside: $1) },
            showFolder: { model.showFolder($0) },
            closeReview: {
                model.chat?.closeReviewPage()
                model.place.close(.review)
            },
            closeTerminal: { model.closeTerminal($0) },
            openWeb: { model.openWeb($0, from: agent) },
            openAsPreview: { model.openAsPreview($0, from: agent) },
            closeBrowser: { model.closeBrowser($0) },
            previewDevice: { model.previewDevice(agent) })
    }

    private func launch(_ state: LaunchState) -> some View {
        LaunchScreen(
            state: state, updateReady: model.update != nil,
            retry: { Task { await model.start() } }, restartToUpdate: { model.restartToUpdate() })
    }

    private var main: MainContent {
        let stores = model.stores
        return MainContent(
            profiles: model.profiles, profile: model.selected,
            fleet: FleetContent(
                sections: stores?.fleet.sections ?? [], needYou: stores?.fleet.needYou ?? 0,
                loaded: stores?.fleet.loaded ?? false, now: stores?.fleet.orderedAt ?? Date()),
            hosts: stores?.hosts.hosts ?? [], thisMac: stores?.hosts.local, ready: stores?.hosts.ready ?? [],
            ignored: stores?.hosts.ignored ?? [], newDevices: stores?.hosts.anyNew ?? false,
            asks: model.asks, started: model.started, code: model.shownCode, ssh: model.ssh,
            toFinish: model.setup?.toFinish ?? 0, offer: model.offer, usage: model.usage, problem: model.problem, note: model.note,
            signingIn: model.signingIn, signInCode: model.signInCode?.userCode,
            updateReady: model.update != nil,
            member: { model.member($0) }, head: { model.head(of: $0) }, draft: { model.starting?.message },
            opened: opened)
    }

    /// The open agent's relatives, tabs and actions, for the bars
    /// around its chat.
    private var opened: OpenAgentBar? {
        guard model.place.surface == .agents, let agent = model.place.agent else { return nil }
        return OpenAgentBar(
            family: model.family(agent), files: model.chat?.filesTabs ?? [:], lookIn: { model.chat?.files },
            terminals: model.chat?.model.terminals,
            terminalTabs: model.chat?.terminalItems ?? [:], previewDevice: model.previewDevice(agent),
            browserTitles: model.browserTitles, actions: agentActions(agent))
    }

    private var actions: MainActions {
        MainActions(
            openProfile: { model.selected = $0 },
            signIn: { Task { await model.signInFromMenu() } },
            cancelSignIn: { model.cancelSignIn() },
            signOut: { Task { await model.signOut() } },
            finishSettingUp: { model.setup?.finishSettingUp() },
            dismissFinishing: { model.setup?.dismissFinishing() },
            dismissOffer: { model.dismiss($0) },
            openTrial: { model.openTrial() },
            restartToUpdate: { model.restartToUpdate() },
            newAgent: { model.newAgent() },
            newAgentOn: { model.newAgent(on: $0, in: $1) },
            files: { model.files(of: $0) }, showFiles: { model.place.browsingFiles = $0 }, here: here,
            search: { model.stores?.filterFleet(FleetFilter(words: $0, only: nil)) },
            act: { act, agent in Task { await model.request(act, on: agent) } },
            deleteWarning: { agent in
                guard let stores = model.stores else { return .failure(RuntimeFailure("amux isn’t running")) }
                return await stores.deleteWarning(agent).mapError { $0 }
            },
            dismissProblem: { model.dismissProblem() },
            dismissNote: { model.dismissNote() },
            reveals: { model.local($0) != nil },
            reveal: { agent in model.local(agent).map { model.reveal($0) } },
            folderApp: { model.folderApps.chosen.name },
            openFolder: { model.openFolder($0) },
            unpair: { await model.unpair($0, othersToo: $1) }, ignore: { model.ignore($0, $1) },
            lookAtDevices: { model.lookAtDevices($0) },
            pairing: PairingActions(
                pair: { model.pair($0) }, agree: { model.stores?.agreeToPair(introduce: $0) }, leave: { model.leavePairing() },
                answer: { model.answer($0, $1) }, showCode: { model.showCode(introduce: $0) }, hideCode: { model.hideCode() },
                getPro: { model.openTrial() }),
            ssh: SshActions(
                add: { model.addOverSsh($0) }, answer: { model.answerSsh($0) }, stop: { model.stopAdding() }))
    }
}

private struct SetupHost: View {
    @Bindable var setup: Setup
    let content: SetupContent

    var body: some View {
        SetupScreen(content: content, choices: $setup.choices, actions: setup.actions)
            .background(WindowFit(size: SetupWindowSize.size, after: MainWindowSize.first))
    }
}

/// Sizes the window to `size` while the view shows, centred, and to `after`
/// when it goes: setting up is a compact window, the app a large one.
private struct WindowFit: NSViewRepresentable {
    let size: CGSize
    let after: CGSize

    final class Fitting: NSView {
        var size = CGSize.zero
        var after = CGSize.zero
        private weak var fitted: NSWindow?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let window {
                guard fitted !== window else { return }
                fitted = window
                fit(window, to: size)
            } else if let fitted {
                fit(fitted, to: after)
                self.fitted = nil
            }
        }

        private func fit(_ window: NSWindow, to size: CGSize) {
            guard !window.styleMask.contains(.fullScreen) else { return }
            window.setContentSize(size)
            window.center()
        }
    }

    func makeNSView(context: Context) -> Fitting {
        let view = Fitting()
        view.size = size
        view.after = after
        return view
    }

    func updateNSView(_ view: Fitting, context: Context) {}
}

/// Hands over the window it is put in.
struct WindowReader: NSViewRepresentable {
    let read: @MainActor (NSWindow) -> Void

    final class Reading: NSView {
        var read: (@MainActor (NSWindow) -> Void)?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let window { read?(window) }
        }
    }

    func makeNSView(context: Context) -> Reading {
        let view = Reading()
        view.read = read
        return view
    }

    func updateNSView(_ view: Reading, context: Context) {}
}
