import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// Where a new agent runs, its device and its folder picked together: the
/// devices down the left and the folders beside them, opening on the ones
/// agents started in lately on every device. A search covers them all, and
/// takes a path no device lists.
///
/// The panel keeps one size whatever it lists, as the model picker does.
/// The keys do what the pointer does: typing searches, the arrows move up
/// and down the folders and, with nothing typed, across the devices, Return
/// picks and Escape closes.
public struct PlacePicker: View {
    let surface: any NewAgentSurface
    /// A folder was picked, or the person closed the picker.
    let done: @MainActor () -> Void

    /// What the folders are of.
    private enum Column: Hashable {
        /// Every device's recent folders; with a search, all it finds.
        case all
        case device([UInt8])
    }

    @State private var column: Column?
    @State private var query = ""
    /// The folder Return takes, by its place among those that can be taken.
    @State private var lit = 0
    @FocusState private var searching: Bool

    static let height: CGFloat = 400
    static let deviceWidth: CGFloat = 158
    static let folderWidth: CGFloat = 382

    public init(surface: any NewAgentSurface, done: @escaping @MainActor () -> Void = {}) {
        self.surface = surface
        self.done = done
    }

    public var body: some View {
        let devices = surface.places
        let index = PlaceIndex(devices: devices)
        VStack(spacing: 0) {
            search(index)
            Rectangle().fill(Palette.line).frame(height: 1)
            HStack(spacing: 0) {
                if devices.count > 1 {
                    deviceColumn(index)
                    Rectangle().fill(Palette.line).frame(width: 1)
                }
                folderColumn(index).frame(width: Self.folderWidth)
            }
        }
        .font(.ui(.body))
        .frame(height: Self.height)
        .onAppear { searching = true }
    }

    // MARK: - What is shown

    private var words: String { query.trimmingCharacters(in: .whitespaces) }

    /// The column showing: the recent folders of every device to begin with,
    /// or the chosen device's while no agent has started anywhere.
    private func shown(_ index: PlaceIndex) -> Column {
        let chosen = surface.machine.map(Column.device) ?? .all
        if index.devices.count < 2 { return index.devices.first.map { .device($0.host.hostId) } ?? .all }
        return column ?? (words.isEmpty && index.recent.isEmpty ? chosen : .all)
    }

    private func sections(_ index: PlaceIndex) -> [PlaceIndex.Section] {
        switch shown(index) {
        case .all where words.isEmpty:
            let recent = index.recent
            return recent.isEmpty ? [] : [.init(id: "recent", title: "Recent on all devices", rows: recent)]
        case .device(let host) where words.isEmpty: return index.sections(of: host)
        case .all: return index.found(words)
        case .device(let host):
            return PlaceIndex(devices: index.devices.filter { $0.host.hostId == host }).found(words)
        }
    }

    private func device(_ index: PlaceIndex) -> DevicePlaces? {
        guard case .device(let host) = shown(index) else { return nil }
        return index.devices.first { $0.host.hostId == host }
    }

    // MARK: - Picks

    private func pick(_ row: PlaceIndex.Row) {
        surface.choose(directory: row.directory.path, on: row.host)
        done()
    }

    private func pickLit(_ index: PlaceIndex) {
        let rows = sections(index).flatMap(\.rows).filter(\.online)
        if rows.indices.contains(lit) { pick(rows[lit]) }
    }

    private func move(_ by: Int, _ index: PlaceIndex) {
        let count = sections(index).flatMap(\.rows).filter(\.online).count
        lit = min(max(lit + by, 0), max(count - 1, 0))
    }

    /// The column `by` on from the one showing.
    private func across(_ by: Int, _ index: PlaceIndex) {
        let all = [Column.all] + index.devices.map { .device($0.host.hostId) }
        guard index.devices.count > 1, let at = all.firstIndex(of: shown(index)) else { return }
        show(all[min(max(at + by, 0), all.count - 1)])
    }

    private func show(_ wanted: Column) {
        column = wanted
        lit = 0
        searching = true
    }

