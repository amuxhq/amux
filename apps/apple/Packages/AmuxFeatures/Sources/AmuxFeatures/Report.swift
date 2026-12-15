import AmuxAppCore
import AmuxDesign
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The offer to report what is on screen, after the system has taken a
/// screenshot of it.
///
/// One tap either way. Taking it opens the report on the frame that was frozen
/// when the offer appeared; anywhere else on the screen puts the offer away
/// and lets go of the capture, so an accidental screenshot costs nothing.
public struct ReportPrompt: View {
    @Environment(\.design) private var design
    private let take: @MainActor () -> Void

    public init(take: @escaping @MainActor () -> Void) {
        self.take = take
    }

    public var body: some View {
        Button(action: take) {
            HStack(spacing: 9) {
                Icon(.bug, size: 18)
                    .foregroundStyle(design.inkMuted.color)
                Text("Report")
                    .designFont(.detail, design)
                    .foregroundStyle(design.ink.color)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 11)
            .frosted(Capsule(), wash: 0.88, as: .glass)
            .thumbTarget(y: 2)
        }
        .buttonStyle(.plain)
        .identified("report.prompt", label: "Report")
        .reclaimingThumbTarget(y: 2)
    }
}

/// The offer over the app's content, retained while system UI covers the app.
///
/// Written as a modifier so every surface that can be photographed carries it
/// the same way: the shell puts it over the whole app, and a capture of the
/// screenshot state puts it over the one screen being photographed.
public struct ReportOffer: ViewModifier {
    private let offering: Bool
    private let take: @MainActor () -> Void
    private let dismiss: @MainActor () -> Void

    public init(
        offering: Bool,
        take: @escaping @MainActor () -> Void,
        dismiss: @escaping @MainActor () -> Void
    ) {
        self.offering = offering
        self.take = take
        self.dismiss = dismiss
    }

    public func body(content: Content) -> some View {
        content.overlay {
            if offering {
                // One layer, in order: anywhere-else first so the prompt sits
                // on top of it and stays pressable. Two `overlay` calls would
                // not do — the later one is always the higher one, whatever
                // either says about its depth.
                ZStack(alignment: .bottomLeading) {
                    // Anywhere else is no. The catcher exists only while the
                    // offer does, so nothing it does can swallow a press meant
                    // for the screen underneath at any other time.
                    Color.clear
                        .contentShape(Rectangle())
                        .onTapGesture(perform: dismiss)
                        .accessibilityHidden(true)
                    ReportPrompt(take: take)
                        // Leave room near the corner for a system thumbnail.
                        // This is only a layout inset: iOS does not expose its
                        // preview's geometry and can cover the whole app.
                        .padding(.leading, 101)
                        // Above the composer and the tab bar, both of which
                        // live against the bottom of whatever screen has them.
                        .padding(.bottom, 108)
                }
                .transition(.opacity)
            }
        }
    }
}

extension View {
    /// Offers to report this screen, when something has just been frozen.
    public func reportOffer(
        _ offering: Bool,
        take: @escaping @MainActor () -> Void,
        dismiss: @escaping @MainActor () -> Void
    ) -> some View {
        modifier(ReportOffer(offering: offering, take: take, dismiss: dismiss))
    }
}

/// The surfaces stacked on screen, so the offer and the report are drawn on
/// the one at the top.
///
/// A sheet is a layer of its own: anything drawn over the app underneath it
/// stays underneath it. A screenshot taken with Settings, New Agent or a
/// chat's overview raised has to offer the report over that sheet, and
/// Report a Problem, pressed in Settings, has to open over Settings. So the
/// app hands the drawing down, every surface that can be on top carries
/// `surface()`, and each surface registers as it appears. The last to
/// appear and not yet gone is the top one, and only it draws.
@MainActor
@Observable
public final class ReportLayers {
    @ObservationIgnored let draw: @MainActor () -> AnyView
    private var stack: [UUID] = []

    public init(@ViewBuilder draw: @escaping @MainActor () -> some View) {
        self.draw = { AnyView(draw()) }
    }

    func enter(_ layer: UUID) {
        stack.removeAll { $0 == layer }
        stack.append(layer)
    }

    func leave(_ layer: UUID) {
        stack.removeAll { $0 == layer }
    }

    func isTop(_ layer: UUID) -> Bool {
        stack.last == layer
    }
}

extension EnvironmentValues {
    @Entry public var reportLayers: ReportLayers? = nil
}

