use std::time::Duration;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// What there is for sandboxes: what their person allows them between them,
/// and what the computer has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    /// What all awake machines may have.
    pub memory_mib: u64,
    /// What they could have beside everything else that runs there now: what
    /// is free, and what they hold.
    pub computer_mib: u64,
    pub pressure: Pressure,
    /// What they may have on the disk, asleep or not.
    pub disk_bytes: u64,
    /// What they have on it. A block that two files share counts once.
    pub held_bytes: u64,
    /// What is free on it.
    pub free_bytes: u64,
}

/// What a computer's own system says of its memory. A Mac does. Linux says it
/// by what is free, and holds machines to their limit itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pressure {
    #[default]
    None,
    Warning,
    Critical,
}

/// A machine that has memory now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Awake {
    pub size_mib: u64,
    /// What it has of the computer's memory.
    pub held_mib: u64,
    /// How much more that becomes in a second.
    pub grows_mib: u64,
    /// What it had as it last fell asleep.
    pub slept_with_mib: Option<u64>,
    pub since: Duration,
    /// How long ago it last gave back what it only cached, and was asked to
    /// sleep.
    pub trimmed: Option<Duration>,
    pub asked: Option<Duration>,
    /// It was stopped to make room, and only just went on.
    pub just_went_on: bool,
    /// A chat in it is open in front of its person. It may sleep all the same
    /// once nothing goes on in it: that is quick to undo, and loses nothing.
    pub is_watched: bool,
    /// It is on its way to sleep, and gives all of it back.
    pub is_leaving: bool,
}

impl Awake {
    /// One that is about to start.
    pub fn starting(size_mib: u64, slept_with_mib: Option<u64>) -> Self {
        Awake {
            size_mib,
            held_mib: 0,
            grows_mib: 0,
            slept_with_mib,
            since: Duration::ZERO,
            trimmed: None,
            asked: None,
            just_went_on: false,
            is_watched: false,
            is_leaving: false,
        }
    }

    /// What it is taken to have. One that only just started has yet to touch
    /// what it is about to need.
    fn counted(&self) -> u64 {
        let held = if self.since < SETTLES {
            self.held_mib
                .max(self.slept_with_mib.unwrap_or(STARTS_WITH_MIB))
        } else {
            self.held_mib
        };
        held.min(self.size_mib)
    }

    fn can_grow(&self) -> u64 {
        self.size_mib - self.counted()
    }

    /// What it is about to take, if it goes on growing.
    fn may_take(&self) -> u64 {
        let to = if self.since < SETTLES {
            self.counted()
        } else {
            self.size_mib
        };
        to.saturating_sub(self.held_mib)
    }
}

/// What these have, with whichever could still grow most at its full size.
pub fn could_take<'a>(awake: impl IntoIterator<Item = &'a Awake>) -> u64 {
    let (mut all, mut most) = (0, 0);
    for one in awake {
        all += one.counted();
        most = most.max(one.can_grow());
    }
    all + most
}

/// A sleeping machine's memory file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asleep {
    pub since: Duration,
    /// What deleting the file gives back.
    pub bytes: u64,
    /// It was stopped to make room, and is to go on where it was.
    pub is_paused: bool,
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
    /// Within the person's limit, but something else on the computer uses the
    /// memory now.
    ComputersMemory,
    Disk,
    /// Within the person's limit too: the computer itself is short.
    ComputersDisk,
}

/// How long a machine sleeps before what ran in it is worth less than room
/// for another.
const OLD_ENOUGH_TO_DROP: Duration = Duration::from_secs(60 * 60);

/// How long a machine is taken to need what machines do need, and how long
/// each step is given before it is taken again.
const SETTLES: Duration = Duration::from_secs(60);
/// What one that never slept has once its programs run.
const STARTS_WITH_MIB: u64 = 2048;
/// What a computer keeps for itself of its memory while machines run, and of
/// its disk whatever the person allows.
const SPARE_MIB: u64 = 512;
const SPARE_BYTES: u64 = 5 * GIB;
/// With less than this left, one that grows is stopped.
const LAST_MIB: u64 = 1024;
/// An idle machine has about this. Less is not worth asking for.
const WORTH_TRIMMING_MIB: u64 = 1024;
/// How much memory a machine can take in a second at most: a linker does.
const FASTEST_MIB: u64 = 3 * 1024;

impl Room {
    /// What machines may have now, and which of the two that comes from.
    fn memory(&self) -> (u64, Full) {
        let computers = self.computer_mib.saturating_sub(SPARE_MIB);
        if computers < self.memory_mib {
            (computers, Full::ComputersMemory)
        } else {
            (self.memory_mib, Full::Memory)
        }
    }

