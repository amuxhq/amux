import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// What stands over the whole window wherever the person is: a crash to
/// say what becomes of, a report being written, a sign-in that went wrong,
/// something done to an agent that did not take, and an agent that was not
/// started while the person was elsewhere.
public struct OverEverything: ViewModifier {
    let pages: Parts<Pages>
    /// The window's frame, which says of an agent that was not started.
    let frame: Parts<DeskFrame>
    @Environment(\.desk) private var desk

    public init(pages: Parts<Pages>, frame: Parts<DeskFrame>) {
        self.pages = pages
        self.frame = frame
    }

    public func body(content: Content) -> some View {
        let notice = OverNotice.first(pages)
        let report = pages.report
        content
            .overlay(alignment: .bottom) {
                if let notMade = frame.notMade {
                    NotMadeBanner(notMade: notMade.notMade, open: frame.menu.newAgent, putAway: notMade.putAway)
                        .padding(16)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .alert(
                notice?.title ?? "", isPresented: desk.shown(notice != nil, putAway: notice?.putAway),
                presenting: notice
            ) { notice in
                notice.buttons(desk)
            } message: { notice in
                Text(notice.message)
            }
            .sheet(isPresented: desk.shown(report != nil, putAway: report?.putAway)) {
                if let report { ReportSheet(report: report) }
            }
    }
}

/// One thing to say over the window at a time, the most pressing first.
private enum OverNotice: Identifiable {
    case crashes(CrashesView)
    case signInEnd(SignInEnd)
    case accountProblem(AccountProblem)
    case notOffered(OfferNotMade)
    case mayOffer(device: String, email: String, make: Offer, notNow: Offer)
    case trouble(TroubleView)

    @MainActor static func first(_ pages: Parts<Pages>) -> OverNotice? {
        if let crashes = pages.crashes { return .crashes(crashes) }
        let account = pages.account
        if let end = account?.end { return .signInEnd(end) }
        if let problem = account?.problem { return .accountProblem(problem) }
        if let notMade = account?.offerNotMade { return .notOffered(notMade) }
        if case .mayMake(_, let device, let email, let make, let notNow)? = account?.offer,
            pages.setup?.step == nil
        {
            return .mayOffer(device: device, email: email, make: make, notNow: notNow)
        }
        if let trouble = pages.agents?.trouble { return .trouble(trouble) }
        return nil
    }

    var id: String {
        switch self {
        case .crashes: "crashes"
        case .signInEnd: "end"
        case .accountProblem: "problem"
        case .notOffered: "not offered"
        case .mayOffer: "offer"
        case .trouble: "trouble"
        }
    }

    var title: String {
        switch self {
        case .crashes(.maySend): CrashWords.question
        case .crashes(.notSent): CrashWords.notSent
        case .signInEnd(.failed): "Sign-in didn’t finish"
        case .signInEnd(.somebodyElse(_, let came, _, _)): "Signed in as \(came)"
        case .accountProblem(let problem): NoticeWords.accountChange(problem.what, email: problem.email)
        case .notOffered(let notMade): "\(notMade.deviceName) wasn’t offered the account"
        case .mayOffer(let device, _, _, _): "Sign \(device) in too?"
        case .trouble(let trouble): "\(NoticeWords.change(trouble.what)): \(trouble.name)"
        }
    }

    var message: String {
        switch self {
        case .crashes(.maySend): CrashWords.detail
        case .crashes(.notSent(let why, _, _)): NoticeWords.notTaken(why)
        case .signInEnd(.failed(let why, _, _)): NoticeWords.notTaken(why)
        case .signInEnd(.somebodyElse(let wanted, let came, _, _)):
            "This Mac was signing back in to \(wanted), and \(came) came back. Keep \(came), or let it go and stay signed out."
        case .accountProblem(let problem): NoticeWords.notTaken(problem.why)
        case .notOffered(let notMade): NoticeWords.notTaken(notMade.why)
        case .mayOffer(let device, let email, _, _):
            email.isEmpty
                ? "\(device) can use this Mac’s account, so with Pro it reaches this Mac from any network. It asks you to confirm."
                : "\(device) can sign in as \(email), so with Pro it reaches this Mac from any network. It asks you to confirm."
        case .trouble(let trouble):
            trouble.device.isEmpty
                ? NoticeWords.notDone(trouble.why) : "\(NoticeWords.notDone(trouble.why)) (\(trouble.device))"
        }
    }

    /// What putting it away without a button does.
    var putAway: Offer {
        switch self {
        case .crashes(.maySend(_, _, _, let dontSend)), .crashes(.notSent(_, _, let dontSend)): dontSend
        case .signInEnd(.failed(_, _, let putAway)): putAway
        case .signInEnd(.somebodyElse(_, _, _, let letGo)): letGo
        case .accountProblem(let problem): problem.putAway
        case .notOffered(let notMade): notMade.putAway
        case .mayOffer(_, _, _, let notNow): notNow
        case .trouble(let trouble): trouble.putAway
        }
    }

    @ViewBuilder @MainActor func buttons(_ desk: DeskDoing) -> some View {
        switch self {
        case .crashes(.maySend(_, let send, let always, let dontSend)):
            Button(CrashWords.send) { desk.press(send) }
            Button(CrashWords.alwaysSend) { desk.press(always) }
            Button(CrashWords.dontSend, role: .cancel) { desk.press(dontSend) }
        case .crashes(.notSent(_, let tryAgain, let dontSend)):
            Button(CrashWords.tryAgain) { desk.press(tryAgain) }
            Button(CrashWords.cancel, role: .cancel) { desk.press(dontSend) }
        case .signInEnd(.failed(_, let tryAgain, let putAway)):
            if tryAgain.shown { Button("Try Again") { desk.press(tryAgain) } }
            Button("OK", role: .cancel) { desk.press(putAway) }
        case .signInEnd(.somebodyElse(_, let came, let keep, let letGo)):
            Button("Keep \(came)") { desk.press(keep) }
            Button("Let It Go", role: .cancel) { desk.press(letGo) }
        case .mayOffer(let device, _, let make, let notNow):
            Button("Sign In \(device)") { desk.press(make) }
            Button("Not Now", role: .cancel) { desk.press(notNow) }
        case .accountProblem, .notOffered, .trouble:
            Button("OK", role: .cancel) { desk.press(putAway) }
        }
    }
}

extension ReportView {
    /// What putting the report away does: turning the offer down, or
    /// closing it, which asks first where something was written.
    var putAway: Offer {
        switch self {
        case .offered(_, let no): no
        case .open(let report): report.close
        }
    }
}

/// An agent that was not started while the person was elsewhere: how its
/// message begins and why, and the way back to the New Agent page, where
/// what was written waits.
private struct NotMadeBanner: View {
    let notMade: NotMade
    let open: DeskOffer
    let putAway: DeskOffer

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Icon(.triangleAlert, size: 14).foregroundStyle(Palette.failure)
            VStack(alignment: .leading, spacing: 2) {
                Text("“\(notMade.begins)…” wasn’t started").font(.ui(.body, weight: .medium)).lineLimit(1)
                Text(NoticeWords.notStarted(notMade.why))
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 8)
            if notMade.onPage {
                DeskButton("Open New Agent", open).buttonStyle(PillButtonStyle(small: true))
            }
            DeskButton(putAway) { Icon(.x, size: 12) }
                .buttonStyle(.plain)
                .foregroundStyle(Palette.textTertiary)
                .help("Dismiss")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .frame(maxWidth: 520)
        .background(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.raised))
        .overlay(RoundedRectangle(cornerRadius: Radius.card, style: .continuous).strokeBorder(Palette.line))
        .elevation(.raised)
    }
}
