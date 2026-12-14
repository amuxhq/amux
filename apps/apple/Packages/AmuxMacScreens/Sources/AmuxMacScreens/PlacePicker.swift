import AmuxValues
import AmuxWords
import SwiftUI

/// Where a new agent runs, its device and its folder picked together: the
/// devices down the left and the folders beside them, opening on the ones
/// agents started in lately on every device. One field finds a folder by
/// its name, or completes a path as it is typed; Browse walks from home.
///
/// The panel keeps one size whatever it lists, as the model picker does.
/// The keys do what the pointer does: the arrows move up and down the
/// folders, Return takes a repository and opens any other folder, Tab looks
/// in either, and with nothing typed so does the right arrow, the left one
/// going back up.
public struct PlacePicker: View {
    let surface: any NewAgentSurface
    /// A folder was picked, or the person closed the picker.
    let done: @MainActor () -> Void

    /// What the folders are of.
    private enum Column: Hashable {
        /// Every device's recent folders; with words typed, all they find.
        case all
        case device([UInt8])
    }

    @State private var column: Column?
    @State private var query: String
    /// Choosing on each device looked at, for as long as the picker is open.
    @State private var walks: [[UInt8]: FolderWalk] = [:]
    /// The folder Return takes, by its place in the list.
    @State private var lit = 0
    @State private var searching = true

    static let height: CGFloat = 400
    static let deviceWidth: CGFloat = 158
    static let folderWidth: CGFloat = 402

    public init(surface: any NewAgentSurface, words: String = "", done: @escaping @MainActor () -> Void = {}) {
        self.surface = surface
        _query = State(initialValue: words)
        self.done = done
    }

    public var body: some View {
        let devices = surface.places
        VStack(spacing: 0) {
            field(devices)
            Rectangle().fill(Palette.line).frame(height: 1)
            HStack(spacing: 0) {
                if devices.count > 1 {
                    deviceColumn(devices)
                    Rectangle().fill(Palette.line).frame(width: 1)
                }
                folderColumn(devices).frame(width: Self.folderWidth)
            }
        }
        .font(.ui(.body))
        .frame(height: Self.height)
        .onAppear {
            if FolderWords.isPath(words), let machine = surface.machine { column = .device(machine) }
            ask()
        }
        .onChange(of: query) {
            // A path is on one device, so typing one leaves the list of all.
            if FolderWords.isPath(words), column == nil, let machine = surface.machine { column = .device(machine) }
            lit = 0
            ask()
        }
        .onChange(of: column) { ask() }
        .onDisappear { for walk in walks.values { walk.end() } }
    }

    // MARK: - What is shown

    private var words: String { query.trimmingCharacters(in: .whitespaces) }

    private func shown(_ devices: [DevicePlaces]) -> Column {
        if devices.count < 2 { return devices.first.map { .device($0.host.hostId) } ?? .all }
        if let column { return column }
        return words.isEmpty && Self.recent(devices).isEmpty ? surface.machine.map(Column.device) ?? .all : .all
    }

    private struct Row: Identifiable {
        let host: [UInt8]
        let folder: FolderChoice
        let online: Bool
        /// The device, said on the row where the list spans several.
        var device: DevicePlaces?
        var id: String { "\(host)/\(folder.path)" }
    }

    private struct Group: Identifiable {
        let id: String
        let title: String?
        let rows: [Row]
    }

    /// Where agents started lately on every device in reach, newest first.
    static func recent(_ devices: [DevicePlaces]) -> [(device: DevicePlaces, directory: Directory)] {
        devices.filter(\.online)
            .flatMap { device in device.folders.filter { $0.lastUsedMs != nil }.map { (device, $0) } }
            .sorted { ($0.1.lastUsedMs ?? 0) > ($1.1.lastUsedMs ?? 0) }
    }