    /// What they may still write, and which of the two that comes from.
    fn disk(&self) -> (u64, Full) {
        let allowed = self.disk_bytes.saturating_sub(self.held_bytes);
        let computers = self.free_bytes.saturating_sub(SPARE_BYTES);
        if computers < allowed {
            (computers, Full::ComputersDisk)
        } else {
            (allowed, Full::Disk)
        }
    }

    /// What must be left on the disk beside `mib` of memory: room to save all
    /// of it, and one `part`th of the disk to go on writing to.
    fn keeps(&self, mib: u64, part: u64) -> u64 {
        mib * MIB + self.disk_bytes / part
    }

    /// How much must be free on the disk before one of `size_mib` starts,
    /// with none awake.
    pub fn wants_free(&self, size_mib: u64) -> u64 {
        self.keeps(size_mib, 10) + SPARE_BYTES
    }
}

/// Whether `one` may start beside those that are `awake`.
///
/// What all of them have now, and the most any single one could still grow,
/// must fit both in what the person allows and in what the computer has. So
/// whichever works hardest can always reach its full size, and those that do
/// little cost what they use. Several that grow at once can pass it: that is
/// what [`relief`] is for. The disk keeps room for the same, so that all of
/// them can always be saved.
///
/// Those that were stopped to make room go before any other that isn't its
/// `turn`.
pub fn admit(
    room: &Room,
    awake: &[Awake],
    one: &Awake,
    asleep: &[Asleep],
    turn: bool,
) -> Admission {
    let mib = could_take(awake.iter().chain([one]));
    let (memory, full) = room.memory();
    let is_behind = !turn && asleep.iter().any(|file| file.is_paused);
    if mib > memory || is_behind {
        return Admission::Wait(full);
    }
    // A mere warning comes long before there is none left: one that waited for
    // its end could wait all day beside what the person themselves has open.
    if room.pressure == Pressure::Critical {
        return Admission::Wait(Full::ComputersMemory);
    }
    let Some((short, full)) = short_of_disk(room, awake, one) else {
        return Admission::Go;
    };
    match drop_oldest(asleep, short) {
        Some(files) => Admission::Drop(files),
        None => Admission::Wait(full),
    }
}

/// How much has to go from the disk before `one` fits beside those `awake`,
/// and whether that is for the computer or for what the person allows.
pub fn short_of_disk(room: &Room, awake: &[Awake], one: &Awake) -> Option<(u64, Full)> {
    let mib = could_take(awake.iter().chain([one]));
    let (disk, full) = room.disk();
    let short = room.keeps(mib, 10).saturating_sub(disk);
    (short > 0).then_some((short, full))
}

/// The memory files of those asleep longest that give back `short` bytes, if
/// old ones do.
fn drop_oldest(asleep: &[Asleep], short: u64) -> Option<Vec<usize>> {
    let is_old = |file: &Asleep| !file.is_paused && file.since >= OLD_ENOUGH_TO_DROP;
    let mut oldest: Vec<usize> = (0..asleep.len())
        .filter(|&at| is_old(&asleep[at]))
        .collect();
    oldest.sort_by_key(|&at| std::cmp::Reverse(asleep[at].since));
    let mut given = 0;
    let mut files = Vec::new();
    for at in oldest {
        files.push(at);
        given += asleep[at].bytes;
        if given >= short {
            return Some(files);
        }
    }
    None
}

/// What to do about the disk with these `awake`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiskRelief {
    /// The memory files at these places go.
    Drop(Vec<usize>),
    /// Every awake machine must sleep now, while there is still room to save
    /// them. Past this the disk would fail under all of them, whichever one
    /// filled it, and databases don't survive that.
    AllSleep,
}

pub fn disk_relief(room: &Room, awake: &[Awake], asleep: &[Asleep]) -> Option<DiskRelief> {
    let short = room
        .keeps(could_take(awake), 20)
        .saturating_sub(room.disk().0);
    if short == 0 || awake.is_empty() {
        return None;
    }
    Some(drop_oldest(asleep, short).map_or(DiskRelief::AllSleep, DiskRelief::Drop))
}

/// How large the file is to be that machines are kept in where the computer's
/// own filesystem can't clone, given what it has now and what is free in it:
/// it takes from the computer only as they fill it. None while there is room
/// for one more of `size_mib`.
pub fn pool(room: &Room, now: u64, free_in_it: u64, awake: &[Awake], size_mib: u64) -> Option<u64> {
    const STEP: u64 = 10 * GIB;
    let one = Awake::starting(size_mib, None);
    let wants = room.keeps(could_take(awake.iter().chain([&one])), 10);
    let short = wants.max(now / 5).saturating_sub(free_in_it);
    let computers = room.free_bytes.saturating_sub(free_in_it + SPARE_BYTES);
    let to = (now + short.min(computers))
        .next_multiple_of(STEP)
        .min(now + computers)
        .min(room.disk_bytes);
    (short > 0 && to > now).then_some(to)
}

