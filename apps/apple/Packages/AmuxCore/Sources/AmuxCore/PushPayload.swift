import AmuxPush
import AmuxValues
import Foundation

/// What a notification names: the agent, the host it runs on, and for a
/// command that finished in a terminal of its workspace, the terminal.
///
/// A push arrives sealed, addressed to the profile it is for:
///
///     {"aps": {"content-available": 1, "alert": {…}},
///      "amux": {"to": "<host id>", "sealed": "<base64>"}}
///
/// The notification extension opens it and leaves the ids in its place,
/// under the same key, which is what a tap and the clearing of answered
/// notifications read:
///
///     {"amux": {"host": "<uuid>", "agent": "<uuid>"}}
///
/// A background wake gets the raw payload, the extension's work being on a
/// copy, so the app opens that itself.
public enum PushPayload {
    /// What a notification is about.
    public struct Subject: Equatable, Sendable {
        public let agent: AgentKey
        /// The terminal whose command finished; nil for the agent's own word.
        public let terminal: String?
    }

    /// What a payload names. `keys` opens a payload still sealed, and
    /// without them, or with none that fits, a sealed payload names nobody.
    public static func subject(
        _ payload: [AnyHashable: Any], keys: (any PushKeys)? = nil
    ) -> Subject? {
        if let amux = payload["amux"] as? [String: Any],
           let named = key(host: amux["host"] as? String, agent: amux["agent"] as? String) {
            return Subject(agent: named, terminal: amux["terminal"] as? String)
        }
        guard let keys, let opened = SealedPush.open(payload, keys: keys),
              let named = key(host: opened.host, agent: opened.agent)
        else { return nil }
        if case .terminalFinished(let terminal, _, _, _) = opened.notice {
            return Subject(agent: named, terminal: terminal)
        }
        return Subject(agent: named, terminal: nil)
    }

    /// The agent a payload names.
    public static func agent(_ payload: [AnyHashable: Any], keys: (any PushKeys)? = nil) -> AgentKey? {
        subject(payload, keys: keys)?.agent
    }

    private static func key(host: String?, agent: String?) -> AgentKey? {
        guard let host = host.flatMap(HostId.init),
              let agent = agent.flatMap(UUID.init(uuidString:)) else { return nil }
        return AgentKey(host: host, agent: agent)
    }

    /// Which of the notifications on show, each its identifier and payload,
    /// are for one of `settled`: agents that no longer need you, whose
    /// notifications would open onto a chat that has moved on. One about a
    /// terminal's command stays: it was never about the agent needing you.
    public static func stale(
        _ delivered: [(id: String, payload: [AnyHashable: Any])], settled: Set<AgentKey>
    ) -> [String] {
        delivered.compactMap { notification in
            subject(notification.payload).flatMap {
                $0.terminal == nil && settled.contains($0.agent) ? notification.id : nil
            }
        }
    }
}
