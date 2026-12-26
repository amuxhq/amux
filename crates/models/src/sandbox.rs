//! One sandbox's life: made, told what it is, put to sleep, woken, lost and
//! deleted, by two of a person's devices with nobody in charge, on a
//! provider that may do anything short of lying in a listing.
//!
//! What decides is real. Each device holds a `sandbox_core::device::Device`
//! and its own `shared_values::List`, and tidies up by
//! `sandbox_core::chores::loose`; the sandbox holds a
//! `sandbox_core::rest::Rest`, the list it was told, and the record
//! `daemon_core::generation::at_start` reads. Around them, as the daemon
//! does it, is what carries their decisions out: the sandbox's entry in the
//! shared list, the command that tells a machine what it is, the clean mark,
//! links, and copies of the one chat.
//!
//! The provider is an environment, not a rule of amux's, so it is the
//! model's own and freer than any real one: a stop takes any time, and is
//! called off by a start; memory goes at any moment after one, where the
//! provider keeps it for a while only. An answer may be lost, a call never
//! heard, or carried out long after its caller gave up on it. A machine may
//! lose its power, stop at its time limit, vanish, or be put back to the
//! disk it last slept with.
//!
//! Time stands still while the world is explored: a device that waits may
//! act at once, as it does when its person asks again, since any wait can
//! be over before anything else happens. What only a long wait brings on is
//! reached by letting [`LATER`] pass, a bounded number of times.
//!
//! What must come right in the end is judged in every state, by leaving the
//! world alone from there: no more faults, nothing more from the person,
//! everything under way finishing, and the clock moving to each next wait as
//! the code asks. So a wait that never ends or a round without end is found
//! wherever it starts, with no assumption of fairness.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use daemon_core::generation::{LastRun, at_start};
use sandbox_core::chores::{self, Known};
use sandbox_core::device::{Asked, Device, Do, Done, Entry, Ms, Next, Seen};
use sandbox_core::provider::{
    Facts, From, Listing, Machine as Listed, MachineName, MachineRef, Power, ProviderError, Size,
};
use sandbox_core::rest::{Act, Rest, Ways, Work};
use shared_values::List;

use crate::{Machine, Property};

const SANDBOX: [u8; 16] = [7; 16];
/// A sandbox of the same person's that a device neither of these has met
/// started.
const UNMET: [u8; 16] = [9; 16];
const MARK: &str = "ada";
/// The names of the shared list the model uses, one for each kind that
/// matters here.
const ENTRY: &str = "sandbox/7";
/// Set once its chat was deleted, and never changed: apart from the entry,
/// so that a device that has not heard and writes that does not undo it.
const DELETED: &str = "deleted/7";
const STANDING: [&str; 2] = ["standing/0", "standing/1"];
const IDLE: Ms = 2 * 60_000;
/// Longer than any wait a device keeps.
const LATER: Ms = 3 * 60_000;
/// How long a sandbox that was stopped and is still up looks before it is
/// stopped again, a look a second.
const LOOKS: u32 = 130;
/// The time limit a provider stops a machine at.
const LIMIT: Ms = 2 * 60 * 60_000;
/// How many machines are made before linked devices hear each other out: one
/// that has not heard of a deletion makes one again as often as another
/// deletes it.
const MADE: u8 = 3;
/// The most steps the world takes to come to rest when it is left alone.
const MOST_ALONE: usize = 600;
/// The most ends of such ways each thread remembers.
const MOST_REMEMBERED: usize = 1 << 20;

/// The first message, handed over with the sandbox's work.
const TASK: u8 = 1;
/// Set on what the sandbox writes by itself.
const OWN: u8 = 0x80;

/// A mistake put in on purpose, which the checker must find.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Plant {
    /// A device deletes machines of sandboxes it never heard of.
    DeletesUnfamiliar,
    /// The sandbox takes a message once it has begun to sleep.
    AcceptsAtRest,
    /// The sandbox writes while its record says that it ended cleanly.
    WritesWhileMarked,
    /// A sandbox that is woken leaves the record of a clean end as it is.
    KeepsMarkAwake,
    /// It goes to sleep without recording that it ended cleanly.
    SleepsUnmarked,
    /// A deletion is kept in the sandbox's entry alone, which a device that
    /// has not heard of it writes again.
    DeletesInPlace,
    /// A device that has not got the sandbox's work makes its machine too.
    AnybodyMakes,
    /// A name is picked for the machine after it was asked for, not before.
    NamesTooLate,
    /// A lost machine is made again, empty.
    ForgetsItWasThere,
    /// The agent starts whether or not setup has ended.
    StartsBeforeSetUp,
    /// What a device tells the sandbox replaces what others told it.
    TellsOverNewer,
    /// Machines of deleted sandboxes are left for the device that deleted.
    LeavesDeleted,
}

/// The kind of provider the sandbox is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// It stops itself, and its memory goes a while after.
    Forgets,
    /// It has to be stopped from outside, and keeps its memory.
    Keeps,
}

/// The sandbox's life within its bounds: how often each thing may happen,
/// all told.
#[derive(Clone, Debug)]
pub struct SandboxLife {
    pub kind: Kind,
    /// Messages after the first.
    pub messages: u8,
    /// Times a person starts to type and may think better of it.
    pub types: u8,
    /// A person deletes the chat, on either device.
    pub deletes: bool,
    /// A person removes the second device, on the first.
    pub removes: bool,
    /// Times a device goes off, in the middle of whatever it was doing.
    pub offs: u8,
    /// Answers lost, and calls never heard or late.
    pub lost: u8,
    /// Times the daemon in the sandbox dies and its machine goes on.
    pub crashes: u8,
    /// Times a running machine loses its power.
    pub cuts: u8,
    /// Times a machine is stopped at its provider's time limit.
    pub limits: u8,
    /// The provider loses the machine.
    pub vanishes: bool,
    /// The provider puts the machine back to the disk it last slept with.
    pub put_backs: u8,
    /// Times a long while passes.
    pub laters: u8,
    pub plant: Option<Plant>,
    pub facts: Facts,
}

/// What is kept of the sandbox in the shared list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Kept {
    asked: Option<Asked>,
    /// Its machine took what it was told once.
    told: bool,
}

impl Kept {
    fn read(bytes: &[u8]) -> Kept {
        let (asked, told) = serde_json::from_slice(bytes).expect("an entry reads back");
        Kept { asked, told }
    }

    fn write(&self) -> Vec<u8> {
        serde_json::to_vec(&(&self.asked, self.told)).expect("an entry is written")
    }
}

/// What a machine is told, as it was when the device asked for it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Given {
    /// What the person said of each device.
    values: List,
    /// It was told before, so its disk is to know it.
    told: bool,
    /// With what it is to do first.
    task: bool,
}

/// One call to the provider.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Call {
    what: Do,
    given: Option<Given>,
}

/// A link, and what the sandbox last said over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Link {
    vm: u8,
    resting: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Copied {
    generation: u64,
    chat: Vec<u8>,
}

/// One of the person's devices.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Dev {
    on: bool,
    device: Device,
    list: List,
    flight: Option<Call>,
    typing: bool,
    /// Written here and not taken by the sandbox yet; kept over a restart.
    to_send: Option<u8>,
    /// It started the sandbox, and has not handed over its work yet; kept
    /// over a restart.
    task: bool,
    /// The entry as it was when the person deleted it here.
    deleted: Option<Kept>,
    link: Option<Link>,
    copy: Copied,
}

