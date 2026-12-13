import AmuxCore
import AmuxValues

extension Profile {
    /// Pairs with `desk`, another profile of the same installation, by the
    /// link its code holds: the desk shows a code, and this profile takes it
    /// up and says yes. Nil when the two did not pair.
    public func pairByLink(with desk: Profile) async -> HostId? {
        let (links, shown) = AsyncStream<String>.makeStream()
        let showing = Task {
            for await progress in desk.showCode(introduce: false) {
                if case .open(let link, _) = progress { shown.yield(link) }
            }
            shown.finish()
        }
        defer { showing.cancel() }
        guard let link = await links.first(where: { _ in true }) else { return nil }
        for await progress in pair(.link(link)) {
            switch progress {
            case .connecting: continue
            case .compare(let token, _, _, _):
                Task { _ = await runtime.answerAsk(profile: id, token: token, .pair(introduce: false)) }
            case .paired(let device): return HostId(bytes: device.hostId)
            case .ended: return nil
            }
        }
        return nil
    }
}
