import UIKit
import WebKit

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
    }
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
