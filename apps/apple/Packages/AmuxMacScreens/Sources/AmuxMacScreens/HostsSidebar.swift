import AmuxAppCore
import AmuxValues
import AmuxWords
import SwiftUI

/// A device as the agent rows are drawn: its kind's icon in the column
/// the agents' marks take, its name, and how this Mac reaches it. One it
/// cannot reach reads quieter; one nobody has looked at has a dot.
struct HostRow<Trailing: View>: View {
    let row: DeviceRow
    let now: Date
    let selected: Bool
    @ViewBuilder let trailing: Trailing
    @State private var hovering = false

    var body: some View {
        let present = HostWords.present(row)
        HStack(spacing: 10) {
            HostTile(platform: row.platform, present: present, size: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(PlaceNames.host(row.name))
                    .font(.ui(.row, weight: .medium))
                    .foregroundStyle(present ? Palette.text : Palette.text.opacity(0.75))
                    .lineLimit(1)
                    .frame(height: 20)
                ViewThatFits(in: .horizontal) {
                    Text(DeviceWords.status(row, now: now))
                    // Who added it matters more than that it has not
                    // connected, which its fainter name says too.
                    if let added = DeviceWords.added(row) { Text(added) }
                }
                .font(.ui(.meta))
                .foregroundStyle(Palette.textSecondary)
                .lineLimit(1)
                .frame(height: 16)
            }
            Spacer(minLength: 0)
            if row.new {
                Circle().fill(Palette.accent).frame(width: 7, height: 7).accessibilityLabel("New")
            }
            trailing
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

/// A device's kind on a plain tile, where a repository would have its
/// letters.
struct HostTile: View {
    let platform: Platform?
    var present = true
    var size: CGFloat = 30

    var body: some View {
        Icon(HostWords.symbol(platform), size: size * 0.6, optical: false)
            .foregroundStyle(Palette.textSecondary)
            .frame(width: size, height: size)
            .background(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).fill(Palette.well))
            .overlay(RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).strokeBorder(Palette.line))
            .opacity(present ? 1 : 0.6)
    }
}

/// How the Mac draws a device, past the words every device list shares.
enum HostWords {
    /// It answers now, or is there to pair with; anything else reads
    /// quieter.
    static func present(_ row: DeviceRow) -> Bool {
        switch row.place {
        case .thisDevice, .ready: true
        case .paired: row.reach.online
        case .ignored: false
        }
    }

    /// A device's kind as one of the app's icons.
    static func symbol(_ platform: Platform?) -> AmuxIcon {
        switch platform {
        case .ios, .android: .phone
        case .linux, .windows: .server
        case .macos, .unspecified, nil: .laptop
        }
    }

    /// Whether agents run on it: a phone only follows them.
    static func runsAgents(_ platform: Platform) -> Bool { platform != .ios && platform != .android }
}