/// What a machine's drive holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Disk {
    /// It was made this sandbox's.
    known: bool,
    list: List,
    record: Option<Record>,
    chat: Vec<u8>,
    set_up: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Record {
    boot: u8,
    clean: bool,
    counter: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Doing {
    #[default]
    Nothing,
    Settling,
    /// The command that stops the machine is under way, and has or has not
    /// got through.
    Stopping {
        heard: bool,
    },
}

/// The sandbox's daemon: what goes with the machine's memory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Daemon {
    rest: Rest,
    doing: Doing,
    links: [bool; 2],
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Vm {
    id: u8,
    name: MachineName,
    power: Power,
    boot: u8,
    disk: Disk,
    /// How much of the chat a power cut leaves.
    synced: u8,
    /// The disk it last slept with.
    slept: Option<Disk>,
    /// It has not lost its memory since it last came up.
    memory: bool,
    daemon: Option<Daemon>,
    /// Everything is on the drive and nothing writes: what the record of a
    /// clean end is to say.
    settled: bool,
    /// It lost its memory with something perhaps not on the drive.
    cut: bool,
    /// Times it may have lost what it wrote, which tells what it writes
    /// next from what it wrote then.
    lives: u8,
}

/// How often each thing has happened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Counts {
    messages: u8,
    types: u8,
    offs: u8,
    lost: u8,
    crashes: u8,
    cuts: u8,
    limits: u8,
    put_backs: u8,
    laters: u8,
    names: u8,
    made: u8,
}

/// What was seen to happen, for the promises about a step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Witness {
    deleted: bool,
    /// The device it was deleted on.
    deleted_on: Option<usize>,
    removed: bool,
    vanished: bool,
    has_worked: bool,
    // What must not happen.
    deleted_unasked: bool,
    deleted_unmet: bool,
    lost_after_clean_end: bool,
    raised_for_nothing: bool,
    started_early: bool,
    obeyed_removed: bool,
    made_again: bool,
    just: Just,
}

/// What the last step did, for the promises that something can happen. Not
/// kept past it: states that differ in how they were come by are one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Just {
    refused_at_rest: bool,
    woke_forgetful_and_kept: bool,
    raised: bool,
    called_off: bool,
    found_by_name: bool,
    tidied: bool,
    late_came: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct State {
    now: Ms,
    devices: [Dev; 2],
    vms: Vec<Vm>,
    late: Vec<Call>,
    counts: Counts,
    seen: Witness,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// A person writes a message on the device.
    Write(usize),
    Type(usize),
    /// The person stops typing.
    Leave(usize),
    Delete(usize),
    /// The person removes the second device on the first.
    Remove,
    /// A device goes off; a call it was making is carried out later, or
    /// never.
    Off {
        device: usize,
        arrives: bool,
    },
    On(usize),
    /// The device does what is next: something of its own, or a call that is
    /// then on its way.
    Acts(usize),
    /// The device's call is carried out, and answered.
    Answered(usize),
    AnswerLost(usize),
    NeverHeard(usize),
    /// The device gives up on its call, which is carried out later.
    GoesLate(usize),
    LateArrives(usize),
    /// The device takes what is newer in the other's list.
    Hears(usize),
    /// The device looks for machines no sandbox accounts for.
    Tidies(usize),
    Links {
        device: usize,
        vm: u8,
    },
    /// The device finds its link dead.
    LinkEnds(usize),
    /// What the sandbox says of itself reaches the device.
    Says(usize),
    /// The device sends the sandbox its message.
    Sends(usize),
    /// A machine that was starting runs, or one that was stopping is asleep.
    Moves(u8),
    SetUpEnds(u8),
    TurnEnds(u8),
    /// With nothing going on for long enough, the sandbox settles.
    GoesIdle(u8),
    Settled(u8),
    /// The sandbox's command that stops its machine gets through.
    StopHeard(u8),
    StopAnswered(u8),
    /// That command fails, and gets through later or not at all.
    StopFails {
        vm: u8,
        late: bool,
    },
    /// Stopped long ago and still up, the sandbox stops its machine again.
    StopsAgain(u8),
    /// A sleeping machine's memory goes, with what was not on the drive.
    Forgets {
        vm: u8,
        loses: bool,
    },
    Crashes(u8),
    LosesPower {
        vm: u8,
        loses: bool,
    },
    ReachesLimit(u8),
    Vanishes(u8),
    PutBack(u8),
    /// A long while passes.
    Later,
    /// Something writes in a sandbox that has settled: planted.
    Strays(u8),
}

/// Not now: whatever the reason, the same is done about it.
fn busy() -> ProviderError {
    ProviderError::Busy {
        retry_after: None,
        said: String::new(),
    }
}

/// The sandbox's agent has something to answer.
fn at_work(chat: &[u8]) -> bool {
    chat.last().is_some_and(|last| last & OWN == 0)
}

fn deleted(list: &List) -> bool {
    list.get(DELETED).is_some()
        || list
            .entry(ENTRY)
            .is_some_and(|entry| entry.value.is_none())
}

/// The sandbox's entry, unless it was deleted.
fn kept(list: &List) -> Option<Kept> {
    list.get(ENTRY).filter(|_| !deleted(list)).map(Kept::read)
}

fn removed(list: &List, device: usize) -> bool {
    list.get(STANDING[device]).is_some()
}

impl Dev {
    fn new(list: List) -> Dev {
        Dev {
            on: true,
            device: Device::default(),
            list,
            flight: None,
            typing: false,
            to_send: None,
            task: false,
            deleted: None,
            link: None,
            copy: Copied::default(),
        }
    }

    /// The sandbox as this device looks after it, and whether to delete it.
    fn knows(&self) -> Option<(Kept, bool)> {
        match kept(&self.list) {
            Some(kept) => Some((kept, false)),
            None => self.deleted.clone().map(|kept| (kept, true)),
        }
    }

    fn entry(&self) -> Entry {
        match self.knows() {
            Some((kept, deleted)) => Entry {
                asked: kept.asked,
                deleted,
            },
            None => Entry {
                asked: None,
                deleted: true,
            },
        }
    }

    /// Somebody here waits for it or uses it.
    fn wants(&self) -> bool {
        self.typing || self.to_send.is_some()
    }

    /// Before it was told what it is, only the device that has its work can
    /// tell it, so no other wants it.
    fn sees(&self, kept: &Kept, anybody: bool) -> Seen {
        let left_at_work = self.link.is_none()
            && self.device.power() != Some(Power::Running)
            && at_work(&self.copy.chat);
        Seen {
            wanted: match kept.told {
                true => self.wants() || left_at_work,
                false => self.task || anybody && self.wants(),
            },
            linked: self.link.is_some(),
            resting: self.link.is_some_and(|link| link.resting),
            // What it is for, moving a time limit, is left out.
            busy: false,
        }
    }

    fn change(&mut self, by: usize, name: &str, value: Option<Vec<u8>>, now: Ms) {
        let host = [by as u8 + 1; 16];
        let change = self.list.change(name, value, now as i64, host);
        if let Some(entry) = change.expect("the model's values are small") {
            self.list.take(name.to_owned(), entry);
        }
    }

    /// Changes the sandbox's entry, unless it was deleted.
    fn keep(&mut self, by: usize, now: Ms, change: impl FnOnce(&mut Kept)) {
        let Some(mut kept) = kept(&self.list) else {
            return;
        };
        change(&mut kept);
        self.change(by, ENTRY, Some(kept.write()), now);
    }

    fn given(&self, kept: &Kept) -> Given {
        let mut values = List::default();
        for name in STANDING {
            if let Some(entry) = self.list.entry(name) {
                values.take(name.to_owned(), entry.clone());
            }
        }
        Given {
            values,
            told: kept.told,
            task: self.task,
        }
    }
}

impl Vm {
    /// Its programs run.
    fn runs(&self) -> bool {
        matches!(self.power, Power::Running | Power::Stopping)
    }

    fn is(&self, id: &MachineRef) -> bool {
        id.0 == format!("m{}", self.id)
    }

    fn write(&mut self, entry: u8, devices: &mut [Dev; 2]) {
        self.disk.chat.push(entry);
        let links = self.daemon.as_ref().map_or([false; 2], |on| on.links);
        for (device, _) in devices.iter_mut().zip(links).filter(|(_, linked)| *linked) {
            device.copy.chat.push(entry);
        }
    }

