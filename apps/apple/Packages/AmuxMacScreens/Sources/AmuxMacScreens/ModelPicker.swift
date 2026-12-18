import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit
import SwiftUI

/// Pure safe-triangle ("menu-aim") pointer tracker for multi-column flyovers.
/// When the pointer moves diagonally from a left column toward the column to
/// its right, crossing adjacent rows in the left column should not swap out
/// the right column mid-travel. Moving vertically, moving left, or pausing on
/// a row switches immediately or after a brief dwell.
struct HoverAim {
    struct Sample: Equatable {
        let point: CGPoint
        let time: TimeInterval
    }

    private(set) var samples: [Sample] = []
    /// How far back to look for the movement's anchor point.
    var window: TimeInterval = 0.25
    /// Extra vertical slack (in points) above/below the target column's edge.
    var verticalSlack: CGFloat = 12
    /// Minimum rightward travel (in points) before treating movement as aiming right.
    var minRightwardDelta: CGFloat = 1.5

    mutating func record(_ point: CGPoint, at time: TimeInterval) {
        samples.append(Sample(point: point, time: time))
        let cutoff = time - window
        if let first = samples.firstIndex(where: { $0.time >= cutoff }), first > 0 {
            samples.removeFirst(first)
        }
        if samples.count > 16 {
            samples.removeFirst(samples.count - 16)
        }
    }

    mutating func reset() {
        samples.removeAll()
    }

    /// Whether recent pointer movement is heading rightward inside the aiming
    /// triangle from the movement's anchor to the vertical edge of the column
    /// at `targetLeftX` spanning `0...height`.
    func isAimingRight(toward targetLeftX: CGFloat, height: CGFloat) -> Bool {
        guard samples.count >= 2, let now = samples.last, now.point.x < targetLeftX else { return false }
        let prev = samples[samples.count - 2]
        // Moving left is never aiming at the column to the right; allow 0-dx
        // vertical stairstep ticks during diagonal trackpad sweeps so the
        // anchor check decides overall rightward progress.
        guard now.point.x >= prev.point.x else { return false }
        let cutoff = now.time - window
        // Walk back to the start of the current rightward travel within `window`.
        var anchor = prev
        for sample in samples.dropLast(2).reversed() {
            guard sample.time >= cutoff, sample.point.x <= anchor.point.x else { break }
            anchor = sample
        }
        let dx = now.point.x - anchor.point.x
        guard dx >= minRightwardDelta else { return false }
        let dxToEdge = targetLeftX - anchor.point.x
        guard dxToEdge > 0 else { return false }
        let topSlope = (-verticalSlack - anchor.point.y) / dxToEdge
        let bottomSlope = (height + verticalSlack - anchor.point.y) / dxToEdge
        let moveSlope = (now.point.y - anchor.point.y) / dx
        return moveSlope >= topSlope && moveSlope <= bottomSlope
    }
}

/// Coordinates safe-triangle hover deferral between the picker's columns.
@MainActor
private final class HoverAimController {
    private var aim = HoverAim()
    private var pendingProvider: (id: String, commit: (String) -> Void)?
    private var pendingModel: (id: String, commit: (String) -> Void)?
    private var providerTimer: Task<Void, Never>?
    private var modelTimer: Task<Void, Never>?
    private let dwellNs: UInt64 = 220_000_000

    var modelColumnLeftX: CGFloat = 0
    var sideColumnLeftX: CGFloat = 0
    var panelHeight: CGFloat = ModelPicker.height

    func moved(to point: CGPoint, at time: TimeInterval = ProcessInfo.processInfo.systemUptime) {
        aim.record(point, at: time)
        if point.x >= modelColumnLeftX {
            cancelPendingProvider()
        } else if let pending = pendingProvider,
            !aim.isAimingRight(toward: modelColumnLeftX, height: panelHeight)
        {
            cancelPendingProvider()
            pending.commit(pending.id)
        }
        if point.x >= sideColumnLeftX {
            cancelPendingModel()
        } else if let pending = pendingModel,
            !aim.isAimingRight(toward: sideColumnLeftX, height: panelHeight)
        {
            cancelPendingModel()
            pending.commit(pending.id)
        }
    }

