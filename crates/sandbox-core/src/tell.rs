//! When the person's phones are told that a sandbox can't start until they do
//! something about it.
//!
//! An ended key or a used-up plan stops every sandbox on the account, so it is
//! told once for all of them. The others are about one sandbox. Nothing is
//! told of a sandbox nobody wanted when the trouble was met, nor of a trouble
//! that is over before the wait is. Whoever wanted it may be gone by then:
//! a call is refused at once where waiting gets nowhere.
//!
//! Each device tells for itself, of each account, and forgets what it told
//! when it restarts. What it sends then takes the first one's place on the
//! phone, as another device's does.

use std::collections::{BTreeMap, BTreeSet};

use crate::device::{Ms, Trouble};

/// Whether the person is told of it. amux Pro is not among them: without it
/// nothing is sent.
fn is_told(trouble: Trouble) -> bool {
    trouble.is_hopeless() && trouble != Trouble::NeedsPro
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
    /// What stops each that was wanted as it was met, and since when.
    stopped: BTreeMap<T, (Trouble, Ms)>,
    /// Those told, by the sandbox where it is about one.
    told: BTreeSet<(Trouble, Option<T>)>,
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
    /// `trouble` is what is in the way of `who` now, and `wanted` whether
    /// somebody wants it. `wait` is how long that has to last. Answered with
    /// [`Tell::Now`], whoever asks tells it.
    pub fn stands(
        &mut self,
        who: T,
        trouble: Option<Trouble>,
        wanted: bool,
        wait: Ms,
        now: Ms,
    ) -> Tell {
        let trouble = trouble.filter(|trouble| is_told(*trouble));
        let met = self.stopped.get(&who).filter(|met| Some(met.0) == trouble);
        let since = met.map_or(now, |met| met.1);
        let Some(trouble) = trouble.filter(|_| met.is_some() || wanted) else {
            self.stopped.remove(&who);
            return Tell::Nothing;
        };
        self.stopped.insert(who, (trouble, since));
        let at = since + wait;
        let told = (trouble, (!trouble.is_the_accounts()).then_some(who));
        if self.told.contains(&told) {
            return Tell::Nothing;
        }
        if now < at {
            return Tell::At(at);
        }
        self.told.insert(told);
        Tell::Now
    }

    /// The provider started one, so its key and its plan are good. What it
    /// refused before is over, though another may not have asked since.
    pub fn started(&mut self) {
        self.told.retain(|(trouble, _)| !trouble.is_the_accounts());
        self.stopped
            .retain(|_, (trouble, _)| !trouble.is_the_accounts());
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

    /// Somebody wants `who`, which `stop` stops.
    fn wanted(tells: &mut Tells<u64>, who: u64, stop: Trouble, now: Ms) -> Tell {
        tells.stands(who, Some(stop), true, WAIT, now)
    }

    /// The same, and nobody does.
    fn left(tells: &mut Tells<u64>, who: u64, stop: Trouble, now: Ms) -> Tell {
        tells.stands(who, Some(stop), false, WAIT, now)
    }

    #[test]
    fn a_trouble_is_told_once_after_the_wait_though_whoever_waited_was_refused() {
        let mut tells = Tells::default();
        for stop in [
            Trouble::SignIn,
            Trouble::Plan,
            Trouble::Refused,
            Trouble::NeverAnswered,
            Trouble::Gone,
        ] {
            assert_eq!(wanted(&mut tells, 1, stop, 5_000), Tell::At(35_000));
            assert_eq!(left(&mut tells, 1, stop, 5_001), Tell::At(35_000));
            assert_eq!(left(&mut tells, 1, stop, 34_999), Tell::At(35_000));
            assert_eq!(left(&mut tells, 1, stop, 35_000), Tell::Now, "{stop:?}");
            assert_eq!(left(&mut tells, 1, stop, 35_000), Tell::Nothing);
            assert_eq!(wanted(&mut tells, 1, stop, 1_000_000), Tell::Nothing);
        }
    }

    #[test]
    fn one_that_is_over_by_then_or_that_nobody_wanted_is_not_told() {
        let mut tells = Tells::default();
        for passes in [Trouble::NeedsPro, Trouble::Busy, Trouble::ServerOffline] {
            assert_eq!(wanted(&mut tells, 1, passes, 0), Tell::Nothing);
        }
        assert_eq!(left(&mut tells, 1, Trouble::SignIn, 0), Tell::Nothing);
        assert_eq!(left(&mut tells, 1, Trouble::SignIn, WAIT), Tell::Nothing);
        assert_eq!(
            wanted(&mut tells, 1, Trouble::SignIn, 40_000),
            Tell::At(70_000)
        );
        let over = tells.stands(1, None, true, WAIT, 60_000);
        assert_eq!(over, Tell::Nothing);
        assert_eq!(left(&mut tells, 1, Trouble::SignIn, 70_000), Tell::Nothing);
        assert_eq!(
            wanted(&mut tells, 1, Trouble::SignIn, 80_000),
            Tell::At(110_000)
        );
    }

    #[test]
    fn ten_stopped_by_their_account_are_told_once_by_the_first() {
        for stop in [Trouble::SignIn, Trouble::Plan] {
            let mut tells = Tells::default();
            for who in 0..10 {
                wanted(&mut tells, who, stop, who * 100);
            }
            let told: Vec<u64> = (0..100)
                .flat_map(|step| (0..10).map(move |who| (who, 29_000 + step * 100)))
                .filter(|(who, now)| left(&mut tells, *who, stop, *now) == Tell::Now)
                .map(|(who, _)| who)
                .collect();
            assert_eq!(told, [0], "{stop:?}");
        }
    }

    #[test]
    fn what_is_wrong_with_one_sandbox_is_told_of_each() {
        for stop in [Trouble::Refused, Trouble::NeverAnswered, Trouble::Gone] {
            let mut tells = Tells::default();
            for who in [1, 2] {
                wanted(&mut tells, who, stop, 0);
                assert_eq!(left(&mut tells, who, stop, WAIT), Tell::Now);
            }
        }
    }

    /// The device may still hold the old refusal: nobody has asked since.
    #[test]
    fn a_refusal_from_before_the_account_was_put_right_is_not_told_again() {
        for stop in [Trouble::SignIn, Trouble::Plan] {
            for is_replaced in [true, false] {
                let mut tells = Tells::default();
                tells.account_is_of(7);
                for who in [1, 2] {
                    wanted(&mut tells, who, stop, 0);
                }
                assert_eq!(left(&mut tells, 1, stop, WAIT), Tell::Now);
                match is_replaced {
                    true => tells.account_is_of(8),
                    false => tells.started(),
                }
                for who in [1, 2] {
                    assert_eq!(left(&mut tells, who, stop, WAIT + 1), Tell::Nothing);
                }
            }
        }
    }

    #[test]
    fn it_is_told_again_once_it_was_put_right_and_came_back() {
        fn told(tells: &mut Tells<u64>, stop: Trouble, from: Ms) -> bool {
            tells.stands(1, None, true, WAIT, from);
            wanted(tells, 1, stop, from);
            left(tells, 1, stop, from + WAIT) == Tell::Now
        }
        let mut tells = Tells::default();
        tells.account_is_of(7);
        assert!(told(&mut tells, Trouble::SignIn, 0));
        // Its person asked for it again, and nothing had changed.
        tells.account_is_of(7);
        assert!(!told(&mut tells, Trouble::SignIn, 100_000));
        tells.account_is_of(8);
        assert!(told(&mut tells, Trouble::SignIn, 200_000), "of another key");
        tells.started();
        assert!(
            told(&mut tells, Trouble::SignIn, 300_000),
            "one had started"
        );

        assert!(told(&mut tells, Trouble::NeverAnswered, 400_000));
        // It starts each time, and that is not what is wrong with it.
        tells.started();
        assert!(!told(&mut tells, Trouble::NeverAnswered, 500_000));
        tells.is_up(1);
        assert!(told(&mut tells, Trouble::NeverAnswered, 600_000));
    }
}
