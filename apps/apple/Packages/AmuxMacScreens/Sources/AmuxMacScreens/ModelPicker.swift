import AmuxAppCore
import AmuxValues
import AmuxWords
import AppKit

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
    private var pendingProvider: (id: String, commit: @MainActor (String) -> Void)?
    private var pendingModel: (id: String, commit: @MainActor (String) -> Void)?
    private var providerTimer: Task<Void, Never>?
    private var modelTimer: Task<Void, Never>?
    private let dwellNs: UInt64 = 220_000_000

    var modelColumnLeftX: CGFloat = 0
    var sideColumnLeftX: CGFloat = 0
    var panelHeight: CGFloat = ModelPickerView.height

    isolated deinit {
        providerTimer?.cancel()
        modelTimer?.cancel()
    }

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

    func hoverProvider(_ id: String, apply: @escaping @MainActor (String) -> Void) {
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

    func hoverModel(_ id: String, apply: @escaping @MainActor (String) -> Void) {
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
@MainActor
final class ModelPickerView: MacView, NSTextFieldDelegate {
    /// A provider the agent could be, for a new agent; none once it runs.
    struct ProviderItem: Identifiable, Equatable {
        /// The provider's id, as its host lists it.
        let provider: String
        let name: String
        /// Its mark, where the app carries one; else the name stands alone.
        let glyph: Glyph?
        /// What stands in its way there: "Not signed in on build-box".
        var note: String?
        var id: String { provider }
    }

    /// The panel's one height: eight models with a line of description each,
    /// under the search.
    static let height: CGFloat = 400
    static let agentWidth: CGFloat = 140
    static let modelWidth: CGFloat = 248
    static let sideWidth: CGFloat = 176

    private enum Column { case agent, model, side }
    private enum SideRow {
        case effort(EffortChoice)
        case permission(PermissionChoice)
        case mode(ModeChoice)
    }

    /// The "Older models" row's place among the model rows' ids.
    private static let olderRow = "\u{0}older"

    private var providers: [ProviderItem]
    private var provider: String?
    private var settings: SettingsView?
    private var initialSetting: AgentSetting?
    private let preview: @MainActor (String) -> SettingsView?
    private let chooseProvider: @MainActor (String) -> Void
    private let chooseModel: @MainActor (String?, String) -> Void
    private let chooseEffort: @MainActor (String?, String) -> Void
    private let choosePermission: @MainActor (String?, String) -> Void
    private let chooseMode: @MainActor (String?, String) -> Void
    private let onDismiss: @MainActor () -> Void

    private var query = ""
    private var column = Column.model
    private var litAgent: String?
    private var litModel: String?
    private var litSide: Int?
    private var showOlder = false
    private let aim = HoverAimController()
    private var trackingArea: NSTrackingArea?
    private var focusedOnce = false

    private let providerColumnView = NSView()
    private let providerDivider = MacHairlineView(axis: .vertical)
    private let providerListStack = MacVStackView(spacing: 2, alignment: .width)

    private let modelColumnView = NSView()
    private let searchContainer = MacSurfaceView(fill: Palette.nsWell, cornerRadius: Radius.control)
    private let searchField = NSTextField()
    private let modelScrollView = PickerScrollView()
    private let modelListStack = MacVStackView(spacing: 2, alignment: .width)
    private var modelRowViews: [String: PickerRowView] = [:]
    private var providerRowViews: [String: PickerRowView] = [:]

    private let sideColumnView = NSView()
    private let sideScrollView = PickerScrollView()
    private let sideListStack = MacVStackView(
        spacing: 2, alignment: .width, insets: NSEdgeInsets(top: 6, left: 6, bottom: 6, right: 6))

    init(
        providers: [ProviderItem] = [],
        provider: String? = nil,
        settings: SettingsView?,
        initialSetting: AgentSetting? = nil,
        preview: @escaping @MainActor (String) -> SettingsView? = { _ in nil },
        chooseProvider: @escaping @MainActor (String) -> Void = { _ in },
        chooseModel: @escaping @MainActor (String?, String) -> Void,
        chooseEffort: @escaping @MainActor (String?, String) -> Void,
        choosePermission: @escaping @MainActor (String?, String) -> Void,
        chooseMode: @escaping @MainActor (String?, String) -> Void,
        onDismiss: @escaping @MainActor () -> Void = {}
    ) {
        self.providers = providers
        self.provider = provider
        self.settings = settings
        self.initialSetting = initialSetting
        self.preview = preview
        self.chooseProvider = chooseProvider
        self.chooseModel = chooseModel
        self.chooseEffort = chooseEffort
        self.choosePermission = choosePermission
        self.chooseMode = chooseMode
        self.onDismiss = onDismiss
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false

        buildLayout()
        syncAimGeometry()
        rebuildAll()
    }

    isolated deinit {
        aim.cancelAll()
    }

    func update(
        providers: [ProviderItem]? = nil,
        provider: String?? = nil,
        settings: SettingsView?
    ) {
        let nextProviders = providers ?? self.providers
        let nextProvider = provider ?? self.provider
        // The page says itself again for things the picker does not show, and
        // rows made anew lose the pointer over them.
        guard nextProviders != self.providers || nextProvider != self.provider || settings != self.settings || previewing
        else { return }
        self.providers = nextProviders
        self.provider = nextProvider
        self.settings = settings
        syncAimGeometry()
        rebuildAll()
    }

    private var hasProviders: Bool { providers.count > 1 }
    private var modelColumnLeftX: CGFloat { hasProviders ? Self.agentWidth + 1 : 0 }
    private var sideColumnLeftX: CGFloat { modelColumnLeftX + Self.modelWidth + 1 }
    private var totalWidth: CGFloat {
        (hasProviders ? Self.agentWidth + 1 : 0) + Self.modelWidth + 1 + Self.sideWidth
    }

    override var intrinsicContentSize: NSSize {
        NSSize(width: totalWidth, height: Self.height)
    }

    private func buildLayout() {
        // Provider column
        providerColumnView.translatesAutoresizingMaskIntoConstraints = false
        providerColumnView.constrainSize(width: Self.agentWidth, height: Self.height)
        let providerScroll = PickerScrollView()
        providerScroll.setContent(providerListStack)
        let providerStack = MacVStackView(
            spacing: 2,
            alignment: .width,
            insets: NSEdgeInsets(top: 6, left: 6, bottom: 6, right: 6),
            arrangedSubviews: [ColumnHeadView("Agent"), providerScroll]
        )
        providerColumnView.addPinnedSubview(providerStack)

        // Model column
        modelColumnView.translatesAutoresizingMaskIntoConstraints = false
        modelColumnView.constrainSize(width: Self.modelWidth, height: Self.height)
        let searchIcon = MacIconView(.search, size: 13, tint: Palette.nsTextTertiary)
        searchField.translatesAutoresizingMaskIntoConstraints = false
        searchField.placeholderString = "Search models"
        searchField.isBordered = false
        searchField.drawsBackground = false
        searchField.focusRingType = .none
        searchField.cell?.usesSingleLineMode = true
        searchField.cell?.isScrollable = true
        searchField.font = Faces.ui(.body)
        searchField.textColor = Palette.nsText
        searchField.delegate = self
        let searchRow = MacHStackView(
            spacing: 6,
            alignment: .centerY,
            insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8),
            arrangedSubviews: [searchIcon, searchField]
        )
        searchContainer.constrainSize(height: 28)
        searchContainer.addPinnedSubview(searchRow)

        modelScrollView.setContent(modelListStack)
        let modelStack = MacVStackView(
            spacing: 4,
            alignment: .width,
            insets: NSEdgeInsets(top: 6, left: 6, bottom: 6, right: 6),
            arrangedSubviews: [searchContainer, modelScrollView]
        )
        modelColumnView.addPinnedSubview(modelStack)

        // Side column
        sideColumnView.translatesAutoresizingMaskIntoConstraints = false
        sideColumnView.constrainSize(width: Self.sideWidth, height: Self.height)
        sideScrollView.setContent(sideListStack)
        sideColumnView.addPinnedSubview(sideScrollView)

        let sideDivider = MacHairlineView(axis: .vertical)
        let row = MacHStackView(
            spacing: 0,
            alignment: .top,
            arrangedSubviews: [providerColumnView, providerDivider, modelColumnView, sideDivider, sideColumnView]
        )
        addPinnedSubview(row)
        NSLayoutConstraint.activate([
            providerDivider.heightAnchor.constraint(equalToConstant: Self.height),
            sideDivider.heightAnchor.constraint(equalToConstant: Self.height),
        ])
    }

    private func syncAimGeometry() {
        providerColumnView.isHidden = !hasProviders
        providerDivider.isHidden = !hasProviders
        aim.modelColumnLeftX = modelColumnLeftX
        aim.sideColumnLeftX = sideColumnLeftX
        aim.panelHeight = Self.height
        invalidateIntrinsicContentSize()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window {
            syncAimGeometry()
            if !focusedOnce {
                focusedOnce = true
                focusInitialSetting()
            }
            window.makeFirstResponder(searchField)
        } else {
            aim.cancelAll()
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseMoved, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        let point = convert(event.locationInWindow, from: nil)
        guard bounds.contains(point) else { return }
        aim.moved(to: point)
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
        rebuildSideColumn()
    }

    // MARK: - Search field & keyboard navigation

    func controlTextDidChange(_ obj: Notification) {
        query = searchField.stringValue
        column = .model
        litModel = modelRows.first?.value
        litSide = nil
        rebuildModelsColumn()
        rebuildSideColumn()
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        switch commandSelector {
        case #selector(NSResponder.moveDown(_:)):
            move(1)
            return true
        case #selector(NSResponder.moveUp(_:)):
            move(-1)
            return true
        case #selector(NSResponder.moveLeft(_:)):
            across(-1)
            return true
        case #selector(NSResponder.moveRight(_:)):
            across(1)
            return true
        case #selector(NSResponder.insertNewline(_:)):
            enter()
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            onDismiss()
            return true
        default:
            return false
        }
    }

    // MARK: - What is shown

    private var shownProvider: String? { litAgent ?? provider }
    private var previewing: Bool { litAgent != nil && litAgent != provider }
    private var view: SettingsView? {
        guard previewing, let litAgent else { return settings }
        return preview(litAgent)
    }

    private var models: [ModelChoice] { view?.models ?? [] }
    private var older: [ModelChoice] { models.filter(\.older) }

    private var words: String { query.trimmingCharacters(in: .whitespaces).lowercased() }
    private var filtering: Bool { !words.isEmpty }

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

    private var modelIds: [String] {
        let rows = modelRows.map(\.value)
        return !filtering && !older.isEmpty ? rows + [Self.olderRow] : rows
    }

    private var focusedModel: ModelChoice? {
        models.first { $0.value == litModel } ?? models.first(where: \.current)
    }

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

    private var sideRows: [SideRow] {
        efforts.map(SideRow.effort) + permissions.map(SideRow.permission) + modes.map(SideRow.mode)
    }

    // MARK: - Picks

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
        litSide = nil
        rebuildAll()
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
        rebuildAll()
    }

    // MARK: - Keys

    private var columns: [Column] { hasProviders ? [.agent, .model, .side] : [.model, .side] }

    private func move(_ step: Int) {
        switch column {
        case .agent:
            let ids = providers.map(\.provider)
            guard !ids.isEmpty else { return }
            let at = ids.firstIndex(of: shownProvider ?? "") ?? 0
            let next = ids[(at + step).clamped(to: 0...(ids.count - 1))]
            if litAgent != next {
                litAgent = next
                litModel = nil
                litSide = nil
                showLitProvider()
            }
        case .model:
            let ids = modelIds
            guard !ids.isEmpty else { return }
            let from = ids.firstIndex(of: litModel ?? focusedModel?.value ?? "")
            let at = from.map { $0 + step } ?? 0
            let next = ids[at.clamped(to: 0...(ids.count - 1))]
            if litModel != next {
                litModel = next
                litSide = nil
                updateModelLitStates()
                rebuildSideColumn()
                scrollLitModelIntoView()
            }
        case .side:
            let rows = sideRows
            guard !rows.isEmpty else { return }
            let from = litSide ?? sideCurrent ?? -step
            litSide = (from + step).clamped(to: 0...(rows.count - 1))
            updateSideLitStates()
        }
    }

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
        case .agent:
            if litAgent == nil { litAgent = provider }
        case .model:
            if litModel == nil { litModel = focusedModel?.value ?? modelIds.first }
        case .side:
            if litSide == nil { litSide = sideCurrent ?? (sideRows.isEmpty ? nil : 0) }
        }
        rebuildAll()
        if next == .model { scrollLitModelIntoView() }
    }

    private func enter() {
        switch column {
        case .agent:
            if let litAgent { chooseProvider(litAgent) }
            self.litAgent = nil
            rebuildAll()
        case .model:
            if litModel == Self.olderRow {
                showOlder.toggle()
                rebuildModelsColumn()
            } else if let model = modelRows.first(where: { $0.value == (litModel ?? focusedModel?.value) }) {
                pick(model: model)
            }
        case .side:
            if let litSide, sideRows.indices.contains(litSide) { pick(side: sideRows[litSide]) }
        }
    }

    private func scrollLitModelIntoView() {
        guard let litModel, let row = modelRowViews[litModel] else { return }
        // Rows just made have no place to scroll to until they are laid out.
        modelScrollView.layoutSubtreeIfNeeded()
        row.scrollToVisible(row.bounds)
    }

    // MARK: - Rendering columns

    private func rebuildAll() {
        rebuildProviderColumn()
        rebuildModelsColumn()
        rebuildSideColumn()
    }

    /// Lights the provider under the pointer or the keys, and lists its
    /// models beside it.
    private func showLitProvider() {
        for (id, row) in providerRowViews { row.isLit = id == litAgent }
        rebuildModelsColumn()
        rebuildSideColumn()
    }

    private func rebuildProviderColumn() {
        clearStack(providerListStack)
        providerRowViews.removeAll(keepingCapacity: true)
        guard hasProviders else { return }
        for item in providers {
            let iconBox = NSView()
            iconBox.translatesAutoresizingMaskIntoConstraints = false
            iconBox.constrainSize(width: 14, height: 14)
            if let glyph = item.glyph {
                let icon = MacIconView(glyph, size: 14, tint: Palette.nsText, brand: true)
                iconBox.addSubview(icon)
                icon.center(in: iconBox)
            }
            let nameLabel = MacLabel(item.name, size: .body, color: Palette.nsText, lines: 1)
            let labelStack = MacVStackView(spacing: 1, alignment: .width, arrangedSubviews: [nameLabel])
            if let note = item.note {
                let noteLabel = MacLabel(note, size: .caption, color: Palette.nsTextTertiary, lines: 0, lineBreakMode: .byWordWrapping)
                labelStack.addArrangedSubview(noteLabel)
            }
            let content = NSView()
            content.translatesAutoresizingMaskIntoConstraints = false
            content.addPinnedSubview(labelStack, insets: NSEdgeInsets(top: 0, left: 14 + 8, bottom: 0, right: 0))
            content.addSubview(iconBox)
            iconBox.leadingAnchor.constraint(equalTo: content.leadingAnchor).isActive = true
            iconBox.centre(on: nameLabel).isActive = true
            let row = PickerRowView(
                selected: item.provider == provider,
                lit: item.provider == litAgent,
                enabled: true,
                checkOn: nameLabel,
                content: content,
                onHover: { [weak self] inside in
                    guard inside, let self else { return }
                    self.aim.hoverProvider(item.provider) { [weak self] hovered in
                        guard let self else { return }
                        self.column = .agent
                        guard self.litAgent != hovered else { return }
                        self.litAgent = hovered
                        self.litModel = nil
                        self.litSide = nil
                        self.showLitProvider()
                    }
                },
                onPick: { [weak self] in
                    guard let self else { return }
                    self.aim.cancelAll()
                    self.chooseProvider(item.provider)
                    self.litAgent = nil
                    self.litSide = nil
                    self.rebuildAll()
                }
            )
            providerRowViews[item.provider] = row
            providerListStack.addArrangedSubview(row)
        }
    }

    private func rebuildModelsColumn() {
        clearStack(modelListStack)
        modelRowViews.removeAll(keepingCapacity: true)
        if view == nil {
            let loading = MacLabel("Loading models…", size: .body, color: Palette.nsTextSecondary, lines: 1)
            let wrap = NSView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(loading, inset: 8)
            modelListStack.addArrangedSubview(wrap)
        } else if models.isEmpty {
            let empty = MacLabel("No models listed", size: .body, color: Palette.nsTextSecondary, lines: 1)
            let wrap = NSView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(empty, inset: 8)
            modelListStack.addArrangedSubview(wrap)
        }
        for choice in modelRows {
            let nameLabel = MacLabel(choice.displayName, size: .body, color: Palette.nsText, lines: 1)
            let stack = MacVStackView(spacing: 1, alignment: .width, arrangedSubviews: [nameLabel])
            if !choice.description.isEmpty {
                let desc = MacLabel(choice.description, size: .meta, color: Palette.nsTextSecondary, lines: 1)
                stack.addArrangedSubview(desc)
            }
            let row = PickerRowView(
                selected: choice.current && !previewing,
                lit: choice.value == litModel,
                enabled: view?.changeable.model == true,
                checkOn: nameLabel,
                content: stack,
                onHover: { [weak self] inside in
                    guard inside, let self else { return }
                    self.aim.hoverModel(choice.value) { [weak self] hovered in
                        guard let self else { return }
                        let changed = self.litModel != hovered
                        self.litModel = hovered
                        self.column = .model
                        if changed { self.litSide = nil }
                        self.updateModelLitStates()
                        if changed { self.rebuildSideColumn() }
                    }
                },
                onPick: { [weak self] in
                    guard let self else { return }
                    self.aim.cancelAll()
                    self.pick(model: choice)
                }
            )
            modelRowViews[choice.value] = row
            modelListStack.addArrangedSubview(row)
        }
        if !filtering, !older.isEmpty {
            let chevron = MacIconView(showOlder ? .chevronDown : .chevronRight, size: 11, tint: Palette.nsTextTertiary)
            let title = MacLabel("Older models", size: .body, color: Palette.nsTextSecondary, lines: 1)
            let count = MacLabel("\(older.count)", size: .caption, color: Palette.nsTextTertiary, lines: 1)
            let spacer = NSView()
            spacer.translatesAutoresizingMaskIntoConstraints = false
            spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
            let content = MacHStackView(
                spacing: 6, alignment: .centerY, arrangedSubviews: [chevron, title, count, spacer])
            let row = PickerRowView(
                selected: false,
                lit: litModel == Self.olderRow,
                enabled: true,
                checkOn: nil,
                content: content,
                onHover: { [weak self] inside in
                    guard inside, let self else { return }
                    self.aim.hoverModel(Self.olderRow) { [weak self] hovered in
                        guard let self else { return }
                        let changed = self.litModel != hovered
                        self.litModel = hovered
                        self.column = .model
                        if changed { self.litSide = nil }
                        self.updateModelLitStates()
                        if changed { self.rebuildSideColumn() }
                    }
                },
                onPick: { [weak self] in
                    guard let self else { return }
                    self.showOlder.toggle()
                    self.rebuildModelsColumn()
                }
            )
            modelRowViews[Self.olderRow] = row
            modelListStack.addArrangedSubview(row)
        }
        if filtering, modelRows.isEmpty {
            let none = MacLabel("No matching models", size: .body, color: Palette.nsTextSecondary, lines: 1)
            let wrap = NSView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(none, inset: 8)
            modelListStack.addArrangedSubview(wrap)
        }
    }

    private func updateModelLitStates() {
        for (id, row) in modelRowViews {
            row.isLit = (id == litModel)
        }
    }

    private func rebuildSideColumn() {
        clearStack(sideListStack)
        let rows = sideRows
        for (index, row) in rows.enumerated() {
            if let heading = sectionHeading(at: index, in: rows) {
                let head = ColumnHeadView(heading, topPadding: index == 0 ? 0 : 6)
                sideListStack.addArrangedSubview(head)
            }
            let enabled = isPickable(row)
            let (label, line) = sideLabelView(row)
            let viewRow = PickerRowView(
                selected: sideSelected(row),
                lit: litSide == index,
                enabled: enabled,
                checkOn: line,
                content: label,
                onHover: { [weak self] inside in
                    guard let self else { return }
                    if inside {
                        self.litSide = index
                        self.column = .side
                        self.updateSideLitStates()
                    } else if self.litSide == index, self.column != .side {
                        self.litSide = nil
                        self.updateSideLitStates()
                    }
                },
                onPick: { [weak self] in
                    guard let self else { return }
                    self.aim.cancelAll()
                    self.pick(side: row)
                }
            )
            viewRow.tagIndex = index
            sideListStack.addArrangedSubview(viewRow)
        }
        if rows.isEmpty, view != nil {
            sideListStack.addArrangedSubview(ColumnHeadView("Effort"))
            let none = MacLabel("Nothing to choose", size: .meta, color: Palette.nsTextTertiary, lines: 1)
            let wrap = NSView()
            wrap.translatesAutoresizingMaskIntoConstraints = false
            wrap.addPinnedSubview(none, insets: NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8))
            sideListStack.addArrangedSubview(wrap)
        }
    }

    private func updateSideLitStates() {
        for subview in sideListStack.arrangedSubviews {
            if let row = subview as? PickerRowView {
                row.isLit = (row.tagIndex == litSide)
            }
        }
    }

    private func isPickable(_ row: SideRow) -> Bool {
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

    /// What a row says, and the first line of it.
    private func sideLabelView(_ row: SideRow) -> (NSView, MacLabel) {
        switch row {
        case .effort(let effort):
            let label = MacLabel(ChatWords.effort(effort.value), size: .body, color: Palette.nsText, lines: 1)
            return (label, label)
        case .permission(let permission):
            let detail = ChatWords.permissionDetail(permission)
            var titleItems: [NSView] = []
            if permission.neverAsks {
                titleItems.append(MacIconView(.shieldAlert, size: 12, tint: Palette.nsCaution))
            }
            let title = MacLabel(
                ChatWords.permission(permission),
                size: .body,
                color: permission.neverAsks ? Palette.nsCaution : Palette.nsText,
                lines: 1)
            titleItems.append(title)
            let headRow = MacHStackView(spacing: 5, alignment: .centerY, arrangedSubviews: titleItems)
            let stack = MacVStackView(spacing: 1, alignment: .width, arrangedSubviews: [headRow])
            if !detail.isEmpty {
                let detailLabel = MacLabel(
                    detail,
                    size: .caption,
                    color: permission.neverAsks ? Palette.nsCaution.withAlphaComponent(0.8) : Palette.nsTextTertiary,
                    lines: 2)
                detailLabel.cell?.wraps = true
                stack.addArrangedSubview(detailLabel)
            }
            return (stack, title)
        case .mode(let mode):
            let label = MacLabel(ChatWords.mode(mode), size: .body, color: Palette.nsText, lines: 1)
            return (label, label)
        }
    }

    private func clearStack(_ stack: NSStackView) {
        for view in stack.arrangedSubviews {
            stack.removeArrangedSubview(view)
            view.removeFromSuperview()
        }
    }
}

