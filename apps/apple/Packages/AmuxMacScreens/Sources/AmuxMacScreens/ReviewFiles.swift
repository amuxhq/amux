import AmuxValues
import AmuxWords
import SwiftUI

/// The files a review lists, under their folders, in the page's own order.
struct ReviewFiles: Equatable {
    struct File: Equatable, Identifiable {
        /// Its row in the list. Not its head's key: the page's scrolling
        /// goes by that, and would move the list to it too.
        struct ID: Hashable { let key: String }

        /// Its head's row in the page, which the list goes to.
        let key: String
        var id: ID { ID(key: key) }
        let head: ReviewFileHead
        var name: String { (head.path as NSString).lastPathComponent }
    }

    struct Folder: Equatable, Identifiable {
        /// Empty for the repository's top.
        let path: String
        var files: [File]
        var id: String { files.first?.key ?? path }
    }

    let folders: [Folder]
    var count: Int { folders.reduce(0) { $0 + $1.files.count } }

    init(_ rows: [ReviewRow]) {
        var folders: [Folder] = []
        for row in rows {
            guard case .file(let head) = row.of else { continue }
            let path = (head.path as NSString).deletingLastPathComponent
            let file = File(key: row.key, head: head)
            if folders.last?.path == path {
                folders[folders.count - 1].files.append(file)
            } else {
                folders.append(Folder(path: path, files: [file]))
            }
        }
        self.folders = folders
    }

    /// O(F) initializer from pre-segmented file sections (avoids scanning all
    /// code rows on every update).
    init(_ sections: [ReviewSectionSnapshot]) {
        var folders: [Folder] = []
        folders.reserveCapacity(sections.count)
        for section in sections {
            guard let first = section.rows.first, case .file(let head) = first.of else { continue }
            let path = (head.path as NSString).deletingLastPathComponent
            let file = File(key: first.key, head: head)
            if folders.last?.path == path {
                folders[folders.count - 1].files.append(file)
            } else {
                folders.append(Folder(path: path, files: [file]))
            }
        }
        self.folders = folders
    }

    /// The narrowest pane that has room for the list beside the code.
    static let room: CGFloat = 800
    static let column: CGFloat = 248
    static let floating: CGFloat = 280
}

/// Which file the page is at. Observed by the list of files alone, so the
/// page scrolling past a head redraws nothing but the list.
@MainActor
@Observable
final class FollowedFile {
    /// The file whose head stands at the top of the page, by its row's key.
    @ObservationIgnored var top: String? { didSet { light() } }
    /// The file the person went to from the list. It stays lit until they
    /// scroll: near the page's end its head can't reach the top.
    @ObservationIgnored private(set) var held: String? { didSet { light() } }
    @ObservationIgnored private var heldSince = ContinuousClock.now
    private(set) var current: String?
    /// The file gone to was folded, and its rows are on their way.
    @ObservationIgnored var unfolding = false

    func hold(_ file: String) {
        held = file
        heldSince = .now
    }

    /// The page moved. Right after a file is gone to, that is the page on
    /// its way there; later, it is the reader, by whatever they scroll with.
    func moved() {
        if held != nil, heldSince.duration(to: .now) > .milliseconds(300) { held = nil }
    }

    private func light() {
        let file = held ?? top
        if current != file { current = file }
    }
}

/// The review's files, each a row that goes to it: its lines, its comments,
/// whether it is new, struck through where it was deleted, and quiet where
/// the page starts it folded. The one at the top of the page is lit.
struct ReviewFileList: View {
    let files: ReviewFiles
    let following: FollowedFile
    let open: @MainActor (ReviewFiles.File) -> Void

    private var current: String? { following.current ?? files.folders.first?.files.first?.key }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(files.folders) { folder in
                        if !folder.path.isEmpty {
                            Text(folder.path)
                                .font(.ui(.caption))
                                .foregroundStyle(Palette.textTertiary)
                                .lineLimit(1)
                                .truncationMode(.head)
                                .padding(.horizontal, 8)
                                .padding(.top, 9)
                                .padding(.bottom, 3)
                                .help(folder.path)
                        }
                        ForEach(folder.files) { file in
                            Row(file: file, current: file.key == current) { open(file) }
                        }
                    }
                }
                .padding(6)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollBounceBehavior(.basedOnSize)
            // Follows the page down a list longer than the pane.
            .onChange(of: current) { _, current in
                if let current { proxy.scrollTo(ReviewFiles.File.ID(key: current)) }
            }
        }
    }

    private struct Row: View {
        let file: ReviewFiles.File
        let current: Bool
        let open: @MainActor () -> Void
        @State private var hovering = false

        private var head: ReviewFileHead { file.head }
        private var quiet: Bool { head.status == .deleted || !head.flags.isEmpty }

        var body: some View {
            Button(action: open) {
                HStack(spacing: 6) {
                    Text(file.name)
                        .strikethrough(head.status == .deleted)
                        .foregroundStyle(quiet ? Palette.textTertiary : Palette.text)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Spacer(minLength: 4)
                    HStack(spacing: 5) {
                        if head.comments > 0 {
                            HStack(spacing: 3) {
                                Icon(.messageSquareText, size: 12, optical: false)
                                Text("\(head.comments)")
                            }
                            .foregroundStyle(Palette.textSecondary)
                        }
                        if head.status == .added { Text("new").foregroundStyle(Palette.added) }
                        if head.added > 0 { Text("+\(head.added)").foregroundStyle(Palette.added) }
                        if head.removed > 0 { Text("−\(head.removed)").foregroundStyle(Palette.removed) }
                    }
                    .font(.ui(.caption))
                    .monospacedDigit()
                    .fixedSize()
                }
                .font(.ui(.body))
                .padding(.horizontal, 8)
                .frame(height: 26)
                .background(
                    RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
                        .fill(current ? Palette.pressed : hovering ? Palette.hover : .clear))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .onHover { hovering = $0 }
            .help(head.path)
            .accessibilityAddTraits(current ? .isSelected : [])
        }
    }
}
