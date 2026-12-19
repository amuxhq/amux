import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import AppKit

/// What stands over the whole window wherever the person is: a crash to
/// say what becomes of, a report being written, a sign-in that went wrong,
/// something done to an agent that did not take, and an agent that was not
/// started while the person was elsewhere.
///
/// It lies over the window and takes the pointer only on the banner; the
/// alert and the report are sheets on the window.
final class OverEverythingView: MacView {
    private let mirror: DeskMirror
    private let desk: DeskDoing
    private let alerts = AlertSlot()
    private let sheets = SheetSlot()
    private let banner: NotMadeBannerView

    init(mirror: DeskMirror, desk: DeskDoing) {
        self.mirror = mirror
        self.desk = desk
        self.banner = NotMadeBannerView(desk: desk)
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        addSubview(banner)
        NSLayoutConstraint.activate([
            banner.centerXAnchor.constraint(equalTo: centerXAnchor),
            banner.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -16),
            banner.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 16),
            banner.widthAnchor.constraint(lessThanOrEqualToConstant: 520),
        ])
        let wide = banner.widthAnchor.constraint(equalToConstant: 520)
        wide.priority = .defaultHigh
        wide.isActive = true
        banner.isHidden = true
    }

    isolated deinit {
        alerts.dismiss()
        sheets.dismiss()
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard !banner.isHidden else { return nil }
        let local = convert(point, from: superview)
        return banner.frame.contains(local) ? super.hitTest(point) : nil
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            alerts.dismiss()
            sheets.dismiss()
        } else {
            setNeedsUpdateProperties()
        }
    }

    override func updateProperties() {
        super.updateProperties()
        let pages = mirror.shared.pages
        let frame = mirror.frame
        if let notMade = frame.notMade {
            banner.update(notMade: notMade.notMade, open: frame.menu.newAgent, putAway: notMade.putAway)
            banner.isHidden = false
        } else {
            banner.isHidden = true
        }

        if let notice = OverNotice.first(pages) {
            alerts.show(
                notice.key, on: window, title: notice.title, message: notice.message, buttons: notice.buttons(desk))
        } else {
            alerts.dismiss()
        }

        if let report = pages.report {
            let desk = desk
            sheets.show(
                "report", on: window,
                make: { ReportSheetView(report: report, desk: desk) },
                update: { $0.update(report: report) })
        } else {
            sheets.dismiss()
        }
    }
}

/// One thing to say over the window at a time, the most pressing first.
private enum OverNotice {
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

    /// Tells one question from the next, so a new one is asked afresh.
    var key: String { "\(kind)|\(title)|\(message)" }

    private var kind: String {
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

    @MainActor func buttons(_ desk: DeskDoing) -> [AlertSlot.Button] {
        switch self {
        case .crashes(.maySend(_, let send, let always, let dontSend)):
            [
                .init(title: CrashWords.send) { desk.press(send) },
                .init(title: CrashWords.alwaysSend) { desk.press(always) },
                .init(title: CrashWords.dontSend, role: .cancel) { desk.press(dontSend) },
            ]
        case .crashes(.notSent(_, let tryAgain, let dontSend)):
            [
                .init(title: CrashWords.tryAgain) { desk.press(tryAgain) },
                .init(title: CrashWords.cancel, role: .cancel) { desk.press(dontSend) },
            ]
        case .signInEnd(.failed(_, let tryAgain, let putAway)):
            (tryAgain.shown ? [.init(title: "Try Again") { desk.press(tryAgain) }] : [])
                + [.init(title: "OK", role: .cancel) { desk.press(putAway) }]
        case .signInEnd(.somebodyElse(_, let came, let keep, let letGo)):
            [
                .init(title: "Keep \(came)") { desk.press(keep) },
                .init(title: "Let It Go", role: .cancel) { desk.press(letGo) },
            ]
        case .mayOffer(let device, _, let make, let notNow):
            [
                .init(title: "Sign In \(device)") { desk.press(make) },
                .init(title: "Not Now", role: .cancel) { desk.press(notNow) },
            ]
        case .accountProblem, .notOffered, .trouble:
            [.init(title: "OK", role: .cancel) { [putAway] in desk.press(putAway) }]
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
private final class NotMadeBannerView: MacSurfaceView {
    private let desk: DeskDoing
    private let title = MacLabel("", size: .body, weight: .medium, lines: 1)
    private let why = MacLabel("", size: .meta, color: Palette.nsTextSecondary, lines: 0)
    private let openButton = MacPillButton("Open New Agent", small: true)
    private let closeButton: MacButton
    private var open: DeskOffer = .hidden
    private var putAway: DeskOffer = .hidden

    init(desk: DeskDoing) {
        self.desk = desk
        let x = MacIconView(.x, size: 12, tint: Palette.nsTextTertiary)
        let xBox = NSView()
        xBox.translatesAutoresizingMaskIntoConstraints = false
        xBox.constrainSize(width: 20, height: 20)
        xBox.addSubview(x)
        x.center(in: xBox)
        closeButton = MacButton(label: "Dismiss", help: "Dismiss", content: xBox)
        closeButton.hoverFill = nil
        closeButton.pressedFill = nil
        super.init(fill: Palette.nsRaised, border: Palette.nsLine, borderWidth: 1, cornerRadius: Radius.card)
        Elevation.raised.apply(to: layer)

        let alert = MacIconView(.triangleAlert, size: 14, tint: Palette.nsFailure)
        let words = MacVStackView(spacing: 2, alignment: .leading, arrangedSubviews: [title, why])
        words.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let row = MacHStackView(
            spacing: 10, alignment: .top,
            insets: NSEdgeInsets(top: 11, left: 14, bottom: 11, right: 14),
            arrangedSubviews: [alert, words, openButton, closeButton])
        row.setCustomSpacing(8, after: words)
        addPinnedSubview(row)

        openButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.open)
        }
        closeButton.onClick = { [weak self] in
            guard let self else { return }
            self.desk.press(self.putAway)
        }
    }

    func update(notMade: NotMade, open: DeskOffer, putAway: DeskOffer) {
        self.open = open
        self.putAway = putAway
        title.stringValue = "“\(notMade.begins)…” wasn’t started"
        why.stringValue = NoticeWords.notStarted(notMade.why)
        openButton.isHidden = !notMade.onPage
    }
}
