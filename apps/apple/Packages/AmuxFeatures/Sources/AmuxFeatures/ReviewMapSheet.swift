import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxReview
import AmuxValues
import AmuxWords
import SwiftUI

/// Everything a review changed, over the page: each folder over its files,
/// and a file opened to the definitions its change touches. Choosing any of
/// them goes there. The search at the bottom looks through the change alone.
public struct ReviewMapSheet: View {
    @Environment(\.design) private var design
    @Environment(\.dynamicTypeSize) private var type
    @Environment(\.dismiss) private var dismiss
    @Environment(\.phone) private var phone
    let chat: ChatMirror
    let id: ChatId
    let page: ReviewPageView
    /// The file at the top of the page behind.
    let reading: String?
    /// Files whose definitions show where they otherwise would not, or the
    /// other way.
    @State private var turned: Set<String> = []
    @State private var words = ""
    @State private var rev: UInt64?
    @State private var searching = false
    @FocusState private var focused: Bool

    public init(chat: ChatMirror, id: ChatId, page: ReviewPageView, reading: String?) {
        self.chat = chat
        self.id = id
        self.page = page
        self.reading = reading
    }

    private var hasQuery: Bool { !words.trimmingCharacters(in: .whitespaces).isEmpty }

    public var body: some View {
        NavigationStack {
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if hasQuery { results(page.found) } else { map }
                    }
                    .padding(.bottom, Space.m)
                }
                .scrollDismissesKeyboard(.immediately)
                .onAppear { if !hasQuery, let reading { scroll.scrollTo(reading, anchor: .center) } }
            }
            .background(Ground())
            .safeAreaBar(edge: .bottom) {
                SearchBar(
                    prompt: ChatWords.reviewSearch, words: $words, focused: $focused, searching: searching || focused,
                    identifier: "review.map.search"
                ) {
                    words = ""
                    searching = false
                    focused = false
                }
            }
            .navigationBarTitleDisplayMode(.inline)
            // The title is words on the bar alone, with no glass of its own
            // to keep rows from being read through it.
            .toolbarBackground(design.ground.color, for: .navigationBar)
            .toolbarBackgroundVisibility(.visible, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .principal) { title }
                ToolbarItem(placement: .cancellationAction) {
                    BarButton(.x, label: String(localized: "Close"), identifier: "review.map.close") { dismiss() }
                }
            }
        }
        .onChange(of: page.search.rev, initial: true) { _, now in
            guard now != rev else { return }
            rev = now
            words = page.search.words.text
            if !words.isEmpty { searching = true }
        }
        .onChange(of: words) { _, now in
            guard let rev, now != page.search.words.text else { return }
            phone.act(fieldTyped(field: .reviewSearch(id), words: AmuxAppCore.Words(text: now, files: []), rev: rev))
        }
        .onChange(of: focused) { if focused { searching = true } }
        .presentationDragIndicator(.hidden)
        .accessibilityElement(children: .contain)
        .reported("review.map", value: hasQuery ? "search" : "map")
    }

    private var title: some View {
        VStack(spacing: 0) {
            Text("Changes")
                .designFont(.bodyEmphasis, design)
                .foregroundStyle(design.ink.color)
            if let header = page.header {
                Text(verbatim: ChatWords.reviewCounts(header))
                    .designFont(.caption, design)
                    .monospacedDigit()
                    .foregroundStyle(design.inkMuted.color)
            }
        }
        .dynamicTypeSize(...DynamicTypeSize.xLarge)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private func leave(path: String, row: String?) {
        dismiss()
        phone.act(.review(id, .goTo(path: path, row: row)))
    }

    // MARK: - The map

    private enum MapItem {
        case folder(String)
        case file(ReviewMapFile, open: Bool?)
        case definition(path: String, ReviewOutlineEntry)
    }

    private func opens(_ file: ReviewMapFile) -> Bool { (file.path == reading) != turned.contains(file.path) }

    private var mapItems: [MapItem] {
        var items: [MapItem] = []
        var folder = ""
        for file in chat.parts.reviewMap {
            let cut = file.path.lastIndex(of: "/")
            let here = cut.map { String(file.path[..<$0]) } ?? ""
            if here != folder {
                folder = here
                if !here.isEmpty { items.append(.folder(here)) }
            }
            let open = file.outline.isEmpty ? nil : opens(file)
            items.append(.file(file, open: open))
            if open == true {
                items += file.outline.map { .definition(path: file.path, $0) }
            }
        }
        return items
    }

    @ViewBuilder private var map: some View {
        ForEach(Array(mapItems.enumerated()), id: \.offset) { _, item in
            switch item {
            case .folder(let path):
                Text(verbatim: path)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .lineLimit(1)
                    .truncationMode(.head)
                    .padding(.horizontal, design.metrics.gutter)
                    .padding(.top, 16)
                    .padding(.bottom, 4)
                    .accessibilityAddTraits(.isHeader)
            case .file(let file, let open): self.file(file, open: open).id(file.path)
            case .definition(let path, let entry): definition(entry, of: path)
            }
        }
    }

    private func file(_ file: ReviewMapFile, open: Bool?) -> some View {
        let name = (file.path as NSString).lastPathComponent
        let here = file.path == reading
        // At the largest text sizes what changed goes under the name.
        let layout = type.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2)) : AnyLayout(HStackLayout(spacing: 10))
        let summary = [
            ReviewWords.delta(file.added, file.removed),
            file.comments > 0 ? ChatWords.comments(Int(file.comments)) : nil,
            file.read ? String(localized: "Read") : nil,
        ].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: ", ")
        return HStack(spacing: 0) {
            Button {
                withAnimation(.snappy(duration: 0.2)) { _ = turned.formSymmetricDifference([file.path]) }
            } label: {
                Icon(.chevronRight, size: 16)
                    .foregroundStyle(design.inkFaint.color)
                    .rotationEffect(.degrees(open == true ? 90 : 0))
                    .frame(width: 40, height: 46)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.amuxControl)
            .opacity(open == nil ? 0 : 1)
            .disabled(open == nil)
            .accessibilityHidden(open == nil)
            .accessibilityLabel(open == true ? "Hide what changed in it" : "Show what changed in it")
            .identified("review.map.open", label: file.path, value: open == true ? "open" : "closed")
            Button { leave(path: file.path, row: nil) } label: {
                layout {
                    Text(verbatim: name)
                        .designFont(.body, design)
                        .strikethrough(file.status == .deleted)
                        .foregroundStyle(file.read ? design.inkMuted.color : design.ink.color)
                        .lineLimit(type.isAccessibilitySize ? 3 : 1)
                        .truncationMode(.middle)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    HStack(spacing: 10) {
                        if file.read {
                            Icon(.check, size: 16).foregroundStyle(design.inkFaint.color)
                        }
                        if file.comments > 0 {
                            HStack(spacing: 3) {
                                Icon(.messageSquareText, size: 15)
                                Text(verbatim: "\(file.comments)").designFont(.caption, design)
                            }
                            .foregroundStyle(design.accent.color)
                        }
                        Delta(added: file.added, removed: file.removed).designFont(.detail, design)
                    }
                }
                .monospacedDigit()
                .padding(.trailing, 12)
                .frame(minHeight: 46)
                .contentShape(Rectangle())
            }
            .buttonStyle(.amuxPush)
            .accessibilityLabel(file.path)
            .accessibilityValue(summary)
            .identified("review.map.file", label: file.path, value: here ? "reading" : nil)
        }
        .background {
            if here { RoundedRectangle(cornerRadius: 12, style: .continuous).fill(design.sunken.color) }
        }
        .padding(.horizontal, 8)
    }

    private func definition(_ entry: ReviewOutlineEntry, of path: String) -> some View {
        Button { leave(path: path, row: entry.target) } label: {
            HStack(spacing: 10) {
                (Text(verbatim: entry.word.isEmpty ? "" : entry.word + " ").foregroundStyle(design.inkFaint.color)
                    + Text(verbatim: entry.name).strikethrough(entry.gone).foregroundStyle(design.inkMuted.color))
                    .designFont(.detail, design)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Delta(added: entry.added, removed: entry.removed)
                    .designFont(.caption, design)
                    .monospacedDigit()
            }
            .padding(.leading, 48)
            .padding(.trailing, 20)
            .frame(minHeight: 40)
            .contentShape(Rectangle())
        }
        .buttonStyle(.amuxPush)
        .identified("review.map.definition", label: entry.name, value: ReviewWords.delta(entry.added, entry.removed))
    }

    // MARK: - What was searched for

    @ViewBuilder
    private func results(_ found: ReviewFound) -> some View {
        if found.files.isEmpty, found.definitions.isEmpty, found.lines.isEmpty {
            Text(ChatWords.reviewNothingFound)
                .designFont(.body, design)
                .foregroundStyle(design.inkMuted.color)
                .padding(.horizontal, design.metrics.gutter)
                .padding(.top, 18)
                .identified("review.map.nothing", label: ChatWords.reviewNothingFound)
        }
        if !found.files.isEmpty {
            ListHeading(title: ChatWords.reviewFoundFiles)
            ForEach(found.files, id: \.path) { file in
                row(path: file.path, target: nil, key: "f/\(file.path)", label: file.path) {
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 1) {
                            LitText(file.name, .body)
                            LitText(file.folder, .caption, ink: design.inkFaint).truncationMode(.head)
                        }
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        Delta(added: file.added, removed: file.removed).designFont(.detail, design)
                    }
                    .padding(.vertical, 8)
                }
            }
        }
        if !found.definitions.isEmpty {
            ListHeading(title: ChatWords.reviewFoundDefinitions)
            ForEach(Array(found.definitions.enumerated()), id: \.offset) { _, entry in
                row(path: entry.path, target: entry.target, key: entry.target, label: entry.path) {
                    HStack(spacing: 10) {
                        VStack(alignment: .leading, spacing: 1) {
                            HStack(spacing: 5) {
                                if !entry.word.isEmpty {
                                    Text(verbatim: entry.word)
                                        .designFont(.body, design)
                                        .foregroundStyle(design.inkFaint.color)
                                }
                                LitText(entry.name, .body)
                            }
                            Text(verbatim: entry.path)
                                .designFont(.caption, design)
                                .foregroundStyle(design.inkFaint.color)
                                .truncationMode(.head)
                        }
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        Delta(added: entry.added, removed: entry.removed).designFont(.detail, design)
                    }
                    .padding(.vertical, 8)
                }
            }
        }
        if !found.lines.isEmpty {
            ListHeading(title: ChatWords.reviewFoundLines, count: "\(found.count)")
            ForEach(Array(found.lines.enumerated()), id: \.offset) { at, line in
                if at == 0 || found.lines[at - 1].path != line.path {
                    Text(verbatim: line.path)
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkFaint.color)
                        .lineLimit(1)
                        .truncationMode(.head)
                        .padding(.horizontal, design.metrics.gutter)
                        .padding(.top, 8)
                }
                row(path: line.path, target: line.target, key: line.target, label: line.path) {
                    HStack(spacing: 8) {
                        Text(verbatim: line.added ? "+" : "\u{2212}")
                            .designFont(.monoSmall, design)
                            .foregroundStyle((line.added ? design.added : design.removed).color)
                        LitText(line.text, .monoSmall).lineLimit(1)
                        Spacer(minLength: 0)
                    }
                    .frame(minHeight: 40)
                }
            }
        }
    }

    private func row(
        path: String, target: String?, key: String, label: String, @ViewBuilder _ content: () -> some View
    ) -> some View {
        Button { leave(path: path, row: target) } label: {
            content()
                .monospacedDigit()
                .padding(.horizontal, design.metrics.gutter)
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.amuxPush)
        .identified("review.map.result", label: label, value: key)
    }
}
