import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// Where a new agent runs, its device and its folder picked together, as
/// the core's chooser has them: the places down the left (every device,
/// then each) and the folders beside them. One field finds a folder by its
/// name, or completes a path as it is typed; Browse walks from home.
///
/// The panel keeps one size whatever it lists, as the model picker does.
/// The keys do what the pointer does: the arrows move what Return takes,
/// Return takes it, Tab looks in it, and with nothing typed so does the
/// right arrow, the left one going back up.
struct PlacePicker: View {
    let folders: FoldersView
    let profile: ByteKey
    /// Each device's platform, for its mark.
    let devices: [DeviceChoice]
    @Environment(\.desk) private var desk

    static let height: CGFloat = 400
    static let deviceWidth: CGFloat = 158
    static let folderWidth: CGFloat = 402

    var body: some View {
        VStack(spacing: 0) {
            field
            Rectangle().fill(Palette.line).frame(height: 1)
            HStack(spacing: 0) {
                if folders.places.count > 1 {
                    deviceColumn
                    Rectangle().fill(Palette.line).frame(width: 1)
                }
                folderColumn.frame(width: Self.folderWidth)
            }
        }
        .font(.ui(.body))
        .frame(height: Self.height)
    }

    private func act(_ act: FoldersAct) { desk.act(.newAgent(profile, .folders(act))) }

    /// The place whose folders show, for the words that name it.
    private var shown: FolderPlace? { folders.places.first(where: \.shown) }

    private var typed: Bool { !folders.words.words.text.isEmpty }

    // MARK: - The field

    private var field: some View {
        HStack(spacing: 8) {
            Icon(.search, size: 15).foregroundStyle(Palette.textSecondary)
            FolderWordsField(
                profile: profile, given: folders.words,
                prompt: folders.places.count > 1 ? "Search every device, or type a path" : "Search folders, or type a path"
            )
            .onKeyPress(.downArrow) { act(.move(1)); return .handled }
            .onKeyPress(.upArrow) { act(.move(-1)); return .handled }
            .onKeyPress(.return) { desk.press(folders.enter); return .handled }
            .onKeyPress(.escape) { act(.close); return .handled }
            .onKeyPress(.tab) { look() }
            // With words typed, they move the caret among them.
            .onKeyPress(.rightArrow) { typed ? .ignored : look() }
            .onKeyPress(.leftArrow) {
                guard !typed, folders.up.ready != nil else { return .ignored }
                desk.press(folders.up)
                return .handled
            }
        }
        .padding(.horizontal, 14)
        .frame(height: 42)
    }

    private func look() -> KeyPress.Result {
        guard folders.lookIn.ready != nil else { return .ignored }
        desk.press(folders.lookIn)
        return .handled
    }

    // MARK: - The places

