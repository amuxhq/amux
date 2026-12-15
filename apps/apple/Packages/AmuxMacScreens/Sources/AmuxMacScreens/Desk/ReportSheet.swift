import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// A report of a problem: offered after a screenshot, or written, with what
/// was wrong, the marks drawn round parts of the screen, and how sending it
/// went.
struct ReportSheet: View {
    let report: ReportView
    @Environment(\.desk) private var desk

    var body: some View {
        Group {
            switch report {
            case .offered(let take, let no): offered(take: take, no: no)
            case .open(let open): OpenReportForm(report: open)
            }
        }
        .padding(20)
        .frame(width: 440)
        .textTiers()
        .background(Palette.raised)
    }

    private func offered(take: Offer, no: Offer) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Report a problem?").font(.ui(.title, weight: .semibold))
            Text("Send the screenshot you just took, with a note of what went wrong.")
                .foregroundStyle(Palette.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Spacer()
                ActButton("Not Now", no)
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                ActButton("Report…", take)
                    .buttonStyle(AccentButtonStyle())
                    .keyboardShortcut(.defaultAction)
            }
        }
    }
}

private struct OpenReportForm: View {
    let report: OpenReport
    @Environment(\.desk) private var desk

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Report a problem").font(.ui(.title, weight: .semibold))
            GivenField(.reportNote, given: report.note, prompt: "What went wrong?")
            FrozenFrame(size: report.size, marks: report.marks)
            ForEach(Array(report.marks.enumerated()), id: \.element.id) { at, mark in
                MarkRow(number: at + 1, mark: mark)
            }
            Text(records)
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            standing
            HStack(spacing: 8) {
                Spacer()
                ActButton(closeTitle, report.close)
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                ActButton("Send", report.send)
                    .buttonStyle(AccentButtonStyle())
                    .keyboardShortcut(.defaultAction)
            }
        }
        .alert(
            "Throw away this report?",
            isPresented: desk.shown(report.question != nil, putAway: report.question?.no)
        ) {
            if let question = report.question {
                Button("Keep Writing", role: .cancel) { desk.press(question.no) }
                Button("Throw Away", role: .destructive) { desk.press(question.yes) }
            }
        } message: {
            Text("What you wrote isn’t sent.")
        }
    }

    private var closeTitle: String {
        if case .sent = report.standing { "Done" } else { "Cancel" }
    }

    private var records: String {
        switch report.records {
        case .onTheirWay: "amux’s records of this Mac are being gathered to go with it."
        case .here: "amux’s records of this Mac go with it. Never your chats, code, or file names."
        case .missing: "Only the screen goes with it: amux’s records couldn’t be gathered."
        }
    }

    @ViewBuilder private var standing: some View {
        switch report.standing {
        case .writing:
            EmptyView()
        case .sending:
            WaitingWords("Sending…")
        case .notSent(let why):
            Text("It wasn’t sent: \(NoticeWords.notTaken(why)) A copy is kept on this Mac.")
                .font(.ui(.meta))
                .foregroundStyle(Palette.failure)
                .fixedSize(horizontal: false, vertical: true)
        case .sent(let reference):
            Text("Sent. Mention \(reference) if you write about it.")
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .textSelection(.enabled)
        }
    }
}

/// The screen as it froze, at the sheet's width, with the parts drawn
/// round on it, each by its number; dragging across it draws round
/// another.
private struct FrozenFrame: View {
    let size: FrameSize
    let marks: [MarkLine]
    @Environment(\.desk) private var desk
    /// The part being drawn round, in the view's points.
    @State private var drawing: CGRect?

    /// The frame's size in its own unit, the unit of the marks' areas.
    private var extent: CGSize {
        switch size {
        case .cells(let width, let height): CGSize(width: Double(width), height: Double(height))
        case .points(let width, let height, _): CGSize(width: width, height: height)
        }
    }

    var body: some View {
        GeometryReader { box in
            let scale = box.size.width / max(1, extent.width)
            ZStack(alignment: .topLeading) {
                RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Palette.well)
                ForEach(Array(marks.enumerated()), id: \.element.id) { at, mark in
                    let area = mark.area
                    Rectangle().fill(mark.hidden ? Color.black : .clear)
                        .overlay(Rectangle().strokeBorder(Palette.accent, lineWidth: 2))
                        .overlay(alignment: .topLeading) { MarkNumber(number: at + 1).offset(x: -6, y: -6) }
                        .frame(width: area.width * scale, height: area.height * scale)
                        .offset(x: area.x * scale, y: area.y * scale)
                }
                if let drawing {
                    Rectangle().strokeBorder(Palette.accent, style: StrokeStyle(lineWidth: 2, dash: [4, 3]))
                        .frame(width: drawing.width, height: drawing.height)
                        .offset(x: drawing.minX, y: drawing.minY)
                }
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 4)
                    .onChanged { drag in
                        drawing = CGRect(origin: drag.startLocation, size: .zero).union(
                            CGRect(origin: drag.location, size: .zero)
                        ).intersection(CGRect(origin: .zero, size: box.size))
                    }
                    .onEnded { _ in
                        guard let drawn = drawing, scale > 0 else { return }
                        drawing = nil
                        let area = Area(
                            x: drawn.minX / scale, y: drawn.minY / scale, width: drawn.width / scale,
                            height: drawn.height / scale)
                        desk.act(.reports(.mark(area)))
                    })
        }
        .aspectRatio(extent.width / max(1, extent.height), contentMode: .fit)
        .accessibilityLabel("The screen as it was")
        .help("Drag across what is wrong to mark it")
    }
}

/// A mark's number, on the frame and beside its note.
private struct MarkNumber: View {
    let number: Int

    var body: some View {
        Text("\(number)").font(.ui(.meta, weight: .semibold)).monospacedDigit()
            .foregroundStyle(Palette.onPrimary)
            .frame(minWidth: 16, minHeight: 16)
            .background(Circle().fill(Palette.accent))
    }
}

/// One part of the screen drawn round: what is wrong there, whether it is
/// blacked out, and its removal.
private struct MarkRow: View {
    let number: Int
    let mark: MarkLine
    @Environment(\.desk) private var desk

    var body: some View {
        HStack(spacing: 8) {
            MarkNumber(number: number)
            GivenField(.reportMark(mark.id), given: mark.note, prompt: "What’s wrong here?")
            Toggle("Black out", isOn: desk.flip(mark.hidden, mark.hide))
                .toggleStyle(AccentCheckbox())
                .fixedSize()
            ActButton(mark.remove) { Icon(.x, size: 11).foregroundStyle(Palette.textSecondary) }
                .buttonStyle(.plain)
                .help("Remove")
                .accessibilityLabel("Remove")
        }
    }
}
