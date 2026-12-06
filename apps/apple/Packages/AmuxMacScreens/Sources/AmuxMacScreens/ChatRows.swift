import AmuxValues
import Foundation

/// Layout constants for the native AppKit feed grid (`NativeFeedCells.swift`).
enum GridLine {
    /// The glyph's column, and where every grid row's text starts.
    static let cell: CGFloat = 18
    static let text: CGFloat = cell + 10
}

/// Helper extraction for review chips attached to a prompt.
enum PromptBubble {
    /// The reviews sent with the prompt.
    static func reviews(_ segments: [Segment]) -> [SentReviewChip.Sent] {
        segments.compactMap(review)
    }

    static func review(_ segment: Segment) -> SentReviewChip.Sent? {
        if case .attachment(.sentReview(let comments, let sent, let text)) = segment {
            return SentReviewChip.Sent(comments: comments, sent: sent, text: text)
        }
        return nil
    }
}

/// Model for a review chip sent into the chat: "Review · 3 comments".
enum SentReviewChip {
    struct Sent: Identifiable {
        let comments: UInt32
        let sent: SentReviewRef
        /// What the agent read, shown once the host holds none of the round.
        let text: String
        /// The review and the input that sent it name it: the host finds
        /// its round by the input.
        var id: String {
            [sent.reviewId, sent.inputId].map { bytes in
                bytes.map { String(format: "%02x", $0) }.joined()
            }.joined(separator: ".")
        }
    }
}

extension ExploreVerb {
    /// What a step of this kind is drawn with: reading a file looks
    /// different from searching for one, and both from the web.
    var symbol: String {
        switch self {
        case .read: "file-text"
        case .search: "search"
        case .list: "folder"
        case .fetch, .webSearch: "globe"
        }
    }
}

/// An opened command's output as the terminal shows a step's end: its last
/// lines, with how many came before them.
struct StepTail: Equatable {
    let lines: [String]
    /// The output's lines in all, of which `lines` are the last.
    let total: Int
    /// The output's start was dropped where it was recorded.
    let trimmed: Bool

    var earlier: Int { max(0, total - lines.count) }
}
