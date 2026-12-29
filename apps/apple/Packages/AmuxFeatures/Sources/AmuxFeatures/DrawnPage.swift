import AmuxAppCore
import AmuxDesign
import AmuxMirror
import UIKit

/// A page drawn by the core's own toolkit, with the app's bar around it and the
/// fields one writes in as the only native views on it.
@MainActor
public struct DrawnPage {
    /// It scrolls by itself, and to the system stands where the page does, for
    /// a bar over it to follow and fade it. In a sheet its own height is that of
    /// all there is on the page.
    public let view: UIScrollView
    /// The screen as it froze for the report the page is of, as a picture's
    /// file.
    public let froze: (Data) -> Void
    /// Whether it is on screen: one that is not takes in nothing new until it
    /// is again.
    public let onScreen: (Bool) -> Void
    /// The view that stands where the page has a place of this number, for a
    /// field to be put in.
    public let fieldPlace: (UInt64) -> UIView?
    /// The page has no such place any more.
    public let fieldGone: (UInt64) -> Void
    /// A chat's page keeps a place over its foot for the edge its overview is
    /// pulled in by. What stands there is laid out as the place moves.
    public let overviewPlace: () -> UIView?
    /// Where the box a message is written in stands on the page.
    public let messageBox: () -> CGRect?
    /// What `DrawnPageHost.attach` put up is going.
    public let attachClosed: () -> Void
    /// Has it stand at another offset, for the bar to be measured as it is
    /// there, until it is told none.
    public let barTried: (CGFloat?) -> Void
    /// The bar over it has these heights, or only the one it has.
    public let underBar: (FoldingBar?) -> Void
    /// What of the app's stands on it beside its fields.
    public let hosts: () -> PageHosts?
    public let webStands: (PageWebStands) -> Void
    /// Whether a keyboard of keys is connected.
    public let attached: (Bool) -> Void
    /// Two fingers have code so many times as large as when they came down, and
    /// have lifted or not. Nil where there is no code to size.
    public let pinched: ((CGFloat, Bool) -> Void)?
    /// How tall that view wants to be at the width it has.
    public let fieldTall: (UInt64, CGFloat) -> Void
    /// That view took the keyboard, or let it go.
    public let fieldHasKeyboard: (UInt64, Bool) -> Void

    public init(
        view: UIScrollView,
        froze: @escaping (Data) -> Void,
        onScreen: @escaping (Bool) -> Void,
        fieldPlace: @escaping (UInt64) -> UIView?,
        fieldGone: @escaping (UInt64) -> Void,
        overviewPlace: @escaping () -> UIView?,
        messageBox: @escaping () -> CGRect?,
        attachClosed: @escaping () -> Void,
        barTried: @escaping (CGFloat?) -> Void,
        underBar: @escaping (FoldingBar?) -> Void,
        hosts: @escaping () -> PageHosts?,
        webStands: @escaping (PageWebStands) -> Void,
        attached: @escaping (Bool) -> Void,
        pinched: ((CGFloat, Bool) -> Void)?,
        fieldTall: @escaping (UInt64, CGFloat) -> Void,
        fieldHasKeyboard: @escaping (UInt64, Bool) -> Void
    ) {
        self.view = view
        self.froze = froze
        self.onScreen = onScreen
        self.fieldPlace = fieldPlace
        self.fieldGone = fieldGone
        self.overviewPlace = overviewPlace
        self.messageBox = messageBox
        self.attachClosed = attachClosed
        self.barTried = barTried
        self.underBar = underBar
        self.hosts = hosts
        self.webStands = webStands
        self.attached = attached
        self.pinched = pinched
        self.fieldTall = fieldTall
        self.fieldHasKeyboard = fieldHasKeyboard
    }
}

/// The heights of a bar that a page folds as it goes under it.
public struct FoldingBar: Equatable {
    /// Where its foot is while the page is at its beginning.
    public let foot: CGFloat
    /// How much of that folds away.
    public let title: CGFloat
    /// How much further down it comes when it is pulled, for a search field.
    public let above: CGFloat

    public init(foot: CGFloat, title: CGFloat, above: CGFloat) {
        self.foot = foot
        self.title = title
        self.above = above
    }
}

/// A sheet to be up, with a drawn page in it.
public struct DrawnSheetNow: Equatable {
    /// Another's is another sheet, which comes up as this one goes.
    public let id: UInt64
    /// What pulling it down does; none where only what is on it answers it.
    public let shuts: PhoneIntent?
    /// It is a page of its own, as tall as there is room for.
    public let tall: Bool

    public init(id: UInt64, shuts: PhoneIntent?, tall: Bool) {
        self.id = id
        self.shuts = shuts
        self.tall = tall
    }
}

