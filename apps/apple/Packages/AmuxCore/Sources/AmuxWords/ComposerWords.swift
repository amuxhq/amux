import AmuxAppCore
import AmuxValues
import Foundation

/// What a composer says above its field: why something was not sent,
/// attached or done.
extension ChatWords {
    /// `agent` is the program's name, as its host gives it.
    public static func notice(_ notice: Notice, agent: String?) -> String {
        switch notice {
        case .notSent(let refused): notSent(refused)
        case .notAttached(let file): notAttached(file)
        case .noLongerWaiting: String(localized: "The agent had already started on it.")
        case .notConfirmed: notConfirmed
        case .noSuchCommand(let command, let offered, let hint):
            noSuchCommand(command, offered: offered, hint: hint, agent: agent)
        case .noSuchValue(let command, let value, let offered):
            noSuchValue(command, value: value, offered: offered)
        case .notRunning(let command): notRunning(command)
        case .notRenamed(let why): String(localized: "Not renamed: \(why)")
        case .notRestarted(let why): String(localized: "Not started again: \(why)")
        }
    }

    private static func notAttached(_ file: NotAttached) -> String {
        switch file.why {
        case .tooLarge(let limit): 
            String(localized: "\(file.name) is not attached because it is over the \(Int(limit)) MB limit for attachments.")
        case .noImages: String(localized: "This agent takes no images.")
        case .failed(let why): String(localized: "\(file.name) is not attached: \(why)")
        }
    }

    private static func notRunning(_ command: ClientCommand) -> String {
        switch command {
        case .model: String(localized: "The model can be changed once the agent runs.")
        case .effort: String(localized: "The effort can be changed once the agent runs.")
        case .rename: String(localized: "The agent can be renamed once it runs.")
        }
    }

    /// "Codex does not run /status here. It runs /compact, /clear." or, for a
    /// skill, "Codex takes a skill as a mention: type $lint."
    public static func noSuchCommand(
        _ command: String, offered: [String], hint: String? = nil, agent named: String?
    ) -> String {
        let name = command.hasPrefix("/") ? command : "/" + command
        let agent = named.flatMap { $0.isEmpty ? nil : $0 } ?? String(localized: "This agent")
        if let hint { return String(localized: "\(agent) takes a skill as a mention: type \(hint).") }
        let runs = offered.map { $0.hasPrefix("/") || $0.hasPrefix("$") ? $0 : "/" + $0 }
        guard !runs.isEmpty else { return String(localized: "\(agent) does not run \(name) here.") }
        return String(localized: "\(agent) does not run \(name) here. It runs \(runs.joined(separator: ", ")).")
    }

    /// "No model named fast. It offers sonnet, opus."
    public static func noSuchValue(_ command: ClientCommand, value: String, offered: [String]) -> String {
        let list = offered.joined(separator: ", ")
        switch command {
        case .effort:
            return offered.isEmpty
                ? String(localized: "No effort level named \(value).")
                : String(localized: "No effort level named \(value). It offers \(list).")
        default:
            return offered.isEmpty
                ? String(localized: "No model named \(value).")
                : String(localized: "No model named \(value). It offers \(list).")
        }
    }

    /// Why an input was not sent, as a notice.
    public static func notSent(_ refused: Refusal) -> String {
        String(localized: "Not sent: \(refusal(refused))")
    }

    /// Why the agent or its host refused an input: the refusal's own words
    /// when it has them.
    public static func refusal(_ refused: Refusal) -> String {
        if let detail = refused.detail { return detail }
        return switch refused.reason {
        case .exited: String(localized: "it had exited")
        case .exiting: String(localized: "it was exiting")
        case .agentClosed: String(localized: "it is settled")
        case .draining: String(localized: "its device is shutting down")
        case .hostUnreachable: String(localized: "its device is away")
        case .unsupported: String(localized: "this agent can’t take it")
        case .closedAsk: String(localized: "the ask had already closed")
        case .notQueued: String(localized: "it was no longer queued")
        case .tooLong: String(localized: "it is longer than the agent takes")
        case .unspecified: String(localized: "it was refused")
        }
    }

    /// What was asked of the agent and not done, and why, or that it may not
    /// have been.
    public static func notDone(_ view: NotDoneView) -> String {
        guard let why = view.why.map(refusal) else {
            return switch view.asked {
            case .stop: String(localized: "The agent may not have stopped")
            case .set(.model(let model)): String(localized: "The model may not have changed to \(model)")
            case .set(.effort(let effort)): String(localized: "The effort may not have changed to \(effort)")
            case .set: String(localized: "The setting may not have changed")
            }
        }
        return switch view.asked {
        case .stop: String(localized: "The agent didn’t stop: \(why)")
        case .set(.model(let model)): String(localized: "The model didn’t change to \(model): \(why)")
        case .set(.effort(let effort)): String(localized: "The effort didn’t change to \(effort): \(why)")
        case .set: String(localized: "The setting didn’t change: \(why)")
        }
    }

    public static let notConfirmed = String(
        localized: "The connection dropped before the agent answered.")
}