    private var deviceColumn: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 1) {
                ForEach(Array(folders.places.enumerated()), id: \.offset) { index, place in
                    DeviceRow(
                        symbol: symbol(place), name: place.name, shown: place.shown, online: place.reachable,
                        count: place.found.map(Int.init)
                    ) { desk.press(place.show) }
                    .disabled(place.show.ready == nil && !place.shown)
                    if place.device == nil, index == 0 {
                        Rectangle().fill(Palette.line).frame(height: 1).padding(.horizontal, 8).padding(.vertical, 6)
                    }
                }
            }
            .padding(6)
        }
        .scrollIndicators(.automatic)
        .frame(width: Self.deviceWidth)
    }

    private func symbol(_ place: FolderPlace) -> AmuxIcon {
        guard let device = place.device else { return typed ? .devices : .clock }
        return Self.symbol(devices.first(where: { $0.device == device })?.platform)
    }

    static func symbol(_ platform: Platform?) -> AmuxIcon {
        switch platform {
        case .ios?, .android?: .phone
        case .linux?, .windows?: .server
        default: .laptop
        }
    }

    // MARK: - The folders

    private func title(_ group: FolderGroup) -> String? {
        switch group.of {
        case .latelyEverywhere: "Recent on all devices"
        case .kept: FolderWords.repositories
        case .lately: FolderWords.recent
        case .found(let device): folders.places.first(where: { $0.device == device })?.name
        case .inside: nil
        }
    }

    private func deviceName(_ key: ByteKey) -> String? {
        folders.places.first(where: { $0.device == key })?.name
    }

    private var folderColumn: some View {
        let groups = folders.groups
        let walking = groups.contains { $0.of == .inside }
        return VStack(spacing: 0) {
            ScrollViewReader { scroller in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 1) {
                        if let inside = folders.inside, folders.up.shown {
                            UpRow(path: inside.name) { desk.press(folders.up) }
                        }
                        ForEach(Array(groups.enumerated()), id: \.offset) { index, group in
                            if let title = title(group) {
                                SectionTitle(text: title, first: index == 0).padding(.leading, 2)
                            }
                            ForEach(group.rows, id: \.self) { row in
                                FolderRow(
                                    row: row,
                                    device: group.of == .latelyEverywhere ? deviceName(row.device) : nil,
                                    deviceMark: Self.symbol(devices.first(where: { $0.device == row.device })?.platform),
                                    placed: group.of != .inside && !walking
                                )
                                .contextMenu { keeping(row) }
                            }
                        }
                        if folders.browse.shown {
                            BrowseRow(name: shown?.name ?? "this device", lit: folders.browseLit) {
                                desk.press(folders.browse)
                            }
                            .id(Self.browseId)
                        }
                        said
                    }
                    .padding(6)
                }
                .scrollIndicators(.automatic)
                .onChange(of: litId) { _, now in
                    if let now { scroller.scrollTo(now) }
                }
            }
            if let take = folders.take {
                Rectangle().fill(Palette.line).frame(height: 1)
                HStack {
                    Spacer()
                    ActButton(take.take) {
                        Text(FilesWords.use(take.folder.plainName == "~" ? FolderWords.home : take.folder.plainName))
                    }
                    .buttonStyle(PillButtonStyle(prominent: true, small: true))
                }
                .padding(.horizontal, 10)
                .frame(height: 44)
            }
        }
    }

    private static let browseId = "browse"

    /// What Return takes, to keep it in view.
    private var litId: String? {
        if folders.browseLit { return Self.browseId }
        return folders.groups.lazy.flatMap(\.rows).first(where: \.lit).map { FolderRow.id($0) }
    }

    /// Keeps a folder among its device's repositories, or takes it off its
    /// lists.
    @ViewBuilder private func keeping(_ row: PlaceRow) -> some View {
        ActButton("Keep in Repositories", row.keep)
        ActButton("Remove from Repositories", row.letGo)
        ActButton("Remove from Recent", row.remove)
    }

    /// What stands where no folder is listed, or why the device cannot
    /// show what was asked.
    @ViewBuilder private var said: some View {
        let device = shown?.name ?? "the device"
        if let problem = folders.problem {
            message(FilesWords.problem(problem, on: device, folder: true))
            if folders.askAgain.shown {
                ActButton("Try Again", folders.askAgain)
                    .buttonStyle(PillButtonStyle(small: true))
                    .padding(.horizontal, 8)
            }
        } else if let missing = folders.missing {
            message(FolderWords.missing(missing, on: device))
        } else if folders.groups.allSatisfy(\.rows.isEmpty) {
            if folders.loading {
                message(FilesWords.loading)
            } else if folders.inside != nil {
                message(FolderWords.noFolders)
            } else if typed {
                message(FolderWords.unmatched)
            }
        }
    }

    private func message(_ text: String) -> some View {
        Text(text)
            .font(.ui(.meta))
            .foregroundStyle(Palette.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 8)
            .padding(.vertical, 8)
    }
}

/// The chooser's words, which the core keeps: what they find, or the path
/// they complete.
private struct FolderWordsField: View {
    let profile: ByteKey
    let given: Given
    let prompt: String
    @Environment(\.desk) private var desk
    @FocusState private var focused: Bool

    var body: some View {
        GivenField(.newAgentFolder(profile), given: given, prompt: prompt)
            .textFieldStyle(.plain)
            .font(.ui(.body))
            .focused($focused)
            .keysTarget(.field(.newAgentFolder(profile)), focused: $focused)
            .onAppear { focused = true }
    }
}

/// A device in the picker's left column: lit while its folders show, faint
/// while it is out of reach, with how many of its folders a search found.
private struct DeviceRow: View {
    let symbol: AmuxIcon
    let name: String
    let shown: Bool
    var online = true
    var count: Int?
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                Icon(symbol, size: 15).foregroundStyle(Palette.textSecondary)
                Text(name).lineLimit(1)
                Spacer(minLength: 4)
                if let count {
                    Text("\(count)").font(.ui(.meta)).foregroundStyle(Palette.textTertiary).monospacedDigit()
                } else if !online {
                    Icon(.offline, size: 13).foregroundStyle(Palette.textTertiary)
                }
            }
            .opacity(online && count != 0 ? 1 : 0.5)
            .padding(.horizontal, 8)
            .frame(height: FolderRow.height)
            // Over a popover's own material, which no ground of the app's is
            // sure to show on.
            .background(
                RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                    .fill(Palette.text.opacity(shown ? 0.09 : 0)))
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .accessibilityAddTraits(shown ? .isSelected : [])
    }
}

