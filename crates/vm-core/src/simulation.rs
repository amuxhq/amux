//! Many machines on one computer, over hours: they idle, build and link, some
//! as fast as a computer can, while the disk is slow and the person's own
//! programs come and go. Everything random comes from a seed, and the worst
//! that can be is looked for in many of them.

use super::*;

const GB: u64 = 1024;
/// How many looks there are in a second at most.
const LOOKS: u64 = 10;

struct Random(u64);

impl Random {
    fn next(&mut self, below: u64) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) % below
    }

    /// Whether something happens now that does about every so many seconds.
    fn is_time(&mut self, every: u64) -> bool {
        self.next(every * LOOKS) == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    Asleep,
    /// Stopped by a step, and to go on.
    Paused,
    /// Somebody waits for it.
    Wanted,
    Awake,
    /// Its memory is being written out.
    Saving {
        left: u64,
        paused: bool,
    },
}

#[derive(Clone, Debug)]
struct One {
    is: Is,
    /// When that began, and when it last changed because of a step.
    since: u64,
    forced: Option<u64>,
    size: u64,
    /// What its programs have, and what it only caches.
    has: u64,
    caches: u64,
    /// What they are on their way to, and how much of that a second.
    to: u64,
    speed: u64,
    works_until: u64,
    /// What was left of that as it was stopped.
    works_for: u64,
    before: u64,
    slept_with: Option<u64>,
    /// Its memory file, which stays until the next takes its place.
    file: u64,
    trimmed: Option<u64>,
    asked: Option<u64>,
    is_watched: bool,
}

struct Computer {
    random: Random,
    now: u64,
    all: Vec<One>,
    room: Room,
    memory: u64,
    /// What the person's own programs have, and are on their way to.
    own: u64,
    own_to: u64,
    /// How much its disk writes in a second, and what is on it beside memory.
    writes: u64,
    files: u64,
    /// Only one of them works at a time, and it is the only thing that does.
    one_works: bool,
    is_over: bool,
    pauses: usize,
    fills: usize,
    most_awake: usize,
}

fn secs(looks: u64) -> Duration {
    Duration::from_millis(looks * 1000 / LOOKS)
}

impl One {
    fn held(&self) -> u64 {
        self.has + self.caches
    }

    fn is_here(&self) -> bool {
        matches!(self.is, Is::Awake | Is::Saving { .. })
    }

    fn becomes(&mut self, is: Is, now: u64) {
        (self.is, self.since) = (is, now);
    }

    /// Changed by nobody's wish but a step's, and not again within a minute.
    fn is_forced(&mut self, is: Is, now: u64) {
        let before = self.forced.replace(now);
        assert!(
            before.is_none_or(|before| now - before >= 60 * LOOKS),
            "twice in a minute: {self:?}"
        );
        self.becomes(is, now);
    }
}