    private func groups(_ devices: [DevicePlaces]) -> [Group] {
        switch shown(devices) {
        case .all where words.isEmpty:
            let rows = Self.recent(devices).map { place in
                Row(
                    host: place.device.host.hostId,
                    folder: FolderChoice(place.directory, shown: PlaceNames.path(place.directory.path)), online: true,
                    device: place.device)
            }
            return rows.isEmpty ? [] : [Group(id: "recent", title: "Recent on all devices", rows: rows)]
        case .all:
            return devices.compactMap { device in
                let rows = self.rows(walks[device.host.hostId]?.choices?.all ?? [], on: device)
                return rows.isEmpty ? nil : Group(id: "\(device.host.hostId)", title: device.name, rows: rows)
            }
        case .device(let host):
            guard let device = devices.first(where: { $0.host.hostId == host }), let choices = walks[host]?.choices
            else { return [] }
            let walking = walks[host]?.inside != nil && words.isEmpty
            let title = walking ? nil
                : words.isEmpty ? FolderWords.repositories
                : FolderWords.isPath(words) ? choices.inside.map { FolderWords.inside($0.name) }
                : FolderWords.used(on: device.spoken)
            return [
                Group(id: "folders", title: title, rows: rows(choices.folders, on: device)),
                Group(id: "recent", title: FolderWords.recent, rows: rows(choices.recent, on: device)),
            ].filter { !$0.rows.isEmpty }
        }
    }

    private func rows(_ folders: [FolderChoice], on device: DevicePlaces) -> [Row] {
        folders.map { Row(host: device.host.hostId, folder: $0, online: device.online) }
    }

    /// The device whose folders are listed, and choosing on it.
    private func current(_ devices: [DevicePlaces]) -> (device: DevicePlaces, walk: FolderWalk)? {
        guard case .device(let host) = shown(devices), let walk = walks[host],
            let device = devices.first(where: { $0.host.hostId == host })
        else { return nil }
        return (device, walk)
    }

    /// Asks the devices listed for what to offer.
    private func ask() {
        let devices = surface.places
        let wanted: [[UInt8]] = switch shown(devices) {
        case .all: words.isEmpty ? [] : devices.filter(\.online).map(\.host.hostId)
        case .device(let host): [host]
        }
        for host in wanted {
            if let walk = walks[host] {
                if walk.words == query { walk.begin() } else { walk.words = query }
            } else if let walk = surface.walk(on: host) {
                walk.words = query
                if query.isEmpty { walk.begin() }
                walks[host] = walk
            }
        }
    }

    // MARK: - Picks

    private func take(_ folder: FolderChoice, on host: [UInt8]) {
        surface.choose(directory: folder.path, inRepository: folder.inRepository, on: host)
        done()
    }

    /// Looks in a folder.
    private func open(_ row: Row) {
        // A folder of the list of all is on one device, whose own list this
        // becomes.
        if walks[row.host] == nil { walks[row.host] = surface.walk(on: row.host) }
        guard let walk = walks[row.host] else { return }
        walk.open(row.folder)
        query = walk.words
        column = .device(row.host)
        lit = 0
        searching = true
    }

    private func press(_ row: Row) {
        if row.folder.takes { take(row.folder, on: row.host) } else { open(row) }
    }

    private func up(_ walk: FolderWalk) {
        walk.up()
        lit = 0
        searching = true
    }

    private func key(_ key: PanelField.Key) {
        let devices = surface.places
        let rows = groups(devices).flatMap(\.rows).filter(\.online)
        let current = current(devices)
        let browses = current.map { offersBrowsing($0.walk) } ?? false
        let last = rows.count - 1 + (browses ? 1 : 0)
        switch key {
        case .down: lit = min(lit + 1, max(0, last))
        case .up: lit = max(lit - 1, 0)
        case .escape: done()
        case .enter:
            if rows.indices.contains(lit) {
                press(rows[lit])
            } else if browses, lit == rows.count {
                current?.walk.browse()
                lit = 0
            } else if let current, let folder = current.walk.choices?.take {
                take(folder, on: current.device.host.hostId)
            }
        }
    }

