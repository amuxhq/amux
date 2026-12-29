// The values of `crates/wire/src/said.rs`, as a push carries them. The tests
// here open what the daemon's own tests sealed, so the two can't differ.

import Foundation

public enum Said: Codable, Hashable, Sendable {
    /// The head ask.
    case ask(key: String, wants: Wants, why: String, more: UInt32)
    /// A turn stopped because the provider isn't signed in.
    case signedOut
    /// A turn stopped at a spent usage window; it resets at the latest reset
    /// of the windows that are, when the provider says.
    case usageLimit(resetsAtMs: Int64?)
    /// The provider's words for why its turn failed.
    case failed(message: String)
    /// The process ended unexpectedly: pushed, never on a row, which has the
    /// exit from the inventory.
    case died(detail: String)
    /// A long command in a terminal of the agent's workspace finished while
    /// nobody watched it: pushed, never on a row.
    case terminalFinished(terminal: String, command: String, exitCode: Int32?, durationMs: UInt64)
    /// An agent in a sandbox proposes how its repository is set up, or
    /// `changes` to that: pushed, never on a row.
    case setUpProposed(repository: String, changes: Bool)
    /// It asks its person to allow what takes a key, as whoever asks calls
    /// it, one to be pasted where it is `new`: to change something at the
    /// website `changes`, to run `command`, or to read where both are empty.
    case keyWanted(key: String, new: Bool, changes: String, command: String)
    /// Its sandbox can't start until its person does something: pushed, never
    /// on a row. `runsOn` is what the sandbox runs on: `boat`.
    case sandboxStopped(runsOn: String, why: SandboxStop)

    private enum Tag: String, CodingKey {
        case ask = "Ask"
        case usageLimit = "UsageLimit"
        case failed = "Failed"
        case died = "Died"
        case terminalFinished = "TerminalFinished"
        case setUpProposed = "SetUpProposed"
        case keyWanted = "KeyWanted"
        case sandboxStopped = "SandboxStopped"
    }

    private enum AskKeys: String, CodingKey {
        case key
        case wants
        case why
        case more
    }

    private enum UsageLimitKeys: String, CodingKey {
        case resetsAtMs = "resets_at_ms"
    }

    private enum FailedKeys: String, CodingKey {
        case message
    }

    private enum DiedKeys: String, CodingKey {
        case detail
    }

    private enum TerminalFinishedKeys: String, CodingKey {
        case terminal
        case command
        case exitCode = "exit_code"
        case durationMs = "duration_ms"
    }

    private enum SetUpProposedKeys: String, CodingKey {
        case repository
        case changes
    }

    private enum KeyWantedKeys: String, CodingKey {
        case key
        case new
        case changes
        case command
    }

    private enum SandboxStoppedKeys: String, CodingKey {
        case runsOn = "runs_on"
        case why
    }