    /// Its memory goes, and with `loses` what was not on the drive.
    fn forget(&mut self, loses: bool, seen: &mut Witness) {
        if loses && usize::from(self.synced) < self.disk.chat.len() {
            self.disk.chat.truncate(usize::from(self.synced));
            self.lives += 1;
            seen.lost_after_clean_end |= self.settled;
        }
        self.synced = self.disk.chat.len() as u8;
        self.cut |= !self.settled && self.disk.record.is_some();
        self.memory = false;
        self.daemon = None;
    }

    fn start_daemon(&mut self, seen: &mut Witness) {
        let boot = self.boot.to_string();
        let last = self.disk.record;
        let last_boot = last.map(|last| last.boot.to_string());
        let counter = at_start(
            last.zip(last_boot.as_ref()).map(|(last, boot_id)| LastRun {
                boot_id,
                clean: last.clean,
                counter: last.counter,
            }),
            &boot,
        );
        if let Some(last) = last {
            seen.raised_for_nothing |= counter > last.counter && !self.cut;
            seen.just.raised |= counter > last.counter;
            seen.just.woke_forgetful_and_kept |= last.boot != self.boot && counter == last.counter;
        }
        self.disk.record = Some(Record {
            boot: self.boot,
            clean: false,
            counter,
        });
        self.cut = false;
        self.settled = false;
        self.memory = true;
        self.daemon = Some(Daemon::default());
    }

    fn generation(&self) -> u64 {
        self.disk.record.map_or(0, |record| record.counter)
    }
}

/// What a device did when it was asked what is next.
enum Acted {
    Did,
    Waits(Ms),
    Nothing,
}

/// How the world stands once it was left alone and came to rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct End {
    rests: bool,
    awake: bool,
    asleep: bool,
    gone: bool,
    one: bool,
    same: bool,
    heard: bool,
}

impl End {
    const NEVER: End = End {
        rests: false,
        awake: true,
        asleep: true,
        gone: true,
        one: true,
        same: true,
        heard: true,
    };
}

/// Since when each machine has been up as it is: with its daemon at rest, or
/// not, or with none.
type Waited = BTreeMap<(u8, Option<bool>), Ms>;

impl SandboxLife {
    /// A sandbox on a provider of `kind` that nothing happens to: the bounds
    /// others are made from.
    pub fn quiet(kind: Kind) -> Self {
        let size = Size {
            cpus: 4,
            memory_gb: 8,
        };
        SandboxLife {
            kind,
            messages: 0,
            types: 0,
            deletes: false,
            removes: false,
            offs: 0,
            lost: 0,
            crashes: 0,
            cuts: 0,
            limits: 0,
            vanishes: false,
            put_backs: 0,
            laters: 0,
            plant: None,
            facts: Facts {
                deadline: None,
                sleeps_itself: (kind == Kind::Forgets).then(|| "sleep".into()),
                stays_awake: None,
                idle: Duration::from_millis(IDLE),
                memory: (kind == Kind::Forgets).then_some(Duration::ZERO),
                touch_every: None,
                default_size: size,
                sizes: vec![size],
                resizes: true,
            },
        }
    }

    fn planted(&self, plant: Plant) -> bool {
        self.plant == Some(plant)
    }

    fn ways(&self) -> Ways {
        Ways {
            idle: self.facts.idle,
            stops_itself: self.facts.sleeps_itself.is_some(),
            // What keeps a busy machine up is the time limit's business,
            // which here comes when it likes.
            stays_awake: false,
            forgets: self.facts.memory.is_some(),
        }
    }

    /// The device asks what is next, as it does at every change, and has
    /// taken note of what it sees by the time it acts on it.
    fn notices(&self, s: &mut State, at: usize) {
        let dev = &mut s.devices[at];
        let Some((kept, _)) = dev.knows().filter(|_| dev.on && dev.flight.is_none()) else {
            return;
        };
        let seen = dev.sees(&kept, self.planted(Plant::AnybodyMakes));
        let mut asked = dev.device.clone();
        if !matches!(asked.next(&dev.entry(), seen, &self.facts, s.now), Next::Do(_)) {
            dev.device = asked;
        }
    }

    /// The device asks what is next and does it, up to a call that is then
    /// on its way.
    fn act(&self, s: &mut State, at: usize) -> Acted {
        let (now, names) = (s.now, s.counts.names);
        let dev = &mut s.devices[at];
        if !dev.on || dev.flight.is_some() {
            return Acted::Nothing;
        }
        let Some((kept, deleted)) = dev.knows() else {
            return Acted::Nothing;
        };
        let entry = Entry {
            asked: kept.asked.clone(),
            deleted,
        };
        let seen = dev.sees(&kept, self.planted(Plant::AnybodyMakes));
        let next = dev.device.next(&entry, seen, &self.facts, now);
        let what = match next {
            Next::Do(what) => what,
            Next::Wait(until) => return Acted::Waits(until),
            Next::Rest => return Acted::Nothing,
        };
        match what {
            Do::Name => {
                let asked = Asked {
                    name: MachineName::new(MARK, &SANDBOX, u32::from(names)),
                    from: From::Base,
                    size: self.facts.default_size,
                    seen: false,
                };
                s.counts.names += 1;
                dev.keep(at, now, |kept| kept.asked = Some(asked));
            }
            Do::KeepSeen => dev.keep(at, now, |kept| {
                if let Some(asked) = &mut kept.asked {
                    asked.seen = !self.planted(Plant::ForgetsItWasThere);
                }
            }),
            Do::Forget => dev.deleted = None,
            Do::Tell { .. } if !kept.told && !dev.task => {
                // The device that started it has not finished doing so.
                dev.device.failed(busy(), now);
                return Acted::Did;
            }
            Do::List => {
                // At once: what it says is no older when the device next
                // acts on it than if the answer had taken its time.
                let listed = Done::Listed(self.listing(s));
                let entry = s.devices[at].entry();
                s.devices[at].device.did(&entry, &self.facts, listed, now);
                return Acted::Did;
            }
            what => {
                let given = matches!(what, Do::Tell { .. }).then(|| dev.given(&kept));
                dev.flight = Some(Call { what, given });
                return Acted::Did;
            }
        }
        let entry = dev.entry();
        dev.device.did(&entry, &self.facts, Done::Done, now);
        if dev.knows().is_none() {
            dev.device = Device::default();
        }
        Acted::Did
    }

    /// The call `at` had under way is carried out as `goes` says, and
    /// answered.
    fn answer(&self, s: &mut State, at: usize, fault: Option<Action>) -> bool {
        let Some(call) = s.devices[at].flight.take() else {
            return false;
        };
        let answer = match fault {
            None => self.provider(s, &call),
            Some(Action::AnswerLost(_)) => {
                let _ = self.provider(s, &call);
                Err(busy())
            }
            Some(Action::GoesLate(_)) => {
                s.late.push(call.clone());
                Err(busy())
            }
            Some(_) => Err(busy()),
        };
        let now = s.now;
        let dev = &mut s.devices[at];
        if answer.is_ok() && matches!(call.what, Do::Tell { .. }) {
            dev.keep(at, now, |kept| kept.told = true);
            dev.task = false;
        }
        if dev.knows().is_none() {
            // Deleted elsewhere meanwhile: it is looked after no more.
            dev.device = Device::default();
            return true;
        }
        let entry = dev.entry();
        match answer {
            Ok(done) => dev.device.did(&entry, &self.facts, done, now),
            Err(error) => dev.device.failed(error, now),
        }
        true
    }