    private func look(in rows: [Row]) -> KeyPress.Result {
        guard rows.indices.contains(lit) else { return .ignored }
        open(rows[lit])
        return .handled
    }

    // MARK: - The field

    private func field(_ devices: [DevicePlaces]) -> some View {
        HStack(spacing: 8) {
            Icon(.search, size: 15).foregroundStyle(Palette.textSecondary)
            PanelField(
                prompt: devices.count > 1 ? "Search every device, or type a path" : "Search folders, or type a path",
                text: $query, focused: $searching, size: .body, key: key)
        }
        .padding(.horizontal, 14)
        .frame(height: 42)
        .onKeyPress(.tab) { look(in: groups(devices).flatMap(\.rows).filter(\.online)) }
        // With words typed, they move the caret among them.
        .onKeyPress(.rightArrow) {
            query.isEmpty ? look(in: groups(devices).flatMap(\.rows).filter(\.online)) : .ignored
        }
        .onKeyPress(.leftArrow) {
            guard query.isEmpty, let walk = current(devices)?.walk, walk.inside != nil else { return .ignored }
            up(walk)
            return .handled
        }
    }

    // MARK: - The devices

    private func deviceColumn(_ devices: [DevicePlaces]) -> some View {
        let shown = shown(devices)
        let finding = !words.isEmpty && !FolderWords.isPath(words)
        return ScrollView {
            VStack(alignment: .leading, spacing: 1) {
                DeviceRow(
                    symbol: finding ? .devices : .clock, name: finding ? "All devices" : "Recent", shown: shown == .all
                ) { show(.all) }
                Rectangle().fill(Palette.line).frame(height: 1).padding(.horizontal, 8).padding(.vertical, 6)
                ForEach(devices, id: \.host.hostId) { device in
                    DeviceRow(
                        symbol: HostWords.symbol(device.host), name: device.name,
                        shown: shown == .device(device.host.hostId), online: device.online,
                        count: finding && shown == .all ? walks[device.host.hostId]?.choices?.all.count : nil
                    ) { show(.device(device.host.hostId)) }
                    .help(device.host.local ? "This Mac" : "\(device.name): \(DeviceWords.status(device.host, now: Date()))")
                }
            }
            .padding(6)
        }
        .scrollIndicators(.automatic)
        .frame(width: Self.deviceWidth)
    }

    private func show(_ wanted: Column) {
        // What was typed as a path means nothing across devices.
        if wanted == .all, FolderWords.isPath(words) { query = "" }
        column = wanted
        lit = 0
        searching = true
    }

    // MARK: - The folders

    /// The way to any folder there is, under the ones used.
    private func offersBrowsing(_ walk: FolderWalk) -> Bool {
        walk.inside == nil && words.isEmpty && walk.choices?.problem == nil
    }

