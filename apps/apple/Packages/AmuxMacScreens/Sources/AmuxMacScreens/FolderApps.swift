import AmuxAppCore
import AmuxWords
import AppKit
import SwiftUI

/// An app that opens a folder.
public struct FolderApp: Identifiable, Hashable, Sendable {
    /// Its bundle identifier, which is what the person's choice is kept as.
    public let id: String
    public let name: String
    /// Where it is, for its icon and to open the folder with.
    public let url: URL

    public init(id: String, name: String, url: URL) {
        self.id = id
        self.name = name
        self.url = url
    }

    public static let finder = FolderApp(
        id: "com.apple.finder", name: "Finder", url: URL(filePath: "/System/Library/CoreServices/Finder.app"))
}

/// The apps the agent's folder opens in: the editors on this Mac, the one
/// the person uses among them, and Finder.
public struct FolderApps: Equatable {
    /// The editors found here, in the order they are offered.
    public var editors: [FolderApp]
    /// The bundle identifier last picked; nil before the person picks one.
    public var picked: String?

    public init(editors: [FolderApp] = [], picked: String? = nil) {
        self.editors = editors
        self.picked = picked
    }

    /// What the menu lists.
    var all: [FolderApp] { editors + [.finder] }

    /// The app used: the one picked while it is still on this Mac, else the
    /// first editor found, else Finder.
    public var chosen: FolderApp {
        all.first { $0.id == picked } ?? all[0]
    }

    /// The chosen app when it is an editor, for opening a file in.
    public var editor: FolderApp? { chosen == .finder ? nil : chosen }

    /// Editors that open a folder as a project, in the order they are looked
    /// for. Launch Services also lists terminals, disk tools and archivers
    /// among the apps that open a folder, so editors are known by name.
    private static let known = [
        "com.todesktop.230313mzl4w4u92",  // Cursor
        "com.microsoft.VSCode",
        "com.microsoft.VSCodeInsiders",
        "com.vscodium",
        "com.exafunction.windsurf",
        "com.google.antigravity",
        "dev.zed.Zed",
        "dev.zed.Zed-Preview",
        "com.sublimetext.4",
        "com.sublimetext.3",
        "com.panic.Nova",
        "com.jetbrains.intellij",
        "com.jetbrains.intellij.ce",
        "com.jetbrains.WebStorm",
        "com.jetbrains.pycharm",
        "com.jetbrains.pycharm.ce",
        "com.jetbrains.goland",
        "com.jetbrains.rustrover",
        "com.jetbrains.CLion",
        "com.jetbrains.PhpStorm",
        "com.jetbrains.rubymine",
        "com.jetbrains.rider",
        "com.google.android.studio",
        "com.apple.dt.Xcode",
        "com.macromates.TextMate",
        "com.barebones.bbedit",
    ]

    /// The editors on this Mac now.
    @MainActor public static func installed() -> [FolderApp] {
        known.compactMap { id in
            NSWorkspace.shared.urlForApplication(withBundleIdentifier: id).map { url in
                let name = FileManager.default.displayName(atPath: url.path)
                return FolderApp(id: id, name: name.hasSuffix(".app") ? String(name.dropLast(4)) : name, url: url)
            }
        }
    }
}

/// The app this Mac's person opens folders in: which apps are here is the
/// Mac's to know, and the pick is kept with the app's own defaults.
@MainActor @Observable public final class FolderAppChoice {
    public static let shared = FolderAppChoice()
    private static let pickedKey = "folderApp"

    public private(set) var apps = FolderApps(
        editors: FolderApps.installed(), picked: UserDefaults.standard.string(forKey: pickedKey))

    /// Looks for the editors again, since one may have been installed or
    /// removed while the app was in the background.
    public func lookAgain() { apps.editors = FolderApps.installed() }

    public func pick(_ app: FolderApp) {
        apps.picked = app.id
        UserDefaults.standard.set(app.id, forKey: Self.pickedKey)
    }

    /// Opens a folder in an app.
    public static func open(_ path: URL, in app: FolderApp) {
        NSWorkspace.shared.open([path], withApplicationAt: app.url, configuration: NSWorkspace.OpenConfiguration())
    }
}

/// The end of the card's first row: the chosen editor's own icon, which
/// opens the agent's folder in it, and an arrow that picks another.
struct EditorButton: View {
    let folder: String
    let branch: String?
    /// The agent's own offer to open its folder in the chosen app.
    let open: Offer
    @Environment(\.desk) private var desk
    @State private var hovering = false

    var body: some View {
        let choice = FolderAppChoice.shared
        let app = choice.apps.chosen
        HStack(spacing: 0) {
            Button { desk.press(open) } label: {
                AppIcon(app: app)
                    .padding(.leading, 4).padding(.trailing, 2)
                    .frame(height: 22)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Open in \(app.name) (⌘O)")
            .accessibilityLabel("Open in \(app.name)")
            Menu {
                ForEach(choice.apps.all) { app in
                    Button {
                        choice.pick(app)
                        desk.press(open)
                    } label: {
                        Label { Text(app.name) } icon: { Image(nsImage: AppIcon.image(app)) }
                    }
                }
                Divider()
                if let branch { Button("Copy Branch Name") { Self.copy(branch) } }
                Button("Copy Folder Path") { Self.copy(folder) }
            } label: {
                Icon(.chevronDown, size: 10, optical: false)
                    .foregroundStyle(hovering ? Palette.textSecondary : Palette.textTertiary)
                    .padding(.trailing, 3)
                    .frame(height: 22)
                    .contentShape(Rectangle())
            }
            .menuStyle(.button)
            .buttonStyle(.plain)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("Open in another app")
            .accessibilityLabel("Open in another app")
        }
        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(hovering ? Palette.hover : .clear))
        .onHover { hovering = $0 }
    }

    private static func copy(_ words: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(words, forType: .string)
    }
}

/// An app's own icon at a row's size.
private struct AppIcon: View {
    let app: FolderApp

    var body: some View { Image(nsImage: Self.image(app)).interpolation(.high) }

    @MainActor private static var images: [URL: NSImage] = [:]

    /// Kept once read: asking for it again reads the app's bundle.
    @MainActor static func image(_ app: FolderApp) -> NSImage {
        if let image = images[app.url] { return image }
        let image = NSWorkspace.shared.icon(forFile: app.url.path)
        image.size = NSSize(width: 16, height: 16)
        images[app.url] = image
        return image
    }
}
