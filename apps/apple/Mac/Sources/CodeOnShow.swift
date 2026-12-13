import AmuxCore
import AmuxMacScreens
import AmuxValues
import Observation

/// A pairing code on show, for as long as somebody looks at it.
///
/// The daemon makes the code and pairs whoever scans it. The code ends with
/// the call that asked for it, so putting it away, closing the profile and
/// quitting the app all end it alike.
@MainActor
@Observable
final class CodeOnShow {
    private(set) var code: ShownCode?
    @ObservationIgnored private var showing: Task<Void, Never>?

    /// Shows a code of the profile's; `paired` hears of the device that
    /// used it, and the code is gone by then.
    func show(_ profile: Profile, paired: @escaping @MainActor (PairingDevice) -> Void) {
        hide()
        code = .getting
        showing = Task { [weak self] in
            for await progress in profile.showCode() {
                guard let self, !Task.isCancelled else { return }
                switch progress {
                case .open(let link):
                    self.code = .open(link: link)
                case .joining(let device):
                    if let link = self.code?.link { self.code = .joining(link: link, device) }
                case .paired(let device):
                    self.hide()
                    paired(device)
                    return
                }
            }
            if !Task.isCancelled { self?.code = .failed }
        }
    }

    func hide() {
        showing?.cancel()
        showing = nil
        code = nil
    }
}
