import AmuxCore
import AmuxMacScreens
import AmuxValues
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
                    detail
                } inspector: {
                    tools
                }
                .onChange(of: model.stores?.newAgent.created) { _, created in
                    if let created, model.starting != nil { model.started(created) }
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
            ChatPane(chat: chat, row: row, feed: model.feed, actions: agentActions(agent))
        } else if model.place.surface == .agents, model.place.agent == nil {
            newAgentPage
        } else if model.place.surface == .hosts, let id = model.place.host, let host = host(id) {
            hostPage(host, id: id)
        } else {
            EmptyCentre(surface: model.place.surface) { model.newAgent() }
        }
    }

    @ViewBuilder private var newAgentPage: some View {
        if let starting = model.starting {
            NewAgentPage(surface: starting)
        } else {
            Color.clear.onAppear { model.prepareNewAgent() }
        }
    }

    private func hostPage(_ host: HostView, id: [UInt8]) -> some View {
        HostPage(
            host: host,
            agents: model.stores?.fleet.rows.filter { $0.card.agent.host == id } ?? [],
            now: model.stores?.fleet.orderedAt ?? Date(),
            openAgent: { model.openChat($0) },
            revoke: { model.revoke($0) }
        )
        .id(id)
    }

    @ViewBuilder private var tools: some View {
        if let chat = model.chat, let agent = model.place.agent, model.toolsShown {
            if model.shownTool == .file, let file = chat.file {
                FilePane(
                    file: file, open: agentActions(agent).openFile,
                    here: model.isLocal(agent)
                        ? .init(edit: { model.openInEditor($0) }, reveal: { model.reveal($0) }) : nil)
            } else if model.shownTool == .terminal {
                TerminalPane(surface: chat.model, focus: $model.place.focusingTerminal) { link in
                    switch link.kind {
                    case .url: if let url = URL(string: link.target) { NSWorkspace.shared.open(url) }
                    case .path: agentActions(agent).openFile(FileLink(path: link.target, line: link.line))
                    }
                }
                .id(agent)
            } else {
                ChangesPane(chat: chat)
            }
        }
    }

    /// What the card and the chat can do about the open agent.
    private func agentActions(_ agent: AgentKey) -> AgentActions {
        let model = model
        // A provider subagent has no folder, so no changes pane to open:
        // the choice would only carry over to the next agent opened.
        return AgentActions(
            openChanges: { if model.row(agent)?.native != true { model.place.showReview() } },
            openAgent: { model.openChat($0) },
            openFile: { link in
                model.chat?.open(file: link)
                model.place.showFile()
            },
            closeFile: {
                model.chat?.closeFile()
                model.place.closedFile()
            },
            openTerminal: { model.place.showTerminal() },
            closeTerminal: {
                model.chat?.model.closeTerminal()
                model.place.closedTerminal()
            })
    }

    /// A host on the hosts surface, this Mac among them.
    private func host(_ id: [UInt8]) -> HostView? {
        guard let hosts = model.stores?.hosts else { return nil }
        return ([hosts.local].compactMap { $0 } + hosts.hosts).first { $0.hostId == id }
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
                sections: stores?.fleet.sections ?? [], loaded: stores?.fleet.loaded ?? false,
                now: stores?.fleet.orderedAt ?? Date()),
            hosts: stores?.hosts.hosts ?? [], thisMac: stores?.hosts.local,
            toFinish: model.setup?.toFinish ?? 0, problem: model.problem, note: model.note,
            signingIn: model.signingIn, signInCode: model.signInCode?.userCode,
            updateReady: model.update != nil,
            member: { model.member($0) }, head: { model.head(of: $0) },
            opened: opened)
    }

    /// The open agent's branch, changes, relatives and actions, for the
    /// bars around its chat.
    private var opened: OpenAgentBar? {
        guard model.place.surface == .agents, let agent = model.place.agent else { return nil }
        return OpenAgentBar(
            branch: model.chat?.frame?.git?.branch, changes: model.chat?.changes, family: model.family(agent),
            file: model.chat?.file?.name, terminals: model.chat?.model.terminals,
            terminal: model.chat?.model.terminalOnScreen, actions: agentActions(agent))
    }

    private var actions: MainActions {
        MainActions(
            openProfile: { model.selected = $0 },
            signIn: { Task { await model.signInFromMenu() } },
            cancelSignIn: { model.cancelSignIn() },
            signOut: { Task { await model.signOut() } },
            finishSettingUp: { model.setup?.finishSettingUp() },
            dismissFinishing: { model.setup?.dismissFinishing() },
            restartToUpdate: { model.restartToUpdate() },
            newAgent: { model.newAgent() },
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
            unpair: { model.revoke($0) })
    }
}

private struct SetupHost: View {
    @Bindable var setup: Setup
    let content: SetupContent

    var body: some View {
        SetupScreen(content: content, choices: $setup.choices, actions: setup.actions)
    }
}