    private func addRepositories(on host: [UInt8]) {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.prompt = "Add"
        panel.message = "Choose folders for agents to work in."
        guard panel.runModal() == .OK else { return }
        for url in panel.urls {
            surface.pin(Directory(path: url.path, name: url.lastPathComponent, repository: nil), true, on: host)
        }
        if let first = panel.urls.first {
            surface.choose(directory: first.path, on: host)
            done()
        }
    }

    // MARK: - The search

    private func search(_ index: PlaceIndex) -> some View {
        HStack(spacing: 8) {
            Icon(.search, size: 15).foregroundStyle(Palette.textSecondary)
            TextField(
                index.devices.count > 1 ? "Search every device, or type a path" : "Search folders, or type a path",
                text: $query
            )
            .textFieldStyle(.plain)
            .focused($searching)
            .onSubmit { pickLit(index) }
            .onKeyPress(.downArrow) { move(1, index); return .handled }
            .onKeyPress(.upArrow) { move(-1, index); return .handled }
            // With words typed, they move the caret among them.
            .onKeyPress(.leftArrow) {
                guard query.isEmpty else { return .ignored }
                across(-1, index)
                return .handled
            }
            .onKeyPress(.rightArrow) {
                guard query.isEmpty else { return .ignored }
                across(1, index)
                return .handled
            }
            .onKeyPress(.escape) { done(); return .handled }
            .onChange(of: words.isEmpty) { column = nil }
            .onChange(of: query) { lit = 0 }
        }
        .padding(.horizontal, 14)
        .frame(height: 42)
    }

    // MARK: - The devices

    private func deviceColumn(_ index: PlaceIndex) -> some View {
        let shown = shown(index)
        return ScrollView {
            VStack(alignment: .leading, spacing: 1) {
                DeviceRow(
                    symbol: words.isEmpty ? .clock : .devices, name: words.isEmpty ? "Recent" : "All devices",
                    shown: shown == .all) { show(.all) }
                Rectangle().fill(Palette.line).frame(height: 1).padding(.horizontal, 8).padding(.vertical, 6)
                ForEach(index.devices, id: \.host.hostId) { device in
                    DeviceRow(
                        symbol: HostWords.symbol(device.host), name: device.name,
                        shown: shown == .device(device.host.hostId), online: device.online,
                        count: words.isEmpty ? nil : index.matches(words, on: device).filter { !$0.typed }.count
                    ) { show(.device(device.host.hostId)) }
                    .help(device.host.local ? "This Mac" : "\(device.name): \(DeviceWords.status(device.host, now: Date()))")
                }
            }
            .padding(6)
        }
        .scrollIndicators(.automatic)
        .frame(width: Self.deviceWidth)
    }

    // MARK: - The folders