    public init(from decoder: any Decoder) throws {
        if let _single = try? decoder.singleValueContainer(),
           let _name = try? _single.decode(String.self)
        {
            switch _name {
            case "SignedOut": self = .signedOut
            default:
                throw DecodingError.dataCorruptedError(
                    in: _single, debugDescription: "no Said is named \(_name)")
            }
            return
        }
        let _container = try decoder.container(keyedBy: Tag.self)
        guard _container.allKeys.count == 1, let _tag = _container.allKeys.first else {
            throw DecodingError.dataCorrupted(
                .init(
                    codingPath: decoder.codingPath,
                    debugDescription: "a Said names exactly one variant"))
        }
        switch _tag {
        case .ask:
            let _fields = try _container.nestedContainer(
                keyedBy: AskKeys.self, forKey: .ask)
            self = .ask(
                key: try _fields.decode(String.self, forKey: .key),
                wants: try _fields.decode(Wants.self, forKey: .wants),
                why: try _fields.decode(String.self, forKey: .why),
                more: try _fields.decode(UInt32.self, forKey: .more))
        case .usageLimit:
            let _fields = try _container.nestedContainer(
                keyedBy: UsageLimitKeys.self, forKey: .usageLimit)
            self = .usageLimit(
                resetsAtMs: try _fields.decodeIfPresent(Int64.self, forKey: .resetsAtMs))
        case .failed:
            let _fields = try _container.nestedContainer(
                keyedBy: FailedKeys.self, forKey: .failed)
            self = .failed(
                message: try _fields.decode(String.self, forKey: .message))
        case .died:
            let _fields = try _container.nestedContainer(
                keyedBy: DiedKeys.self, forKey: .died)
            self = .died(
                detail: try _fields.decode(String.self, forKey: .detail))
        case .terminalFinished:
            let _fields = try _container.nestedContainer(
                keyedBy: TerminalFinishedKeys.self, forKey: .terminalFinished)
            self = .terminalFinished(
                terminal: try _fields.decode(String.self, forKey: .terminal),
                command: try _fields.decode(String.self, forKey: .command),
                exitCode: try _fields.decodeIfPresent(Int32.self, forKey: .exitCode),
                durationMs: try _fields.decode(UInt64.self, forKey: .durationMs))
        case .setUpProposed:
            let _fields = try _container.nestedContainer(
                keyedBy: SetUpProposedKeys.self, forKey: .setUpProposed)
            self = .setUpProposed(
                repository: try _fields.decode(String.self, forKey: .repository),
                changes: try _fields.decode(Bool.self, forKey: .changes))
        case .keyWanted:
            let _fields = try _container.nestedContainer(
                keyedBy: KeyWantedKeys.self, forKey: .keyWanted)
            self = .keyWanted(
                key: try _fields.decode(String.self, forKey: .key),
                new: try _fields.decode(Bool.self, forKey: .new),
                changes: try _fields.decode(String.self, forKey: .changes),
                command: try _fields.decode(String.self, forKey: .command))
        case .sandboxStopped:
            let _fields = try _container.nestedContainer(
                keyedBy: SandboxStoppedKeys.self, forKey: .sandboxStopped)
            self = .sandboxStopped(
                runsOn: try _fields.decode(String.self, forKey: .runsOn),
                why: try _fields.decode(SandboxStop.self, forKey: .why))
        }
    }

    public func encode(to encoder: any Encoder) throws {
        switch self {
        case .ask(let key, let wants, let why, let more):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: AskKeys.self, forKey: .ask)
            try _fields.encode(key, forKey: .key)
            try _fields.encode(wants, forKey: .wants)
            try _fields.encode(why, forKey: .why)
            try _fields.encode(more, forKey: .more)
        case .signedOut:
            var _container = encoder.singleValueContainer()
            try _container.encode("SignedOut")
        case .usageLimit(let resetsAtMs):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: UsageLimitKeys.self, forKey: .usageLimit)
            try _fields.encodeIfPresent(resetsAtMs, forKey: .resetsAtMs)
        case .failed(let message):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: FailedKeys.self, forKey: .failed)
            try _fields.encode(message, forKey: .message)
        case .died(let detail):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: DiedKeys.self, forKey: .died)
            try _fields.encode(detail, forKey: .detail)
        case .terminalFinished(let terminal, let command, let exitCode, let durationMs):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(
                keyedBy: TerminalFinishedKeys.self, forKey: .terminalFinished)
            try _fields.encode(terminal, forKey: .terminal)
            try _fields.encode(command, forKey: .command)
            try _fields.encode(exitCode, forKey: .exitCode)
            try _fields.encode(durationMs, forKey: .durationMs)
        case .setUpProposed(let repository, let changes):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(
                keyedBy: SetUpProposedKeys.self, forKey: .setUpProposed)
            try _fields.encode(repository, forKey: .repository)
            try _fields.encode(changes, forKey: .changes)
        case .keyWanted(let key, let new, let changes, let command):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(
                keyedBy: KeyWantedKeys.self, forKey: .keyWanted)
            try _fields.encode(key, forKey: .key)
            try _fields.encode(new, forKey: .new)
            try _fields.encode(changes, forKey: .changes)
            try _fields.encode(command, forKey: .command)
        case .sandboxStopped(let runsOn, let why):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(
                keyedBy: SandboxStoppedKeys.self, forKey: .sandboxStopped)
            try _fields.encode(runsOn, forKey: .runsOn)
            try _fields.encode(why, forKey: .why)
        }
    }
}

/// What only the person can put right about a sandbox.
public enum SandboxStop: String, Codable, Hashable, Sendable {
    /// What it runs on takes the account's key no more.
    case key = "Key"
    /// The account's plan starts no more.
    case plan = "Plan"
    /// What it runs on won't have this one, at the size it is.
    case refused = "Refused"
    /// It started and never answered.
    case neverAnswered = "NeverAnswered"
    /// Its machine is there no more.
    case gone = "Gone"
}

