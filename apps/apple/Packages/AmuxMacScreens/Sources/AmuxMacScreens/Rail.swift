import AmuxValues
import SwiftUI

/// The frame's left column: the surfaces as tiles, the one open drawn as
/// a small window of the same stuff as the windows beside it, with
/// Settings and the profile at its foot. It has no ground of its own: it is
/// the frame, and the window drags from its empty part.
struct Rail: View {
    let content: MainContent
    @Binding var surface: Surface
    let actions: MainActions
    /// The pointer came to rest on the usage button, or left it.
    var glance: @MainActor (Bool) -> Void = { _ in }

    var body: some View {
        VStack(spacing: 8) {
            // Usage is a glyph to keep in sight, at the foot.
            ForEach([Surface.agents, .hosts]) { each in
                RailButton(
                    surface: each, selected: surface == each, badge: badge(each),
                    new: each == .hosts && content.newDevices
                ) { surface = each }
            }
            Spacer()
            UsageButton(page: content.usage, selected: surface == .usage, hover: glance) { surface = .usage }
            SettingsLink {
                Icon(.settings, size: 18)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: Metrics.railButton, height: Metrics.railButton)
                    .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .help("Settings (⌘,)")
            ProfileMenu(content: content, actions: actions)
                .frame(width: Metrics.railButton, height: Metrics.railButton)
                .padding(.bottom, Metrics.gap)
        }
        // The first button centres on the sidebar's search row.
        .padding(.top, (Metrics.bar - Metrics.railButton) / 2)
        .frame(width: Metrics.railButton)
        .frame(maxHeight: .infinity)
        .frame(width: Metrics.rail)
    }

    /// The rail counts what waits for the person: the families that need
    /// them, as their rows say it (the head itself, or a subagent its head
    /// speaks for), and the devices asking to pair.
    private func badge(_ surface: Surface) -> Int {
        switch surface {
        case .agents: content.fleet.live.flatMap(\.rows).filter { $0.state == .needsYou }.count
        case .hosts: content.asks.filter { !$0.answered }.count
        case .usage: 0
        }
    }
}

private struct RailButton: View {
    let surface: Surface
    let selected: Bool
    let badge: Int
    /// Something there is new and not looked at.
    let new: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            Icon(surface.symbol, size: 18, solid: selected)
                .foregroundStyle(selected ? AnyShapeStyle(.primary) : AnyShapeStyle(Palette.textTertiary))
                .frame(width: Metrics.railButton, height: Metrics.railButton)
                .background(
                    RoundedRectangle(cornerRadius: Radius.rail, style: .continuous)
                        .fill(selected || hovering ? Palette.hover : .clear))
                .contentShape(Rectangle())
                .overlay(alignment: .topTrailing) {
                    if badge > 0 {
                        Text("\(badge)")
                            .font(.ui(.badge, weight: .bold).monospacedDigit())
                            .foregroundStyle(.white)
                            .padding(.horizontal, 3.5)
                            .frame(minWidth: 14, minHeight: 14)
                            .background(Capsule().fill(Palette.accent))
                            .overlay(Capsule().stroke(Palette.frame, lineWidth: 1.5))
                            .offset(x: -3, y: 3)
                    } else if new {
                        Circle().fill(Palette.accent)
                            .frame(width: 8, height: 8)
                            .overlay(Circle().stroke(Palette.frame, lineWidth: 1.5))
                            .offset(x: -5, y: 5)
                    }
                }
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help("\(surface.title) (⌘\((Surface.allCases.firstIndex(of: surface) ?? 0) + 1))")
        .accessibilityLabel(
            badge > 0 ? "\(surface.title), \(badge) waiting for you" : new ? "\(surface.title), new" : surface.title)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The open profile's picture, which switches profiles and signs in or out.
private struct ProfileMenu: View {
    let content: MainContent
    let actions: MainActions

    var body: some View {
        Menu {
            if let current = content.current {
                Section(current.account.email.isEmpty ? Words.profileName(current) : current.account.email) {
                    if current.account.binding == .signedIn {
                        Button("Sign Out") { actions.signOut() }
                    } else if content.signingIn {
                        if let code = content.signInCode, !code.isEmpty {
                            Text("Signing in (\(code))…")
                        } else {
                            Text("Signing in…")
                        }
                        Button("Cancel Sign In") { actions.cancelSignIn() }
                    } else {
                        Button("Sign In…") { actions.signIn() }
                    }
                }
            }
            if content.profiles.count > 1 {
                Section("Profiles") {
                    ForEach(content.profiles, id: \.id) { profile in
                        Toggle(
                            Words.profileName(profile),
                            isOn: Binding(
                                get: { profile.id == content.profile },
                                set: { if $0 { actions.openProfile(profile.id) } }))
                    }
                }
            }
        } label: {
            Picture(profile: content.current, size: 24)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .fixedSize()
        .help(content.current.map(Words.profileName) ?? "Profile")
        .accessibilityLabel("Profile: \(content.current.map(Words.profileName) ?? "none")")
    }
}

/// The account's picture, or its initial while there is none.
struct Picture: View {
    let profile: ProfileView?
    var size: CGFloat = 28

    var body: some View {
        AsyncImage(url: profile.flatMap { URL(string: $0.account.picture) }) { image in
            image.resizable().scaledToFill()
        } placeholder: {
            Text(initial)
                .font(.system(size: size * 0.42, weight: .semibold, design: .rounded))
                .foregroundStyle(.primary)
                // Rounded capitals centred by their line sit high.
                .offset(y: size * 0.04)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Palette.raised)
        }
        .frame(width: size, height: size)
        .clipShape(Circle())
        .overlay(Circle().strokeBorder(Palette.line))
    }

    private var initial: String {
        profile.map { String(Words.profileName($0).prefix(1)).uppercased() } ?? "?"
    }
}

/// How the window words its own small things.
enum Words {
    static func profileName(_ profile: ProfileView) -> String {
        if !profile.account.name.isEmpty { return profile.account.name }
        return profile.label
    }
}
