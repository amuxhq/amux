import AmuxAppCore

/// The desktop app's screen as its views read it: a copy of the core's, kept
/// level by what the core hands over and changed by nothing else.
@MainActor
public final class DeskMirror {
    public let frame: Parts<DeskFrame>
    public let shared: SharedMirror

    /// Starts from the first thing the core hands over, which has the whole
    /// screen.
    public init(_ first: DeskChanges) {
        guard let opened = first.opened else { preconditionFailure("a screen starts whole") }
        frame = Parts(opened.frame)
        shared = SharedMirror(opened.pages)
        apply(first)
    }

    /// Brings it level. What only the platform can do is left to whoever
    /// runs the core.
    public func apply(_ changes: DeskChanges) {
        for part in changes.frame {
            switch part {
            case .windows(let now): frame.set(\.windows, now)
            case .rail(let now): frame.set(\.rail, now)
            case .chat(let now): frame.set(\.chat, now)
            case .sidebar(let now): frame.set(\.sidebar, now)
            case .tools(let now): frame.set(\.tools, now)
            case .menu(let now): frame.set(\.menu, now)
            case .codeSize(let now): frame.set(\.codeSize, now)
            case .device(let now): frame.set(\.device, now)
            case .usage(let now): frame.set(\.usage, now)
            case .usageAt(let now): frame.set(\.usageAt, now)
            case .picker(let now): frame.set(\.picker, now)
            case .waiting(let now): frame.set(\.waiting, now)
            case .notMade(let now): frame.set(\.notMade, now)
            case .notices(let now): frame.set(\.notices, now)
            }
        }
        shared.apply(changes.shared)
    }

    /// The chat in the middle of the window.
    public var chat: ChatMirror? {
        frame.chat.flatMap { shared.chats[$0] }
    }
}
