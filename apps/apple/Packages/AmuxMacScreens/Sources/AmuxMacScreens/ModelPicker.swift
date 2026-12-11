import AmuxValues
import AmuxWords
import SwiftUI

/// The agent's model, effort and mode, picked in one panel rather than a
/// long menu: the providers down the left when the agent is not started
/// yet, the provider's models in the middle with what each is for and a
/// search, and the chosen model's efforts and the agent's modes on the
/// right. A pick applies at once and the panel stays, so a model and its
/// effort are chosen in one visit.
///
/// The panel keeps one size whatever it lists, and each column scrolls on
/// its own: a popover that grew and shrank with the agent's list jumped
/// about under the pointer, and could flip to the chip's other side.
/// Hovering an agent shows its models without choosing it, so a model of
/// another agent is one click; hovering a model shows its efforts. The
/// keys do the same: typing searches, the arrows move up and down a column
/// and across the columns, Return picks and Escape closes.
struct ModelPicker: View {
    /// A provider the agent could be, for a new agent; none once it runs.
    struct ProviderItem: Identifiable {
        /// The provider's id, as its host lists it.
        let provider: String
        let name: String
        /// Its mark, where the app carries one; else the name stands alone.
        let glyph: Glyph?
        /// What stands in its way there: "Not signed in on build-box". It
        /// can still be picked, as on the phone: the page then says how to
        /// sign in, and a person who signed in elsewhere tries by sending.
        var note: String?
        var id: String { provider }
    }

    var providers: [ProviderItem] = []
    var provider: String?
    let settings: SettingsView?
    /// What another provider would offer, shown while it is hovered; nil
    /// until its host says.
    var preview: (String) -> SettingsView? = { _ in nil }
    var chooseProvider: (String) -> Void = { _ in }
    let chooseModel: (String) -> Void
    let chooseEffort: (String) -> Void
    let chooseMode: (String) -> Void
    /// Leaves a new agent's mode unpicked, so it starts in the one its own
    /// settings name; offered where its modes name no normal one.
    var chooseOwnMode: (() -> Void)?

    /// The panel's one height: eight models with a line of description
    /// each, under the search.
    static let height: CGFloat = 400
    static let agentWidth: CGFloat = 140
    static let modelWidth: CGFloat = 248
    static let sideWidth: CGFloat = 140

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

