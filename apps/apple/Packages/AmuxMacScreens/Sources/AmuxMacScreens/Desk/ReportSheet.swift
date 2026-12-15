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
            ForEach(report.marks, id: \.id) { mark in
                MarkRow(mark: mark)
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

/// One part of the screen drawn round: what is wrong there, whether it is
/// blacked out, and its removal.
private struct MarkRow: View {
    let mark: MarkLine
    @Environment(\.desk) private var desk

    var body: some View {
        HStack(spacing: 8) {
            Icon(.square, size: 14).foregroundStyle(Palette.textSecondary)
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
