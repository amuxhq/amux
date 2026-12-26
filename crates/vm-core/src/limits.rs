use std::time::Duration;

/// The two things a person decides about sandboxes on their server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// What all awake machines may have between them.
    pub memory_mib: u64,
    /// What they may have on the disk.
    pub disk_bytes: u64,
    /// What of the filesystem the machines are kept on is not theirs, and
    /// stays free.
    pub leave_free: u64,
}

impl Limits {
    /// What must be free with `awake_mib` awake: room to save all of them,
    /// and one `part`th of the disk for them to go on writing to.
    fn needs(self, awake_mib: u64, part: u64) -> u64 {
        self.leave_free + self.disk_bytes / part + awake_mib * MIB
    }
}

/// A sleeping machine's memory file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asleep {
    pub since: Duration,
    /// What deleting the file gives back.
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    Go,
    /// These fit once the memory files at these places in the list are
    /// gone. Their machines start from their disks.
    Drop(Vec<usize>),
    Wait(Full),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Full {
    Memory,
    /// Within the person's limit, but something else on the server uses the
    /// memory now.
    Server,
    Disk,
}

/// How long a machine sleeps before its programs are worth less than room
/// for another.
pub const OLD_ENOUGH_TO_DROP: Duration = Duration::from_secs(24 * 60 * 60);

/// What the server keeps for itself while machines run.
const SPARE_MIB: u64 = 512;
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// Whether a machine of `size_mib` may start beside machines that have
/// `awake_mib` between them.
///
/// Memory is counted at each machine's full size, touched or not, so that
/// builds in all of them at once still fit, both in the person's limit and
/// in `server_mib`: what all machines could have between them beside
/// everything else that runs there now. Past that the kernel kills whatever
/// is largest. Room is kept on the disk for
/// the memory of every awake machine, so that each can always be saved.
pub fn admit(
    limits: Limits,
    awake_mib: u64,
    server_mib: u64,
    asleep: &[Asleep],
    free: u64,
    size_mib: u64,
) -> Admission {
    let mib = awake_mib + size_mib;
    if mib > limits.memory_mib {
        return Admission::Wait(Full::Memory);
    }
    if mib + SPARE_MIB > server_mib {
        return Admission::Wait(Full::Server);
    }
    let mut short = limits.needs(mib, 10).saturating_sub(free);
    if short == 0 {
        return Admission::Go;
    }
    let mut oldest: Vec<usize> = (0..asleep.len())
        .filter(|&at| asleep[at].since >= OLD_ENOUGH_TO_DROP)
        .collect();
    oldest.sort_by_key(|&at| std::cmp::Reverse(asleep[at].since));
    let mut drop = Vec::new();
    for at in oldest {
        drop.push(at);
        short = short.saturating_sub(asleep[at].bytes);
        if short == 0 {
            return Admission::Drop(drop);
        }
    }
    Admission::Wait(Full::Disk)
}

/// Whether every awake machine must sleep now, while there is still room to
/// save them. Past this the disk would fail under all of them, whichever one
/// filled it, and databases don't survive that.
pub fn is_running_out(limits: Limits, awake_mib: u64, free: u64) -> bool {
    free < limits.needs(awake_mib, 20)
}

/// What to offer someone turning this on: three quarters of the memory that
/// is free, and half the free disk, from 50 GB to 500 GB, with 20 GB left.
/// Memory in MiB, disk in bytes.
pub fn suggest(free_memory_mib: u64, free_disk: u64) -> (u64, u64) {
    let disk = (free_disk / 2)
        .clamp(50 * GIB, 500 * GIB)
        .min(free_disk.saturating_sub(20 * GIB));
    (free_memory_mib / 4 * 3, disk)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        memory_mib: 24 * 1024,
        disk_bytes: 100 * GIB,
        leave_free: 10 * GIB,
    };
    const PLENTY: u64 = 1024 * 1024;
    const DAY: Duration = OLD_ENOUGH_TO_DROP;

    fn asleep(days: u32, gib: u64) -> Asleep {
        Asleep {
            since: DAY * days,
            bytes: gib * GIB,
        }
    }

    #[test]
    fn a_machine_that_would_pass_the_memory_limit_waits() {
        let at = |awake| admit(LIMITS, awake, PLENTY, &[], 500 * GIB, 8192);
        assert_eq!(at(16 * 1024), Admission::Go);
        assert_eq!(at(16 * 1024 + 1), Admission::Wait(Full::Memory));
    }

    /// The limit would let it in, and other programs have taken the memory.
    #[test]
    fn a_machine_waits_for_memory_the_server_uses_itself() {
        let at = |server| admit(LIMITS, 8192, server, &[], 500 * GIB, 8192);
        assert_eq!(at(16 * 1024 + 512), Admission::Go);
        assert_eq!(at(16 * 1024 + 511), Admission::Wait(Full::Server));
    }

    /// Two awake at 8 GB may each have to be saved, so both sizes are kept
    /// free as well as what the person asked to leave.
    #[test]
    fn room_is_kept_to_save_every_awake_machine() {
        let at = |free| admit(LIMITS, 8192, PLENTY, &[], free, 8192);
        assert_eq!(at(36 * GIB), Admission::Go);
        assert_eq!(at(36 * GIB - 1), Admission::Wait(Full::Disk));
    }

    /// Started with just enough room, they may write half the spare tenth
    /// before they are put to sleep, and can all be saved then.
    #[test]
    fn a_filling_disk_puts_machines_to_sleep_while_they_can_be_saved() {
        let full = |free| is_running_out(LIMITS, 16 * 1024, free);
        assert!(!full(36 * GIB));
        assert!(!full(31 * GIB));
        assert!(full(31 * GIB - 1));
    }

    #[test]
    fn the_longest_asleep_give_up_their_memory_first_and_recent_ones_never() {
        let files = [asleep(2, 3), asleep(0, 9), asleep(5, 3), asleep(3, 3)];
        let at = |free| admit(LIMITS, 0, PLENTY, &files, free, 8192);
        assert_eq!(at(25 * GIB), Admission::Drop(vec![2]));
        assert_eq!(at(23 * GIB), Admission::Drop(vec![2, 3]));
        assert_eq!(at(18 * GIB), Admission::Wait(Full::Disk));
    }

    #[test]
    fn a_small_disk_keeps_20_gb() {
        assert_eq!(suggest(64_000, 1000 * GIB), (48_000, 500 * GIB));
        assert_eq!(suggest(8000, 60 * GIB).1, 40 * GIB);
        assert_eq!(suggest(8000, 10 * GIB).1, 0);
    }
}