/// The folder walked to, over what is in it: pressing it goes back up.
private struct UpRow: View {
    let path: String
    let up: () -> Void

    var body: some View {
        Button(action: up) {
            HStack(spacing: 8) {
                Icon(.chevronLeft, size: 14).frame(width: 16)
                Text(path).lineLimit(1).truncationMode(.head)
                Spacer(minLength: 0)
            }
            .foregroundStyle(Palette.textSecondary)
            .padding(.horizontal, 8)
            .frame(height: FolderRow.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .help("Back")
        .accessibilityLabel("Back from \(path)")
    }
}

private struct BrowseRow: View {
    let name: String
    let lit: Bool
    let browse: () -> Void

    var body: some View {
        Button(action: browse) {
            HStack(spacing: 8) {
                Icon(.folder, size: 14).foregroundStyle(Palette.textSecondary).frame(width: 16)
                Text(FilesWords.browse(name))
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .frame(height: FolderRow.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle(active: lit))
    }
}

/// One folder: a click takes a repository or a folder used before, and
/// looks in any other. Its arrow looks in the first kind too.
private struct FolderRow: View {
    static let height: CGFloat = 30

    let row: PlaceRow
    /// Said on the row where the list spans devices.
    let device: String?
    let deviceMark: AmuxIcon
    /// Says where it is, which a list of one folder's need not.
    let placed: Bool
    @Environment(\.desk) private var desk
    @State private var hovering = false

    static func id(_ row: PlaceRow) -> String { "\(row.device.hashValue)/\(row.folder.path)" }

    private var folder: FolderChoice { row.folder }
    private var online: Bool { row.press.ready != nil }

    var body: some View {
        Button { desk.press(row.press) } label: {
            HStack(spacing: 8) {
                if let repository = folder.mark {
                    RepositoryTile(repository: repository, size: 16)
                } else {
                    Icon(.folder, size: 13).foregroundStyle(Palette.textTertiary).frame(width: 16)
                }
                LitText(folder.name).lineLimit(1).layoutPriority(1)
                if placed {
                    Text(folder.shown)
                        .font(.ui(.meta))
                        .foregroundStyle(Palette.textTertiary)
                        .lineLimit(1)
                        .truncationMode(.head)
                }
                Spacer(minLength: 6)
                if let device {
                    HStack(spacing: 5) {
                        Icon(deviceMark, size: 13)
                        Text(device).font(.ui(.meta)).lineLimit(1)
                    }
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize()
                }
                if row.chosen { Icon(.check, size: 13).foregroundStyle(Palette.textSecondary) }
                Color.clear.frame(width: 20, height: 1)
            }
            .padding(.leading, 8)
            .padding(.trailing, 4)
            .frame(height: Self.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .overlay(alignment: .trailing) {
            if !folder.takes {
                Icon(.chevronRight, size: 12).foregroundStyle(Palette.textTertiary).frame(width: 24).padding(.trailing, 4)
                    .allowsHitTesting(false)
            } else if (hovering || row.lit), row.lookIn.ready != nil {
                BarButton(symbol: .chevronRight, help: "Look in \(folder.plainName)", size: 12) { desk.press(row.lookIn) }
            }
        }
        .disabled(!online)
        .opacity(online ? 1 : 0.5)
        .background(
            RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                .fill(hovering || row.lit ? Palette.hover : .clear))
        .onHover { hovering = $0 }
        .help(folder.shown)
        .accessibilityAddTraits(row.chosen ? .isSelected : [])
        .id(Self.id(row))
    }
}

/// A name with the letters a search matched lit.
struct LitText: View {
    let runs: [FoundRun]
    init(_ runs: [FoundRun]) { self.runs = runs }

    var body: some View {
        runs.reduce(Text("")) { text, run in
            text + (run.lit ? Text(run.text).foregroundStyle(Palette.accent).fontWeight(.semibold) : Text(run.text))
        }
    }
}
