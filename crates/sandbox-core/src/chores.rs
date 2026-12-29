//! What the whole of an account's listing asks of whichever device looks,
//! beside the sandboxes in use ([`crate::device`]).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::device::Ms;
use crate::provider::{CopyRef, Listing, Machine, MachineName, Power, SavedCopy};

/// A sandbox this person's devices know, or knew.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    /// With the machine it runs on, once one was asked for.
    Kept(Option<MachineName>),
    Deleted,
}

/// What a listing holds that no sandbox accounts for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loose {
    /// Machines of sandboxes the person deleted: these go. A create that
    /// arrived after the delete leaves one, and so does a device that went
    /// away between the two.
    pub deleted: Vec<Machine>,
    /// Machines of sandboxes no device here has heard of. These are never
    /// deleted unasked: another device started them, and the two have not
    /// met since.
    pub unknown: Vec<Machine>,
}

/// How long another device has to say what it made a machine for, before the
/// person is asked about it.
pub const STRANGE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Sorts the machines marked `mark` by whether a sandbox accounts for them.
/// Anybody else's in the same account are left out, and so are the unknown
/// that are newer at `now` than [`STRANGE_AFTER`].
pub fn loose(listing: &Listing, mark: &str, known: &BTreeMap<[u8; 16], Known>, now: Ms) -> Loose {
    let mut loose = Loose::default();
    for machine in &listing.machines {
        if !machine.name.is_marked(mark) {
            continue;
        }
        let Some(sandbox) = machine.name.sandbox() else {
            loose.unknown.push(machine.clone());
            continue;
        };
        match known.get(&sandbox) {
            Some(Known::Deleted) => loose.deleted.push(machine.clone()),
            Some(Known::Kept(Some(name))) if *name == machine.name => {}
            // The sandbox is known, and this is not its machine: another
            // device picked a name for it too, and may have used this one.
            Some(Known::Kept(_)) | None => loose.unknown.push(machine.clone()),
        }
    }
    let strange = now.saturating_sub(STRANGE_AFTER.as_millis() as Ms);
    let new = |machine: &Machine| machine.made_at.is_some_and(|made| made > strange);
    loose.unknown.retain(|machine| !new(machine));
    loose
}

/// The sandboxes to wake for a moment, longest asleep first: a disk left for
/// `touch_every` may be cleared.
pub fn stale(
    listing: &Listing,
    known: &BTreeMap<[u8; 16], Known>,
    touch_every: Duration,
    now: Ms,
) -> Vec<[u8; 16]> {
    let old = now.saturating_sub(touch_every.as_millis() as Ms);
    let mut stale: Vec<(Ms, [u8; 16])> = known
        .iter()
        .filter_map(|(sandbox, known)| {
            let Known::Kept(Some(name)) = known else {
                return None;
            };
            let machine = listing.machine(name)?;
            let since = machine.asleep_since?;
            (machine.power == Power::Asleep && since <= old).then_some((since, *sandbox))
        })
        .collect();
    stale.sort_unstable();
    stale.into_iter().map(|(_, sandbox)| sandbox).collect()
}

/// A sandbox all of whose chats are settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settled {
    pub sandbox: [u8; 16],
    pub since: Ms,
    pub has_repository: bool,
    /// It has said that it has work which is nowhere else.
    pub has_work: bool,
    /// What it is on can be asked for it now.
    pub in_reach: bool,
    /// When this device last could not have it say what it holds.
    pub was_silent: Option<Ms>,
    /// What it takes on a computer's disk that is nearly full.
    pub in_the_way: Option<u64>,
}

/// How long a sandbox is kept once all its chats are settled.
pub const KEPT: Duration = Duration::from_secs(28 * 24 * 60 * 60);

/// How long one that said nothing is left before it is asked again, where its
/// room is not needed.
const ASKED_AGAIN: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Whether a settled sandbox ever goes by itself. One for no repository works
/// where Git sees nothing, so nobody could say that nothing in it is lost. One
/// that has said it has work is not woken to say so again: somebody has to be
/// in it for the answer to be another, and it then says that by itself.
pub fn goes_by_itself(has_repository: bool, has_work: bool) -> bool {
    has_repository && !has_work
}

/// The sandboxes that may go by themselves, those settled longest first, and
/// last those that said nothing when they were asked before. Each is to be
/// asked first, and goes only where it says that nothing is lost.
pub fn may_go(settled: &[Settled], now: Ms) -> Vec<Settled> {
    let mut may: Vec<Settled> = settled
        .iter()
        .filter(|one| goes_by_itself(one.has_repository, one.has_work) && one.in_reach)
        .filter(|one| {
            let waits = |at| !is_past(at, ASKED_AGAIN, now);
            one.in_the_way.is_some() || one.is_due(now) && !one.was_silent.is_some_and(waits)
        })
        .copied()
        .collect();
    may.sort_unstable_by_key(|one| (one.was_silent, one.since));
    may
}

