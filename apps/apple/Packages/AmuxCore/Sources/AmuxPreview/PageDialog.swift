import WebKit

#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

/// The dialogs a page asks for with `alert`, `confirm` and `prompt`, drawn
/// over its web view.
@MainActor enum PageDialog {
    /// Shows `message` with OK, a Cancel beside it when it `cancels`, and a
    /// field holding `text` when there is one. Answers with the field's
    /// words, empty without one, or nil for Cancel.
    static func show(
        _ message: String, cancels: Bool, text: String? = nil, over view: WKWebView,
        done: @escaping @MainActor (String?) -> Void
    ) {
        let answer = Answer(done)
        #if os(macOS)
            guard let window = view.window else { return }
            let alert = NSAlert()
            alert.messageText = message
            alert.addButton(withTitle: "OK")
            if cancels { alert.addButton(withTitle: "Cancel") }
            let field = text.map { NSTextField(string: $0) }
            if let field {
                field.frame = NSRect(x: 0, y: 0, width: 260, height: 24)
                alert.accessoryView = field
                alert.window.initialFirstResponder = field
            }
            alert.beginSheetModal(for: window) { pressed in
                answer.give(pressed == .alertFirstButtonReturn ? field?.stringValue ?? "" : nil)
            }
        #else
            var top = view.window?.rootViewController
            while let over = top?.presentedViewController { top = over }
            guard let top, !top.isBeingDismissed else { return }
            let alert = UIAlertController(title: nil, message: message, preferredStyle: .alert)
            if let text { alert.addTextField { $0.text = text } }
            if cancels { alert.addAction(UIAlertAction(title: "Cancel", style: .cancel) { _ in answer.give(nil) }) }
            alert.addAction(
                UIAlertAction(title: "OK", style: .default) { [weak alert] _ in
                    answer.give(alert?.textFields?.first?.text ?? "")
                })
            top.present(alert, animated: true)
        #endif
    }

    #if os(macOS)
        /// Picks the files a page's file field asks for. A phone's web view
        /// shows its own picker.
        static func chooseFiles(
            _ parameters: WKOpenPanelParameters, over view: WKWebView, done: @escaping @MainActor ([URL]?) -> Void
        ) {
            guard let window = view.window else { return done(nil) }
            let panel = NSOpenPanel()
            panel.allowsMultipleSelection = parameters.allowsMultipleSelection
            panel.canChooseDirectories = parameters.allowsDirectories
            panel.beginSheetModal(for: window) { answer in done(answer == .OK ? panel.urls : nil) }
        }
    #endif
}

/// Gives a page its answer once, as cancelled if its dialog goes away
/// without one: the page waits on it, and WebKit ends the app when a dialog
/// is dropped unanswered.
@MainActor private final class Answer {
    private var done: (@MainActor (String?) -> Void)?

    init(_ done: @escaping @MainActor (String?) -> Void) { self.done = done }

    func give(_ text: String?) {
        done?(text)
        done = nil
    }

    deinit {
        guard let done else { return }
        Task { @MainActor in done(nil) }
    }
}