    func hoverProvider(_ id: String, apply: @escaping (String) -> Void) {
        if modelColumnLeftX > 0, aim.isAimingRight(toward: modelColumnLeftX, height: panelHeight) {
            pendingProvider = (id, apply)
            providerTimer?.cancel()
            providerTimer = Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: self?.dwellNs ?? 220_000_000)
                guard !Task.isCancelled, let self, let pending = self.pendingProvider, pending.id == id else { return }
                self.pendingProvider = nil
                pending.commit(pending.id)
            }
        } else {
            cancelPendingProvider()
            apply(id)
        }
    }

    func hoverModel(_ id: String, apply: @escaping (String) -> Void) {
        if aim.isAimingRight(toward: sideColumnLeftX, height: panelHeight) {
            pendingModel = (id, apply)
            modelTimer?.cancel()
            modelTimer = Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: self?.dwellNs ?? 220_000_000)
                guard !Task.isCancelled, let self, let pending = self.pendingModel, pending.id == id else { return }
                self.pendingModel = nil
                pending.commit(pending.id)
            }
        } else {
            cancelPendingModel()
            apply(id)
        }
    }

    func cancelAll() {
        cancelPendingProvider()
        cancelPendingModel()
        aim.reset()
    }

    private func cancelPendingProvider() {
        providerTimer?.cancel()
        providerTimer = nil
        pendingProvider = nil
    }

    private func cancelPendingModel() {
        modelTimer?.cancel()
        modelTimer = nil
        pendingModel = nil
    }
}

/// Passive background view that reports local mouse-moved positions in top-left
/// panel coordinates without intercepting clicks or scrolling.
private struct PointerTrackView: NSViewRepresentable {
    let onMove: (CGPoint) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(onMove: onMove) }

    func makeNSView(context: Context) -> TrackNSView {
        let view = TrackNSView()
        context.coordinator.attach(to: view)
        return view
    }

    func updateNSView(_ nsView: TrackNSView, context: Context) {
        context.coordinator.onMove = onMove
    }

    static func dismantleNSView(_ nsView: TrackNSView, coordinator: Coordinator) {
        coordinator.detach()
    }

    final class TrackNSView: NSView {
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }

    @MainActor
    final class Coordinator {
        var onMove: (CGPoint) -> Void
        private weak var view: NSView?
        private var monitor: Any?

        init(onMove: @escaping (CGPoint) -> Void) {
            self.onMove = onMove
        }

        func attach(to view: NSView) {
            self.view = view
            detach()
            monitor = NSEvent.addLocalMonitorForEvents(matching: .mouseMoved) { [weak self] event in
                self?.handle(event)
                return event
            }
        }

        func detach() {
            if let monitor {
                NSEvent.removeMonitor(monitor)
                self.monitor = nil
            }
        }

        private func handle(_ event: NSEvent) {
            guard let view, let window = view.window, event.window === window else { return }
            let local = view.convert(event.locationInWindow, from: nil)
            guard view.bounds.contains(local) else { return }
            let flipped = CGPoint(x: local.x, y: view.bounds.height - local.y)
            onMove(flipped)
        }
    }
}

