import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// The provider accounts beside the middle, while Usage is in front: the
/// whole of what was used, then each account, those signed in to first.
public struct UsageSidebarPart: View {
    let mirror: DeskMirror
    @Environment(\.desk) private var desk

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        VStack(spacing: 0) {
            WindowBar(leading: 14, rule: false) {
                Text("Usage").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.textSecondary)
                Spacer()
            }
            if let page = mirror.shared.pages.usage {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        UsageRow(selected: page.open == nil, mark: overviewMark, words: overviewWords)
                            .onTapGesture { if let open = page.open { desk.press(open.close) } }
                            .accessibilityAddTraits(page.open == nil ? [.isButton, .isSelected] : .isButton)
                            .padding(.top, 6)
                        section("Accounts", page.accounts.filter(\.account.signedIn), open: page.open)
                        // One nothing is signed in to now, kept for what was
                        // used on it.
                        section("Signed out", page.accounts.filter { !$0.account.signedIn }, open: page.open)
                    }
                    .padding(.horizontal, 8)
                    .padding(.bottom, 8)
                }
            } else {
                Spacer()
            }
        }
    }

    private func words(_ account: UsageAccount) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                Text(account.providerName).font(.ui(.row, weight: .medium)).foregroundStyle(Palette.text)
                Spacer(minLength: 4)
                if let tightest = account.tightestLimit {
                    Text(UsageWords.left(tightest))
                        .font(.ui(.meta)).monospacedDigit()
                        .foregroundStyle(Palette.limit(tightest.standing, ink: Palette.textSecondary))
                }
            }
            .frame(height: 20)
            Text(UsageWords.detail(account))
                .font(.ui(.meta)).foregroundStyle(Palette.textSecondary)
                .lineLimit(1).truncationMode(.middle)
                .frame(height: 16)
        }
    }

    private var overviewMark: some View {
        Icon(.usage, size: 17, optical: false).foregroundStyle(Palette.textSecondary)
    }

    private var overviewWords: some View {
        Text("Overview").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.text)
    }

    @ViewBuilder private func section(_ title: String, _ lines: [AmuxAppCore.AccountLine], open: AccountPage?) -> some View {
        if !lines.isEmpty {
            SectionTitle(text: title)
            ForEach(lines, id: \.account.key) { line in
                let account = line.account
                let selected = open?.account.key == account.key
                UsageRow(
                    selected: selected, mark: ProviderTile(provider: account.provider, name: account.providerName),
                    words: words(account))
                .onTapGesture { desk.press(line.open) }
                .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
                .accessibilityAction { desk.press(line.open) }
            }
        }
    }
}

/// What the accounts have left and what the agents used, in the middle.
public struct UsagePart: View {
    let mirror: DeskMirror

    public init(mirror: DeskMirror) {
        self.mirror = mirror
    }

    public var body: some View {
        if let page = mirror.shared.pages.usage {
            if page.loading {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                TimelineView(.everyMinute) { time in UsagePane(page: page, now: time.date) }
            }
        } else {
            Color.clear
        }
    }
}