/// The report on screen: the floating offer after a screenshot, or the full
/// report form with the frozen frame, whatever has been drawn on it, one note
/// about the whole thing, and Send.
public struct ReportScreen: View {
    @Environment(\.phone) private var phone
    private let report: ReportView

    public init(report: ReportView) {
        self.report = report
    }

    public var body: some View {
        switch report {
        case .offered(let take, let no):
            ZStack(alignment: .bottomLeading) {
                Color.clear
                    .contentShape(Rectangle())
                    .onTapGesture { phone.press(no) }
                    .accessibilityHidden(true)
                ReportPrompt { phone.press(take) }
                    .padding(.leading, 101)
                    .padding(.bottom, 108)
            }
            .transition(.opacity)
        case .open(let open):
            OpenReportScreen(report: open)
        }
    }
}

/// The open report form: the frozen frame, marks, whole-report note, and Send.
///
/// The frame is a photograph and not a live screen. Nothing on it can be
/// pressed, scrolled or opened, because none of it is there any more — what is
/// drawn is the moment somebody complained about, and a rectangle put on it
/// means the same place to whoever reads the bundle on a Mac.
private struct OpenReportScreen: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let report: OpenReport
    @State private var noteText = ""
    @State private var noteRev: UInt64?
    @State private var image: CGImage?
    @State private var copiedReference = false
    @FocusState private var noteFocused: Bool

    var body: some View {
        NavigationStack {
            ZStack(alignment: .topLeading) {
                Ground()
                if case .sent(let reference) = report.standing {
                    sent(reference)
                } else {
                    form
                }
            }
            .navigationTitle("Report a Problem")
            .toolbarTitleDisplayMode(.inline)
            .toolbar { bar }
        }
        .tint(design.accentColor)
        .task(id: report.pictures.first?.source) {
            if let source = report.pictures.first?.source, let data = phone.picture(source) {
                image = UIImage(data: data)?.cgImage
            } else {
                image = nil
            }
        }
        .alert(
            String(localized: "Throw away this report?"),
            isPresented: phone.shown(report.question != nil, putAway: report.question?.no),
            presenting: report.question
        ) { question in
            Button(String(localized: "Keep Writing"), role: .cancel) { phone.press(question.no) }
            Button(String(localized: "Throw Away"), role: .destructive) { phone.press(question.yes) }
        } message: { _ in
            Text("What you wrote isn’t sent.")
        }
        // A container, so Cancel and Send keep their own names. Without this
        // the screen's identifier is what every control under it reports, and
        // nothing on the page can be reached by the name it declared — by
        // VoiceOver or by anything driving it.
        .accessibilityElement(children: .contain)
        .identified("report.screen", value: state)
    }

    private var locked: Bool {
        switch report.standing {
        case .writing, .notSent: false
        case .sending, .sent: true
        }
    }

    private var form: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                frame.disabled(locked)
                guidance("Drag a box around anything wrong. Each box takes a note.")
                if !report.marks.isEmpty {
                    marks.disabled(locked)
                }
                if case .notSent(let why) = report.standing {
                    refusal(PhoneNoticeWords.notTaken(why))
                }
                note.disabled(locked)
                guidance(recordsGuidance)
            }
            .padding(.horizontal, design.metrics.gutter)
            .padding(.top, 8)
            .padding(.bottom, 16)
        }
        .scrollDismissesKeyboard(.interactively)
    }

    private var recordsGuidance: String {
        switch report.records {
        case .onTheirWay:
            String(localized: "Includes this screen and amux’s own logs (gathering…), never your conversations.")
        case .here:
            String(localized: "Includes this screen and amux’s own logs, never your conversations.")
        case .missing:
            String(localized: "Includes this screen only: amux’s logs couldn’t be gathered.")
        }
    }

    /// Close on the left, and on the right the one thing that leaves the
    /// phone: Send, the breathing mark while it goes, and nothing once it has.
    @ToolbarContentBuilder
    private var bar: some ToolbarContent {
        ToolbarItem(placement: .cancellationAction) {
            BarButton(.x, label: closeTitle, identifier: "report.cancel") {
                phone.press(report.close)
            }
        }
        if sending {
            ToolbarItem(placement: .confirmationAction) {
                StateMark(state: .working)
                    .frame(width: 36, height: 36)
                    .identified("report.sending", label: "Sending")
            }
            .sharedBackgroundVisibility(.hidden)
        } else if report.send.shown {
            ToolbarItem(placement: .confirmationAction) {
                Button {
                    noteFocused = false
                    phone.press(report.send)
                } label: {
                    Icon(sendSymbol, fixed: true).foregroundStyle(design.onAccent.color)
                }
                .buttonStyle(.glassProminent)
                .tint(design.accent.color)
                .disabled(report.send.ready == nil)
                .accessibilityLabel(sendTitle)
                .identified("report.send", label: sendTitle, enabled: report.send.ready != nil)
            }
        }
    }

    /// Send, or Retry once the cloud has already turned one down. The same
    /// press either way: nothing about the report changes on a failure, so
    /// offering a second, different action would be a lie about what happens.
    private var sendTitle: String {
        if case .notSent = report.standing { return String(localized: "Retry") }
        return String(localized: "Send")
    }

    private var sendSymbol: AmuxIcon {
        if case .notSent = report.standing { return .refreshCw }
        return .arrowUp
    }

    /// Once it has gone there is nothing left to cancel.
    private var closeTitle: String {
        isSent ? String(localized: "Close") : String(localized: "Cancel")
    }

    private var isSent: Bool {
        if case .sent = report.standing { return true }
        return false
    }

    private var sending: Bool { report.standing == .sending }

    /// What the screen is, in one word, for anybody asking it from outside.
    private var state: String {
        switch report.standing {
        case .writing: "ready"
        case .sending: "sending"
        case .notSent: "failed"
        case .sent: "sent"
        }
    }

    /// The frozen frame with everything drawn on it, at the shape it was taken
    /// at. The aspect comes from the recorded point size rather than from the
    /// pixels: dividing by the recorded scale is the only thing that puts a
    /// rectangle back where the finger drew it.
    private var frame: some View {
        let extent = Self.extent(of: report.size)
        let scale = Self.scale(of: report.size)
        return FrozenFrameView(image: image, extent: extent, scale: scale, marks: report.marks) { area in
            phone.act(.reports(.mark(area)))
        }
        .aspectRatio(extent.width / max(1, extent.height), contentMode: .fit)
        .frame(maxWidth: .infinity)
        // Inset a long way. The picture is a whole screen shrunk to fit
        // inside another one, and drawn any wider it fills this screen
        // too — leaving the note and the boxes' own notes below the fold,
        // which is where the person is being asked to write.
        .padding(.horizontal, 64)
    }

    private static func extent(of size: FrameSize) -> CGSize {
        switch size {
        case .points(let width, let height, _): CGSize(width: max(1, width), height: max(1, height))
        case .cells(let width, let height): CGSize(width: max(1, Double(width)), height: max(1, Double(height)))
        }
    }

    private static func scale(of size: FrameSize) -> CGFloat {
        switch size {
        case .points(_, _, let scale): CGFloat(max(1, scale))
        case .cells: 1
        }
    }

    /// Each rectangle's own note, as rows of one list in the order they were
    /// drawn, numbered as the boxes on the picture are.
    private var marks: some View {
        // Drawn as a container whatever the design's separation: these are
        // fields, and a field with no edge is a placeholder floating on the
        // page.
        Surface(always: true) {
            VStack(spacing: 0) {
                ForEach(Array(report.marks.enumerated()), id: \.element.id) { at, mark in
                    if at > 0 {
                        Rectangle()
                            .fill(design.hairline.color)
                            .frame(height: design.metrics.hairline)
                            .padding(.leading, 45)
                    }
                    ReportMarkNoteRow(at: at, mark: mark)
                }
            }
        }
    }

    /// The one note about the whole thing.
    private var note: some View {
        Surface(always: true) {
            TextField("What went wrong?", text: $noteText, axis: .vertical)
                .focused($noteFocused)
                .designFont(.body, design)
                .foregroundStyle(design.ink.color)
                .textInputAutocapitalization(.sentences)
                .lineLimit(3...)
                // Take the width offered and grow downwards. A vertical field
                // left to size itself horizontally settles a few points wider
                // or narrower depending on what is already in it, and a note
                // that wrapped in a different place on two runs made a
                // capture of this screen disagree with itself.
                .fixedSize(horizontal: false, vertical: true)
                // Stretched before it is padded, not after. Padded first, the
                // field sizes itself to its own text and the stretch happens
                // to the box around it — so the line it wraps on depends on
                // what the field measured itself at, which is not the same on
                // two runs.
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(13)
                .onChange(of: report.note.rev, initial: true) { _, now in
                    guard now != noteRev else { return }
                    noteRev = now
                    noteText = report.note.words.text
                }
                .onChange(of: noteText) { _, now in
                    guard let noteRev, now != report.note.words.text else { return }
                    phone.act(fieldTyped(field: .reportNote, words: AmuxAppCore.Words(text: now, files: []), rev: noteRev))
                }
        }
        .identified("report.note", label: "What went wrong?", value: noteText)
    }

    /// The two lines that say what to do and what is being sent.
    private func guidance(_ text: String) -> some View {
        Text(text)
            .designFont(.caption, design)
            .foregroundStyle(design.inkFaint.color)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The cloud would not take it, in its own words, in red as every failure
    /// in the app is said. The draft is all still here, and Retry is where
    /// Send was.
    private func refusal(_ why: String) -> some View {
        Text("Not sent: \(why)")
            .designFont(.detail, design)
            .foregroundStyle(design.removed.color)
            .fixedSize(horizontal: false, vertical: true)
            .identified("report.refusal", label: "Not sent", value: why)
    }

    /// It arrived, and the page says so as the app's other finished pages do.
    /// The receipt is what somebody quotes when they ask about it.
    private func sent(_ reference: String) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Report sent")
                    .designFont(.screenTitle, design)
                    .foregroundStyle(design.ink.color)
                Explain("Quote \(reference) if you write to us about it.")
            }
            Button {
                phone.copy(reference)
                copiedReference = true
            } label: {
                ActionLabel(copiedReference ? String(localized: "Copied") : String(localized: "Copy Reference"), kind: .outline)
            }
            .buttonStyle(.amuxControl)
            .identified("report.copy", label: "Copy Reference", value: reference)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, design.metrics.gutter)
        .padding(.top, Space.l)
        .accessibilityElement(children: .contain)
        .identified("report.sent", label: "Report sent", value: reference)
    }
}

