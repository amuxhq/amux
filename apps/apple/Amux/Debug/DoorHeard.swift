import UIKit

/// What VoiceOver finds on screen, read through the accessibility a view
/// gives it: a drawn page's elements, the system's bars and native views
/// alike. What the door reports is therefore what a person using VoiceOver
/// can reach, by the words they hear.
@MainActor
enum DoorHeard {
    /// The system names much of what it draws only while something reads the
    /// screen, so this says that something does, in this app alone. It loads a
    /// good deal to do so, which no person's phone does as the app opens, so
    /// it waits until something is first read.
    private static let reading: Void = {
        guard let library = dlopen("/usr/lib/libAccessibility.dylib", RTLD_NOW),
              let symbol = dlsym(library, "_AXSSetAutomationEnabled")
        else { return }
        unsafeBitCast(symbol, to: (@convention(c) (Int32) -> Void).self)(1)
    }()

    struct One {
        let node: NSObject
        let window: UIWindow
        let said: VisibleElement
    }

    /// Everything heard, in the order VoiceOver goes through it: what is
    /// presented over the app after what it leaves of the app.
    static func all() -> [One] {
        reading
        guard let window = DoorWindow.current else { return [] }
        let found = ([window] + DoorWindow.others.reversed()).flatMap(all(in:))
        // The tab bar's own buttons say no more than its tabs do; a page's title
        // may be a tab's name too. What is presented covers them.
        let presents = window.rootViewController?.presentedViewController.map { !$0.isBeingDismissed } ?? false
        let tabs = presents ? [] : TabSource.tabs(in: window)
        return found.filter { one in
            one.said.role != "button" || !tabs.contains { $0.said.name == one.said.name }
        } + tabs
    }

    static func all(in window: UIWindow) -> [One] {
        var found: [One] = []
        var seen = Set<ObjectIdentifier>()
        for view in inFront(of: window) { read(view, in: window, into: &found, seen: &seen) }
        return found
    }

    /// The one of them called `name`, after `nth` others called the same.
    static func named(_ name: String, nth: Int) -> One? {
        let called = all().filter { $0.said.name == name }
        return called.indices.contains(nth) ? called[nth] : nil
    }

    /// The view drawn over the page that keeps the rest of it from VoiceOver.
    static func modal(in view: UIView) -> UIView? {
        if isHidden(view) { return nil }
        if isModal(view) { return view }
        return view.subviews.reversed().lazy.compactMap(modal(in:)).first
    }

    /// Has what is in front turn a page, as VoiceOver's three fingers do.
    /// Says whether anything had more to show that way.
    static func turn(_ way: UIAccessibilityScrollDirection, in window: UIWindow) -> Bool {
        inFront(of: window).reversed().contains { turn(way, $0) }
    }

    /// What is drawn last is in front.
    private static func turn(_ way: UIAccessibilityScrollDirection, _ node: NSObject) -> Bool {
        if isHidden(node) || node.isAccessibilityElement { return false }
        if children(of: node).reversed().contains(where: { turn(way, $0) }) { return true }
        // The system's scroll view says it moved, and only the page can move it.
        return !(node is UIView) && node.accessibilityScroll(way)
    }

    /// A sheet or a dialog keeps what is under it to itself, though the views
    /// under it are still there.
    private static func inFront(of window: UIWindow) -> [UIView] {
        var top = window.rootViewController
        while let presented = top?.presentedViewController, !presented.isBeingDismissed { top = presented }
        guard let container = top?.presentingViewController == nil ? nil : top?.presentationController?.containerView,
              let at = window.subviews.firstIndex(where: container.isDescendant(of:))
        else { return [window] }
        return Array(window.subviews[at...])
    }

    /// The shade the system draws under a sheet says it is modal too, beside
    /// the sheet, with nothing in it.
    private static func isModal(_ view: UIView) -> Bool {
        view.accessibilityViewIsModal && !view.subviews.isEmpty
    }

    private static func isHidden(_ node: NSObject) -> Bool {
        guard let view = node as? UIView else { return false }
        return view.isHidden || view.alpha == 0 || view.accessibilityElementsHidden
    }