    private func folderColumn(_ devices: [DevicePlaces]) -> some View {
        let groups = groups(devices)
        let takeable = groups.flatMap(\.rows).filter(\.online)
        let litId = takeable.indices.contains(lit) ? takeable[lit].id : lit == takeable.count ? Self.browseId : nil
        let current = current(devices)
        let walking = current.map { $0.walk.inside != nil && words.isEmpty } ?? false
        return VStack(spacing: 0) {
            ScrollViewReader { scroller in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 1) {
                        if let current, let why = HostWords.unstartable(current.device.host) { message(why) }
                        if let current, walking {
                            UpRow(path: current.walk.choices?.inside?.name ?? "~") { up(current.walk) }
                        }
                        ForEach(groups) { group in
                            if let title = group.title {
                                SectionTitle(text: title, first: group.id == groups.first?.id).padding(.leading, 2)
                            }
                            ForEach(group.rows) { row in
                                FolderRow(
                                    folder: row.folder, lit: row.id == litId,
                                    chosen: row.host == surface.machine && row.folder.path == surface.directory,
                                    online: row.online, device: row.device, placed: !walking && !FolderWords.isPath(words),
                                    press: { press(row) }, open: { open(row) }
                                )
                                .contextMenu { if !walking { keeping(row, devices) } }
                            }
                        }
                        if let current, offersBrowsing(current.walk) {
                            BrowseRow(name: current.device.spoken, lit: litId == Self.browseId) {
                                current.walk.browse()
                                lit = 0
                                searching = true
                            }
                            .id(Self.browseId)
                        }
                        if let said = said(current?.device, current?.walk, empty: groups.isEmpty) { message(said) }
                    }
                    .padding(6)
                }
                .scrollIndicators(.automatic)
                .onChange(of: litId) { _, now in
                    if let now { scroller.scrollTo(now) }
                }
            }
            if let current, let folder = current.walk.choices?.take {
                Rectangle().fill(Palette.line).frame(height: 1)
                HStack {
                    Spacer()
                    Button(FilesWords.use(folder.plainName == "~" ? FolderWords.home : folder.plainName)) {
                        take(folder, on: current.device.host.hostId)
                    }
                    .buttonStyle(PillButtonStyle(prominent: true, small: true))
                }
                .padding(.horizontal, 10)
                .frame(height: 44)
            }
        }
    }

    private static let browseId = "browse"

    /// Keeps a folder among its device's repositories, or takes it off its
    /// lists.
    @ViewBuilder private func keeping(_ row: Row, _ devices: [DevicePlaces]) -> some View {
        if let device = devices.first(where: { $0.host.hostId == row.host }),
            let directory = device.folders.first(where: { $0.path == row.folder.path })
        {
            let kept = device.repositories.contains { $0.path == directory.path }
            Button(kept ? "Remove from Repositories" : "Keep in Repositories") {
                surface.pin(directory, !kept, on: row.host)
            }
            if !kept { Button("Remove from Recent") { surface.remove(directory, on: row.host) } }
        }
    }

    /// What stands where no folder is listed.
    private func said(_ device: DevicePlaces?, _ walk: FolderWalk?, empty: Bool) -> String? {
        if let device, let choices = walk?.choices {
            if let problem = choices.problem { return FilesWords.problem(problem, on: device.name, folder: true) }
            if let missing = choices.missing { return FolderWords.missing(missing, on: device.name) }
            guard empty else { return nil }
            if choices.loading { return FilesWords.loading }
            if FolderWords.isPath(words) || walk?.inside != nil { return choices.take == nil ? nil : FolderWords.noFolders }
        }
        guard empty, !words.isEmpty else { return nil }
        return FolderWords.unmatched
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
/// opens any other. Its arrow opens the first kind too.
private struct FolderRow: View {
    static let height: CGFloat = 30

    let folder: FolderChoice
    /// Return takes this one.
    let lit: Bool
    let chosen: Bool
    let online: Bool
    /// Said on the row where the list spans devices.
    let device: DevicePlaces?
    /// Says where it is, which a list of one folder's need not.
    let placed: Bool
    let press: () -> Void
    let open: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: press) {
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
                        Icon(HostWords.symbol(device.host), size: 13)
                        Text(device.name).font(.ui(.meta)).lineLimit(1)
                    }
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize()
                }
                if chosen { Icon(.check, size: 13).foregroundStyle(Palette.textSecondary) }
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
            } else if hovering || lit {
                BarButton(symbol: .chevronRight, help: "Look in \(folder.plainName)", size: 12, action: open)
            }
        }
        .disabled(!online)
        .opacity(online ? 1 : 0.5)
        .background(
            RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                .fill(hovering || lit ? Palette.hover : .clear))
        .onHover { hovering = $0 }
        .help(folder.shown)
        .accessibilityAddTraits(chosen ? .isSelected : [])
        .id("\(folder.path)")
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