    private func folderColumn(_ index: PlaceIndex) -> some View {
        let sections = sections(index)
        let takeable = sections.flatMap(\.rows).filter(\.online)
        let litId = takeable.indices.contains(lit) ? takeable[lit].id : nil
        let device = device(index)
        return ScrollViewReader { scroller in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 1) {
                    if let device, let why = HostWords.unstartable(device.host) { message(why) }
                    ForEach(sections) { section in
                        if let title = section.title {
                            SectionTitle(text: title, first: section.id == sections.first?.id).padding(.leading, 2)
                        }
                        ForEach(section.rows) { row in
                            folder(row, lit: row.id == litId, across: device == nil && words.isEmpty, in: index)
                        }
                    }
                    if let device, device.host.local, words.isEmpty { addRepository(on: device.host.hostId) }
                    if let empty = emptyWords(device, none: sections.isEmpty) { message(empty) }
                }
                .padding(6)
            }
            .scrollIndicators(.automatic)
            .onChange(of: litId) { _, now in
                if let now { scroller.scrollTo(now) }
            }
        }
    }

    private func folder(
        _ row: PlaceIndex.Row, lit: Bool, across: Bool, in index: PlaceIndex
    ) -> some View {
        let device = index.devices.first { $0.host.hostId == row.host }
        return FolderRow(
            row: row, lit: lit, chosen: row.host == surface.machine && row.directory.path == surface.directory,
            pinned: device?.repositories.contains { $0.path == row.directory.path } ?? false,
            device: across && index.devices.count > 1 ? device : nil,
            choose: { pick(row) },
            pin: { surface.pin(row.directory, $0, on: row.host) },
            remove: { surface.remove(row.directory, on: row.host) })
    }

    private func addRepository(on host: [UInt8]) -> some View {
        Button { addRepositories(on: host) } label: {
            HStack(spacing: 8) {
                Icon(.plus, size: 14).foregroundStyle(Palette.textSecondary).frame(width: 16)
                Text("Add repository…")
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .frame(height: FolderRow.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
    }

    /// What stands where no folder is listed.
    private func emptyWords(_ device: DevicePlaces?, none: Bool) -> String? {
        switch device?.listing {
        case .asking?: return none ? "Loading folders…" : nil
        case .unavailable?: return "Couldn’t list the folders on \(device?.spoken ?? "it"). Type a path instead."
        default: break
        }
        guard none else { return nil }
        if !words.isEmpty { return "No matching folders. Type a whole path to use one that isn’t listed." }
        guard let device, device.online else { return nil }
        return device.host.local
            ? "No repositories yet. Add one, or type a path above."
            : "No agent has started on \(device.name) yet. Type a path above."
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
            .background(
                RoundedRectangle(cornerRadius: Radius.control, style: .continuous).fill(shown ? Palette.well : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(HoverButtonStyle())
        .accessibilityAddTraits(shown ? .isSelected : [])
    }
}

/// One folder: a click starts there. Under the pointer a pin keeps it among
/// its device's repositories, or lets it go, and a cross takes one that is
/// not kept off the list.
private struct FolderRow: View {
    static let height: CGFloat = 30

    let row: PlaceIndex.Row
    /// Return takes this one.
    let lit: Bool
    let chosen: Bool
    let pinned: Bool
    /// Said on the row where the list spans devices.
    let device: DevicePlaces?
    let choose: () -> Void
    let pin: (Bool) -> Void
    let remove: () -> Void
    @State private var hovering = false

    /// The pin and the cross show in place of what the row's end says.
    private var edits: Bool { hovering && !row.typed }

    var body: some View {
        Button(action: choose) {
            HStack(spacing: 8) {
                if row.typed {
                    Icon(.cornerDownRight, size: 14).foregroundStyle(Palette.textTertiary).frame(width: 16)
                    Text("Use \(row.directory.path)").lineLimit(1).truncationMode(.middle)
                } else {
                    DirectoryMark(directory: row.directory, size: 16)
                    Text(row.directory.name).lineLimit(1).layoutPriority(1)
                    Text(PlaceNames.path(row.directory.path))
                        .font(.ui(.meta))
                        .foregroundStyle(Palette.textTertiary)
                        .lineLimit(1)
                        .truncationMode(.head)
                }
                Spacer(minLength: 6)
                HStack(spacing: 8) {
                    if let device {
                        HStack(spacing: 5) {
                            Icon(HostWords.symbol(device.host), size: 13)
                            Text(device.name).font(.ui(.meta)).lineLimit(1)
                        }
                        .foregroundStyle(Palette.textSecondary)
                        .fixedSize()
                    }
                    Icon(.check, size: 13).foregroundStyle(Palette.accent).opacity(chosen ? 1 : 0)
                }
                .frame(minWidth: edits ? 50 : nil)
                .opacity(edits ? 0 : 1)
            }
            .padding(.horizontal, 8)
            .frame(height: Self.height)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!row.online)
        .opacity(row.online ? 1 : 0.5)
        .overlay(alignment: .trailing) {
            if edits {
                HStack(spacing: 0) {
                    if !pinned {
                        BarButton(symbol: .x, help: "Remove from recent", size: 14, action: remove)
                    }
                    BarButton(
                        symbol: pinned ? .pinOff : .pin,
                        help: pinned ? "Remove from repositories" : "Keep in repositories", size: 14
                    ) { pin(!pinned) }
                }
                .padding(.trailing, 2)
            }
        }
        .background(
            RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                .fill(hovering || lit ? Palette.hover : .clear))
        .onHover { hovering = $0 }
        .help(row.typed ? "" : PlaceNames.path(row.directory.path))
        .accessibilityAddTraits(chosen ? .isSelected : [])
        .id(row.id)
    }
}