    fn listing(&self, s: &State) -> Listing {
        let ours = s.vms.iter().map(|vm| Listed {
            id: MachineRef(format!("m{}", vm.id)),
            name: vm.name.clone(),
            power: vm.power,
            said: String::new(),
        });
        let unmet = (!s.seen.deleted_unmet).then(|| Listed {
            id: MachineRef("unmet".into()),
            name: MachineName::new(MARK, &UNMET, 1),
            power: Power::Asleep,
            said: String::new(),
        });
        Listing {
            machines: ours.chain(unmet).collect(),
            copies: Vec::new(),
        }
    }

    /// The provider carries `call` out.
    fn provider(&self, s: &mut State, call: &Call) -> Result<Done, ProviderError> {
        let find = |s: &State, id: &MachineRef| {
            let found = s.vms.iter().position(|vm| vm.is(id));
            found.ok_or(ProviderError::Gone)
        };
        match &call.what {
            Do::Create(asked) => {
                let mut name = asked.name.clone();
                if self.planted(Plant::NamesTooLate) {
                    name = MachineName::new(MARK, &SANDBOX, 100 + u32::from(s.counts.made));
                }
                if s.vms.iter().any(|vm| vm.name == name) {
                    s.seen.just.found_by_name = true;
                    return Ok(Done::Done);
                }
                s.seen.made_again |= s.seen.has_worked && !s.seen.deleted;
                s.vms.push(Vm {
                    id: s.counts.made,
                    name,
                    power: Power::Running,
                    boot: 0,
                    disk: Disk::default(),
                    synced: 0,
                    slept: None,
                    memory: true,
                    daemon: None,
                    settled: false,
                    cut: false,
                    lives: 0,
                });
                s.counts.made += 1;
            }
            Do::Start(id, _) => {
                let at = find(s, id)?;
                let vm = &mut s.vms[at];
                vm.power = match vm.power {
                    Power::Stopping => {
                        s.seen.just.called_off = true;
                        Power::Running
                    }
                    Power::Asleep if !vm.memory => {
                        // Told only from the boot its record was written
                        // under, so two numbers are enough.
                        vm.boot = vm.disk.record.map_or(0, |record| record.boot ^ 1);
                        vm.memory = true;
                        Power::Starting
                    }
                    Power::Asleep => Power::Running,
                    other => other,
                };
            }
            Do::Stop(id) => {
                let at = find(s, id)?;
                match &mut s.vms[at].power {
                    Power::Starting => return Err(busy()),
                    power @ Power::Running => *power = Power::Stopping,
                    _ => {}
                }
            }
            Do::Delete(id) => {
                if let Ok(at) = find(s, id) {
                    s.vms.remove(at);
                    s.seen.deleted_unasked |= !s.seen.deleted;
                } else if id.0 == "unmet" {
                    s.seen.deleted_unmet = true;
                }
            }
            Do::SetDeadline(id, _) => {
                find(s, id)?;
            }
            Do::Tell { id, .. } => {
                let at = find(s, id)?;
                if s.vms[at].power != Power::Running {
                    return Err(busy());
                }
                let given = call.given.as_ref().expect("it is told something");
                self.apply(s, at, given)?;
            }
            Do::List | Do::Name | Do::KeepSeen | Do::Forget => {}
        }
        Ok(Done::Done)
    }

    /// The machine is told how it should be now.
    fn apply(&self, s: &mut State, at: usize, given: &Given) -> Result<(), ProviderError> {
        let State {
            vms, devices, seen, ..
        } = s;
        let vm = &mut vms[at];
        if given.told && !vm.disk.known {
            return Err(busy());
        }
        if vm.daemon.is_none() {
            vm.start_daemon(seen);
        }
        let daemon = vm.daemon.as_mut().expect("it was just started");
        let roused = daemon.rest.told();
        if roused.map_err(|_| busy())?.is_some() {
            self.rouse(vm);
        }
        if self.planted(Plant::TellsOverNewer) {
            vm.disk.list = given.values.clone();
        }
        for (name, entry) in given.values.entries() {
            vm.disk.list.take(name.to_owned(), entry.clone());
        }
        vm.disk.known = true;
        if let Some(daemon) = &mut vm.daemon {
            for (device, linked) in daemon.links.iter_mut().enumerate() {
                *linked &= !removed(&vm.disk.list, device);
            }
        }
        if given.task && vm.disk.chat.is_empty() {
            vm.write(TASK, devices);
            seen.has_worked = true;
        }
        Ok(())
    }

    /// Lets the sandbox write again, once its record no longer says that it
    /// ended.
    fn rouse(&self, vm: &mut Vm) {
        if let Some(record) = &mut vm.disk.record
            && !self.planted(Plant::KeepsMarkAwake)
        {
            record.clean = false;
        }
        vm.settled = false;
    }

    fn does(&self, vm: &mut Vm, act: Option<Act>) {
        match act {
            None | Some(Act::StayAwake) => {}
            Some(Act::Rouse) => self.rouse(vm),
            Some(act @ (Act::Settle | Act::Stop)) => {
                let daemon = vm.daemon.as_mut().expect("its own daemon decided it");
                daemon.doing = match act {
                    Act::Settle => Doing::Settling,
                    _ => Doing::Stopping { heard: false },
                };
            }
        }
    }

    /// What goes on in the sandbox, as its daemon counts it.
    fn work(s: &State, vm: &Vm) -> Work {
        let links = vm.daemon.as_ref().map_or([false; 2], |on| on.links);
        let held = links
            .iter()
            .zip(&s.devices)
            .any(|(linked, dev)| *linked && dev.wants());
        Work {
            at_work: held || at_work(&vm.disk.chat),
            ..Work::default()
        }
    }

    /// The sandbox looks at `now` whether it has anything to do.
    fn looks(&self, s: &mut State, at: usize, now: Ms) -> bool {
        let work = Self::work(s, &s.vms[at]);
        let vm = &mut s.vms[at];
        let runs = vm.runs();
        let up = |on: &&mut Daemon| runs && !on.rest.resting();
        let Some(daemon) = vm.daemon.as_mut().filter(up) else {
            return false;
        };
        let act = daemon.rest.next(&work, &self.ways(), now);
        self.does(vm, act);
        act.is_some()
    }

    /// One that was stopped and is up looks until it is stopped again.
    fn stops_again(&self, s: &mut State, at: usize) -> bool {
        let work = Self::work(s, &s.vms[at]);
        let (now, vm) = (s.now, &mut s.vms[at]);
        let up = vm.power == Power::Running;
        let resting = |on: &&mut Daemon| up && on.rest.resting() && on.doing == Doing::Nothing;
        let Some(daemon) = vm.daemon.as_mut().filter(resting) else {
            return false;
        };
        let act = (0..LOOKS).find_map(|_| daemon.rest.next(&work, &self.ways(), now));
        self.does(vm, act);
        act.is_some()
    }

    fn settle(&self, vm: &mut Vm) -> bool {
        let ways = self.ways();
        let settling = |on: &&mut Daemon| on.doing == Doing::Settling;
        if !vm.runs() {
            return false;
        }
        let Some(daemon) = vm.daemon.as_mut().filter(settling) else {
            return false;
        };
        daemon.doing = Doing::Nothing;
        let act = daemon.rest.settled(true, &ways);
        vm.synced = vm.disk.chat.len() as u8;
        vm.settled = true;
        if let Some(record) = &mut vm.disk.record
            && !self.planted(Plant::SleepsUnmarked)
        {
            record.clean = true;
        }
        self.does(vm, act);
        true
    }

    /// The command that stops the machine gets through, or its answer comes.
    fn stop(&self, vm: &mut Vm, answered: bool) -> bool {
        let stopping =
            |on: &&mut Daemon| matches!(on.doing, Doing::Stopping { heard } if heard == answered);
        if !vm.runs() {
            return false;
        }
        let Some(daemon) = vm.daemon.as_mut().filter(stopping) else {
            return false;
        };
        if answered {
            daemon.doing = Doing::Nothing;
            let act = daemon.rest.stopped(true);
            self.does(vm, act);
        } else {
            daemon.doing = Doing::Stopping { heard: true };
            vm.power = Power::Stopping;
        }
        true
    }