/// A field on such a page.
public struct DrawnPageField {
    /// The number of its place.
    public let number: UInt64
    public let field: FieldId
    public let given: Given
    /// What it says while nothing is written in it.
    public let hint: String
    /// What a screen reader calls it.
    public let called: String
    /// What is written is not shown.
    public let secret: Bool
    /// The keys in it are dots, but on the line the person is on.
    public let hidesKeys: Bool
    /// It takes a number.
    public let numeric: Bool

    public init(
        number: UInt64, field: FieldId, given: Given, hint: String, called: String, secret: Bool, hidesKeys: Bool,
        numeric: Bool
    ) {
        self.number = number
        self.field = field
        self.given = given
        self.hint = hint
        self.called = called
        self.secret = secret
        self.hidesKeys = hidesKeys
        self.numeric = numeric
    }
}

/// What a drawn page has the screen around it do.
@MainActor
public protocol DrawnPageHost: AnyObject {
    /// These are the fields it has from now on. First told as the page is
    /// made, before its maker has it.
    func writes(in fields: [DrawnPageField])
    /// This is the bar over it from now on. First told as the page is made.
    func show(_ bar: DrawnBar)
    /// Asks which photos, or else which files, go with what is written there.
    func pick(photos: Bool, for field: FieldId)
    /// Puts up what those are picked from, until `DrawnPage.attachClosed`.
    func attach(to field: FieldId)
    /// Empties a field as the person would.
    func clear(_ field: FieldId)
    /// Takes what is half written as it is.
    func finishWriting()
    func beginReport()
    func leaveField()
    /// Has the web view go to the page it was on before, or forward again.
    func turnWeb(forward: Bool)
    /// Types what is on the clipboard into the terminal.
    func paste()
}

/// A native view one writes in, which its page gives a width and asks a
/// height of.
@MainActor
protocol PageField: UIView {
    /// It wants another height, or was given another width.
    var measureChanged: (() -> Void)? { get set }
    var focusChanged: ((Bool) -> Void)? { get set }
    func show(_ field: DrawnPageField)
    func height(forWidth width: CGFloat) -> CGFloat
    func clear()
    func finish()
    func leave()
    /// Takes the core's words though they are of the edit it has: another field
    /// may have been written in meanwhile that is of the same words.
    func takeWords()
    /// Where the caret is, for what is put in there.
    var caret: UInt32? { get }
}

extension PageField {
    var caret: UInt32? { nil }
}

/// The fields of one drawn page, each made as the page first has it.
@MainActor
final class PageFields {
    /// What the fields stand on, once it is there.
    var page: DrawnPage? { didSet { told.forEach(stand) } }

    private let make: (DrawnPageField) -> any PageField
    private var told: [DrawnPageField] = []
    private var views: [UInt64: any PageField] = [:]

    init(make: @escaping (DrawnPageField) -> any PageField) { self.make = make }

    func show(_ fields: [DrawnPageField]) {
        told = fields
        for (number, view) in views where !fields.contains(where: { $0.number == number }) {
            view.leave()
            page?.fieldGone(number)
            views[number] = nil
        }
        fields.forEach(stand)
    }

    func clear(_ field: FieldId) {
        guard let number = told.first(where: { $0.field == field })?.number else { return }
        views[number]?.clear()
    }

    func finish() { views.values.forEach { $0.finish() } }
    func takeWords() { views.values.filter { !$0.isFirstResponder }.forEach { $0.takeWords() } }
    func caret(in field: FieldId) -> UInt32? {
        told.first { $0.field == field }.flatMap { views[$0.number]?.caret }
    }

    private func stand(_ field: DrawnPageField) {
        guard let page else { return }
        if let view = views[field.number] { return view.show(field) }
        guard let place = page.fieldPlace(field.number) else { return }
        let view = make(field)
        let number = field.number
        views[number] = view
        // The page holds the field, and so the field not the page.
        view.measureChanged = { [weak self, weak view] in
            guard let view, view.bounds.width > 1 else { return }
            self?.page?.fieldTall(number, view.height(forWidth: view.bounds.width))
        }
        view.focusChanged = { [weak self] in self?.page?.fieldHasKeyboard(number, $0) }
        view.show(field)
        // Placed by its frame, by the page.
        view.translatesAutoresizingMaskIntoConstraints = true
        place.addSubview(view)
    }
}

/// A field for plain words, or for a secret or a number, on a frame the page
/// draws.
@MainActor
final class PlainPageField: UIView, PageField, UITextViewDelegate, UITextFieldDelegate {
    var measureChanged: (() -> Void)?
    var focusChanged: ((Bool) -> Void)?