/// The agent's model, effort, permission and mode, picked in one unified
/// flyover: the providers down the left when creating a new agent, the
/// provider's models in the middle with search and "Older models", and the
/// focused model's efforts, permissions and modes on the right.
///
/// The panel keeps one size whatever it lists, and each column scrolls on its
/// own so the popover never jumps or flips under the pointer. Hovering an
/// agent previews its models; hovering a model previews its efforts, with
/// safe-triangle aim tracking so diagonal travel into the right column never
/// swaps out the list underneath the pointer.
struct ModelPicker: View {
    /// A provider the agent could be, for a new agent; none once it runs.
    struct ProviderItem: Identifiable {
        /// The provider's id, as its host lists it.
        let provider: String
        let name: String
        /// Its mark, where the app carries one; else the name stands alone.
        let glyph: Glyph?
        /// What stands in its way there: "Not signed in on build-box".
        var note: String?
        var id: String { provider }
    }

    var providers: [ProviderItem] = []
    var provider: String?
    let settings: SettingsView?
    /// Which section was specifically asked for (e.g. `/effort`), used to set
    /// initial keyboard focus when opened.
    var initialSetting: AgentSetting?
    /// What another provider would offer, shown while it is hovered; nil until
    /// its host says.
    var preview: (String) -> SettingsView? = { _ in nil }
    var chooseProvider: (String) -> Void = { _ in }
    /// Target provider (nil for a running chat) plus the picked value.
    let chooseModel: (String?, String) -> Void
    let chooseEffort: (String?, String) -> Void
    let choosePermission: (String?, String) -> Void
    let chooseMode: (String?, String) -> Void

    /// The panel's one height: eight models with a line of description each,
    /// under the search.
    static let height: CGFloat = 400
    static let agentWidth: CGFloat = 140
    static let modelWidth: CGFloat = 248
    static let sideWidth: CGFloat = 176

    private enum Column { case agent, model, side }

    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @FocusState private var searching: Bool
    @State private var column = Column.model
    /// The agent shown in the middle: hovered or reached by the keys. Nil
    /// shows the chosen one.
    @State private var litAgent: String?
    /// The model row lit in the middle, by its value or `olderRow`; its
    /// efforts show on the right. Nil lights the current model.
    @State private var litModel: String?
    /// The row lit on the right, by its place.
    @State private var litSide: Int?
    @State private var showOlder = false
    @State private var aim = HoverAimController()

    /// The "Older models" row's place among the model rows' ids.
    private static let olderRow = "\u{0}older"

