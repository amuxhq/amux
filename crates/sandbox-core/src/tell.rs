//! When the person's phones are told that a sandbox can't start until they do
//! something about it.
//!
//! An ended key or a used-up plan stops every sandbox on the account, so it is
//! told once for all of them. The other two are about one machine. Nothing is
//! told of a sandbox nobody wants, nor of a trouble that is over before the
//! wait is.
//!
//! Each device tells for itself, of each account, and forgets what it told
//! when it restarts. What it sends then takes the first one's place on the
//! phone, as another device's does.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::device::Ms;

/// What only the person can put right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Stop {
    /// The provider takes the account's key no more.
    Key,
    /// The account's plan allows no more, or has to be paid.
    Plan,
    NeverAnswered,
    Gone,
}

impl Stop {
    pub fn is_of_account(self) -> bool {
        matches!(self, Self::Key | Self::Plan)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tell {
    Now,
    /// Then, if nothing changes.
    At(Ms),
    Nothing,
}

/// What there is to tell of the sandboxes on one account.
#[derive(Clone, Debug)]
pub struct Tells<T> {
    /// What stops each that is wanted, and since when.
    stopped: BTreeMap<T, (Stop, Ms)>,
    /// Those told, by the sandbox where it is about one.
    told: BTreeSet<(Stop, Option<T>)>,
    /// When the account's entry was last written, by the device that did.
    changed_at: Option<i64>,
}

impl<T> Default for Tells<T> {
    fn default() -> Self {
        Self {
            stopped: BTreeMap::new(),
            told: BTreeSet::new(),
            changed_at: None,
        }
    }
}

impl<T: Copy + Ord> Tells<T> {
    /// `stop` is what stops `who` now; none where nobody wants it, or where it
    /// is stopped by nothing of the kind. `wait` is how long that has to last.
    /// Answered with [`Tell::Now`], whoever asks tells it.
    pub fn stands(&mut self, who: T, stop: Option<Stop>, wait: Ms, now: Ms) -> Tell {
        let Some(stop) = stop else {
            self.stopped.remove(&who);
            return Tell::Nothing;
        };
        let held = self.stopped.entry(who).or_insert((stop, now));
        if held.0 != stop {
            *held = (stop, now);
        }
        let at = held.1 + wait;
        let told = (stop, (!stop.is_of_account()).then_some(who));
        if self.told.contains(&told) {
            return Tell::Nothing;
        }
        if now < at {
            return Tell::At(at);
        }
        self.told.insert(told);
        Tell::Now
    }

    /// The provider started one, so its key and its plan are good.
    pub fn started(&mut self) {
        self.told.retain(|(stop, _)| !stop.is_of_account());
    }

    /// `who` is up.
    pub fn is_up(&mut self, who: T) {
        self.told.retain(|(_, of)| *of != Some(who));
    }

    /// The account's entry is of `at`: a later one than before may have
    /// another key.
    pub fn account_is_of(&mut self, at: i64) {
        if self.changed_at.replace(at).is_some_and(|was| was != at) {
            self.started();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: Ms = 30_000;

    #[test]
    fn a_trouble_is_told_once_after_the_wait() {
        let mut tells = Tells::default();
        for stop in [Stop::Key, Stop::Plan, Stop::NeverAnswered, Stop::Gone] {
            let mut stands = |now| tells.stands(1, Some(stop), WAIT, now);
            assert_eq!(stands(5_000), Tell::At(35_000), "{stop:?}");
            assert_eq!(stands(34_999), Tell::At(35_000));
            assert_eq!(stands(35_000), Tell::Now);
            assert_eq!(stands(35_000), Tell::Nothing);
            assert_eq!(stands(1_000_000), Tell::Nothing);
        }
    }

    #[test]
    fn one_that_is_over_or_wanted_no_more_by_then_is_not_told() {
        let mut tells = Tells::default();
        tells.stands(1, Some(Stop::Key), WAIT, 0);
        assert_eq!(tells.stands(1, None, WAIT, 20_000), Tell::Nothing);
        // Wanted again later, it waits as long as any other.
        let again = tells.stands(1, Some(Stop::Key), WAIT, 40_000);
        assert_eq!(again, Tell::At(70_000));
    }

    #[test]
    fn ten_stopped_by_their_account_are_told_once_by_the_first() {
        for stop in [Stop::Key, Stop::Plan] {
            let mut tells = Tells::default();
            for who in 0..10 {
                tells.stands(who, Some(stop), WAIT, who * 100);
            }
            let told: Vec<u64> = (0..100)
                .flat_map(|step| (0..10).map(move |who| (who, 29_000 + step * 100)))
                .filter(|(who, now)| tells.stands(*who, Some(stop), WAIT, *now) == Tell::Now)
                .map(|(who, _)| who)
                .collect();
            assert_eq!(told, [0], "{stop:?}");
        }
    }

    #[test]
    fn what_is_wrong_with_one_machine_is_told_of_each() {
        let mut tells = Tells::default();
        for who in [1, 2] {
            tells.stands(who, Some(Stop::Gone), WAIT, 0);
            let told = tells.stands(who, Some(Stop::Gone), WAIT, WAIT);
            assert_eq!(told, Tell::Now);
        }
    }

    #[test]
    fn it_is_told_again_once_it_was_put_right_and_came_back() {
        fn told(tells: &mut Tells<u64>, stop: Stop, from: Ms) -> bool {
            tells.stands(1, None, WAIT, from);
            tells.stands(1, Some(stop), WAIT, from);
            tells.stands(1, Some(stop), WAIT, from + WAIT) == Tell::Now
        }
        let mut tells = Tells::default();
        tells.account_is_of(7);
        assert!(told(&mut tells, Stop::Key, 0));
        // Its person asked for it again, and nothing had changed.
        tells.account_is_of(7);
        assert!(!told(&mut tells, Stop::Key, 100_000));
        tells.account_is_of(8);
        assert!(told(&mut tells, Stop::Key, 200_000), "of another key");
        tells.started();
        assert!(told(&mut tells, Stop::Key, 300_000), "one had started");

        assert!(told(&mut tells, Stop::NeverAnswered, 400_000));
        // It starts each time, and that is not what is wrong with it.
        tells.started();
        assert!(!told(&mut tells, Stop::NeverAnswered, 500_000));
        tells.is_up(1);
        assert!(told(&mut tells, Stop::NeverAnswered, 600_000));
    }
}
