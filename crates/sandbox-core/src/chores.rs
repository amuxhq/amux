//! What the whole of an account's listing asks of whichever device looks,
//! beside the sandboxes in use ([`crate::device`]).

use std::collections::BTreeMap;
use std::time::Duration;

use crate::device::Ms;
use crate::provider::{Listing, Machine, MachineName, Power};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{MachineRef, Power};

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
        }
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
