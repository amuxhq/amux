@_exported import AmuxPush
import Foundation

/// Lifts UniFFI `SaidData` into pure-Swift `AmuxPush.Said` so `AmuxPush` stays
/// completely free of Rust linkage while `SecondLine.said` carries `AmuxPush.Said`.
public func amuxLiftSaid(_ data: SaidData) -> AmuxPush.Said {
    switch data {
    case .ask(let key, let wants, let why, let more):
        return .ask(key: key, wants: amuxLiftWants(wants), why: why, more: more)
    case .signedOut:
        return .signedOut
    case .usageLimit(let resetsAtMs):
        return .usageLimit(resetsAtMs: resetsAtMs)
    case .failed(let message):
        return .failed(message: message)
    case .died(let detail):
        return .died(detail: detail)
    case .setUpProposed(let repository, let changes):
        return .setUpProposed(repository: repository, changes: changes)
    case .keyWanted(let key, let new, let changes, let command):
        return .keyWanted(key: key, new: new, changes: changes, command: command)
    case .sandboxStopped(let runsOn, let why):
        return .sandboxStopped(runsOn: runsOn, why: amuxLiftSandboxStop(why))
    case .terminalFinished(let terminal, let command, let exitCode, let durationMs):
        return .terminalFinished(
            terminal: terminal, command: command, exitCode: exitCode, durationMs: durationMs)
    }
}

public func amuxLowerSaid(_ said: AmuxPush.Said) -> SaidData {
    switch said {
    case .ask(let key, let wants, let why, let more):
        return .ask(key: key, wants: amuxLowerWants(wants), why: why, more: more)
    case .signedOut:
        return .signedOut
    case .usageLimit(let resetsAtMs):
        return .usageLimit(resetsAtMs: resetsAtMs)
    case .failed(let message):
        return .failed(message: message)
    case .died(let detail):
        return .died(detail: detail)
    case .setUpProposed(let repository, let changes):
        return .setUpProposed(repository: repository, changes: changes)
    case .keyWanted(let key, let new, let changes, let command):
        return .keyWanted(key: key, new: new, changes: changes, command: command)
    case .sandboxStopped(let runsOn, let why):
        return .sandboxStopped(runsOn: runsOn, why: amuxLowerSandboxStop(why))
    case .terminalFinished(let terminal, let command, let exitCode, let durationMs):
        return .terminalFinished(
            terminal: terminal, command: command, exitCode: exitCode, durationMs: durationMs)
    }
}

private func amuxLiftSandboxStop(_ why: SandboxStopData) -> AmuxPush.SandboxStop {
    switch why {
    case .key: .key
    case .plan: .plan
    case .refused: .refused
    case .neverAnswered: .neverAnswered
    case .gone: .gone
    }
}

private func amuxLowerSandboxStop(_ why: AmuxPush.SandboxStop) -> SandboxStopData {
    switch why {
    case .key: .key
    case .plan: .plan
    case .refused: .refused
    case .neverAnswered: .neverAnswered
    case .gone: .gone
    }
}

private func amuxLiftWants(_ data: WantsData) -> AmuxPush.Wants {
    switch data {
    case .run(let command):
        return .run(command: command)
    case .change(let path, let files, let created):
        return .change(path: path, files: files, created: created)
    case .use(let server, let tool):
        return .use(server: server, tool: tool)
    case .question(let text):
        return .question(text: text)
    case .plan(let title):
        return .plan(title: title)
    case .access(let reason):
        return .access(reason: reason)
    case .other(let server, let text):
        return .other(server: server, text: text)
    }
}

private func amuxLowerWants(_ wants: AmuxPush.Wants) -> WantsData {
    switch wants {
    case .run(let command):
        return .run(command: command)
    case .change(let path, let files, let created):
        return .change(path: path, files: files, created: created)
    case .use(let server, let tool):
        return .use(server: server, tool: tool)
    case .question(let text):
        return .question(text: text)
    case .plan(let title):
        return .plan(title: title)
    case .access(let reason):
        return .access(reason: reason)
    case .other(let server, let text):
        return .other(server: server, text: text)
    }
}

extension AgentNameProblem {
    public var rawValue: String {
        switch self {
        case .empty: "Empty"
        case .tooLong: "TooLong"
        case .characters: "Characters"
        }
    }
}

extension ReviewView {
    public var rawValue: String {
        switch self {
        case .all: "All"
        case .sinceLast: "SinceLast"
        }
    }
}

extension ReviewEmpty {
    public var rawValue: String {
        switch self {
        case .nothing: "Nothing"
        case .nothingSince: "NothingSince"
        }
    }
}