extension Comparable {
    fileprivate func clamped(to range: ClosedRange<Self>) -> Self {
        min(max(self, range.lowerBound), range.upperBound)
    }
}

/// Flipped vertical scroll view for a picker column.
@MainActor
private final class PickerScrollView: NSScrollView {
    private let flippedDocument = PickerDocumentView()

    init() {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        drawsBackground = false
        borderType = .noBorder
        hasVerticalScroller = true
        hasHorizontalScroller = false
        autohidesScrollers = true
        scrollerStyle = .overlay
        documentView = flippedDocument
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not supported") }

    func setContent(_ content: NSView) {
        flippedDocument.addPinnedSubview(content)
        flippedDocument.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            flippedDocument.topAnchor.constraint(equalTo: contentView.topAnchor),
            flippedDocument.leadingAnchor.constraint(equalTo: contentView.leadingAnchor),
            flippedDocument.trailingAnchor.constraint(equalTo: contentView.trailingAnchor),
        ])
    }

    private final class PickerDocumentView: NSView {
        override var isFlipped: Bool { true }
    }
}

/// A column's quiet heading.
@MainActor
private final class ColumnHeadView: MacView {
    init(_ title: String, topPadding: CGFloat = 0) {
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        let label = MacLabel(title, size: .caption, weight: .medium, color: Palette.nsTextTertiary, lines: 1)
        addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            label.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -8),
            label.topAnchor.constraint(equalTo: topAnchor, constant: topPadding + 7),
            label.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -7),
        ])
    }
}

