import AmuxValues
import AmuxWords
import SwiftUI

/// The tool window's Review tab: the open agent's changes, to read and
/// comment on line by line. The tab and the toggle that closes it are on
/// the title row above.
///
/// Each time it shows it looks at the agent's review anew. The page stays
/// open behind another tab or chat, as it was left, until its tab closes.
public struct ChangesPane: View {
    let chat: any ChatSurface
    /// Opens a file of the review in Files, at a line of it.
    let wholeFile: @MainActor (_ path: String, _ line: UInt32?) -> Void
    /// Brings the chat back with its message to write; nil while it shows.
    let writeMessage: (@MainActor () -> Void)?

    public init(
        chat: any ChatSurface, wholeFile: @escaping @MainActor (_ path: String, _ line: UInt32?) -> Void = { _, _ in },
        writeMessage: (@MainActor () -> Void)? = nil
    ) {
        self.chat = chat
        self.wholeFile = wholeFile
        self.writeMessage = writeMessage
    }

    public var body: some View {
        Group {
            if let page = chat.reviewPage {
                let _ = page.reading.wholeFile = wholeFile
                ReviewPagePane(review: page, writeMessage: writeMessage)
            } else {
                Color.clear
            }
        }
        .onAppear { chat.openReviewPage() }
        // Another agent's chat is another review, looked at as it shows.
        .id(ObjectIdentifier(chat))
    }
}

/// A file's name in the text colour after its folder in a quieter one, so
/// the eye finds the file; its old path first when it moved.
struct FileName: View {
    let path: String
    let from: String?

    var body: some View {
        let folder = (path as NSString).deletingLastPathComponent
        let name = (path as NSString).lastPathComponent
        (Text(from.map { "\($0) → " } ?? "").foregroundStyle(Palette.textTertiary)
            + Text(folder.isEmpty ? "" : folder + "/").foregroundStyle(Palette.textTertiary)
            + Text(name).foregroundStyle(.primary).fontWeight(.medium))
            .font(.ui(.meta))
            .lineLimit(1)
            .truncationMode(.head)
    }
}