    /// The "Older models" row's place among the model rows' ids.
    private static let olderRow = "\u{0}older"

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            if providers.count > 1 {
                providerColumn
                Rectangle().fill(Palette.line).frame(width: 1)
            }
            modelColumn
            Rectangle().fill(Palette.line).frame(width: 1)
            sideColumn
        }
        .font(.ui(.body))
        .frame(height: Self.height)
        .onAppear { searching = true }
        // The right column's rows are the lit model's or agent's: a row lit
        // there by its place would light a row of another list.
        .onChange(of: litModel) { litSide = nil }
        .onChange(of: litAgent) { litSide = nil }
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

    /// The model rows in order: with a search, every model that matches
    /// it; without, the newest of each line and, once opened, the older.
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

    /// The rows the keys step through in the middle, the "Older models"
    /// row among them.
    private var modelIds: [String] {
        let rows = modelRows.map(\.value)
        return !filtering && !older.isEmpty ? rows + [Self.olderRow] : rows
    }

    /// The model whose efforts show: the one lit, else the current one.
    private var focusedModel: ModelChoice? {
        models.first { $0.value == litModel } ?? models.first(where: \.current)
    }

    /// The focused model's efforts: as the settings mark them for the
    /// current model, else as that model lists them.
    private var efforts: [EffortChoice] {
        guard let model = focusedModel else { return view?.efforts ?? [] }
        if model.current { return view?.efforts ?? [] }
        return model.efforts.map {
            EffortChoice(value: $0, current: false, default: $0 == model.defaultEffort, unlisted: false)
        }
    }

    private var modes: [ModeChoice] { (view?.modes ?? []).filter { !$0.unlisted } }
    private var ownMode: Bool { chooseOwnMode != nil && !modes.isEmpty && !modes.contains(where: \.normal) }

    /// The rows on the right, in order.
    private enum SideRow {
        case effort(EffortChoice)
        case ownMode
        case mode(ModeChoice)
    }

    private var sideRows: [SideRow] {
        efforts.map(SideRow.effort) + (ownMode ? [.ownMode] : []) + modes.map(SideRow.mode)
    }

    // MARK: - Picks

    /// Makes the shown agent the chosen one, if it is not.
    private func adoptShown() {
        if previewing, let litAgent { chooseProvider(litAgent) }
    }

    private func pick(model: ModelChoice) {
        adoptShown()
        litAgent = nil
        chooseModel(model.value)
        litModel = model.value
    }

    private func pick(side row: SideRow) {
        switch row {
        case .effort(let effort):
            adoptShown()
            if let model = focusedModel, !model.current || previewing { chooseModel(model.value) }
            chooseEffort(effort.value)
        case .ownMode:
            adoptShown()
            chooseOwnMode?()
        case .mode(let mode):
            adoptShown()
            chooseMode(mode.value)
        }
        litAgent = nil
    }

    // MARK: - Keys

    private var columns: [Column] { providers.count > 1 ? [.agent, .model, .side] : [.model, .side] }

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

    /// The place of the current effort, else the current mode, on the right.
    private var sideCurrent: Int? {
        sideRows.firstIndex {
            switch $0 {
            case .effort(let effort): effort.current
            case .mode(let mode): mode.current
            case .ownMode: false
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
                            hover: {
                                if $0 {
                                    if litAgent != item.provider { litModel = nil }
                                    litAgent = item.provider
                                    column = .agent
                                }
                            }
                        ) {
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
            // An agent with no mark keeps the mark's room, so every name
            // starts on one line.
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
            // Nothing listed yet, as for an agent that names its models
            // only once a conversation has started: it starts on its own.
            Text("Starts on its own model")
                .foregroundStyle(Palette.textSecondary)
                .padding(8)
        }
        ForEach(modelRows, id: \.value) { choice in
            PickerRow(
                selected: choice.current && !previewing,
                lit: choice.value == litModel,
                enabled: view?.changeable.model == true,
                hover: {
                    if $0 {
                        litModel = choice.value
                        column = .model
                    }
                }
            ) {
                pick(model: choice)
            } content: {
                VStack(alignment: .leading, spacing: 1) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(choice.displayName).foregroundStyle(Palette.text).lineLimit(1)
                        if choice.default {
                            Text("Default").font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
                        }
                    }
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
                hover: {
                    if $0 {
                        litModel = Self.olderRow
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
            case .ownMode: return true
            case .mode: return view?.changeable.mode == true
            }
        }
        return ScrollView {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    if index == 0, case .effort = row { ColumnHead("Effort") }
                    if isFirstMode(index, rows) {
                        ColumnHead("Mode").padding(.top, efforts.isEmpty ? 0 : 6)
                    }
                    PickerRow(
                        selected: sideSelected(row),
                        lit: litSide == index,
                        enabled: pickable(row),
                        hover: {
                            if $0 {
                                litSide = index
                                column = .side
                            } else if litSide == index, column != .side {
                                litSide = nil
                            }
                        }
                    ) {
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

    private func isFirstMode(_ index: Int, _ rows: [SideRow]) -> Bool {
        let isMode: (SideRow) -> Bool = {
            if case .effort = $0 { return false }
            return true
        }
        return isMode(rows[index]) && (index == 0 || !isMode(rows[index - 1]))
    }

    private func sideSelected(_ row: SideRow) -> Bool {
        switch row {
        case .effort(let effort): effort.current && !previewing
        case .ownMode: !previewing && !modes.contains(where: \.current)
        case .mode(let mode): mode.current && !previewing
        }
    }

    @ViewBuilder private func sideLabel(_ row: SideRow) -> some View {
        switch row {
        case .effort(let effort):
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                // As the provider spells it, as every client names an
                // effort: "xhigh", not "Xhigh".
                Text(effort.value)
                if effort.default {
                    Text("Default").font(.ui(.caption)).foregroundStyle(Palette.textTertiary)
                }
            }
        case .ownMode:
            Text(ChatWords.agentsOwnMode)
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
