import AmuxCore
import AmuxMacScreens
import AmuxValues
import Observation

/// The machines SSH reaches, and the one being added.
///
/// The daemon connects, installs and pairs. Adding a machine lasts as long
/// as the call that asked for it, so stopping it, closing the profile and
/// quitting the app all stop it after the step under way, which is safe to
/// do again.
@MainActor
@Observable
final class MachinesOverSsh {
    private(set) var content = SshContent()
    @ObservationIgnored private var adding: Task<Void, Never>?

    /// Reads which machines there are. One that cannot be read leaves the
    /// list as it was: a machine can still be named.
    func look(_ profile: Profile) {
        Task {
            guard let listed = await profile.sshMachines() else { return }
            content.machines = listed.machines
            content.others = listed.others
        }
    }

    /// Adds a machine of the profile's; `added` hears of it once it is
    /// paired.
    func add(_ machine: AddMachine, to profile: Profile, added: @escaping @MainActor (AddedMachine) -> Void) {
        adding?.cancel()
        content.adding = MachineAdding(machine: machine)
        adding = Task { [weak self] in
            for await progress in profile.addOverSsh(machine) {
                guard let self, !Task.isCancelled else { return }
                guard let done = progress.added else {
                    self.content.adding?.progress = progress
                    continue
                }
                self.content.adding = nil
                self.content.added = done
                self.look(profile)
                added(done)
            }
        }
    }

    /// Stops after the step under way, or puts away why it stopped.
    func stop() {
        adding?.cancel()
        adding = nil
        content.adding = nil
    }
}