public enum Wants: Codable, Hashable, Sendable {
    case run(command: String)
    case change(path: String, files: UInt32, created: Bool?)
    case use(server: String, tool: String)
    case question(text: String)
    /// The title is empty when the plan has none of its own.
    case plan(title: String)
    case access(reason: String)
    /// A form, a link or an ask this build cannot read: the provider's own
    /// sentence, and the server that sent it when one did.
    case other(server: String, text: String)

    private enum Tag: String, CodingKey {
        case run = "Run"
        case change = "Change"
        case use = "Use"
        case question = "Question"
        case plan = "Plan"
        case access = "Access"
        case other = "Other"
    }

    private enum RunKeys: String, CodingKey {
        case command
    }

    private enum ChangeKeys: String, CodingKey {
        case path
        case files
        case created
    }

    private enum UseKeys: String, CodingKey {
        case server
        case tool
    }

    private enum QuestionKeys: String, CodingKey {
        case text
    }

    private enum PlanKeys: String, CodingKey {
        case title
    }

    private enum AccessKeys: String, CodingKey {
        case reason
    }

    private enum OtherKeys: String, CodingKey {
        case server
        case text
    }

    public init(from decoder: any Decoder) throws {
        let _container = try decoder.container(keyedBy: Tag.self)
        guard _container.allKeys.count == 1, let _tag = _container.allKeys.first else {
            throw DecodingError.dataCorrupted(
                .init(
                    codingPath: decoder.codingPath,
                    debugDescription: "a Wants names exactly one variant"))
        }
        switch _tag {
        case .run:
            let _fields = try _container.nestedContainer(
                keyedBy: RunKeys.self, forKey: .run)
            self = .run(
                command: try _fields.decode(String.self, forKey: .command))
        case .change:
            let _fields = try _container.nestedContainer(
                keyedBy: ChangeKeys.self, forKey: .change)
            self = .change(
                path: try _fields.decode(String.self, forKey: .path),
                files: try _fields.decode(UInt32.self, forKey: .files),
                created: try _fields.decodeIfPresent(Bool.self, forKey: .created))
        case .use:
            let _fields = try _container.nestedContainer(
                keyedBy: UseKeys.self, forKey: .use)
            self = .use(
                server: try _fields.decode(String.self, forKey: .server),
                tool: try _fields.decode(String.self, forKey: .tool))
        case .question:
            let _fields = try _container.nestedContainer(
                keyedBy: QuestionKeys.self, forKey: .question)
            self = .question(
                text: try _fields.decode(String.self, forKey: .text))
        case .plan:
            let _fields = try _container.nestedContainer(
                keyedBy: PlanKeys.self, forKey: .plan)
            self = .plan(
                title: try _fields.decode(String.self, forKey: .title))
        case .access:
            let _fields = try _container.nestedContainer(
                keyedBy: AccessKeys.self, forKey: .access)
            self = .access(
                reason: try _fields.decode(String.self, forKey: .reason))
        case .other:
            let _fields = try _container.nestedContainer(
                keyedBy: OtherKeys.self, forKey: .other)
            self = .other(
                server: try _fields.decode(String.self, forKey: .server),
                text: try _fields.decode(String.self, forKey: .text))
        }
    }

    public func encode(to encoder: any Encoder) throws {
        switch self {
        case .run(let command):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: RunKeys.self, forKey: .run)
            try _fields.encode(command, forKey: .command)
        case .change(let path, let files, let created):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: ChangeKeys.self, forKey: .change)
            try _fields.encode(path, forKey: .path)
            try _fields.encode(files, forKey: .files)
            try _fields.encodeIfPresent(created, forKey: .created)
        case .use(let server, let tool):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: UseKeys.self, forKey: .use)
            try _fields.encode(server, forKey: .server)
            try _fields.encode(tool, forKey: .tool)
        case .question(let text):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: QuestionKeys.self, forKey: .question)
            try _fields.encode(text, forKey: .text)
        case .plan(let title):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: PlanKeys.self, forKey: .plan)
            try _fields.encode(title, forKey: .title)
        case .access(let reason):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: AccessKeys.self, forKey: .access)
            try _fields.encode(reason, forKey: .reason)
        case .other(let server, let text):
            var _container = encoder.container(keyedBy: Tag.self)
            var _fields = _container.nestedContainer(keyedBy: OtherKeys.self, forKey: .other)
            try _fields.encode(server, forKey: .server)
            try _fields.encode(text, forKey: .text)
        }
    }
}