/// How large that file starts.
pub fn first_pool(disk_bytes: u64) -> u64 {
    disk_bytes.min(40 * GIB)
}

/// One step for when memory gets tight, for the machine at a place in the
/// list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relief {
    /// It gives back what it only cached.
    Trim(usize),
    /// It sleeps if nothing goes on in it.
    AskToSleep(usize),
    /// It is stopped where it is and saved, and goes on later by itself.
    Pause(usize),
}

/// The step that does least harm, or none while all is well. A pause may be
/// asked for at any time. The others are for once a second: what they give
/// back takes a while to come.
///
/// `one_more` is what the next to start would be, and `waits` whether
/// somebody waits for it.
pub fn relief(room: &Room, awake: &[Awake], one_more: &Awake, waits: bool) -> Option<Relief> {
    if let Some(at) = to_pause(room, awake) {
        return Some(Relief::Pause(at));
    }
    let (memory, _) = room.memory();
    let staying = || awake.iter().filter(|one| !one.is_leaving);
    let trims = || to_trim(awake).map(Relief::Trim);
    let asks = || to_ask(awake).map(Relief::AskToSleep);
    if could_take(staying()) > memory || room.pressure > Pressure::None {
        asks().or_else(trims)
    } else if could_take(staying().chain([one_more])) > memory {
        trims().or_else(|| waits.then(asks).flatten())
    } else {
        None
    }
}

/// Whether to look again at once and not in a second: what is left could be
/// gone by then.
pub fn is_tight(room: &Room, awake: &[Awake]) -> bool {
    let held: u64 = awake.iter().map(|one| one.held_mib).sum();
    held + LAST_MIB + FASTEST_MIB > room.memory().0
}

fn is_long_ago(at: Option<Duration>) -> bool {
    at.is_none_or(|at| at >= SETTLES)
}

/// Which place in the list `most` picks, of those that stay awake and `may`.
fn pick<K: Ord>(
    awake: &[Awake],
    may: impl Fn(&Awake) -> bool,
    most: impl Fn(&Awake) -> K,
) -> Option<usize> {
    (0..awake.len())
        .filter(|&at| !awake[at].is_leaving && may(&awake[at]))
        .max_by_key(|&at| most(&awake[at]))
}

fn to_trim(awake: &[Awake]) -> Option<usize> {
    let may = |one: &Awake| is_long_ago(one.trimmed) && one.held_mib > WORTH_TRIMMING_MIB;
    pick(awake, may, |one| one.held_mib)
}

/// Whoever was not asked for longest, and of those what does least.
fn to_ask(awake: &[Awake]) -> Option<usize> {
    let may = |one: &Awake| one.since >= SETTLES && is_long_ago(one.asked);
    pick(awake, may, |one| {
        let asked = one.asked.unwrap_or(Duration::MAX);
        (asked, std::cmp::Reverse(one.grows_mib), one.since)
    })
}

fn to_pause(room: &Room, awake: &[Awake]) -> Option<usize> {
    let (memory, _) = room.memory();
    let held: u64 = awake.iter().map(|one| one.held_mib).sum();
    let left = memory.saturating_sub(held);
    let is_critical = room.pressure == Pressure::Critical;
    let staying: Vec<&Awake> = awake.iter().filter(|one| !one.is_leaving).collect();
    if (left >= LAST_MIB && !is_critical) || staying.len() < 2 {
        return None;
    }
    let is_waited_for = staying.len() < awake.len();
    // One that grows alone was let in with room for all of it. What leaves
    // gives back enough, unless the others are faster.
    let takes = |one: &&Awake| match one.grows_mib {
        0 => 0,
        grows if is_waited_for => one.may_take().min(grows * 2),
        _ => one.may_take(),
    };
    let is_needed =
        held + staying.iter().map(takes).sum::<u64>() > memory || (is_critical && !is_waited_for);
    let fastest = |one: &Awake| (one.grows_mib, one.held_mib);
    is_needed
        .then(|| pick(awake, |one| !one.is_watched && !one.just_went_on, fastest))
        .flatten()
}

/// A machine that was stopped to make room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paused {
    pub since: Duration,
    /// As it is to start.
    pub one: Awake,
}

/// Which of these goes on first, whether or not there is room for it yet:
/// what its person looks at, and then whoever waited longest. None while each
/// was only just stopped.
pub fn next_to_go_on(paused: &[Paused]) -> Option<usize> {
    (0..paused.len())
        .filter(|&at| paused[at].since >= SETTLES)
        .max_by_key(|&at| (paused[at].one.is_watched, paused[at].since))
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "simulation.rs"]
mod simulation;
