import AmuxAppCore
import AmuxDesign
import AmuxFeatures
import AmuxMirror
import AmuxValues
import AmuxWords
import UIKit

/// Drives `UsageScreenController` directly from `mirror.shared.pages.usage`: every
/// account, or the one open, which is a page of its own over the first. The
/// account's page reconciles the reset confirmation `UIAlertController`.
@MainActor
final class CoreUsagePageController: AmuxViewController {
    private let mirror: PhoneMirror
    private let phone: PhoneDoing
    private let ofAccount: Bool

    private var usageController: UsageScreenController?
    private let placeholder = PagePlaceholderView(
        .waiting(String(localized: "Reading usage")), identifier: "usage")
    private weak var presentedQuestionAlert: UIAlertController?
    private var lastQuestionPresent = false

    init(mirror: PhoneMirror, phone: PhoneDoing, ofAccount: Bool = false) {
        self.mirror = mirror
        self.phone = phone
        self.ofAccount = ofAccount
        super.init(design: .app)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = design.ground.uiColor
        placeholder.isHidden = true
        view.addPinnedSubview(placeholder)
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()

        guard let usagePage = mirror.shared.pages.usage else {
            placeholder.isHidden = false
            usageController?.view.isHidden = true
            reconcileQuestion(nil)
            return
        }

        let open = ofAccount ? usagePage.open : nil
        // The account closes in the core as its page leaves, which keeps
        // what it showed until it has gone.
        if ofAccount, open == nil, usageController != nil {
            reconcileQuestion(nil)
            return
        }
        placeholder.isHidden = true
        let range = usagePage.ranges.first(where: \.picked)?.range ?? .week
        let shown = ofAccount ? open?.activity : usagePage.activity
        let activity: ActivityView? = shown.map { act in
            let summary = ActivitySummary(
                used: act.used,
                bars: act.bars,
                providers: act.providers,
                models: act.models,
                repositories: act.repositories,
                agents: act.agents.map(\.used)
            )
            let accounts: [AccountActivity] = open.map {
                [AccountActivity(key: $0.account.key, activity: summary)]
            } ?? []
            return ActivityView(
                range: act.range,
                all: summary,
                accounts: accounts,
                devices: act.devices,
                missing: act.missing
            )
        }
        let wordsPage = AmuxWords.UsagePage(
            usage: UsageView(
                nearest: usagePage.nearest,
                accounts: usagePage.accounts.map(\.account),
                activityMark: 0
            ),
            range: range,
            activity: activity,
            asking: usagePage.loading,
            now: AmuxEnvironment.current.photographedAt ?? Date()
        )
        let openable = Set(
            shown?.agents.compactMap { $0.open.ready != nil ? $0.used.agent : nil } ?? [])

        if let existing = usageController {
            existing.view.isHidden = false
            existing.update(
                page: wordsPage,
                account: open?.account.key,
                opens: { key in openable.contains(key) }
            )
        } else {
            let child = UsageScreenController(
                page: wordsPage,
                account: open?.account.key,
                opens: { key in openable.contains(key) },
                redeem: { [weak self] reset, _ in
                    guard let self, let current = self.mirror.shared.pages.usage else { return "" }
                    if let line = current.open?.resets.first(where: { $0.reset.id == reset.id }) {
                        self.phone.press(line.redeem)
                    }
                    if let standing = current.open?.redeem {
                        switch standing {
                        case .underWay: return String(localized: "Redeeming…")
                        case .came(let outcome): return UsageWords.redeemed(outcome)
                        case .mayHave: return String(localized: "The device didn’t answer in time.")
                        case .failed(let why): return why
                        }
                    }
                    return ""
                },
                action: { [weak self] action in
                    guard let self, let current = self.mirror.shared.pages.usage else { return }
                    switch action {
                    case .range(let wanted):
                        if let line = current.ranges.first(where: { $0.range == wanted }) {
                            self.phone.press(line.pick)
                        }
                    case .openAccount(let key):
                        if let line = current.accounts.first(where: { $0.account.key == key }) {
                            self.phone.press(line.open)
                        }
                    case .openAgent(let agent):
                        if let line = (self.ofAccount ? current.open?.activity : current.activity)?.agents.first(where: { $0.used.agent == agent }) {
                            self.phone.press(line.open)
                        }
                    }
                },
                design: design
            )
            addChild(child)
            child.view.translatesAutoresizingMaskIntoConstraints = false
            view.insertSubview(child.view, belowSubview: placeholder)
            child.view.pin(to: view)
            child.didMove(toParent: self)
            usageController = child
        }

        navigationItem.title = usageController?.navigationItem.title ?? String(localized: "Usage")
        navigationItem.largeTitleDisplayMode = .never
        reconcileQuestion(ofAccount ? usagePage.question : nil)
    }

    private func reconcileQuestion(_ question: RedeemQuestion?) {
        if let question {
            guard !lastQuestionPresent, presentedQuestionAlert == nil else { return }
            lastQuestionPresent = true
            let alert = UIAlertController(
                title: String(localized: "Use a reset?"),
                message: String(localized: "This spends one reset from your provider account and cannot be undone."),
                preferredStyle: .alert
            )
            alert.addAction(UIAlertAction(title: String(localized: "Cancel"), style: .cancel) { [weak self] _ in
                self?.lastQuestionPresent = false
                self?.phone.press(question.no)
            })
            alert.addAction(UIAlertAction(title: String(localized: "Use Reset"), style: .default) { [weak self] _ in
                self?.lastQuestionPresent = false
                self?.phone.press(question.yes)
            })
            presentedQuestionAlert = alert
            present(alert, animated: !AmuxEnvironment.current.motionDisabled)
        } else {
            lastQuestionPresent = false
            if let alert = presentedQuestionAlert, !alert.isBeingDismissed {
                presentedQuestionAlert = nil
                alert.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
            }
        }
    }
}