    fn moves(&self, vm: &mut Vm) -> bool {
        vm.power = match vm.power {
            Power::Starting => Power::Running,
            Power::Stopping => {
                if let Some(daemon) = &mut vm.daemon {
                    daemon.links = [false; 2];
                }
                if self.put_backs > 0 {
                    vm.slept = Some(vm.disk.clone());
                }
                Power::Asleep
            }
            _ => return false,
        };
        true
    }

    fn set_up_ends(vm: &mut Vm) -> bool {
        let ends = vm.runs()
            && vm.daemon.is_some()
            && !vm.settled
            && !vm.disk.set_up
            && !vm.disk.chat.is_empty();
        vm.disk.set_up |= ends;
        ends
    }

    fn turn_ends(&self, s: &mut State, at: usize) -> bool {
        let State {
            vms, devices, seen, ..
        } = s;
        let vm = &mut vms[at];
        let ready = vm.disk.set_up || self.planted(Plant::StartsBeforeSetUp);
        if !vm.runs() || vm.daemon.is_none() || vm.settled || !ready || !at_work(&vm.disk.chat) {
            return false;
        }
        seen.started_early |= !vm.disk.set_up;
        // Told from what it wrote before it last lost something.
        let entry = OWN | vm.lives << 4 | vm.disk.chat.len() as u8;
        vm.write(entry, devices);
        true
    }

    /// Whether the device's link is one the sandbox has too, and to what.
    fn linked(s: &State, device: usize) -> Option<usize> {
        let link = s.devices[device].link?;
        let at = s.vms.iter().position(|vm| vm.id == link.vm)?;
        let linked = s.vms[at].daemon.as_ref()?.links[device];
        (linked && s.vms[at].runs()).then_some(at)
    }

    fn links(&self, s: &mut State, device: usize, at: usize) -> bool {
        let said = Self::said(s, at);
        let State {
            vms, devices, seen, ..
        } = s;
        let (vm, dev) = (&mut vms[at], &mut devices[device]);
        let trusts = vm.disk.known && !removed(&vm.disk.list, device);
        if !dev.on || kept(&dev.list).is_none() || !vm.runs() || !trusts {
            return false;
        }
        let Some(daemon) = &mut vm.daemon else {
            return false;
        };
        if std::mem::replace(&mut daemon.links[device], true) {
            return false;
        }
        dev.link = Some(said);
        let follows = daemon.links;
        let generation = vm.generation();
        if dev.copy.generation == generation && dev.copy.chat.len() > vm.disk.chat.len() {
            // It holds what the sandbox does not: every copy starts over.
            seen.just.raised = true;
            let record = vm.disk.record.as_mut().expect("a daemon has its record");
            record.counter = generation + 1;
            for (dev, _) in devices.iter_mut().zip(follows).filter(|(_, on)| *on) {
                dev.copy = Copied {
                    generation: generation + 1,
                    chat: vm.disk.chat.clone(),
                };
            }
        } else if dev.copy.generation == generation {
            let from = dev.copy.chat.len();
            dev.copy.chat.extend_from_slice(&vm.disk.chat[from..]);
        } else {
            dev.copy = Copied {
                generation,
                chat: vm.disk.chat.clone(),
            };
        }
        true
    }

    fn said(s: &State, at: usize) -> Link {
        let vm = &s.vms[at];
        Link {
            vm: vm.id,
            resting: vm.settled,
        }
    }

    fn says(s: &mut State, device: usize) -> bool {
        let Some(at) = Self::linked(s, device) else {
            return false;
        };
        let said = Some(Self::said(s, at));
        std::mem::replace(&mut s.devices[device].link, said) != said
    }

    fn link_ends(s: &mut State, device: usize) -> bool {
        Self::linked(s, device).is_none() && s.devices[device].link.take().is_some()
    }

    fn sends(&self, s: &mut State, device: usize) -> bool {
        let (Some(at), Some(link)) = (Self::linked(s, device), s.devices[device].link) else {
            return false;
        };
        let Some(message) = s.devices[device].to_send.filter(|_| !link.resting) else {
            return false;
        };
        let State {
            vms, devices, seen, ..
        } = s;
        let vm = &mut vms[at];
        let resting = vm.daemon.as_ref().is_some_and(|on| on.rest.resting());
        if resting && !(vm.settled && self.planted(Plant::AcceptsAtRest)) {
            seen.just.refused_at_rest = true;
            let link = devices[device].link.as_mut().expect("it has one");
            return !std::mem::replace(&mut link.resting, true);
        }
        seen.obeyed_removed |= removed(&vm.disk.list, device);
        devices[device].to_send = None;
        if !vm.disk.chat.contains(&message) {
            vm.write(message, devices);
        }
        true
    }

    /// Whether two devices of the person's are given each other's list.
    fn share(s: &State) -> bool {
        s.devices.iter().all(|dev| dev.on && !removed(&dev.list, 1))
    }

    fn hears(s: &mut State, at: usize) -> bool {
        if !Self::share(s) {
            return false;
        }
        let [first, second] = &mut s.devices;
        let (dev, other) = match at {
            0 => (first, second),
            _ => (second, first),
        };
        if dev.list == other.list {
            return false;
        }
        let held: BTreeMap<String, shared_values::Stamp> = dev
            .list
            .entries()
            .map(|(name, entry)| (name.to_owned(), entry.stamp))
            .collect();
        let mut heard = false;
        for (name, entry) in other.list.newer_than(&held) {
            let told = STANDING.contains(&name.as_str());
            heard |= dev.list.take(name, entry);
            if told {
                dev.device.has_news();
            }
        }
        if heard && dev.knows().is_none() {
            // Deleted on the other device: it is looked after no more.
            (dev.to_send, dev.typing, dev.task) = (None, false, false);
            if dev.flight.is_none() {
                dev.device = Device::default();
            }
        }
        heard
    }

    fn tidies(&self, s: &mut State, at: usize) -> bool {
        if !s.devices[at].on {
            return false;
        }
        let list = &s.devices[at].list;
        let known = match kept(list) {
            Some(kept) => Some(Known::Kept(kept.asked.map(|asked| asked.name))),
            None => deleted(list).then_some(Known::Deleted),
        };
        let known = known.map(|known| (SANDBOX, known)).into_iter().collect();
        let loose = chores::loose(&self.listing(s), MARK, &known);
        let mut goes = loose.deleted;
        if self.planted(Plant::DeletesUnfamiliar) {
            goes.extend(loose.unknown);
        }
        if self.planted(Plant::LeavesDeleted) {
            goes.clear();
        }
        for machine in &goes {
            let what = Do::Delete(machine.id.clone());
            let _ = self.provider(s, &Call { what, given: None });
            s.seen.just.tidied = true;
        }
        !goes.is_empty()
    }

    fn arrives(&self, s: &mut State, at: usize) -> bool {
        if at >= s.late.len() {
            return false;
        }
        let call = s.late.remove(at);
        let _ = self.provider(s, &call);
        s.seen.just.late_came = true;
        true
    }

    /// Everything that happens by itself at this moment, one step of it.
    fn goes_on(&self, s: &mut State) -> bool {
        self.arrives(s, 0)
            || (0..2).any(|at| Self::hears(s, at))
            || (0..s.vms.len()).any(|at| {
                self.settle(&mut s.vms[at])
                    || self.stop(&mut s.vms[at], false)
                    || self.moves(&mut s.vms[at])
                    || self.stop(&mut s.vms[at], true)
                    || Self::set_up_ends(&mut s.vms[at])
                    || self.turn_ends(s, at)
            })
            || (0..2).any(|device| {
                Self::link_ends(s, device)
                    || (0..s.vms.len()).any(|at| self.links(s, device, at))
                    || Self::says(s, device)
                    || self.sends(s, device)
                    || self.answer(s, device, None)
            })
    }

