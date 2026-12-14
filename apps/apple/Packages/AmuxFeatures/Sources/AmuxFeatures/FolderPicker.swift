import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

/// Choosing a new agent's folder: the device's repositories and the folders
/// used lately, a field that finds one by its name or completes a path as it
/// is typed, and a walk through the device's folders from its home.
public struct FolderPicker: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    @Environment(\.dismiss) private var dismiss
    @Bindable var walk: FolderWalk
    let device: String
    /// What can be done with a folder held, where the device listed it.
    let menu: (FolderChoice) -> AnyView?
    let take: (FolderChoice) -> Void
    @State private var screen: CGFloat?
    @FocusState private var focused: Bool

    public init(
        walk: FolderWalk, device: String, menu: @escaping (FolderChoice) -> AnyView?,
        take: @escaping (FolderChoice) -> Void
    ) {
        self.walk = walk
        self.device = device
        self.menu = menu
        self.take = take
    }

    private var typed: Bool { !walk.words.trimmingCharacters(in: .whitespaces).isEmpty }
    private var walking: Bool { walk.inside != nil && !typed }

    public var body: some View {
        NavigationStack {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) { listing }
                    .padding(.bottom, Space.m)
            }
            .scrollIndicators(.hidden)
            .scrollDismissesKeyboard(.interactively)
            .background(Ground())
            .safeAreaBar(edge: .bottom) { foot }
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { screen = $0 }
            .toolbarTitleDisplayMode(.inline)
            .toolbarRole(.editor)
            .toolbar {
                if walking {
                    ToolbarItem(placement: .topBarLeading) {
                        BarButton(.chevronLeft, label: String(localized: "Back"), identifier: "new-agent.folder.up") {
                            walk.up()
                        }
                    }
                    ToolbarSpacer(.fixed, placement: .topBarLeading)
                }
                ToolbarItem(placement: .topBarLeading) {
                    BarTitle(title: title, screen: screen, buttons: walking ? 2 : 1) { Text(verbatim: device) }
                        .accessibilityElement(children: .combine)
                        .accessibilityAddTraits(.isHeader)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    BarButton(.x, label: String(localized: "Cancel"), identifier: "new-agent.folder.cancel") { dismiss() }
                }
            }
        }
        .tint(design.accentColor)
        .onAppear { walk.begin() }
        .onDisappear { walk.end() }
        .accessibilityElement(children: .contain)
        .reported("new-agent.folder", value: walk.choices?.inside?.path ?? walk.words)
    }

    private var title: String {
        guard walking, let inside = walk.choices?.inside else { return String(localized: "Folder") }
        return Self.name(inside)
    }

    private static func name(_ folder: FileCrumb) -> String { folder.name == "~" ? FolderWords.home : folder.name }

    // MARK: - What is offered

    @ViewBuilder
    private var listing: some View {
        if let choices = walk.choices {
            if let problem = choices.problem {
                FilesProblemNote(problem: problem, device: device, folder: true)
            } else {
                if !choices.folders.isEmpty {
                    if let heading = heading(choices) { ListHeading(title: heading) }
                    rows(choices.folders)
                }
                if !choices.recent.isEmpty {
                    ListHeading(title: FolderWords.recent)
                    rows(choices.recent)
                }
                if choices.loading {
                    FilesLoading()
                } else if choices.all.isEmpty, typed || walking {
                    note(empty(choices)).identified("new-agent.folder.none")
                }
            }
            if !walking, !FolderWords.isPath(walk.words) {
                Button { walk.browse() } label: {
                    HStack(spacing: 14) {
                        Icon(.folder, size: 20, fixed: true)
                            .foregroundStyle(design.inkMuted.color)
                            .frame(width: FolderChoiceRow.tile)
                        Text(verbatim: FilesWords.browse(device))
                            .designFont(.body, design)
                            .foregroundStyle(design.ink.color)
                            .frame(maxWidth: .infinity, alignment: .leading)
                        Icon(.chevronRight, size: 14).foregroundStyle(design.inkFaint.color)
                    }
                    .padding(.horizontal, design.metrics.gutter)
                    .frame(minHeight: 56)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.amuxPush)
                .padding(.top, choices.all.isEmpty ? 0 : 14)
                .identified("new-agent.folder.browse", label: FilesWords.browse(device))
            }
        } else {
            FilesLoading()
        }
    }

    private func heading(_ choices: FolderChoices) -> String? {
        if walking { return nil }
        if !typed { return FolderWords.repositories }
        return FolderWords.isPath(walk.words)
            ? choices.inside.map { FolderWords.inside($0.name) } : FolderWords.used(on: device)
    }

    private func empty(_ choices: FolderChoices) -> String {
        if let missing = choices.missing { return FolderWords.missing(missing, on: device) }
        return walking || FolderWords.isPath(walk.words) ? FolderWords.noFolders : FolderWords.unmatched
    }

    private func note(_ words: String) -> some View {
        Text(verbatim: words)
            .designFont(.body, design)
            .foregroundStyle(design.inkMuted.color)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, design.metrics.gutter)
            .padding(.vertical, 13)
    }

    private func rows(_ folders: [FolderChoice]) -> some View {
        ForEach(Array(folders.enumerated()), id: \.element.path) { index, folder in
            let browsed = walking || FolderWords.isPath(walk.words)
            if index > 0 { RowRule(leading: design.metrics.gutter + FolderChoiceRow.tile + 14) }
            HStack(spacing: 0) {
                Button { folder.takes ? pick(folder) : walk.open(folder) } label: {
                    FolderChoiceRow(folder: folder, browsed: browsed)
                }
                .buttonStyle(.amuxPush)
                .contextMenu { menu(folder) }
                .identified("new-agent.folder.row", label: folder.path, value: folder.takes ? "takes" : "opens")
                // A repository is taken by a tap, and looked into by its own
                // chevron.
                if browsed {
                    Button { walk.open(folder) } label: {
                        Icon(.chevronRight, size: 14)
                            .foregroundStyle(design.inkFaint.color)
                            .padding(.trailing, design.metrics.gutter)
                            .frame(minWidth: 52, minHeight: 48, alignment: .trailing)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.amuxControl)
                    .accessibilityLabel(String(localized: "Look in \(folder.plainName)"))
                    .identified("new-agent.folder.open", label: folder.path)
                }
            }
        }
    }

    private func pick(_ folder: FolderChoice) {
        take(folder)
        dismiss()
    }

    // MARK: - The foot

    /// Taking the folder looked in, over the field.
    private var foot: some View {
        VStack(spacing: Space.s) {
            if let folder = walk.choices?.take {
                let words = FilesWords.use(folder.plainName == "~" ? FolderWords.home : folder.plainName)
                Button { pick(folder) } label: { ActionLabel(words, kind: .primary, fill: true) }
                    .buttonStyle(.amuxControl)
                    .padding(.horizontal, design.metrics.gutter)
                    .identified("new-agent.folder.use", label: words)
            }
            SearchBar(
                prompt: String(localized: "Search, or type a path"), words: $walk.words, focused: $focused,
                searching: focused || typed, identifier: "new-agent.folder.search",
                submit: { if let folder = walk.choices?.take { pick(folder) } }
            ) {
                walk.words = ""
                focused = false
            }
        }
    }
}

/// A folder to start in. One used before has its repository's tile and its
/// whole path; one walked past is its name alone.
private struct FolderChoiceRow: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    let folder: FolderChoice
    let browsed: Bool

    static let tile: CGFloat = 30

    var body: some View {
        HStack(spacing: 14) {
            Group {
                if browsed, folder.mark == nil {
                    Icon(.folder, size: 20, fixed: true).foregroundStyle(design.inkMuted.color)
                } else {
                    RepositoryTileView(repository: folder.mark, size: browsed ? 22 : Self.tile)
                }
            }
            .frame(width: Self.tile)
            VStack(alignment: .leading, spacing: 1) {
                LitText(folder.name, .body)
                    .lineLimit(type.isAccessibilitySize ? 3 : 1)
                    .truncationMode(.middle)
                if !browsed {
                    Text(verbatim: folder.shown)
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkMuted.color)
                        .lineLimit(type.isAccessibilitySize ? 3 : 1)
                        .truncationMode(.head)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.leading, design.metrics.gutter)
        .padding(.trailing, browsed ? 0 : design.metrics.gutter)
        .padding(.vertical, 6)
        .frame(maxWidth: .infinity, minHeight: browsed ? 48 : 56, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}
