import AmuxValues
import Foundation

/// How the app words what it asks and shows itself around a chat's drawn page.
public enum ChatWords {
    /// Why a typed agent name will not do.
    public static func nameProblem(_ problem: AgentNameProblem) -> String {
        switch problem {
        case .empty: String(localized: "A name cannot be empty")
        case .tooLong: String(localized: "A name is at most 64 characters")
        case .characters: String(localized: "A name is lowercase letters, digits and hyphens, starting with a letter or digit")
        }
    }

    /// "4s", "1m 42s", "2h": whole seconds, rounded up. A tenth of a
    /// second is precision nobody reads a chat for, and rounding up keeps a
    /// turn that ran at all from claiming it took nothing.
    public static func duration(_ ms: Int64) -> String {
        let secs = (max(0, ms) + 999) / 1_000
        if secs < 60 { return "\(secs)s" }
        let mins = secs / 60
        if mins < 60 { return secs % 60 == 0 ? "\(mins)m" : "\(mins)m \(secs % 60)s" }
        return mins % 60 == 0 ? "\(mins / 60)h" : "\(mins / 60)h \(mins % 60)m"
    }

    /// "12 KB", "3.4 MB", "900 B".
    public static func bytes(_ size: UInt64) -> String {
        switch size {
        case ..<1_024: "\(size) B"
        case ..<1_048_576: "\(size / 1_024) KB"
        default: String(format: "%.1f MB", Double(size) / 1_048_576)
        }
    }

    /// An attachment as its chip names it, from the reference alone.
    public static func chip(_ view: AttachmentView) -> String {
        let (name, detail) = chipParts(view)
        return detail.isEmpty ? name : name + " · " + detail
    }

    /// A chip's name and what it measures, apart: at a large text size the
    /// name wraps and the size goes under it, and neither cuts the other.
    public static func chipParts(_ view: AttachmentView) -> (name: String, detail: String) {
        switch view {
        case .image(let blob), .video(let blob), .file(let blob):
            return (blob.name, bytes(blob.size))
        case .text(let name, let lines, _):
            let title = name.isEmpty || isPastedName(name) ? String(localized: "Pasted text") : name
            return (title, lines == 1 ? String(localized: "1 line") : String(localized: "\(lines) lines"))
        case .sentReview(let comments, _, _):
            return (
                String(localized: "Review"),
                comments == 1 ? String(localized: "1 comment") : String(localized: "\(comments) comments")
            )
        case .page(let title, let comments, _):
            return (
                title,
                comments == 1 ? String(localized: "1 comment") : String(localized: "\(comments) comments")
            )
        case .terminal(let card):
            return (card.command.isEmpty ? card.name : "$ " + card.command, TerminalWords.outcome(card))
        case .empty:
            return (String(localized: "Attachment"), "")
        }
    }

    private static func isPastedName(_ name: String) -> Bool {
        guard name.hasPrefix("pasted-") else { return false }
        let suffix = name.dropFirst("pasted-".count)
        return !suffix.isEmpty && suffix.allSatisfy(\.isASCII) && suffix.allSatisfy(\.isNumber)
    }

    public static func chipGlyph(_ view: AttachmentView) -> AmuxIcon {
        switch view {
        case .image: .image
        case .video: .play
        case .file: .file
        case .text: .fileText
        case .sentReview: .messageSquareText
        case .page: .globe
        case .terminal: .terminal
        case .empty: .paperclip
        }
    }

    /// What settling an agent that cannot be resumed does, said before it
    /// is done: its program cannot reopen the conversation, so settling
    /// ends it for good rather than putting it aside.
    public static func settleEndsForGood(provider: String) -> String {
        String(localized: "\(provider) can’t reopen this conversation, so settling ends it for good.")
    }

    public static func files(_ count: Int) -> String {
        count == 1 ? String(localized: "1 file") : String(localized: "\(count) files")
    }

    /// "4 files, 18 added, 28 removed": the counts as a sentence to hear.
    public static func changes(files: Int, added: UInt32, removed: UInt32) -> String {
        String(localized: "\(Self.files(files)), \(added) added, \(removed) removed")
    }

    /// The chip's ✕ asks this before the drafts go.
    public static func discardDrafts(_ count: UInt32) -> String {
        count == 1
            ? String(localized: "Discard 1 draft?")
            : String(localized: "Discard \(count) drafts?")
    }

    public static let discardDraftsDetail = String(
        localized: "Comments not yet sent are deleted. Sent comments stay.")

    public static let startOverQuestion = String(localized: "Start the review over?")

    public static let startOverDetail = String(
        localized: "Every comment on it is deleted, sent or not, and the next look is a first look. The chat keeps what was sent.")

    public static let deleteCommentQuestion = String(localized: "Delete this comment?")

