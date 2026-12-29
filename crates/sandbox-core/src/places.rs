//! Whose turn it is to ask an account for one more machine awake, once it has
//! refused one because as many are as it allows.
//!
//! A provider may count a start it refused against those a person has in an
//! hour or a day ([`Facts::counts_refused`]). There those that wait look at
//! the account's list, which costs nothing, and only the first of them asks
//! again: once fewer machines are up than when it was refused, or after a long
//! while, as the list may leave out what else takes a place, and the person may
//! get more of them. Elsewhere there is no line, and each asks again before
//! long: a server says no while its other programs have its memory, and no
//! list tells when they let go of it.
//!
//! Each device has a line of its own for each account.

use serde::{Deserialize, Serialize};

use crate::device::Ms;
use crate::provider::{Facts, Listing, Power, ProviderError};

/// How long between looks at how many are up.
const LOOK: Ms = 5_000;
/// How long before the first asks again whatever the list says, which doubles
/// each time that is refused. A day of it comes to 27 starts.
const FIRST_WAIT: Ms = 5 * 60_000;
const LONGEST_WAIT: Ms = 60 * 60_000;

/// What one that is to come up may do about it now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Turn {
    /// Ask the provider.
    #[default]
    Ask,
    /// Look at the list, from then on. `why` there is a line, here and below.
    Look { from: Ms, why: ProviderError },
    /// Nothing: another is before it.
    Wait { why: ProviderError },
}

/// Those that wait for a place at one account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places<T> {
    /// The longest waiting first. With none there is nothing to know.
    line: Vec<T>,
    /// Their person has just asked for these.
    pressed: Vec<T>,
    /// The provider's words.
    said: String,
    /// How many were up once the last was refused.
    up: Option<usize>,
    /// Fewer have been since.
    is_free: bool,
    look_at: Ms,
    ask_at: Ms,
    wait: Ms,
}

impl<T> Default for Places<T> {
    fn default() -> Self {
        Self {
            line: Vec::new(),
            pressed: Vec::new(),
            said: String::new(),
            up: None,
            is_free: false,
            look_at: 0,
            ask_at: 0,
            wait: FIRST_WAIT,
        }
    }
}

impl<T: Copy + PartialEq> Places<T> {
    pub fn turn(&self, who: T, now: Ms) -> Turn {
        let said = self.said.clone();
        let why = ProviderError::TooManyAwake { said };
        match self.line.first() {
            None => Turn::Ask,
            Some(_) if self.pressed.contains(&who) => Turn::Ask,
            Some(first) if *first != who => Turn::Wait { why },
            Some(_) if self.is_free || now >= self.ask_at => Turn::Ask,
            Some(_) => Turn::Look {
                from: self.look_at,
                why,
            },
        }
    }

    /// Whose turn it is.
    pub fn first(&self) -> Option<T> {
        self.line.first().copied()
    }

    /// `who` is to come up as well, and it is not its turn.
    pub fn joins(&mut self, who: T) {
        if !self.line.contains(&who) {
            self.line.push(who);
        }
    }

    /// The person asked for `who` just now: it is tried whoever waits.
    pub fn pressed(&mut self, who: T) {
        if !self.line.is_empty() && !self.pressed.contains(&who) {
            self.pressed.push(who);
        }
    }

    /// The provider has as many up as it allows, and refused `who`.
    pub fn refused(&mut self, who: T, said: String, facts: &Facts, now: Ms) {
        if !facts.counts_refused {
            return;
        }
        self.pressed.retain(|one| *one != who);
        // One the list had promised a place says nothing of the long wait.
        if !self.line.is_empty() && !self.is_free && now >= self.ask_at {
            self.wait = (self.wait * 2).min(LONGEST_WAIT);
        }
        self.joins(who);
        self.said = said;
        self.up = None;
        self.is_free = false;
        self.look_at = now;
        self.ask_at = now + self.wait;
    }

    /// The account has this now.
    pub fn listed(&mut self, listing: &Listing, now: Ms) {
        let is_up = |power| !matches!(power, Power::Asleep | Power::Paused | Power::Broken);
        let machines = listing.machines.iter();
        let up = machines.filter(|machine| is_up(machine.power)).count();
        self.is_free |= up < *self.up.get_or_insert(up);
        self.look_at = now + LOOK;
    }

    /// `who` is on its way up. The next may have a place too, which the list
    /// says once it has this one.
    pub fn started(&mut self, who: T, now: Ms) {
        self.leaves(who);
        self.is_free = false;
        self.wait = FIRST_WAIT;
        self.look_at = now + LOOK;
        self.ask_at = now + self.wait;
    }

    /// `who` is in nobody's way for now: it could not be asked for, for
    /// another reason.
    pub fn steps_back(&mut self, who: T) {
        if let Some(at) = self.line.iter().position(|one| *one == who) {
            self.line[at..].rotate_left(1);
        }
    }

    /// `who` is not to come up any more.
    pub fn leaves(&mut self, who: T) {
        self.pressed.retain(|one| *one != who);
        self.line.retain(|one| *one != who);
        if self.line.is_empty() {
            *self = Self::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Ms = 60 * 60_000;

    fn counts() -> Facts {
        let size = crate::provider::Size {
            cpus: 2,
            memory_gb: 4,
        };
        Facts {
            deadline: None,
            sleeps_itself: None,
            stays_awake: None,
            links_with: None,
            idle: std::time::Duration::from_secs(10),
            memory: None,
            touch_every: None,
            counts_refused: true,
            default_size: size,
            sizes: vec![size],
            resizes: false,
            base: None,
            updates: None,
        }
    }

    /// The list never says that a place is free: the person's other machines
    /// have them all.
    #[test]
    fn a_whole_day_of_waiting_asks_a_few_times_and_one_of_them_only() {
        let mut places = Places::default();
        let facts = counts();
        let mut asked = 0;
        for now in (0..24 * HOUR).step_by(1_000) {
            for who in 0..5 {
                match places.turn(who, now) {
                    Turn::Ask => {
                        asked += 1;
                        places.refused(who, String::new(), &facts, now);
                    }
                    Turn::Look { from, .. } if now >= from => {
                        places.listed(&Listing::default(), now);
                    }
                    Turn::Look { .. } => {}
                    Turn::Wait { .. } => places.joins(who),
                }
            }
        }
        assert_eq!(asked, 1 + 26);
    }

    #[test]
    fn what_its_person_presses_is_tried_at_once_and_keeps_its_place() {
        let mut places = Places::default();
        for who in 1..=3 {
            places.refused(who, String::new(), &counts(), 0);
        }
        assert!(matches!(places.turn(3, 1), Turn::Wait { .. }));
        places.pressed(3);
        assert_eq!(places.turn(3, 1), Turn::Ask);
        assert!(matches!(places.turn(2, 1), Turn::Wait { .. }));
        places.refused(3, String::new(), &counts(), 1);
        assert!(matches!(places.turn(3, 2), Turn::Wait { .. }));
        assert_eq!(places.first(), Some(1));
    }
}