impl Settled {
    /// Whether it may go at `now` whatever room there is.
    pub fn is_due(&self, now: Ms) -> bool {
        is_past(self.since, KEPT, now)
    }
}

fn is_past(since: Ms, long: Duration, now: Ms) -> bool {
    since.saturating_add(long.as_millis() as Ms) <= now
}

/// How much has to go from what sandboxes have of a computer's disk, in bytes,
/// so that the next still starts: `used` of the `given`, and `short` of room
/// for one more. It begins while there is still room to wake one and ask it.
pub fn too_much(used: u64, given: u64, short: u64) -> u64 {
    short.max(used.saturating_sub(given / 5 * 4))
}

/// What a listing's copies ask for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copies {
    /// No repository starts from these any more: they go. Only those whose
    /// making is known to be over, which one just saved is not.
    pub unused: Vec<SavedCopy>,
    /// To be used for a moment, so that they are not cleared.
    pub idle: Vec<SavedCopy>,
}

/// Sorts the copies marked `mark` by whether a repository's sandboxes start
/// from them: `in_use` has those that do.
pub fn copies(
    listing: &Listing,
    mark: &str,
    known: &BTreeMap<[u8; 16], Known>,
    in_use: &BTreeSet<CopyRef>,
    touch_every: Option<Duration>,
    now: Ms,
) -> Copies {
    let old = touch_every.map(|every| now.saturating_sub(every.as_millis() as Ms));
    let mut copies = Copies::default();
    for copy in &listing.copies {
        let is_over = |sandbox| known.get(&sandbox) == Some(&Known::Deleted);
        if in_use.contains(&copy.id) {
            let idle = copy.idle_since.zip(old).is_some_and(|(at, old)| at <= old);
            copies.idle.extend(idle.then(|| copy.clone()));
        } else if copy.name.sandbox(mark).is_some_and(is_over) {
            copies.unused.push(copy.clone());
        }
    }
    copies
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One another device is only just saving, or that is another person's in
    /// the same account, is nobody's to delete here.
    #[test]
    fn a_copy_goes_once_nothing_starts_from_it() {
        let day = 24 * 60 * 60_000;
        let copy = |mark: &str, sandbox: u8, idle_since| SavedCopy {
            id: CopyRef(format!("{mark}{sandbox}")),
            name: CopyName::new(mark, &[sandbox; 16]),
            idle_since,
            disk_bytes: None,
        };
        let listing = Listing {
            copies: vec![
                copy("mine", 1, Some(0)),
                copy("mine", 2, Some(0)),
                copy("mine", 3, None),
                copy("mine", 4, None),
                copy("yours", 2, None),
                copy("mine", 5, Some(19 * day)),
            ],
            ..Listing::default()
        };
        let known = BTreeMap::from([
            ([1; 16], Known::Deleted),
            ([2; 16], Known::Deleted),
            ([3; 16], Known::Kept(None)),
            ([5; 16], Known::Deleted),
        ]);
        let in_use = BTreeSet::from([CopyRef("mine1".into()), CopyRef("mine5".into())]);
        let every = Some(Duration::from_secs(10 * 24 * 60 * 60));
        let found = copies(&listing, "mine", &known, &in_use, every, 20 * day);
        assert_eq!(found.unused, [listing.copies[1].clone()]);
        assert_eq!(found.idle, [listing.copies[0].clone()]);
        let found = copies(&listing, "mine", &known, &in_use, None, 20 * day);
        assert_eq!(found.idle, []);
    }
    use crate::provider::{CopyName, MachineRef};

    #[test]
    fn only_a_deleted_sandboxs_machine_goes() {
        let (kept, gone, other) = ([1; 16], [2; 16], [3; 16]);
        let name = |mark, sandbox: &[u8; 16], random| MachineName::new(mark, sandbox, random);
        let names = [
            name("mine", &kept, 1),
            name("mine", &kept, 2),
            name("mine", &gone, 1),
            name("mine", &other, 1),
            name("yours", &gone, 1),
            MachineName("amux-mine-by-hand".into()),
        ];
        let listing = Listing {
            machines: names
                .iter()
                .map(|name| Machine {
                    id: MachineRef(name.0.clone()),
                    name: name.clone(),
                    power: Power::Asleep,
                    said: String::new(),
                    made_at: None,
                    asleep_since: None,
                    takes: None,
                    repository: String::new(),
                    ran_out: false,
                })
                .collect(),
            copies: Vec::new(),
        };
        let known = BTreeMap::from([
            (kept, Known::Kept(Some(names[0].clone()))),
            (gone, Known::Deleted),
        ]);
        let sorted = loose(&listing, "mine", &known, 0);
        let of = |machines: &[Machine]| -> Vec<MachineName> {
            machines
                .iter()
                .map(|machine| machine.name.clone())
                .collect()
        };
        assert_eq!(of(&sorted.deleted), [names[2].clone()]);
        assert_eq!(
            of(&sorted.unknown),
            [names[1].clone(), names[3].clone(), names[5].clone()]
        );
    }

    fn machine(name: &MachineName, made_at: Ms, asleep_since: Option<Ms>) -> Machine {
        Machine {
            id: MachineRef(name.0.clone()),
            name: name.clone(),
            power: match asleep_since {
                Some(_) => Power::Asleep,
                None => Power::Running,
            },
            said: String::new(),
            made_at: Some(made_at),
            asleep_since,
            takes: None,
            repository: String::new(),
            ran_out: false,
        }
    }

    const DAY: Ms = 24 * 60 * 60 * 1000;
    const NOW: Ms = 100 * DAY;

    fn settled(sandbox: u8, days: Ms, in_the_way: Option<u64>) -> Settled {
        Settled {
            sandbox: [sandbox; 16],
            since: NOW - days * DAY,
            has_repository: true,
            has_work: false,
            in_reach: true,
            was_silent: None,
            in_the_way,
        }
    }

    fn goes(settled: &[Settled]) -> Vec<u8> {
        let may = may_go(settled, NOW);
        may.iter().map(|one| one.sandbox[0]).collect()
    }

    /// Settled so many days ago, what it takes where that is in the way, and
    /// how many days ago it was asked and said nothing.
    #[test]
    fn a_settled_one_goes_after_28_days_or_sooner_where_the_disk_is_short() {
        let table = [
            ("just settled", 0, None, None, false),
            ("nearly there", 27, None, None, false),
            ("28 days", 28, None, None, true),
            ("a day, and room is needed", 1, Some(5), None, true),
            ("silent yesterday", 40, None, Some(1), false),
            ("silent yesterday, in the way", 40, Some(5), Some(1), true),
            ("silent a week ago", 40, None, Some(7), true),
        ];
        for (what, days, in_the_way, silent, may) in table {
            let one = Settled {
                was_silent: silent.map(|days: Ms| NOW - days * DAY),
                ..settled(1, days, in_the_way)
            };
            assert_eq!(!goes(&[one]).is_empty(), may, "{what}");
        }
    }

    /// However long ago it was settled, and however short the disk is.
    #[test]
    fn one_that_may_hold_work_is_neither_deleted_nor_woken_for_it() {
        for in_the_way in [None, Some(5)] {
            let one = settled(1, 90, in_the_way);
            let stays = [
                Settled {
                    has_repository: false,
                    ..one
                },
                Settled {
                    has_work: true,
                    ..one
                },
                Settled {
                    in_reach: false,
                    ..one
                },
            ];
            assert_eq!(goes(&stays), []);
            assert_eq!(goes(&[one]), [1]);
        }
    }

    /// One that never answers does not keep the others from making room.
    #[test]
    fn the_longest_settled_go_first_and_the_silent_last() {
        let mute = Settled {
            was_silent: Some(NOW - DAY / 24),
            ..settled(4, 60, Some(1))
        };
        let of = |sandbox, days| settled(sandbox, days, Some(1));
        assert_eq!(goes(&[mute, of(1, 3), of(2, 30), of(3, 12)]), [2, 3, 1, 4]);
    }

    #[test]
    fn room_is_made_before_the_disk_is_full() {
        assert_eq!(too_much(79, 100, 0), 0);
        assert_eq!(too_much(85, 100, 0), 5);
        assert_eq!(too_much(85, 100, 9), 9, "one more needs that much");
        assert_eq!(too_much(20, 100, 9), 9, "the computer itself is short");
    }

    #[test]
    fn a_stranger_is_asked_about_only_after_a_day() {
        const HOUR: Ms = 60 * 60 * 1000;
        let name = MachineName::new("mine", &[1; 16], 1);
        let listing = Listing {
            machines: vec![machine(&name, HOUR, None)],
            copies: Vec::new(),
        };
        let asked = |now| {
            let sorted = loose(&listing, "mine", &BTreeMap::new(), now);
            sorted.unknown.len()
        };
        assert_eq!([asked(24 * HOUR), asked(25 * HOUR)], [0, 1]);
    }

    #[test]
    fn the_longest_asleep_are_woken_first_and_only_when_due() {
        const DAY: Ms = 24 * 60 * 60 * 1000;
        let ids = [[1; 16], [2; 16], [3; 16], [4; 16]];
        let names = ids.map(|id| MachineName::new("mine", &id, 1));
        let asleep = [Some(3 * DAY), Some(DAY), Some(12 * DAY), None];
        let listing = Listing {
            machines: std::iter::zip(&names, asleep)
                .map(|(name, since)| machine(name, 0, since))
                .collect(),
            copies: Vec::new(),
        };
        let known = std::iter::zip(ids, names)
            .map(|(id, name)| (id, Known::Kept(Some(name))))
            .collect();
        let due = stale(&listing, &known, Duration::from_secs(10 * 86_400), 14 * DAY);
        assert_eq!(due, [ids[1], ids[0]]);
    }
}