/// One rectangle's own note, synced with the core's `MarkLine.note`.
private struct ReportMarkNoteRow: View {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let at: Int
    let mark: MarkLine
    @State private var text = ""
    @State private var rev: UInt64?

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Text("\(at + 1)")
                .designFont(.monoSmall, design)
                .foregroundStyle(design.onAccent.color)
                .frame(width: 22, height: 22)
                .background(Circle().fill(design.accent.color))
            TextField("What is wrong here?", text: $text, axis: .vertical)
                .designFont(.body, design)
                .foregroundStyle(design.ink.color)
                .textInputAutocapitalization(.sentences)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .onChange(of: mark.note.rev, initial: true) { _, now in
                    guard now != rev else { return }
                    rev = now
                    text = mark.note.words.text
                }
                .onChange(of: text) { _, now in
                    guard let rev, now != mark.note.words.text else { return }
                    phone.act(fieldTyped(field: .reportMark(mark.id), words: AmuxAppCore.Words(text: now, files: []), rev: rev))
                }
                // Named in its own right. The row around it is a container
                // and hands nothing down, so without this the field somebody
                // types into has no name at all.
                .identified(
                    "report.mark.\(at).note", label: "What is wrong here?", value: text)
            if mark.hide.shown {
                Button { phone.press(mark.hide) } label: {
                    Text(mark.hidden ? String(localized: "Hidden") : String(localized: "Hide"))
                        .designFont(.caption, design)
                        .foregroundStyle(mark.hidden ? design.ink.color : design.inkMuted.color)
                        .frame(minHeight: 22)
                        .thumbTarget(x: 8, y: 12)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(mark.hidden ? String(localized: "Show Box \(at + 1)") : String(localized: "Black out Box \(at + 1)"))
                .identified("report.mark.\(at).hide", label: "Black out Box \(at + 1)", value: mark.hidden ? "hidden" : "shown")
                .reclaimingThumbTarget(x: 8, y: 12)
            }
            if mark.remove.shown {
                Button { phone.press(mark.remove) } label: {
                    Icon(.x, size: 17)
                        .foregroundStyle(design.inkFaint.color)
                        .frame(width: 22, height: 22)
                        .thumbTarget(x: 12, y: 12)
                }
                .buttonStyle(.plain)
                .identified("report.mark.\(at).remove", label: "Remove Box \(at + 1)")
                .reclaimingThumbTarget(x: 12, y: 12)
            }
        }
        .padding(.horizontal, 13)
        .padding(.vertical, 12)
        // A container for the same reason the screen is one: the field and
        // the cross beside it are what somebody reaches for here.
        .accessibilityElement(children: .contain)
        .identified("report.mark.\(at)", label: "Box \(at + 1)", value: text)
    }
}