    private var hasProviders: Bool { providers.count > 1 }
    private var modelColumnLeftX: CGFloat { hasProviders ? Self.agentWidth + 1 : 0 }
    private var sideColumnLeftX: CGFloat { modelColumnLeftX + Self.modelWidth + 1 }

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            if hasProviders {
                providerColumn
                Rectangle().fill(Palette.line).frame(width: 1)
            }
            modelColumn
            Rectangle().fill(Palette.line).frame(width: 1)
            sideColumn
        }
        .font(.ui(.body))
        .frame(height: Self.height)
        .background(
            PointerTrackView { point in
                aim.modelColumnLeftX = modelColumnLeftX
                aim.sideColumnLeftX = sideColumnLeftX
                aim.panelHeight = Self.height
                aim.moved(to: point)
            }
        )
        .onAppear {
            aim.modelColumnLeftX = modelColumnLeftX
            aim.sideColumnLeftX = sideColumnLeftX
            aim.panelHeight = Self.height
            searching = true
            focusInitialSetting()
        }
        .onDisappear { aim.cancelAll() }
        // The right column's rows are the lit model's or agent's: a row lit
        // there by its place would light a row of another list.
        .onChange(of: litModel) { litSide = nil }
        .onChange(of: litAgent) { litSide = nil }
    }

    private func focusInitialSetting() {
        guard let initialSetting else { return }
        switch initialSetting {
        case .model:
            column = .model
        case .effort:
            column = .side
            litSide = sideRows.firstIndex { if case .effort(let e) = $0 { return e.current } else { return false } }
                ?? sideRows.firstIndex { if case .effort = $0 { return true } else { return false } }
        case .permission:
            column = .side
            litSide = sideRows.firstIndex { if case .permission(let p) = $0 { return p.current } else { return false } }
                ?? sideRows.firstIndex { if case .permission = $0 { return true } else { return false } }
        case .mode:
            column = .side
            litSide = sideRows.firstIndex { if case .mode(let m) = $0 { return m.current } else { return false } }
                ?? sideRows.firstIndex { if case .mode = $0 { return true } else { return false } }
        }
    }

    // MARK: - What is shown

    /// The agent whose models the middle shows.
    private var shownProvider: String? { litAgent ?? provider }
    /// Whether the middle shows an agent other than the chosen one.
    private var previewing: Bool { litAgent != nil && litAgent != provider }
    private var view: SettingsView? {
        guard previewing, let litAgent else { return settings }
        return preview(litAgent)
    }

    private var models: [ModelChoice] { view?.models ?? [] }
    private var older: [ModelChoice] { models.filter(\.older) }

    /// The search's words, lowercased; empty while nothing but spaces is
    /// typed.
    private var words: String { query.trimmingCharacters(in: .whitespaces).lowercased() }
    /// Whether the middle lists what a search finds rather than the newest
    /// models and the "Older models" row.
    private var filtering: Bool { !words.isEmpty }

    /// The model rows in order: with a search, every model that matches it;
    /// without, the newest of each line and, once opened, the older.
    private var modelRows: [ModelChoice] {
        guard !filtering else {
            let words = words
            return models.filter {
                $0.displayName.lowercased().contains(words) || $0.description.lowercased().contains(words)
                    || $0.value.lowercased().contains(words)
            }
        }
        return models.filter { !$0.older } + (showOlder ? older : [])
    }

    /// The rows the keys step through in the middle, the "Older models" row
    /// among them.
    private var modelIds: [String] {
        let rows = modelRows.map(\.value)
        return !filtering && !older.isEmpty ? rows + [Self.olderRow] : rows
    }

    /// The model whose efforts show: the one lit, else the current one.
    private var focusedModel: ModelChoice? {
        models.first { $0.value == litModel } ?? models.first(where: \.current)
    }

    /// The focused model's efforts: as the settings mark them for the current
    /// model, else as that model lists them.
    private var efforts: [EffortChoice] {
        guard let model = focusedModel else { return view?.efforts ?? [] }
        if model.current { return view?.efforts ?? [] }
        return model.efforts.map {
            EffortChoice(value: $0, current: false, default: $0 == model.defaultEffort, unlisted: false)
        }
    }

    private var permissions: [PermissionChoice] {
        (view?.permissions ?? []).filter { $0.settable || $0.current }
    }

    private var modes: [ModeChoice] { (view?.modes ?? []).filter { !$0.unlisted } }

    /// The rows on the right, in order.
    private enum SideRow {
        case effort(EffortChoice)
        case permission(PermissionChoice)
        case mode(ModeChoice)
    }

    private var sideRows: [SideRow] {
        efforts.map(SideRow.effort) + permissions.map(SideRow.permission) + modes.map(SideRow.mode)
    }

    // MARK: - Picks

    /// Makes the shown agent the chosen one, if it is not, and returns the
    /// target provider id to pass to subsequent setting picks.
    private func adoptShown() -> String? {
        let target = shownProvider
        if previewing, let litAgent { chooseProvider(litAgent) }
        return target
    }

    private func pick(model: ModelChoice) {
        let target = adoptShown()
        litAgent = nil
        chooseModel(target, model.value)
        litModel = model.value
    }

    private func pick(side row: SideRow) {
        let target = adoptShown()
        switch row {
        case .effort(let effort):
            if let model = focusedModel, !model.current || previewing {
                chooseModel(target, model.value)
            }
            chooseEffort(target, effort.value)
        case .permission(let permission):
            choosePermission(target, permission.value)
        case .mode(let mode):
            chooseMode(target, mode.value)
        }
        litAgent = nil
    }

    // MARK: - Keys

    private var columns: [Column] { hasProviders ? [.agent, .model, .side] : [.model, .side] }

    private func move(_ step: Int) {
        switch column {
        case .agent:
            let ids = providers.map(\.provider)
            guard !ids.isEmpty else { return }
            let at = ids.firstIndex(of: shownProvider ?? "") ?? 0
            litAgent = ids[(at + step).clamped(to: 0...(ids.count - 1))]
            litModel = nil
        case .model:
            let ids = modelIds
            guard !ids.isEmpty else { return }
            let from = ids.firstIndex(of: litModel ?? focusedModel?.value ?? "")
            let at = from.map { $0 + step } ?? 0
            litModel = ids[at.clamped(to: 0...(ids.count - 1))]
        case .side:
            let rows = sideRows
            guard !rows.isEmpty else { return }
            let from = litSide ?? sideCurrent ?? -step
            litSide = (from + step).clamped(to: 0...(rows.count - 1))
        }
    }

    /// The place of the current effort, else current permission, else current
    /// mode on the right.
    private var sideCurrent: Int? {
        sideRows.firstIndex {
            switch $0 {
            case .effort(let effort): effort.current
            case .permission(let permission): permission.current
            case .mode(let mode): mode.current
            }
        }
    }

    private func across(_ step: Int) {
        let all = columns
        guard let at = all.firstIndex(of: column) else { return }
        let next = all[(at + step).clamped(to: 0...(all.count - 1))]
        guard next != column else { return }
        column = next
        switch next {
        case .agent: litAgent = litAgent ?? provider
        case .model: litModel = litModel ?? focusedModel?.value ?? modelIds.first
        case .side: litSide = litSide ?? sideCurrent ?? (sideRows.isEmpty ? nil : 0)
        }
    }

    private func enter() {
        switch column {
        case .agent:
            if let litAgent { chooseProvider(litAgent) }
            self.litAgent = nil
        case .model:
            if litModel == Self.olderRow {
                showOlder.toggle()
            } else if let model = modelRows.first(where: { $0.value == (litModel ?? focusedModel?.value) }) {
                pick(model: model)
            }
        case .side:
            if let litSide, sideRows.indices.contains(litSide) { pick(side: sideRows[litSide]) }
        }
    }

    // MARK: - Columns

    private var providerColumn: some View {
        VStack(alignment: .leading, spacing: 2) {
            ColumnHead("Agent")
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(providers) { item in
                        PickerRow(
                            selected: item.provider == provider,
                            lit: item.provider == litAgent,
                            enabled: true,
                            hover: { inside in
                                guard inside else { return }
                                aim.hoverProvider(item.provider) { hovered in
                                    if litAgent != hovered { litModel = nil }
                                    litAgent = hovered
                                    column = .agent
                                }
                            }
                        ) {
                            aim.cancelAll()
                            chooseProvider(item.provider)
                            litAgent = nil
                        } content: {
                            providerLabel(item)
                        }
                    }
                }
            }
            .scrollIndicators(.automatic)
        }
        .padding(6)
        .frame(width: Self.agentWidth, alignment: .topLeading)
        .frame(maxHeight: .infinity, alignment: .top)
    }

    private func providerLabel(_ item: ProviderItem) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Group {
                if let glyph = item.glyph {
                    Icon(glyph, size: 14, brand: true)
                } else {
                    Color.clear.frame(width: 14, height: 14)
                }
            }
            .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4.5 }
            VStack(alignment: .leading, spacing: 1) {
                Text(item.name)
                if let note = item.note {
                    Text(note).font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private var search: some View {
        HStack(spacing: 6) {
            Icon(.search, size: 13).foregroundStyle(Palette.textTertiary)
            TextField("Search models", text: $query)
                .textFieldStyle(.plain)
                .focused($searching)
                .onSubmit(enter)
                .onKeyPress(.downArrow) { move(1); return .handled }
                .onKeyPress(.upArrow) { move(-1); return .handled }
                .onKeyPress(.leftArrow) { across(-1); return .handled }
                .onKeyPress(.rightArrow) { across(1); return .handled }
                .onKeyPress(.escape) { dismiss(); return .handled }
                .onChange(of: query) {
                    column = .model
                    litModel = modelRows.first?.value
                }
        }
        .padding(.horizontal, 8)
        .frame(height: 28)
        .background(RoundedRectangle(cornerRadius: Radius.control, style: .continuous).fill(Palette.well))
    }

    private var modelColumn: some View {
        VStack(alignment: .leading, spacing: 4) {
            search
            ScrollViewReader { scroller in
                ScrollView {
                    VStack(alignment: .leading, spacing: 2) { modelList }
                }
                .onChange(of: litModel) { _, lit in
                    if let lit { scroller.scrollTo(lit) }
                }
            }
        }
        .padding(6)
        .frame(width: Self.modelWidth, alignment: .topLeading)
        .frame(maxHeight: .infinity, alignment: .top)
    }

    @ViewBuilder private var modelList: some View {
        if view == nil {
            Text("Loading models…")
                .foregroundStyle(Palette.textSecondary)
                .padding(8)
        } else if models.isEmpty {
            Text("No models listed")
                .foregroundStyle(Palette.textSecondary)
                .padding(8)
        }
        ForEach(modelRows, id: \.value) { choice in
            PickerRow(
                selected: choice.current && !previewing,
                lit: choice.value == litModel,
                enabled: view?.changeable.model == true,
                hover: { inside in
                    guard inside else { return }
                    aim.hoverModel(choice.value) { hovered in
                        litModel = hovered
                        column = .model
                    }
                }
            ) {
                aim.cancelAll()
                pick(model: choice)
            } content: {
                VStack(alignment: .leading, spacing: 1) {
                    Text(choice.displayName).foregroundStyle(Palette.text).lineLimit(1)
                    if !choice.description.isEmpty {
                        Text(choice.description)
                            .font(.ui(.meta))
                            .foregroundStyle(Palette.textSecondary)
                            .lineLimit(1)
                    }
                }
            }
            .id(choice.value)
        }
        if !filtering, !older.isEmpty {
            PickerRow(
                selected: false, lit: litModel == Self.olderRow, enabled: true, check: false,
                hover: { inside in
                    guard inside else { return }
                    aim.hoverModel(Self.olderRow) { hovered in
                        litModel = hovered
                        column = .model
                    }
                }
            ) {
                showOlder.toggle()
            } content: {
                HStack(spacing: 6) {
                    Icon(showOlder ? .chevronDown : .chevronRight, size: 11)
                        .foregroundStyle(Palette.textTertiary)
                    Text("Older models").foregroundStyle(Palette.textSecondary)
                    Text("\(older.count)").font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
                }
            }
            .id(Self.olderRow)
        }
        if filtering, modelRows.isEmpty {
            Text("No matching models").foregroundStyle(Palette.textSecondary).padding(8)
        }
    }

    private var sideColumn: some View {
        let rows = sideRows
        let pickable: (SideRow) -> Bool = { row in
            switch row {
            case .effort:
                guard let view else { return false }
                return focusedModel?.current == true && !previewing ? view.changeable.effort : view.changeable.model
            case .permission(let permission):
                return view?.changeable.permission == true && permission.settable
            case .mode:
                return view?.changeable.mode == true
            }
        }
        return ScrollView {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    if let heading = sectionHeading(at: index, in: rows) {
                        ColumnHead(heading).padding(.top, index == 0 ? 0 : 6)
                    }
                    PickerRow(
                        selected: sideSelected(row),
                        lit: litSide == index,
                        enabled: pickable(row),
                        hover: { inside in
                            if inside {
                                litSide = index
                                column = .side
                            } else if litSide == index, column != .side {
                                litSide = nil
                            }
                        }
                    ) {
                        aim.cancelAll()
                        pick(side: row)
                    } content: {
                        sideLabel(row)
                    }
                }
                if rows.isEmpty, view != nil {
                    ColumnHead("Effort")
                    Text("Nothing to choose")
                        .font(.ui(.meta))
                        .foregroundStyle(Palette.textTertiary)
                        .padding(.horizontal, 8)
                }
            }
            .padding(6)
        }
        .frame(width: Self.sideWidth, alignment: .topLeading)
        .frame(maxHeight: .infinity, alignment: .top)
    }

    private func sectionKind(_ row: SideRow) -> Int {
        switch row {
        case .effort: 0
        case .permission: 1
        case .mode: 2
        }
    }

    private func sectionHeading(at index: Int, in rows: [SideRow]) -> String? {
        let kind = sectionKind(rows[index])
        if index > 0 && sectionKind(rows[index - 1]) == kind { return nil }
        switch rows[index] {
        case .effort: return "Effort"
        case .permission: return "Permission"
        case .mode: return "Mode"
        }
    }

    private func sideSelected(_ row: SideRow) -> Bool {
        switch row {
        case .effort(let effort): effort.current && !previewing
        case .permission(let permission): permission.current && !previewing
        case .mode(let mode): mode.current && !previewing
        }
    }

    @ViewBuilder private func sideLabel(_ row: SideRow) -> some View {
        switch row {
        case .effort(let effort):
            Text(ChatWords.effort(effort.value))
        case .permission(let permission):
            let detail = ChatWords.permissionDetail(permission)
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 5) {
                    if permission.neverAsks {
                        Icon(.shieldAlert, size: 12).foregroundStyle(Palette.caution)
                    }
                    Text(ChatWords.permission(permission))
                        .foregroundStyle(permission.neverAsks ? Palette.caution : Palette.text)
                        .lineLimit(1)
                }
                if !detail.isEmpty {
                    Text(detail)
                        .font(.ui(.caption))
                        .foregroundStyle(permission.neverAsks ? Palette.caution.opacity(0.8) : Palette.textTertiary)
                        .lineLimit(2)
                }
            }
        case .mode(let mode):
            Text(ChatWords.mode(mode))
        }
    }
}