    /// Leaves the world alone until it rests, and says how it then stands.
    /// Devices that are off stay off, and the one that was removed goes off:
    /// what it does with the keys it had is not amux's to prevent.
    /// `known` is shown each state on the way, with since when its machines
    /// have waited, and may say how that one ends.
    fn left_alone(
        &self,
        from: &State,
        mut known: impl FnMut(&State, &Waited) -> Option<End>,
    ) -> End {
        let mut s = from.clone();
        // What may still happen and what has does not matter from here.
        s.counts = Counts {
            names: s.counts.names,
            made: s.counts.made,
            ..Counts::default()
        };
        if removed(&s.devices[0].list, 1) {
            s.devices[1].on = false;
            s.devices[1].flight = None;
            for vm in &mut s.vms {
                if let Some(daemon) = &mut vm.daemon {
                    daemon.links[1] = false;
                }
            }
        }
        let mut idle_since = Waited::new();
        let mut rests = false;
        for _ in 0..MOST_ALONE {
            s.seen.just = Just::default();
            if let Some(end) = known(&s, &idle_since) {
                return end;
            }
            if self.goes_on(&mut s) {
                continue;
            }
            let mut wakes = Vec::new();
            let mut did = false;
            for at in 0..2 {
                match self.act(&mut s, at) {
                    Acted::Did => did = true,
                    Acted::Waits(until) => wakes.push(until),
                    Acted::Nothing => {}
                }
            }
            for at in 0..s.vms.len() {
                let now = s.now;
                did |= self.looks(&mut s, at, now);
            }
            if did || (0..2).any(|at| self.tidies(&mut s, at)) {
                continue;
            }
            // Nothing more happens now: on to whatever is due first.
            let mut limited = Vec::new();
            for (at, vm) in s.vms.iter().enumerate() {
                let up = vm.power == Power::Running;
                let resting = vm.daemon.as_ref().map(|on| on.rest.resting());
                let busy = Self::work(&s, vm).at_work;
                let waits = match resting {
                    Some(false) if up && !busy => IDLE,
                    Some(true) if up && self.ways().stops_itself => Ms::from(LOOKS) * 1_000,
                    None if up => LIMIT,
                    _ => {
                        idle_since.retain(|(of, _), _| *of != vm.id);
                        continue;
                    }
                };
                idle_since.retain(|(of, was), _| *of != vm.id || *was == resting);
                let since = *idle_since.entry((vm.id, resting)).or_insert(s.now);
                if since + waits > s.now {
                    wakes.push(since + waits);
                } else if resting == Some(false) {
                    // It was told something meanwhile, and waits afresh.
                    idle_since.insert((vm.id, resting), s.now);
                    wakes.push(s.now + waits);
                } else {
                    limited.push((at, resting.is_none()));
                    idle_since.remove(&(vm.id, resting));
                }
            }
            if !limited.is_empty() {
                for (at, limit) in limited {
                    match limit {
                        true => s.vms[at].power = Power::Stopping,
                        false => {
                            self.stops_again(&mut s, at);
                        }
                    }
                }
                continue;
            }
            let Some(next) = wakes.into_iter().filter(|at| *at > s.now).min() else {
                rests = true;
                break;
            };
            s.now = next;
        }
        match rests {
            true => self.end(&s),
            false => End::NEVER,
        }
    }

    fn end(&self, s: &State) -> End {
        let about = |at: usize| s.devices[at].on;
        let knows = |at: usize| kept(&s.devices[at].list).is_some();
        let forgot = |at: usize| deleted(&s.devices[at].list);
        let any_forgot = (0..2).any(|at| about(at) && forgot(at));
        let wanting = |at: usize| about(at) && knows(at) && s.devices[at].wants();
        let serves = |at: usize| {
            Self::linked(s, at).is_some_and(|vm| {
                s.vms[vm].power == Power::Running
                    && !s.vms[vm].settled
                    && s.devices[at].to_send.is_none()
            })
        };
        let wanted = (0..2).any(wanting);
        // Its work is on a device that is off, or it is told already and
        // that device has not said so.
        let waits = (0..2).any(|at| s.devices[at].task && !about(at));
        let stopped_by_somebody = self.ways().stops_itself || (0..2).any(about);
        End {
            rests: true,
            awake: s.seen.vanished
                || any_forgot
                || waits
                || (0..2).all(|at| !wanting(at) || serves(at)),
            asleep: wanted
                || !stopped_by_somebody
                || s.vms.iter().all(|vm| vm.power == Power::Asleep),
            gone: !(any_forgot || s.seen.deleted_on.is_some_and(about))
                || s.vms.is_empty() && (0..2).all(|at| !about(at) || !knows(at)),
            one: s.vms.len() <= 1,
            same: !Self::share(s) || s.devices[0].list == s.devices[1].list,
            heard: (0..2).all(|at| {
                let Some(vm) = Self::linked(s, at).map(|vm| &s.vms[vm]) else {
                    return true;
                };
                vm.settled || !removed(&s.devices[at].list, 1) || removed(&vm.disk.list, 1)
            }),
        }
    }

    /// Every state the world goes through once `path` was taken and it is
    /// left alone, for reading a failure: `path` as a verdict prints it.
    pub fn told_alone(&self, path: &[String]) -> Vec<State> {
        let mut s = self.init();
        let mut actions = Vec::new();
        for taken in path {
            actions.clear();
            self.actions(&s, &mut actions);
            let action = actions.iter().find(|action| format!("{action:?}") == *taken);
            let next = action.and_then(|action| self.next(&s, action));
            s = next.expect("the path is one of this model's");
        }
        let mut states = Vec::new();
        self.left_alone(&s, |state, _| {
            states.push(state.clone());
            None
        });
        states
    }

    /// How the world stands once left alone from `s`. Left alone, a world
    /// goes one way only, so each state on the way ends as `s` does; they
    /// are remembered, and a state met again before its end is known is a
    /// round without end.
    fn ends(&self, s: &State) -> End {
        thread_local! {
            static ENDS: RefCell<HashMap<u64, End>> = RefCell::default();
        }
        ENDS.with_borrow_mut(|ends| {
            if ends.len() > MOST_REMEMBERED {
                ends.clear();
            }
            let of = |s: &State, waited: Option<&Waited>| {
                let mut hasher = DefaultHasher::new();
                (self.kind, self.plant, s, waited).hash(&mut hasher);
                hasher.finish()
            };
            let mut way = vec![of(s, None)];
            if let Some(end) = ends.get(&way[0]) {
                return *end;
            }
            let end = self.left_alone(s, |s, waited| {
                let at = of(s, Some(waited));
                let end = ends.get(&at).copied();
                if end.is_none() {
                    ends.insert(at, End::NEVER);
                    way.push(at);
                }
                end
            });
            ends.extend(way.into_iter().map(|at| (at, end)));
            end
        })
    }
}

impl Machine for SandboxLife {
    type State = State;
    type Action = Action;

    /// The first device has just started a sandbox: its entry is in that
    /// device's list, and its work waits there to be handed over.
    fn init(&self) -> State {
        let mut first = Dev::new(List::default());
        first.change(0, ENTRY, Some(Kept::default().write()), 0);
        first.task = true;
        State {
            now: 0,
            devices: [first, Dev::new(List::default())],
            vms: Vec::new(),
            late: Vec::new(),
            counts: Counts::default(),
            seen: Witness::default(),
        }
    }