    public static let deleteCommentDetail = String(localized: "This can’t be undone.")

    /// What closing an agent cuts short, mapped 1:1 from Rust's closed
    /// `SettleCuts` enum to whole localized sentences (zero `" and "` glue).
    public static func closeCuts(name: String, _ warning: SettleWarning) -> String? {
        guard let cuts = warning.cutsSummary else { return nil }
        return closeCuts(name: name, cuts)
    }

    /// Formats one `SettleCuts` combination as a whole localized sentence.
    public static func closeCuts(name: String, _ cuts: SettleCuts) -> String {
        switch cuts {
        case .working:
            String(localized: "\(name) is working.")
        case .workingAndJobs(let jobs):
            jobs == 1
                ? String(localized: "\(name) is working and has 1 background job.")
                : String(localized: "\(name) is working and has \(jobs) background jobs.")
        case .workingAndSubagents(let subagents):
            subagents == 1
                ? String(localized: "\(name) is working and has 1 subagent.")
                : String(localized: "\(name) is working and has \(subagents) subagents.")
        case .workingAndBoth(let jobs, let subagents):
            switch (jobs == 1, subagents == 1) {
            case (true, true):
                String(localized: "\(name) is working and has 1 background job and 1 subagent.")
            case (true, false):
                String(localized: "\(name) is working and has 1 background job and \(subagents) subagents.")
            case (false, true):
                String(localized: "\(name) is working and has \(jobs) background jobs and 1 subagent.")
            case (false, false):
                String(localized: "\(name) is working and has \(jobs) background jobs and \(subagents) subagents.")
            }
        case .needsYou:
            String(localized: "\(name) needs you mid-turn.")
        case .needsYouAndJobs(let jobs):
            jobs == 1
                ? String(localized: "\(name) needs you mid-turn and has 1 background job.")
                : String(localized: "\(name) needs you mid-turn and has \(jobs) background jobs.")
        case .needsYouAndSubagents(let subagents):
            subagents == 1
                ? String(localized: "\(name) needs you mid-turn and has 1 subagent.")
                : String(localized: "\(name) needs you mid-turn and has \(subagents) subagents.")
        case .needsYouAndBoth(let jobs, let subagents):
            switch (jobs == 1, subagents == 1) {
            case (true, true):
                String(localized: "\(name) needs you mid-turn and has 1 background job and 1 subagent.")
            case (true, false):
                String(localized: "\(name) needs you mid-turn and has 1 background job and \(subagents) subagents.")
            case (false, true):
                String(localized: "\(name) needs you mid-turn and has \(jobs) background jobs and 1 subagent.")
            case (false, false):
                String(localized: "\(name) needs you mid-turn and has \(jobs) background jobs and \(subagents) subagents.")
            }
        case .jobs(let jobs):
            jobs == 1
                ? String(localized: "\(name) has 1 background job.")
                : String(localized: "\(name) has \(jobs) background jobs.")
        case .subagents(let subagents):
            subagents == 1
                ? String(localized: "\(name) has 1 subagent.")
                : String(localized: "\(name) has \(subagents) subagents.")
        case .jobsAndSubagents(let jobs, let subagents):
            switch (jobs == 1, subagents == 1) {
            case (true, true):
                String(localized: "\(name) has 1 background job and 1 subagent.")
            case (true, false):
                String(localized: "\(name) has 1 background job and \(subagents) subagents.")
            case (false, true):
                String(localized: "\(name) has \(jobs) background jobs and 1 subagent.")
            case (false, false):
                String(localized: "\(name) has \(jobs) background jobs and \(subagents) subagents.")
            }
        }
    }

    /// What settling ends for good, when nothing can reopen the agent's
    /// conversation; nil when a message resumes it.
    public static func settleEndsForGood(provider: String, _ warning: SettleWarning) -> String? {
        warning.endsForGood ? settleEndsForGood(provider: provider) : nil
    }

    /// A file's counts with a zero side left out: "+20", "−12", "+25 −8".
    public static func counts(added: UInt32, removed: UInt32) -> String {
        [added > 0 ? "+\(added)" : nil, removed > 0 ? "\u{2212}\(removed)" : nil]
            .compactMap { $0 }.joined(separator: " ")
    }

    /// What stopping a subagent from its own chat leaves alone.
    public static let stopSubagentLeaves = String(localized: "The agent that started it carries on without it.")

    /// "4 subagents".
    public static func subagentGroup(_ count: UInt32) -> String {
        count == 1 ? String(localized: "1 subagent") : String(localized: "\(count) subagents")
    }
}

extension SettleWarning {
    /// Settling ends the conversation for good: nothing resumes it. A
    /// provider's subagent goes with its parent, so it never loses anything.
    public var endsForGood: Bool { !resumable && !providerSubagent }
}
