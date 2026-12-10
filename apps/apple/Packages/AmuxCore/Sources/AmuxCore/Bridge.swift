import AmuxValues
import AmuxWords
import Foundation

extension Bridge {
    /// The version of the Rust library this build linked.
    public static var version: String {
        AmuxCore.version()
    }

    /// Every byte this process has received from the hosts it reaches.
    public static var bytesReceived: UInt64 {
        AmuxCore.bytesReceived()
    }

    public static func agentNameProblem(_ name: String) -> AgentNameProblem? {
        AmuxCore.agentNameProblem(name: name)
    }

    public static func newAgentSettings(catalogue: Catalogue, chosen: NewAgentChoices) -> SettingsView {
        AmuxCore.newAgentSettings(catalogue: catalogue, chosen: chosen)
    }

    public static func newAgentPick(
        catalogue: Catalogue, chosen: NewAgentChoices, pick: NewAgentPick
    ) -> NewAgentChoices {
        AmuxCore.newAgentPick(catalogue: catalogue, chosen: chosen, pick: pick)
    }

    public static func onboardingNext(
        onboarding: OnboardingState, after: SetupStep?, run: SetupRun
    ) -> SetupStep? {
        AmuxCore.onboardingNext(onboarding: onboarding, after: after, run: run)
    }

    public static func formProblems(fields: [FormField], values: [FormValue]) -> [FormProblem] {
        AmuxCore.formProblems(fields: fields, values: values)
    }

    public static func askInit(
        spec: AskSpec, kept: AskDraft?, preselectRecommended: Bool = false
    ) -> AskTransition {
        AmuxCore.askInit(spec: spec, kept: kept, preselectRecommended: preselectRecommended)
    }

    public static func askReduce(
        spec: AskSpec, draft: AskDraft, event: AskEvent
    ) -> AskTransition {
        AmuxCore.askReduce(spec: spec, draft: draft, event: event)
    }

    public static func commandMatches(commands: [CommandView], draft: String) -> [CommandMatch] {
        AmuxCore.commandMatches(commands: commands, draft: draft)
    }

    public static func highlightBlock(
        code: String, info: String, streaming: Bool
    ) -> HighlightedCode {
        AmuxCore.highlightBlock(code: code, info: info, streaming: streaming)
    }

    public static func highlightPatch(path: String, hunks: [PatchHunk]) -> HighlightedCode {
        AmuxCore.highlightPatch(path: path, hunks: hunks)
    }

    public static func highlightFile(path: String, text: String) -> HighlightedCode {
        AmuxCore.highlightFile(path: path, text: text)
    }

    /// A new agent with its id and its first message's chosen, for its chat
    /// to open at once with the message drawn as sent; create its `agent`.
    public static func starting(_ agent: NewAgent) -> StartingAgent {
        AmuxCore.startingAgent(agent: agent)
    }

    public static func pastesAsAttachment(_ pasted: String) -> Bool {
        AmuxCore.pastesAsAttachment(pasted: pasted)
    }

    /// `draft` with `words` quoted at its end, as every client quotes a
    /// reply.
    public static func quoteReply(draft: String, words: String) -> String {
        AmuxCore.quoteReply(draft: draft, words: words)
    }

    public static var attachmentLimit: UInt64 {
        AmuxCore.attachmentLimit()
    }

    public static func install(_ options: InstallOptions) -> Result<Installed, RuntimeFailure> {
        do {
            return .success(try AmuxCore.install(options: options))
        } catch {
            return .failure(Bridge.failure(error))
        }
    }

    public static func checkForUpdate(_ check: UpdateCheck) -> Result<AppUpdate?, RuntimeFailure> {
        do {
            return .success(try AmuxCore.checkForUpdate(check: check))
        } catch {
            return .failure(Bridge.failure(error))
        }
    }

    public static func account(_ request: AccountRequest) -> AccountReply {
        AmuxCore.accountRequest(request: request)
    }

    public static func subscriptionsPage(_ source: PurchaseSource) -> String? {
        AmuxCore.subscriptionsPage(source: source)
    }
}

extension Result where Failure == RuntimeFailure {
    /// The answer, or nil when there was none.
    public var answer: Success? { try? get() }
}

extension CodeHighlighting {
    /// Code coloured by the shared view, through the UniFFI bridge.
    public static let bridge = CodeHighlighting { request in
        switch request {
        case .block(let code, let info, let streaming):
            Bridge.highlightBlock(code: code, info: info, streaming: streaming)
        case .patch(let path, let hunks):
            Bridge.highlightPatch(path: path, hunks: hunks)
        case .file(let path, let text):
            Bridge.highlightFile(path: path, text: text)
        }
    }
}
