import AmuxAppCore
import AmuxWords
import AppKit
import Observation

/// An app that opens a folder.
public struct FolderApp: Identifiable, Hashable, Sendable {
    public let id: String
    public let name: String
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
    public var editors: [FolderApp]
    public var picked: String?

    public init(editors: [FolderApp] = [], picked: String? = nil) {
        self.editors = editors
        self.picked = picked
    }

    var all: [FolderApp] { editors + [.finder] }

    public var chosen: FolderApp {
        all.first { $0.id == picked } ?? all[0]
    }

    public var editor: FolderApp? { chosen == .finder ? nil : chosen }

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

    public func lookAgain() { apps.editors = FolderApps.installed() }

    public func pick(_ app: FolderApp) {
        apps.picked = app.id
        UserDefaults.standard.set(app.id, forKey: Self.pickedKey)
    }

    public static func open(_ path: URL, in app: FolderApp) {
        NSWorkspace.shared.open([path], withApplicationAt: app.url, configuration: NSWorkspace.OpenConfiguration())
    }
}

/// Cached 16×16 app bundle icons for `FolderApp`.
@MainActor
enum AppIconCache {
    private static var images: [URL: NSImage] = [:]

    static func image(_ app: FolderApp) -> NSImage {
        if let image = images[app.url] { return image }
        let image = NSWorkspace.shared.icon(forFile: app.url.path)
        image.size = NSSize(width: 16, height: 16)
        images[app.url] = image
        return image
    }
}

/// The end of the card's first row: the chosen editor's own icon, which opens
/// the agent's folder in it, and a chevron menu that picks another editor or
/// copies the branch / folder path.
final class EditorButtonView: MacView {
    private var folder: String
    private var branch: String?
    private var openOffer: Offer
    private let desk: DeskDoing

    private let appImageView = NSImageView()
    private let openButton: MacButton
    private let chevronIcon = MacIconView(.chevronDown, size: 10, tint: Palette.nsTextTertiary, optical: false)
    private let menuButton: MacMenuButton
    private var isHovered = false
    private var trackingArea: NSTrackingArea?

    init(folder: String, branch: String?, open: Offer, desk: DeskDoing) {
        self.folder = folder
        self.branch = branch
        self.openOffer = open
        self.desk = desk

        appImageView.translatesAutoresizingMaskIntoConstraints = false
        appImageView.imageScaling = .scaleProportionallyDown
        appImageView.constrainSize(width: 16, height: 16)
        let openHolder = NSView()
        openHolder.translatesAutoresizingMaskIntoConstraints = false
        openHolder.addSubview(appImageView)
        NSLayoutConstraint.activate([
            appImageView.leadingAnchor.constraint(equalTo: openHolder.leadingAnchor, constant: 4),
            appImageView.trailingAnchor.constraint(equalTo: openHolder.trailingAnchor, constant: -2),
            appImageView.centerYAnchor.constraint(equalTo: openHolder.centerYAnchor),
            openHolder.heightAnchor.constraint(equalToConstant: 22),
        ])
        self.openButton = MacButton(label: "Open", cornerRadius: 0, content: openHolder)
        openButton.hoverFill = nil
        openButton.pressedFill = nil

        let chevronHolder = NSView()
        chevronHolder.translatesAutoresizingMaskIntoConstraints = false
        chevronHolder.addSubview(chevronIcon)
        NSLayoutConstraint.activate([
            chevronIcon.leadingAnchor.constraint(equalTo: chevronHolder.leadingAnchor),
            chevronIcon.trailingAnchor.constraint(equalTo: chevronHolder.trailingAnchor, constant: -3),
            chevronIcon.centerYAnchor.constraint(equalTo: chevronHolder.centerYAnchor),
            chevronHolder.heightAnchor.constraint(equalToConstant: 22),
        ])
        self.menuButton = MacMenuButton(
            label: "Open in another app",
            help: "Open in another app",
            cornerRadius: 0,
            content: chevronHolder
        )
        menuButton.button.hoverFill = nil
        menuButton.button.pressedFill = nil

        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        layer?.cornerRadius = 6
        layer?.cornerCurve = .continuous

        let row = MacHStackView(spacing: 0, alignment: .centerY, arrangedSubviews: [openButton, menuButton])
        addPinnedSubview(row)

        openButton.onClick(owner: self) { view in
            view.desk.press(view.openOffer)
        }
        menuButton.buildMenu = { [weak self] in
            self?.makeMenu()
        }
        setNeedsUpdateProperties()
    }

    func update(folder: String, branch: String?, open: Offer) {
        self.folder = folder
        self.branch = branch
        self.openOffer = open
        setNeedsUpdateProperties()
    }

    override func updateProperties() {
        super.updateProperties()
        let app = FolderAppChoice.shared.apps.chosen
        appImageView.image = AppIconCache.image(app)
        openButton.toolTip = "Open in \(app.name) (⌘O)"
        openButton.setAccessibilityLabel("Open in \(app.name)")
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let trackingArea { removeTrackingArea(trackingArea) }
        let area = NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        addTrackingArea(area)
        trackingArea = area
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        isHovered = true
        applyAppearance()
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        isHovered = false
        applyAppearance()
    }

    override func applyAppearance() {
        super.applyAppearance()
        layer?.backgroundColor = isHovered ? resolvedCGColor(Palette.nsHover) : nil
        chevronIcon.tint = isHovered ? Palette.nsTextSecondary : Palette.nsTextTertiary
    }

    private func makeMenu() -> NSMenu {
        let menu = NSMenu()
        let choice = FolderAppChoice.shared
        for app in choice.apps.all {
            let item = NSMenuItem(title: app.name, image: AppIconCache.image(app)) { [weak self] in
                choice.pick(app)
                guard let self else { return }
                self.desk.press(self.openOffer)
            }
            menu.addItem(item)
        }
        menu.addItem(.separator())
        if let branch {
            menu.addItem(NSMenuItem(title: "Copy Branch Name") {
                Self.copy(branch)
            })
        }
        let currentFolder = folder
        menu.addItem(NSMenuItem(title: "Copy Folder Path") {
            Self.copy(currentFolder)
        })
        return menu
    }

    private static func copy(_ words: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(words, forType: .string)
    }
}
