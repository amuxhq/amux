use std::time::Duration;

/// The two things a person decides about sandboxes on their server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// What all awake machines may have between them.
    pub memory_mib: u64,
    /// What stays free on the filesystem the machines are kept on.
    pub leave_free: u64,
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
    Disk,
}

/// How long a machine sleeps before its programs are worth less than room
/// for another.
pub const OLD_ENOUGH_TO_DROP: Duration = Duration::from_secs(24 * 60 * 60);

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// Whether a machine of `size_mib` may start beside machines that have
/// `awake_mib` between them.
///
/// Memory is counted at each machine's full size, touched or not, so that
/// builds in all of them at once still fit. Room is kept on the disk for
/// the memory of every awake machine, so that each can always be saved.
pub fn admit(
    limits: Limits,
    awake_mib: u64,
    asleep: &[Asleep],
    free: u64,
    size_mib: u64,
) -> Admission {
    let mib = awake_mib + size_mib;
    if mib > limits.memory_mib {
        return Admission::Wait(Full::Memory);
    }
    let mut short = (limits.leave_free + mib * MIB).saturating_sub(free);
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
        leave_free: 20 * GIB,
    };
    const DAY: Duration = OLD_ENOUGH_TO_DROP;

    fn asleep(days: u32, gib: u64) -> Asleep {
        Asleep {
            since: DAY * days,
            bytes: gib * GIB,
        }
    }

    #[test]
    fn a_machine_that_would_pass_the_memory_limit_waits() {
        let at = |awake| admit(LIMITS, awake, &[], 500 * GIB, 8192);
        assert_eq!(at(16 * 1024), Admission::Go);
        assert_eq!(at(16 * 1024 + 1), Admission::Wait(Full::Memory));
    }

    /// Two awake at 8 GB may each have to be saved, so both sizes are kept
    /// free as well as what the person asked to leave.
    #[test]
    fn room_is_kept_to_save_every_awake_machine() {
        let at = |free| admit(LIMITS, 8192, &[], free, 8192);
        assert_eq!(at(36 * GIB), Admission::Go);
        assert_eq!(at(36 * GIB - 1), Admission::Wait(Full::Disk));
    }

    #[test]
    fn the_longest_asleep_give_up_their_memory_first_and_recent_ones_never() {
        let files = [asleep(2, 3), asleep(0, 9), asleep(5, 3), asleep(3, 3)];
        let at = |free| admit(LIMITS, 0, &files, free, 8192);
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
