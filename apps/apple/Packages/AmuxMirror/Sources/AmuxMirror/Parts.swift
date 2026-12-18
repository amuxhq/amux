import Observation

/// A set of parts the core hands over one at a time, such as a chat's. A
/// view that reads one is drawn again when that one changes, and for no
/// other: typing changes the composer's part and leaves the feed alone.
///
/// The value is the core's own record. Which part is which is said once, in
/// a switch beside each set, so a part the core gains does not compile until
/// it is there.
@MainActor
@dynamicMemberLookup
public final class Parts<Whole>: Observable {
    private(set) var whole: Whole
    private let registrar = ObservationRegistrar()

    public init(_ whole: Whole) {
        self.whole = whole
    }

    public subscript<Part>(dynamicMember part: KeyPath<Whole, Part>) -> Part {
        registrar.access(self, keyPath: \.[dynamicMember: part])
        return whole[keyPath: part]
    }

    func set<Part>(_ part: WritableKeyPath<Whole, Part>, _ now: Part) {
        registrar.withMutation(of: self, keyPath: \.[dynamicMember: part]) {
            whole[keyPath: part] = now
        }
    }

    func setIfChanged<Part: Equatable>(_ part: WritableKeyPath<Whole, Part>, _ now: Part) {
        guard whole[keyPath: part] != now else { return }
        set(part, now)
    }
}