    private let phone: PhoneDoing
    private let design: Design
    private let hint = UILabel()
    /// Words that run over several lines, or one line, for what is looked for
    /// by, a name and an answer on a form. UIKit hides a secret only there.
    private let words = UITextView()
    private var hiddenKeys: HiddenKeys?
    private let line = UITextField()
    private var field: DrawnPageField
    private var core: CoreField?
    private var held: GivenView?
    private var width: CGFloat = 0

    private let oneLine: Bool
    /// Goes to what is written, where it is an address. Whether it was one.
    private let visits: () -> Bool

    private var input: UIView & UITextInput { oneLine ? line : words }

    init(_ field: DrawnPageField, phone: PhoneDoing, design: Design, visits: @escaping () -> Bool) {
        self.field = field
        oneLine = field.isOneLine
        self.phone = phone
        self.design = design
        self.visits = visits
        super.init(frame: .zero)
        words.backgroundColor = .clear
        words.textContainerInset = .zero
        words.textContainer.lineFragmentPadding = 0
        words.alwaysBounceVertical = false
        words.delegate = self
        if case .sandboxText = field.field {
            // It is code: nothing is to correct it.
            words.autocorrectionType = .no
            words.autocapitalizationType = .none
            words.smartQuotesType = .no
            words.smartDashesType = .no
            words.smartInsertDeleteType = .no
            words.spellCheckingType = .no
        }
        if field.hidesKeys { hiddenKeys = HiddenKeys(in: words) }
        line.delegate = self
        line.isSecureTextEntry = field.secret
        field.keyboard(on: line)
        line.addAction(UIAction { [weak self] _ in self?.lineEdited() }, for: .editingChanged)
        hint.isAccessibilityElement = false
        for view in [input as UIView, hint] {
            view.translatesAutoresizingMaskIntoConstraints = false
        }
        addPinnedSubview(input)
        addSubview(hint)
        NSLayoutConstraint.activate([
            oneLine
                ? hint.centerYAnchor.constraint(equalTo: centerYAnchor)
                : hint.topAnchor.constraint(equalTo: topAnchor),
            hint.leadingAnchor.constraint(equalTo: leadingAnchor),
            hint.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
        ])
        dress()
        registerForTraitChanges([UITraitPreferredContentSizeCategory.self]) { (self: Self, _) in self.dress() }
        if !oneLine { makeCore() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not drawn from a nib") }

    private var plain: [NSAttributedString.Key: Any] {
        [.font: font, .foregroundColor: design.ink.uiColor]
    }

    private var font: UIFont {
        if case .sandboxText = field.field { return design.uiFont(.monoSmall, traits: traitCollection) }
        return design.uiFont(.body, traits: traitCollection)
    }

    private func dress() {
        words.font = font
        words.textColor = design.ink.uiColor
        words.typingAttributes = plain
        line.font = font
        line.textColor = design.ink.uiColor
        hint.font = font
        hint.textColor = design.inkFaint.uiColor
        tintColor = design.accent.uiColor
        measureChanged?()
    }

    private func makeCore() {
        core = CoreField(
            words, plain: plain,
            piece: { NoPiece($0) },
            given: { [unowned self] in field.given },
            typed: { [unowned self] edit in phone.act(fieldTyped(field: field.field, edit: edit)) })
    }

    func show(_ field: DrawnPageField) {
        self.field = field
        hint.text = field.hint
        input.accessibilityLabel = field.called
        if oneLine {
            if held?.rev != field.given.rev {
                held = field.given
                if line.text != field.given.words.text { line.text = field.given.words.text }
            }
        } else {
            core?.level()
        }
        changed()
    }

    private func lineEdited() {
        if let act = held?.typed(line.text ?? "", in: field.field) { phone.act(act) }
        changed()
    }

    func textViewDidChange(_ textView: UITextView) {
        core?.edited()
        changed()
    }

    private func changed() {
        hint.isHidden = oneLine ? line.text?.isEmpty == false : words.hasText
        measureChanged?()
    }

    func height(forWidth width: CGFloat) -> CGFloat {
        let room = CGSize(width: width, height: .greatestFiniteMagnitude)
        return ceil(input.sizeThatFits(room).height)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.width != width else { return }
        width = bounds.width
        measureChanged?()
    }

    func clear() {
        if oneLine {
            line.text = ""
            lineEdited()
        } else {
            words.text = ""
            textViewDidChange(words)
        }
    }

    func finish() { core?.finish() }
    func leave() { _ = resignFirstResponder() }

    func takeWords() {
        held = nil
        core?.reset()
        show(field)
    }

    func textViewDidBeginEditing(_ textView: UITextView) {
        focusChanged?(true)
        hiddenKeys?.level()
    }
    func textViewDidEndEditing(_ textView: UITextView) {
        focusChanged?(false)
        hiddenKeys?.level()
    }
    func textViewDidChangeSelection(_ textView: UITextView) { hiddenKeys?.level() }
    func textFieldDidBeginEditing(_ textField: UITextField) {
        focusChanged?(true)
        // Another address is written over the one that stands there. UIKit
        // puts the caret where it was tapped after this.
        guard case .address = field.field else { return }
        DispatchQueue.main.async { textField.selectAll(nil) }
    }
    func textFieldDidEndEditing(_ textField: UITextField) { focusChanged?(false) }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        if case .address = field.field, !visits() { return false }
        leave()
        return true
    }

    // The keyboard is the input's.
    override var canBecomeFirstResponder: Bool { input.canBecomeFirstResponder }
    override var isFirstResponder: Bool { input.isFirstResponder }
    override func becomeFirstResponder() -> Bool { input.becomeFirstResponder() }
    override func resignFirstResponder() -> Bool { input.resignFirstResponder() }
}

extension DrawnPageField {
    /// It is looked for by, or is a name: a line of its own ends no such thing.
    fileprivate var isOneLine: Bool {
        if secret || numeric || isSearch { return true }
        return switch field {
        case .ask(_, _, .form), .ask(_, _, .key(_, .name)), .secret(_, .name): true
        case .newAgentName, .agentName, .accountEmail, .address, .sandboxCode: true
        default: false
        }
    }