/// One pick: lit under the pointer or the keys, a check at the end of the
/// current one.
@MainActor
private final class PickerRowView: MacView {
    var tagIndex: Int = -1
    var isLit: Bool {
        didSet {
            if isLit != oldValue { applyAppearance() }
        }
    }
    private let isSelected: Bool
    private let isEnabled: Bool
    private let onHover: @MainActor (Bool) -> Void
    private let onPick: @MainActor () -> Void
    private var trackingArea: NSTrackingArea?

    init(
        selected: Bool,
        lit: Bool,
        enabled: Bool,
        checkOn line: MacLabel?,
        content: NSView,
        onHover: @escaping @MainActor (Bool) -> Void,
        onPick: @escaping @MainActor () -> Void
    ) {
        self.isSelected = selected
        self.isLit = lit
        self.isEnabled = enabled
        self.onHover = onHover
        self.onPick = onPick
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = Radius.control
        layer?.cornerCurve = .continuous
        alphaValue = enabled ? 1 : 0.5

        addPinnedSubview(
            content, insets: NSEdgeInsets(top: 6, left: 8, bottom: 6, right: line == nil ? 8 : 8 + 12 + 8))
        if let line {
            let checkIcon = MacIconView(.check, size: 12, tint: Palette.nsAccent)
            checkIcon.isHidden = !selected
            addSubview(checkIcon)
            checkIcon.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8).isActive = true
            checkIcon.centre(on: line).isActive = true
        }

        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilitySelected(selected)
        setAccessibilityEnabled(enabled)
        applyAppearance()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        onHover(true)
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        onHover(false)
    }

    private var isPressed = false {
        didSet { applyAppearance() }
    }

    override func mouseDown(with event: NSEvent) {
        isPressed = isEnabled
    }

    override func mouseUp(with event: NSEvent) {
        let wasPressed = isPressed
        isPressed = false
        if wasPressed, bounds.contains(convert(event.locationInWindow, from: nil)) { onPick() }
    }

    override func accessibilityPerformPress() -> Bool {
        guard isEnabled else { return false }
        onPick()
        return true
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor =
            isPressed ? resolvedCGColor(Palette.nsPressed) : (isLit && isEnabled) ? resolvedCGColor(Palette.nsHover) : nil
    }
}