impl Computer {
    fn new(seed: u64, one_works: bool) -> Self {
        let mut random = Random((seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let memory = [16, 32, 64][random.next(3) as usize] * GB;
        let limit = [memory * 3 / 8, memory / 2, memory * 3 / 4][random.next(3) as usize];
        let size = if memory == 16 * GB { 4 * GB } else { 8 * GB };
        let of = |random: &mut Random| One {
            is: Is::Asleep,
            since: 0,
            forced: None,
            size: match random.next(4) {
                0 => 2 * GB,
                _ => size,
            },
            has: 0,
            caches: 0,
            to: 0,
            speed: 0,
            works_until: 0,
            works_for: 0,
            before: 0,
            slept_with: None,
            file: 0,
            trimmed: None,
            asked: None,
            is_watched: false,
        };
        Computer {
            now: 0,
            all: (0..30).map(|_| of(&mut random)).collect(),
            room: Room {
                memory_mib: limit,
                computer_mib: 0,
                pressure: Pressure::None,
                disk_bytes: [60, 100, 200][random.next(3) as usize] * GIB,
                held_bytes: 0,
                free_bytes: 500 * GIB,
            },
            memory,
            own: 2 * GB,
            own_to: 2 * GB,
            writes: [200, 500, 2000][random.next(3) as usize],
            files: 0,
            random,
            one_works,
            is_over: false,
            pauses: 0,
            fills: 0,
            most_awake: 0,
        }
    }

    fn held(&self) -> u64 {
        self.all.iter().map(One::held).sum()
    }

    fn seen(&self, one: &One) -> Awake {
        let ago = |at: Option<u64>| at.map(|at| secs(self.now - at));
        Awake {
            size_mib: one.size,
            held_mib: one.held(),
            grows_mib: one.held().saturating_sub(one.before) * LOOKS,
            slept_with_mib: one.slept_with,
            since: secs(self.now - one.since),
            trimmed: ago(one.trimmed),
            asked: ago(one.asked),
            is_watched: one.is_watched,
            just_went_on: one.forced.is_some_and(|at| self.now - at < 60 * LOOKS),
            is_leaving: one.is != Is::Awake,
        }
    }

    /// Those that have memory, and where each is among all.
    fn awake(&self) -> (Vec<Awake>, Vec<usize>) {
        let here = (0..self.all.len()).filter(|&at| self.all[at].is_here());
        here.map(|at| (self.seen(&self.all[at]), at)).unzip()
    }

    fn starts(&self, at: usize) -> Awake {
        Awake {
            is_watched: self.all[at].is_watched,
            ..Awake::starting(self.all[at].size, self.all[at].slept_with)
        }
    }

    /// The memory files of those that sleep, but for one, and where each is.
    fn asleep(&self, but: Option<usize>) -> (Vec<Asleep>, Vec<usize>) {
        let sleeps = |at: &usize| {
            let one = &self.all[*at];
            Some(*at) != but && one.file > 0 && !one.is_here()
        };
        let file = |at: usize| Asleep {
            since: secs(self.now - self.all[at].since),
            bytes: self.all[at].file * MIB,
            is_paused: self.all[at].is == Is::Paused,
        };
        let sleep = (0..self.all.len()).filter(sleeps);
        sleep.map(|at| (file(at), at)).unzip()
    }

    fn may_start(&mut self, at: usize, turn: bool) -> bool {
        let one = self.starts(at);
        let (files, places) = self.asleep(Some(at));
        match admit(&self.room, &self.awake().0, &one, &files, turn) {
            Admission::Go => true,
            Admission::Drop(which) => {
                self.drop_files(which.iter().map(|&at| places[at]));
                true
            }
            Admission::Wait(_) => false,
        }
    }

    fn drop_files(&mut self, which: impl Iterator<Item = usize>) {
        for at in which {
            assert_ne!(self.all[at].is, Is::Paused);
            self.room.held_bytes -= self.all[at].file * MIB;
            self.all[at].file = 0;
        }
    }

    /// The programs in the machines, the person, and the person's own.
    fn lives(&mut self) {
        let now = self.now;
        let is_free = !self
            .all
            .iter()
            .any(|one| now < one.works_until + 150 * LOOKS);
        let mut may_work = !self.is_over && (!self.one_works || is_free);
        let mut saves = self.writes / LOOKS;
        // Past the limit Linux has whoever takes more wait, for up to two
        // seconds each time.
        let slowed = if self.over() > 0 { 10 } else { u64::MAX };
        for one in &mut self.all {
            let random = &mut self.random;
            one.before = one.held();
            match one.is {
                Is::Awake => {
                    if one.has < one.to {
                        // What it only caches makes room first.
                        one.has = (one.has + one.speed.min(slowed) / LOOKS).min(one.to);
                        one.caches = one.caches.min(one.size - one.has);
                    } else if now < one.works_until && one.has + one.caches < one.size {
                        one.caches += random.next(20.min(slowed / LOOKS));
                        one.caches = one.caches.min(one.size - one.has);
                    }
                    if now < one.works_until {
                        self.files += random.next(10);
                    }
                    if now >= one.works_until && one.has > 700 {
                        // It is over, and what it had comes back.
                        (one.to, one.has) = (0, 500 + random.next(200));
                    }
                    if now >= one.works_until && may_work && random.is_time(60) {
                        may_work = !self.one_works;
                        let (most, speed) = match random.next(3) {
                            0 => (one.size, 3 * GB),
                            1 => (one.size * 3 / 4, 500),
                            _ => (one.size / 2, 100),
                        };
                        one.to = most.saturating_sub(random.next(GB)).max(one.has);
                        one.speed = speed;
                        one.works_until = now + (60 + random.next(600)) * LOOKS;
                    }
                    let idle = now.saturating_sub(one.works_until.max(one.since));
                    if idle > 15 * 60 * LOOKS && !one.is_watched {
                        one.is = Is::Saving {
                            left: one.held(),
                            paused: false,
                        };
                    }
                }
                Is::Saving { left, paused } => {
                    let written = saves.min(left);
                    saves -= written;
                    let left = left - written;
                    one.is = Is::Saving { left, paused };
                    if left == 0 {
                        one.slept_with = Some(one.held());
                        one.file = one.held();
                        one.works_for = one.works_until.saturating_sub(now);
                        (one.works_until, one.has, one.caches) = (0, 0, 0);
                        one.becomes(if paused { Is::Paused } else { Is::Asleep }, now);
                    }
                }
                Is::Asleep if !self.is_over && random.is_time(600) => {
                    one.becomes(Is::Wanted, now);
                }
                _ => {}
            }
        }
        // Their person deletes what they no longer need, now and then.
        if self.random.is_time(1200) || self.is_over {
            self.files /= 4;
        }
        let kept: u64 = self.all.iter().map(|one| one.file).sum();
        self.room.held_bytes = (self.files + kept) * MIB;
        // They look at one chat at a time, and at another after a while.
        if self.random.is_time(120) {
            let at = self.random.next(self.all.len() as u64) as usize;
            self.all.iter_mut().for_each(|one| one.is_watched = false);
            self.all[at].is_watched = !self.is_over;
        }
        if !self.one_works && self.random.is_time(300) {
            self.own_to = GB + self.random.next(self.memory / 2);
        }
        self.own = match self.own.cmp(&self.own_to) {
            std::cmp::Ordering::Less => (self.own + 50).min(self.own_to),
            _ => self.own_to,
        };
        self.room.computer_mib = self.memory.saturating_sub(self.own);
    }

    fn goes_on(&mut self, at: usize) {
        let one = &mut self.all[at];
        if one.is == Is::Paused {
            // It wakes with nothing, and takes again what it had.
            one.to = one.slept_with.unwrap_or(0);
            one.speed = one.speed.max(500);
            one.works_until = self.now + one.works_for;
            one.is_forced(Is::Awake, self.now);
        } else {
            one.to = 700;
            one.speed = 2 * GB;
            one.works_until = self.now + 10 * LOOKS;
            one.becomes(Is::Awake, self.now);
        }
        (one.trimmed, one.asked) = (None, None);
    }

    fn start_those_that_fit(&mut self) {
        let paused: Vec<_> = (0..self.all.len())
            .filter(|&at| self.all[at].is == Is::Paused)
            .collect();
        let waits = paused.iter().map(|&at| Paused {
            since: secs(self.now - self.all[at].since),
            one: self.starts(at),
        });
        let waits: Vec<_> = waits.collect();
        if let Some(next) = next_to_go_on(&waits)
            && self.may_start(paused[next], true)
        {
            self.goes_on(paused[next]);
        }
        for at in 0..self.all.len() {
            if self.all[at].is == Is::Wanted && self.may_start(at, self.all[at].is_watched) {
                self.goes_on(at);
            }
        }
    }

    fn step(&mut self) {
        let is_second = self.now.is_multiple_of(LOOKS);
        let (awake, places) = self.awake();
        if is_second {
            let (files, whose) = self.asleep(None);
            match disk_relief(&self.room, &awake, &files) {
                Some(DiskRelief::Drop(which)) => {
                    self.drop_files(which.iter().map(|&at| whose[at]));
                }
                Some(DiskRelief::AllSleep) => {
                    self.fills += 1;
                    for one in self.all.iter_mut().filter(|one| one.is == Is::Awake) {
                        let left = one.held();
                        one.becomes(
                            Is::Saving {
                                left,
                                paused: false,
                            },
                            self.now,
                        );
                    }
                    return;
                }
                None => {}
            }
        }
        if !is_second && !is_tight(&self.room, &awake) {
            return;
        }
        let waits = |one: &One| matches!(one.is, Is::Wanted | Is::Paused);
        let waiting = (0..self.all.len()).find(|&at| waits(&self.all[at]));
        let next = waiting.map_or(Awake::starting(8 * GB, None), |at| self.starts(at));
        let now = self.now;
        match relief(&self.room, &awake, &next, waiting.is_some()) {
            Some(Relief::Pause(at)) => {
                let staying = awake.iter().filter(|one| !one.is_leaving).count();
                assert!(staying > 1, "the last one was stopped");
                let one = &mut self.all[places[at]];
                assert!(!one.is_watched, "somebody looks at it");
                self.pauses += 1;
                let one = &mut self.all[places[at]];
                let left = one.held();
                one.is_forced(Is::Saving { left, paused: true }, now);
            }
            Some(Relief::Trim(at)) if is_second => {
                let one = &mut self.all[places[at]];
                one.trimmed = Some(now);
                one.caches = one.caches.min(500);
            }
            Some(Relief::AskToSleep(at)) if is_second => {
                let one = &mut self.all[places[at]];
                one.asked = Some(now);
                if now >= one.works_until {
                    let left = one.held();
                    one.is_forced(
                        Is::Saving {
                            left,
                            paused: false,
                        },
                        now,
                    );
                }
            }
            _ => {}
        }
    }

    fn look(&mut self) {
        self.now += 1;
        self.lives();
        self.step();
        if self.now.is_multiple_of(LOOKS) {
            self.start_those_that_fit();
        }
        let awake = self.awake().0;
        self.most_awake = self.most_awake.max(awake.len());
        // Whatever happens, all of it can be written out.
        let needs = self.held() * MIB + self.room.held_bytes;
        assert!(
            needs <= self.room.disk_bytes,
            "{} of {:?}",
            self.held(),
            self.room
        );
    }

    /// How much more machines have than they may.
    fn over(&self) -> u64 {
        self.held().saturating_sub(self.room.memory_mib)
    }

    fn for_an_hour(&mut self, mut each: impl FnMut(&Self)) {
        for _ in 0..3600 * LOOKS {
            self.look();
            each(self);
        }
    }
}

/// Whichever of them works, the others are never in its way and it never is
/// in theirs, however fast it is.
#[test]
fn no_limit_is_reached_while_one_grows_at_a_time() {
    for seed in 0..8 {
        let mut computer = Computer::new(seed, true);
        computer.for_an_hour(|at| assert_eq!(at.over(), 0, "seed {seed} at {}", at.now));
        assert_eq!(computer.pauses, 0, "seed {seed}");
    }
}

/// Several at once may pass it for a moment. Linux slows them from there, and
/// ends one only when they are a whole GB further.
#[test]
fn many_that_grow_at_once_are_held_back_and_all_go_on() {
    let (mut pauses, mut most, mut fills) = (0, 0, 0);
    for seed in 0..8 {
        let mut computer = Computer::new(seed, false);
        computer.for_an_hour(|at| assert!(at.over() < GB, "seed {seed} at {}", at.now));
        // Nobody asks for more, and what is under way comes to its end.
        computer.is_over = true;
        computer.own_to = GB;
        (0..2).for_each(|_| computer.for_an_hour(|_| {}));
        let left = |one: &&One| matches!(one.is, Is::Paused | Is::Wanted);
        assert_eq!(
            computer.all.iter().find(left).map(|one| one.is),
            None,
            "seed {seed}"
        );
        pauses += computer.pauses;
        fills += computer.fills;
        most = most.max(computer.most_awake);
    }
    // Else none of it was tried.
    assert!(pauses > 10, "{pauses} were stopped");
    assert!(fills > 0, "the disk was never full");
    assert!(most > 12, "{most} at most were awake at once");
}
