import AmuxValues
import AmuxWords
import SwiftUI

/// The whole of what was used, then each provider account.
struct UsageSidebar: View {
    let page: UsagePage
    @Binding var place: Place

    var body: some View {
        VStack(spacing: 0) {
            WindowBar(leading: 14, rule: false) {
                Text("Usage").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.textSecondary)
                Spacer()
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    row(nil) {
                        Icon(.usage, size: 17, optical: false).foregroundStyle(Palette.textSecondary)
                    } words: {
                        Text("Overview").font(.ui(.row, weight: .medium)).foregroundStyle(Palette.text)
                    }
                    .padding(.top, 6)
                    section("Accounts", page.current)
                    // One nothing is signed in to now, kept for what was
                    // used on it.
                    section("Signed out", page.accounts.filter { !$0.signedIn })
                }
                .padding(.horizontal, 8)
                .padding(.bottom, 8)
            }
        }
    }

    @ViewBuilder private func section(_ title: String, _ accounts: [UsageAccount]) -> some View {
        if !accounts.isEmpty {
            SectionTitle(text: title)
            ForEach(accounts) { account in
                row(account.key) {
                    ProviderTile(provider: account.provider, name: account.providerName)
                } words: {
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
            }
        }
    }

    private func row(
        _ account: [UInt8]?, @ViewBuilder mark: () -> some View, @ViewBuilder words: () -> some View
    ) -> some View {
        UsageRow(selected: place.account == account, mark: mark(), words: words())
            .onTapGesture { place.account = account }
            .accessibilityAddTraits(place.account == account ? [.isButton, .isSelected] : .isButton)
            .accessibilityAction { place.account = account }
    }
}

private struct UsageRow<Mark: View, Words: View>: View {
    let selected: Bool
    let mark: Mark
    let words: Words
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 10) {
            mark.frame(width: 28, height: 28)
            words.frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background {
            let shape = RoundedRectangle(cornerRadius: Radius.row, style: .continuous)
            shape.fill(selected ? Palette.selection : (hovering ? Palette.hover : .clear))
                .overlay(shape.strokeBorder(selected ? Palette.selectionRing : .clear))
        }
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .accessibilityElement(children: .combine)
    }
}

/// A provider's mark on a plain tile, as a device's kind has one; its
/// initial where the apps carry no mark for it.
struct ProviderTile: View {
    let provider: String
    let name: String
    var size: CGFloat = 28

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
        Group {
            if let mark = ProviderMark.glyph(provider) {
                Icon(mark, size: size * 0.57, brand: true, optical: false)
            } else {
                Text(name.prefix(1).uppercased())
                    .font(.system(size: size * 0.42, weight: .semibold, design: .rounded))
                    .foregroundStyle(Palette.textSecondary)
            }
        }
        .frame(width: size, height: size)
        .background(shape.fill(Palette.well))
        .overlay(shape.strokeBorder(Palette.line))
    }
}