    fn actions(&self, s: &State, out: &mut Vec<Action>) {
        let n = &s.counts;
        let behind = Self::share(s) && s.devices[0].list != s.devices[1].list;
        for at in 0..2 {
            let dev = &s.devices[at];
            if !dev.on {
                out.push(Action::On(at));
                continue;
            }
            if n.offs < self.offs {
                out.push(Action::Off {
                    device: at,
                    arrives: false,
                });
                if dev.flight.is_some() {
                    out.push(Action::Off {
                        device: at,
                        arrives: true,
                    });
                }
            }
            if kept(&dev.list).is_some() {
                if n.messages < self.messages && dev.to_send.is_none() {
                    out.push(Action::Write(at));
                }
                if n.types < self.types && !dev.typing {
                    out.push(Action::Type(at));
                }
                if self.deletes && !s.seen.deleted {
                    out.push(Action::Delete(at));
                }
            }
            if dev.typing {
                out.push(Action::Leave(at));
            }
            if dev.flight.is_some() {
                out.push(Action::Answered(at));
                if n.lost < self.lost {
                    out.extend([
                        Action::AnswerLost(at),
                        Action::NeverHeard(at),
                        Action::GoesLate(at),
                    ]);
                }
            } else if n.made < MADE || !behind {
                out.push(Action::Acts(at));
            }
            out.extend([
                Action::Hears(at),
                Action::Tidies(at),
                Action::LinkEnds(at),
                Action::Says(at),
                Action::Sends(at),
            ]);
            out.extend(s.vms.iter().map(|vm| Action::Links {
                device: at,
                vm: vm.id,
            }));
        }
        if self.removes && !s.seen.removed && s.devices[0].on {
            out.push(Action::Remove);
        }
        out.extend((0..s.late.len()).map(Action::LateArrives));
        for vm in &s.vms {
            let id = vm.id;
            let unsynced = usize::from(vm.synced) < vm.disk.chat.len();
            match vm.power {
                Power::Asleep => {
                    if self.kind == Kind::Forgets && vm.memory {
                        out.push(Action::Forgets {
                            vm: id,
                            loses: false,
                        });
                        if unsynced {
                            out.push(Action::Forgets {
                                vm: id,
                                loses: true,
                            });
                        }
                    }
                }
                _ => out.push(Action::Moves(id)),
            }
            if vm.runs() {
                match vm.daemon.as_ref().map(|on| on.doing) {
                    None => {}
                    Some(Doing::Settling) => out.push(Action::Settled(id)),
                    Some(Doing::Stopping { heard: true }) => out.push(Action::StopAnswered(id)),
                    Some(Doing::Stopping { heard: false }) => {
                        out.push(Action::StopHeard(id));
                        if n.lost < self.lost {
                            out.extend(
                                [false, true].map(|late| Action::StopFails { vm: id, late }),
                            );
                        }
                    }
                    Some(Doing::Nothing) => out.extend([
                        Action::GoesIdle(id),
                        Action::StopsAgain(id),
                        Action::SetUpEnds(id),
                        Action::TurnEnds(id),
                    ]),
                }
                if vm.daemon.is_some() && n.crashes < self.crashes {
                    out.push(Action::Crashes(id));
                }
                if n.cuts < self.cuts {
                    out.push(Action::LosesPower {
                        vm: id,
                        loses: false,
                    });
                    if unsynced {
                        out.push(Action::LosesPower {
                            vm: id,
                            loses: true,
                        });
                    }
                }
                if self.planted(Plant::WritesWhileMarked) {
                    out.push(Action::Strays(id));
                }
            }
            if vm.power == Power::Running && n.limits < self.limits {
                out.push(Action::ReachesLimit(id));
            }
            if self.vanishes && !s.seen.vanished {
                out.push(Action::Vanishes(id));
            }
            if vm.slept.is_some() && n.put_backs < self.put_backs {
                out.push(Action::PutBack(id));
            }
        }
        if n.laters < self.laters {
            out.push(Action::Later);
        }
    }