    private var isSearch: Bool {
        switch field {
        case .agentSearch, .findFiles, .fileSearch, .newAgentFolder, .startFrom, .findRepository,
             .reviewSearch: true
        default: false
        }
    }

    /// The keyboard for what is written on one line.
    @MainActor
    fileprivate func keyboard(on line: UITextField) {
        line.returnKeyType = isSearch ? .search : .done
        if numeric { line.keyboardType = .decimalPad }
        switch field {
        case .address:
            line.keyboardType = .URL
            line.returnKeyType = .go
        case .accountEmail: line.keyboardType = .emailAddress
        case .ask: return
        default: break
        }
        line.autocorrectionType = .no
        line.autocapitalizationType = .none
    }
}

/// Has a text view draw a dot for each letter of the keys in it, but on the
/// lines where the person is. What it holds, copies and counts stays the words.
@MainActor
final class HiddenKeys: NSObject, @preconcurrency NSTextContentStorageDelegate {
    private unowned let words: UITextView
    private var text = ""
    private var keys: [NSRange] = []
    /// The lines where the person is, which show.
    private var shows: NSRange?

    init(in words: UITextView) {
        self.words = words
        super.init()
        words.textLayoutManager?.textContentManager?.delegate = self
    }

    private var storage: NSTextContentStorage? {
        words.textLayoutManager?.textContentManager as? NSTextContentStorage
    }

    /// Shows the lines where the person is now.
    func level() { show(words.isFirstResponder ? words.selectedRange : nil) }

    /// Has the lines drawn anew that the person came to, at `at`, or left.
    func show(_ at: NSRange?) {
        let now = at.map { (words.textStorage.string as NSString).lineRange(for: $0) }
        guard now != shows else { return }
        let all = NSRange(location: 0, length: words.textStorage.length)
        let changed = [shows, now].compactMap { $0.map { NSIntersectionRange($0, all) } }
        shows = now
        storage?.performEditingTransaction {
            for line in changed where line.length > 0 {
                words.textStorage.edited(.editedAttributes, range: line, changeInLength: 0)
            }
        }
    }

    func textContentStorage(
        _ textContentStorage: NSTextContentStorage, textParagraphWith range: NSRange
    ) -> NSTextParagraph? {
        guard let storage = textContentStorage.textStorage else { return nil }
        if storage.string != text {
            text = storage.string
            keys = keysIn(text: text).map { NSRange(location: Int($0.start), length: Int($0.end - $0.start)) }
        }
        if let shows, NSIntersectionRange(shows, range).length > 0 { return nil }
        let within = keys.map { NSIntersectionRange($0, range) }.filter { $0.length > 0 }
        if within.isEmpty { return nil }
        let line = NSMutableAttributedString(attributedString: storage.attributedSubstring(from: range))
        for key in within {
            // As long as what it stands for, so that each place in it is one
            // in the words.
            let dots = String(repeating: "•", count: key.length)
            line.replaceCharacters(
                in: NSRange(location: key.location - range.location, length: key.length), with: dots)
        }
        return NSTextParagraph(attributedString: line)
    }
}

/// Only a message has files among its words.
private final class NoPiece: NSTextAttachment, FilePiece {
    let file: FileId

    init(_ file: FileId) {
        self.file = file
        super.init(data: nil, ofType: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not kept in an archive") }
}