    private static func read(
        _ node: NSObject, in window: UIWindow, into found: inout [One], seen: inout Set<ObjectIdentifier>
    ) {
        guard seen.insert(ObjectIdentifier(node)).inserted else { return }
        if isHidden(node) { return }
        // VoiceOver reads an element whole and reaches nothing inside it.
        if node.isAccessibilityElement || isWords(node) {
            if let said = said(node, in: window) { found.append(One(node: node, window: window, said: said)) }
            return
        }
        // What a group is called is said on the way into it.
        if !(node is UIView), let said = said(node, in: window) {
            found.append(One(node: node, window: window, said: said))
        }
        var held: [One] = []
        for child in children(of: node) { read(child, in: window, into: &held, seen: &seen) }
        found += node is UINavigationBar ? asPlaced(held) : held
    }

    /// Row by row from the top, each from its left. A bar's views are in
    /// whatever order the system came to add them; VoiceOver goes by where
    /// they are.
    private static func asPlaced(_ bar: [One]) -> [One] {
        var rows: [[One]] = []
        for one in bar.sorted(by: { $0.said.frame.y < $1.said.frame.y }) {
            let frame = one.said.frame
            if let first = rows.last?.first?.said.frame, frame.y + frame.height / 2 < first.y + first.height {
                rows[rows.count - 1].append(one)
            } else {
                rows.append([one])
            }
        }
        return rows.flatMap { $0.sorted { $0.said.frame.x < $1.said.frame.x } }
    }

    /// The elements something lists, or the views it holds: VoiceOver looks no
    /// further than a list it is given.
    private static func children(of node: NSObject) -> [NSObject] {
        if let listed = node.accessibilityElements as? [NSObject] { return listed }
        guard let view = node as? UIView else { return [] }
        let views = view.subviews
        // A page's bar is drawn over it, and read before it.
        return views.last(where: isModal).map { [$0] }
            ?? views.filter { $0 is UINavigationBar } + views.filter { !($0 is UINavigationBar) }
    }

    /// Words that can be selected. The system hands VoiceOver their
    /// paragraphs one by one, with nothing naming them; here they are one
    /// element saying all of them.
    private static func isWords(_ node: NSObject) -> Bool {
        (node as? UITextView)?.isEditable == false
    }

    private static func said(_ node: NSObject, in window: UIWindow) -> VisibleElement? {
        let field = (node as? any UITextInput & UIView).flatMap { isWords($0) ? nil : $0 }
        var value = node.accessibilityValue.flatMap { $0.isEmpty ? nil : $0 }
        var name = node.accessibilityLabel?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if let field = field as? UITextField {
            value = field.text.flatMap { $0.isEmpty ? nil : $0 }
            if name.isEmpty { name = field.placeholder ?? "" }
        }
        if name.isEmpty, isWords(node) {
            name = value ?? ""
            value = nil
        }
        guard !name.isEmpty, let frame = frame(of: node, in: window) else { return nil }
        let traits = node.accessibilityTraits
        let toggles = traits.contains(.toggleButton)
        let on = toggles && value == "1"
        if toggles { value = nil }
        let control = node as? UIControl
        let presses: UIAccessibilityTraits = [.button, .link, .adjustable, .keyboardKey]
        let role = if field != nil {
            "field"
        } else if toggles {
            "switch"
        } else if !traits.isDisjoint(with: presses) || control != nil {
            "button"
        } else if traits.contains(.header) {
            "heading"
        } else {
            "text"
        }
        let open: Bool? = switch node.accessibilityExpandedStatus {
        case .expanded: true
        case .collapsed: false
        default: nil
        }
        return VisibleElement(
            name: name,
            value: value == name ? nil : value,
            role: role,
            frame: VisibleFrame(
                x: frame.origin.x, y: frame.origin.y, width: frame.width, height: frame.height),
            enabled: control?.isEnabled ?? !traits.contains(.notEnabled),
            selected: on || traits.contains(.selected),
            open: open,
            actions: (node.accessibilityCustomActions ?? []).map(\.name))
    }

    /// Where VoiceOver finds it, in the window's points, and nothing where
    /// none of it is in sight.
    private static func frame(of node: NSObject, in window: UIWindow) -> CGRect? {
        let frame: CGRect
        if let view = node as? UIView {
            // A view's own answer is on the screen only while VoiceOver runs.
            frame = view.convert(view.bounds, to: window)
        } else {
            let found = node.accessibilityFrame
            if found.isNull || found.isInfinite || found.isEmpty { return nil }
            frame = window.convert(found, from: nil)
        }
        let shown = frame.intersection(window.bounds)
        return shown.isNull || shown.isEmpty ? nil : frame
    }
}