extension Comparable {
    fileprivate func clamped(to range: ClosedRange<Self>) -> Self {
        min(max(self, range.lowerBound), range.upperBound)
    }
}

/// A column's quiet heading.
private struct ColumnHead: View {
    let title: String
    init(_ title: String) { self.title = title }

    var body: some View {
        Text(title)
            .font(.ui(.caption, weight: .medium))
            .foregroundStyle(Palette.textTertiary)
            .padding(.horizontal, 8)
            .frame(height: 28, alignment: .leading)
    }
}

/// One pick: lit under the pointer or the keys, a check at the end of the
/// current one.
private struct PickerRow<Content: View>: View {
    let selected: Bool
    let lit: Bool
    let enabled: Bool
    let check: Bool
    let hover: (Bool) -> Void
    let pick: () -> Void
    @ViewBuilder let content: Content

    init(
        selected: Bool, lit: Bool, enabled: Bool, check: Bool = true, hover: @escaping (Bool) -> Void,
        pick: @escaping () -> Void, @ViewBuilder content: () -> Content
    ) {
        self.selected = selected
        self.lit = lit
        self.enabled = enabled
        self.check = check
        self.hover = hover
        self.pick = pick
        self.content = content()
    }

    var body: some View {
        Button(action: pick) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                content.frame(maxWidth: .infinity, alignment: .leading)
                if check {
                    Icon(.check, size: 12)
                        .foregroundStyle(Palette.accent)
                        .opacity(selected ? 1 : 0)
                        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4.5 }
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                    .fill(lit && enabled ? Palette.hover : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .opacity(enabled ? 1 : 0.5)
        .onHover(perform: hover)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
