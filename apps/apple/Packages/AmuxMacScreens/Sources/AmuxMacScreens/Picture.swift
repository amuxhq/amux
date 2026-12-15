import AmuxValues
import SwiftUI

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
