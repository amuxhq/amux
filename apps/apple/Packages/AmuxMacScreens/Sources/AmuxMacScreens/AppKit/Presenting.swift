import AppKit

/// One sheet over a window, shown while the core has something for it and
/// put away when it no longer does. The key names what the sheet shows:
/// the same key updates the sheet in place, another replaces it.
@MainActor
final class SheetSlot {
    private(set) var key: String?
    private var sheet: NSWindow?
    private var content: NSView?

    var isShowing: Bool { sheet != nil }

    func show<Content: NSView>(
        _ key: String,
        on window: NSWindow?,
        make: () -> Content,
        update: (Content) -> Void
    ) {
        if self.key == key, let content = content as? Content, let sheet {
            update(content)
            content.superview?.layoutSubtreeIfNeeded()
            if let root = sheet.contentView { sheet.setContentSize(root.fittingSize) }
            return
        }
        dismiss()
        guard let window else { return }
        let content = make()
        let root = NSView()
        root.addPinnedSubview(content)
        root.layoutSubtreeIfNeeded()
        let sheet = PlainTextWindow(
            contentRect: NSRect(origin: .zero, size: root.fittingSize),
            styleMask: [.titled, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        sheet.titleVisibility = .hidden
        sheet.titlebarAppearsTransparent = true
        sheet.isReleasedWhenClosed = false
        sheet.contentView = root
        sheet.setContentSize(root.fittingSize)
        self.key = key
        self.sheet = sheet
        self.content = content
        window.beginSheet(sheet) { [weak self, weak sheet] _ in
            MainActor.assumeIsolated {
                guard let self, let sheet, self.sheet === sheet else { return }
                self.key = nil
                self.sheet = nil
                self.content = nil
            }
        }
    }

    func dismiss() {
        guard let sheet else { return }
        self.key = nil
        self.sheet = nil
        self.content = nil
        if let parent = sheet.sheetParent {
            parent.endSheet(sheet)
        } else {
            sheet.close()
        }
    }
}

/// One alert over a window, shown while the core asks something and put
/// away when it stops asking. A button answers it once: the same question
/// is not asked again while the core catches up with the answer.
@MainActor
final class AlertSlot {
    struct Button {
        enum Role { case plain, cancel, destructive }
        let title: String
        var role: Role = .plain
        var isEnabled: Bool = true
        var toolTip: String? = nil
        let action: @MainActor () -> Void
    }

    private var key: String?
    private var answered: String?
    private var alert: NSAlert?

    func show(
        _ key: String, on window: NSWindow?, title: String, message: String,
        style: NSAlert.Style = .informational, buttons: [Button]
    ) {
        if self.key == key, alert != nil { return }
        if answered == key { return }
        dismiss()
        answered = nil
        guard let window else { return }
        let alert = NSAlert()
        alert.alertStyle = style
        alert.messageText = title
        alert.informativeText = message
        // The cancelling button goes last, where the system puts it, and
        // answers Escape. Alone it keeps Return, which the system gives the
        // first button and answers for Escape too.
        let ordered = buttons.filter { $0.role != .cancel } + buttons.filter { $0.role == .cancel }
        for button in ordered {
            let made = alert.addButton(withTitle: button.title)
            made.isEnabled = button.isEnabled
            made.toolTip = button.toolTip
            switch button.role {
            case .cancel: if ordered.count > 1 { made.keyEquivalent = "\u{1b}" }
            case .destructive: made.hasDestructiveAction = true
            case .plain: break
            }
        }
        self.key = key
        self.alert = alert
        alert.beginSheetModal(for: window) { [weak self, weak alert] response in
            MainActor.assumeIsolated {
                guard let self, let alert, self.alert === alert else { return }
                self.alert = nil
                self.key = nil
                self.answered = key
                let index = response.rawValue - NSApplication.ModalResponse.alertFirstButtonReturn.rawValue
                if ordered.indices.contains(index) { ordered[index].action() }
            }
        }
    }

    /// Puts the alert away because the core no longer asks.
    func dismiss() {
        answered = nil
        guard let alert else { return }
        self.alert = nil
        key = nil
        if let parent = alert.window.sheetParent {
            parent.endSheet(alert.window)
        } else {
            alert.window.close()
        }
    }
}
