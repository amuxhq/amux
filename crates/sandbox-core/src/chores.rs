//! What the whole of an account's listing asks of whichever device looks,
//! beside the sandboxes in use ([`crate::device`]).

use std::collections::BTreeMap;

use crate::provider::{Listing, Machine, MachineName};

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

/// Sorts the machines marked `mark` by whether a sandbox accounts for them.
/// Anybody else's in the same account are left out.
pub fn loose(listing: &Listing, mark: &str, known: &BTreeMap<[u8; 16], Known>) -> Loose {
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
    loose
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
                })
                .collect(),
            copies: Vec::new(),
        };
        let known = BTreeMap::from([
            (kept, Known::Kept(Some(names[0].clone()))),
            (gone, Known::Deleted),
        ]);
        let loose = loose(&listing, "mine", &known);
        let of = |machines: &[Machine]| -> Vec<MachineName> {
            machines
                .iter()
                .map(|machine| machine.name.clone())
                .collect()
        };
        assert_eq!(of(&loose.deleted), [names[2].clone()]);
        assert_eq!(
            of(&loose.unknown),
            [names[1].clone(), names[3].clone(), names[5].clone()]
        );
    }
}