/// The frozen picture with its rectangles on it, and a drag that draws another.
///
/// The rectangles are held in the frame's own points, not in the points this
/// view happens to be laid out at, so the same report drawn on a phone and
/// read on a Mac describes the same place. The conversion is one scale factor
/// and it happens here, at the one place that knows both sizes.
struct FrozenFrameView: View {
    @Environment(\.design) private var design
    let image: CGImage?
    let extent: CGSize
    let scale: CGFloat
    let marks: [MarkLine]
    let drew: @MainActor (Area) -> Void

    /// Where the finger went down and where it is now, in this view's points.
    @State private var from: CGPoint?
    @State private var to: CGPoint?

    var body: some View {
        GeometryReader { geometry in
            let shown = geometry.size
            let factor = shown.width / max(1, extent.width)
            ZStack(alignment: .topLeading) {
                if let image {
                    Image(decorative: image, scale: scale)
                        .resizable()
                        .aspectRatio(contentMode: .fit)
                } else {
                    Text("The screen could not be photographed.")
                        .designFont(.detail, design)
                        .foregroundStyle(design.inkMuted.color)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                ForEach(Array(marks.enumerated()), id: \.element.id) { at, mark in
                    let rect = CGRect(
                        x: mark.area.x * factor, y: mark.area.y * factor,
                        width: mark.area.width * factor, height: mark.area.height * factor)
                    box(rect, number: at + 1, hidden: mark.hidden)
                }
                if let drawing { box(drawing, number: nil, hidden: false) }
            }
            .frame(width: shown.width, height: shown.height)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 4)
                    .onChanged { drag in
                        if from == nil { from = drag.startLocation }
                        to = drag.location
                    }
                    .onEnded { drag in
                        defer {
                            from = nil
                            to = nil
                        }
                        let rectangle = CGRect(from: drag.startLocation, to: drag.location)
                            .intersection(CGRect(origin: .zero, size: shown))
                        // A tap that slipped is not a box. Anything under a
                        // few points across marks nothing anybody could point
                        // at, and would arrive in the bundle as a rectangle
                        // with no area.
                        guard rectangle.width > 6, rectangle.height > 6, factor > 0 else { return }
                        let area = Area(
                            x: rectangle.minX / factor, y: rectangle.minY / factor,
                            width: rectangle.width / factor, height: rectangle.height / factor)
                        drew(area)
                    })
        }
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        // A hairline round it, because a photograph of this app on this app's
        // own ground has no edge of its own: the two grounds are the same
        // colour and the picture would bleed into the screen holding it.
        .overlay {
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(design.hairline.color, lineWidth: design.metrics.hairline)
        }
        .identified("report.frame", value: "\(marks.count) marked")
    }

    /// The rectangle being drawn right now, if one is.
    private var drawing: CGRect? {
        guard let from, let to else { return nil }
        return CGRect(from: from, to: to)
    }

    /// One rectangle: the accent outline, and its number in the same accent so
    /// the note underneath and the box on the picture are visibly the same
    /// thing. A box still being dragged has no number yet.
    private func box(_ rectangle: CGRect, number: Int?, hidden: Bool) -> some View {
        RoundedRectangle(cornerRadius: 6, style: .continuous)
            .fill(hidden ? Color.black : .clear)
            .overlay {
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(design.accent.color, lineWidth: 2)
            }
            .frame(width: rectangle.width, height: rectangle.height)
            .overlay(alignment: .bottomLeading) {
                if let number {
                    Text("\(number)")
                        .designFont(.monoSmall, design)
                        .foregroundStyle(design.onAccent.color)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(
                            Capsule().fill(design.accent.color))
                        .offset(x: -2, y: 11)
                }
            }
            .offset(x: rectangle.minX, y: rectangle.minY)
    }
}

extension CGRect {
    /// The rectangle two points bound, whichever way round they were given.
    init(from: CGPoint, to: CGPoint) {
        self.init(
            x: Swift.min(from.x, to.x), y: Swift.min(from.y, to.y),
            width: abs(to.x - from.x), height: abs(to.y - from.y))
    }
}