    fn next(&self, state: &State, action: &Action) -> Option<State> {
        let mut next = state.clone();
        let s = &mut next;
        s.seen.just = Just::default();
        let vm = |s: &State, id: u8| s.vms.iter().position(|vm| vm.id == id);
        let done = match *action {
            Action::Write(at) => {
                s.counts.messages += 1;
                s.devices[at].to_send = Some(TASK + s.counts.messages);
                true
            }
            Action::Type(at) => {
                s.counts.types += 1;
                s.devices[at].typing = true;
                true
            }
            Action::Leave(at) => {
                s.devices[at].typing = false;
                true
            }
            Action::Delete(at) => {
                let now = s.now;
                let dev = &mut s.devices[at];
                dev.deleted = dev.knows().map(|(kept, _)| kept);
                dev.change(at, ENTRY, None, now);
                if !self.planted(Plant::DeletesInPlace) {
                    dev.change(at, DELETED, Some(Vec::new()), now);
                }
                (dev.to_send, dev.typing, dev.task) = (None, false, false);
                s.seen.deleted = true;
                s.seen.deleted_on = Some(at);
                true
            }
            Action::Remove => {
                let now = s.now;
                s.devices[0].change(0, STANDING[1], Some(b"removed".to_vec()), now);
                s.devices[0].device.has_news();
                s.seen.removed = true;
                true
            }
            Action::Off { device, arrives } => {
                s.counts.offs += 1;
                let dev = &mut s.devices[device];
                let flight = dev.flight.take();
                dev.on = false;
                dev.device = Device::default();
                (dev.link, dev.deleted, dev.typing) = (None, None, false);
                for daemon in s.vms.iter_mut().filter_map(|vm| vm.daemon.as_mut()) {
                    daemon.links[device] = false;
                }
                s.late.extend(flight.filter(|_| arrives));
                true
            }
            Action::On(at) => {
                s.devices[at].on = true;
                true
            }
            Action::Acts(at) => {
                let was = s.devices[at].clone();
                self.act(s, at);
                s.devices[at] != was
            }
            Action::Answered(at) => self.answer(s, at, None),
            Action::AnswerLost(at) | Action::NeverHeard(at) | Action::GoesLate(at) => {
                s.counts.lost += 1;
                self.answer(s, at, Some(*action))
            }
            Action::LateArrives(at) => self.arrives(s, at),
            Action::Hears(at) => Self::hears(s, at),
            Action::Tidies(at) => self.tidies(s, at),
            Action::Links { device, vm: id } => self.links(s, device, vm(s, id)?),
            Action::LinkEnds(at) => Self::link_ends(s, at),
            Action::Says(at) => Self::says(s, at),
            Action::Sends(at) => self.sends(s, at),
            Action::Moves(id) => {
                let at = vm(s, id)?;
                self.moves(&mut s.vms[at])
            }
            Action::SetUpEnds(id) => {
                let at = vm(s, id)?;
                Self::set_up_ends(&mut s.vms[at])
            }
            Action::TurnEnds(id) => {
                let at = vm(s, id)?;
                self.turn_ends(s, at)
            }
            Action::GoesIdle(id) => {
                let (at, now) = (vm(s, id)?, s.now);
                self.looks(s, at, now) || self.looks(s, at, now + IDLE)
            }
            Action::Settled(id) => {
                let at = vm(s, id)?;
                self.settle(&mut s.vms[at])
            }
            Action::StopHeard(id) | Action::StopAnswered(id) => {
                let at = vm(s, id)?;
                self.stop(&mut s.vms[at], matches!(action, Action::StopAnswered(_)))
            }
            Action::StopFails { vm: id, late } => {
                s.counts.lost += 1;
                let at = vm(s, id)?;
                let vm = &mut s.vms[at];
                let daemon = vm.daemon.as_mut()?;
                daemon.doing = Doing::Nothing;
                let act = daemon.rest.stopped(false);
                self.does(vm, act);
                if late {
                    s.late.push(Call {
                        what: Do::Stop(MachineRef(format!("m{id}"))),
                        given: None,
                    });
                }
                true
            }
            Action::StopsAgain(id) => {
                let at = vm(s, id)?;
                self.stops_again(s, at)
            }
            Action::Forgets { vm: id, loses } => {
                let at = vm(s, id)?;
                s.vms[at].forget(loses, &mut s.seen);
                true
            }
            Action::Crashes(id) => {
                s.counts.crashes += 1;
                let at = vm(s, id)?;
                s.vms[at].daemon = None;
                s.vms[at].settled = false;
                true
            }
            Action::LosesPower { vm: id, loses } => {
                s.counts.cuts += 1;
                let at = vm(s, id)?;
                s.vms[at].forget(loses, &mut s.seen);
                s.vms[at].power = Power::Asleep;
                true
            }
            Action::ReachesLimit(id) => {
                s.counts.limits += 1;
                let at = vm(s, id)?;
                s.vms[at].power = Power::Stopping;
                true
            }
            Action::Vanishes(id) => {
                s.seen.vanished = true;
                let at = vm(s, id)?;
                s.vms.remove(at);
                true
            }
            Action::PutBack(id) => {
                s.counts.put_backs += 1;
                let at = vm(s, id)?;
                let vm = &mut s.vms[at];
                vm.disk = vm.slept.clone()?;
                vm.synced = vm.disk.chat.len() as u8;
                vm.lives += 1;
                (vm.daemon, vm.memory, vm.power) = (None, false, Power::Asleep);
                (vm.settled, vm.cut) = (true, false);
                true
            }
            Action::Later => {
                s.counts.laters += 1;
                s.now += LATER;
                true
            }
            Action::Strays(id) => {
                let at = vm(s, id)?;
                let State { vms, devices, .. } = s;
                let vm = &mut vms[at];
                let last = vm.disk.chat.last().copied().unwrap_or(0);
                let strays = vm.settled && vm.runs() && vm.daemon.is_some() && last != u8::MAX;
                if strays {
                    vm.write(u8::MAX, devices);
                }
                strays
            }
        };
        // Any wait may be over by the next step, as when the person asks again.
        next.devices.iter_mut().for_each(|dev| dev.device.try_now());
        (0..2).for_each(|at| self.notices(&mut next, at));
        done.then_some(next)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(
                "a machine is deleted only when a person deleted its chat",
                |_, s: &State| !s.seen.deleted_unasked,
            ),
            Property::always(
                "a machine of a sandbox no device here has heard of is never deleted",
                |_, s: &State| !s.seen.deleted_unmet,
            ),
            Property::always(
                "a machine that had the sandbox's work is never made again, empty, in its place",
                |_, s: &State| !s.seen.made_again,
            ),
            Property::always(
                "what a sandbox took is in its chat after every sleep it ended cleanly before",
                |_, s: &State| !s.seen.lost_after_clean_end,
            ),
            Property::always(
                "a device that is linked holds the sandbox's chat as the sandbox has it",
                |_, s: &State| {
                    (0..2).all(|at| {
                        Self::linked(s, at).is_none_or(|vm| {
                            let (vm, copy) = (&s.vms[vm], &s.devices[at].copy);
                            copy.generation == vm.generation() && copy.chat == vm.disk.chat
                        })
                    })
                },
            ),
            Property::always(
                "devices drop their copies only when the sandbox may really have gone back",
                |_, s: &State| !s.seen.raised_for_nothing,
            ),
            Property::always(
                "the agent starts only once setup passed, gave up or was skipped",
                |_, s: &State| !s.seen.started_early,
            ),
            Property::always(
                "a removed device controls nothing once the sandbox has heard",
                |_, s: &State| {
                    let linked = s.vms.iter().any(|vm| {
                        removed(&vm.disk.list, 1)
                            && vm.daemon.as_ref().is_some_and(|on| on.links[1])
                    });
                    !s.seen.obeyed_removed && !linked
                },
            ),
            Property::always(
                "left alone, everything comes to rest",
                |model, s: &State| model.ends(s).rests,
            ),
            Property::always(
                "left alone, a sandbox somebody wants is awake and has taken their message",
                |model, s: &State| model.ends(s).awake,
            ),
            Property::always(
                "left alone, a sandbox nobody wants is asleep",
                |model, s: &State| model.ends(s).asleep,
            ),
            Property::always(
                "left alone, a deleted sandbox has no machine",
                |model, s: &State| model.ends(s).gone,
            ),
            Property::always(
                "left alone, a sandbox has one machine at most",
                |model, s: &State| model.ends(s).one,
            ),
            Property::always(
                "left alone, devices that share a list hold the same one",
                |model, s: &State| model.ends(s).same,
            ),
            Property::always(
                "left alone, an awake sandbox has heard of a removal its devices know",
                |model, s: &State| model.ends(s).heard,
            ),
            Property::sometimes(
                "a sandbox going to sleep refuses a message, which its device keeps",
                |model, s: &State| model.messages == 0 || s.seen.just.refused_at_rest,
            ),
            Property::sometimes(
                "a sandbox that forgot everything asleep wakes and its devices keep their copies",
                |model, s: &State| {
                    model.kind == Kind::Keeps
                        || model.messages == 0
                        || s.seen.just.woke_forgetful_and_kept
                },
            ),
            Property::sometimes(
                "a sandbox that may have gone back says so",
                |model, s: &State| model.cuts == 0 || s.seen.just.raised,
            ),
            Property::sometimes("a start calls a stop off", |model, s: &State| {
                model.messages == 0 || s.seen.just.called_off
            }),
            Property::sometimes(
                "a machine asked for twice is found by its name",
                |model, s: &State| model.lost == 0 || s.seen.just.found_by_name,
            ),
            Property::sometimes(
                "a machine its device could not delete is tidied away",
                |model, s: &State| !model.deletes || model.offs == 0 || s.seen.just.tidied,
            ),
            Property::sometimes(
                "a call is carried out after its caller gave up on it",
                |model, s: &State| model.lost == 0 || s.seen.just.late_came,
            ),
        ]
    }
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at {}s", self.now / 1_000)?;
        for (at, dev) in self.devices.iter().enumerate() {
            write!(f, "\n       device {at}:")?;
            if !dev.on {
                write!(f, " off")?;
            }
            match dev.knows() {
                None => write!(f, " no sandbox")?,
                Some((kept, deleted)) => {
                    let name = kept.asked.as_ref().map(|asked| {
                        let end = asked.name.0.len() - 2;
                        (asked.name.0[end..].to_owned(), asked.seen)
                    });
                    write!(f, " machine {name:?} told={}", kept.told)?;
                    if deleted {
                        write!(f, " deleted here")?;
                    }
                }
            }
            for (is, said) in [
                (dev.task, "has its task"),
                (dev.typing, "typing"),
                (removed(&dev.list, 1), "knows the removal"),
            ] {
                if is {
                    write!(f, ", {said}")?;
                }
            }
            if let Some(message) = dev.to_send {
                write!(f, ", to send {message}")?;
            }
            if let Some(call) = &dev.flight {
                write!(f, ", asked {:?}", call.what)?;
            }
            if let Some(link) = &dev.link {
                write!(f, ", {link:?}")?;
            }
            write!(f, ", copy {}:{:x?}", dev.copy.generation, dev.copy.chat)?;
        }
        for vm in &self.vms {
            write!(
                f,
                "\n       m{} {} {:?} boot {} chat {:x?} ({} kept) {:?} set_up={} settled={} {:?}",
                vm.id,
                &vm.name.0[vm.name.0.len() - 2..],
                vm.power,
                vm.boot,
                vm.disk.chat,
                vm.synced,
                vm.disk.record,
                vm.disk.set_up,
                vm.settled,
                vm.daemon,
            )?;
        }
        if !self.late.is_empty() {
            let late: Vec<_> = self.late.iter().map(|call| &call.what).collect();
            write!(f, "\n       late {late:?}")?;
        }
        Ok(())
    }
}
