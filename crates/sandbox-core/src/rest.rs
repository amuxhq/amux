//! When a sandbox goes to sleep, decided by the sandbox itself: it alone
//! sees its agents, its terminals and what its setup is doing, and it may
//! be the only thing of its person's that is on.
//!
//! Going to sleep is in two steps, because the machine may lose its memory
//! there. First the daemon settles: it takes no more messages, stops
//! writing, and records that it ended cleanly, so that a start from disk is
//! read as an ordinary one. Then the machine is stopped, by a command of
//! its own or by a device that sees it rest. From the first step until a
//! device says how the sandbox should be now, it stays at rest.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::device::Ms;

/// How long what an agent left behind keeps the machine up: a command still
/// running after its turn, or a question a sleep would lose.
const LEFT: Ms = 60 * 60_000;
/// How long a terminal keeps it up after it was last used.
const TERMINAL_USED: Ms = 10 * 60_000;
/// How long nothing has gone on where one that is asked to sleep early does.
const EARLY: Duration = Duration::from_secs(60);
/// How often a busy machine tells its provider it is still at work.
const STAY_EVERY: Ms = 5 * 60_000;
/// How many looks a machine that was stopped is given to go down before it
/// is stopped again. Counted, not timed: the clock jumps over a sleep.
const STOP_AGAIN: u32 = 120;

/// What goes on in a sandbox, each as the time that decides it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Work {
    /// An agent is in a turn or starting, setup runs, a terminal has
    /// something running, or a device holds the sandbox awake.
    pub at_work: bool,
    /// The latest moment an agent ended a turn and left a command running.
    pub left_at: Option<Ms>,
    /// The latest moment an agent asked the person something not answered
    /// yet.
    pub asked_at: Option<Ms>,
    pub terminal_used_at: Option<Ms>,
    /// The latest moment a person did something in a preview, sent a
    /// message, or told the sandbox how it should be.
    pub used_at: Option<Ms>,
}

impl Work {
    fn busy(&self, ways: &Ways, now: Ms) -> bool {
        let within = |at: Option<Ms>, long: Ms| at.is_some_and(|at| now < at + long);
        // Asleep with its memory, the turn that asked is still there for the
        // answer.
        let asked = self.asked_at.filter(|_| ways.forgets);
        self.at_work
            || within(self.left_at.max(asked), LEFT)
            || within(self.terminal_used_at, TERMINAL_USED)
    }
}

/// What the sandbox was told of its provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Ways {
    /// How long with nothing going on before it sleeps.
    pub idle: Duration,
    /// It has a command that puts it to sleep.
    pub stops_itself: bool,
    /// It has a command that keeps it up.
    pub stays_awake: bool,
    /// Its memory is not kept for as long as it sleeps.
    pub forgets: bool,
}

/// One thing for the daemon to do. It answers a [`Settle`](Act::Settle)
/// with [`Rest::settled`] and a [`Stop`](Act::Stop) with [`Rest::stopped`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Act {
    /// Take no more messages, stop writing, and record a clean end.
    Settle,
    /// Run the command that puts the machine to sleep.
    Stop,
    /// Clear the record, on the drive, and only then write again.
    Rouse,
    /// Run the command that keeps the machine up.
    StayAwake,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Stage {
    #[default]
    Up,
    Settling,
    /// Settled, and stopped so many looks ago.
    Down(u32),
    /// Settled, with the command that stops it under way.
    Stopping,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rest {
    stage: Stage,
    idle_since: Option<Ms>,
    stayed_at: Option<Ms>,
    /// The person said to sleep now, and it has not since.
    hurried: bool,
    /// Its computer is short of memory, and asks that it sleep if it can.
    early: bool,
}

/// It is going to sleep, and is asked again once it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoingToSleep;

impl Rest {
    /// Whether it has stopped taking messages.
    pub fn resting(&self) -> bool {
        self.stage != Stage::Up
    }

    /// What to do now. Asked about every second.
    pub fn next(&mut self, work: &Work, ways: &Ways, now: Ms) -> Option<Act> {
        let idle = match std::mem::take(&mut self.early) {
            true => ways.idle.min(EARLY),
            false => ways.idle,
        };
        match &mut self.stage {
            Stage::Up if self.hurried && !work.at_work => {
                self.stage = Stage::Settling;
                Some(Act::Settle)
            }
            Stage::Up if work.busy(ways, now) => {
                self.idle_since = None;
                let due = self
                    .stayed_at
                    .is_none_or(|at| !(at..at + STAY_EVERY).contains(&now));
                (ways.stays_awake && due).then(|| {
                    self.stayed_at = Some(now);
                    Act::StayAwake
                })
            }
            Stage::Up => {
                let since = *self.idle_since.get_or_insert(now);
                let since = since.max(work.used_at.unwrap_or(0));
                // A clock that went back starts the wait again.
                if since > now {
                    self.idle_since = Some(now);
                    return None;
                }
                (now - since >= idle.as_millis() as Ms).then(|| {
                    self.stage = Stage::Settling;
                    Act::Settle
                })
            }
            Stage::Settling | Stage::Stopping => None,
            Stage::Down(looks) => {
                *looks += 1;
                (ways.stops_itself && *looks > STOP_AGAIN).then(|| self.stop())
            }
        }
    }

    /// The person says to sleep, whatever was left behind here: it does as
    /// soon as nothing is at work.
    pub fn sleep_now(&mut self) {
        self.hurried = true;
    }

    /// The computer it is on wants its memory: it sleeps now if nothing has
    /// gone on for a minute, and is asked again if something has.
    pub fn sleep_early(&mut self) {
        self.early = true;
    }

    /// The daemon settled, or found something at work after all.
    pub fn settled(&mut self, settled: bool, ways: &Ways) -> Option<Act> {
        if self.stage != Stage::Settling {
            return None;
        }
        if !settled {
            return Some(self.rouse());
        }
        if ways.stops_itself {
            return Some(self.stop());
        }
        self.stage = Stage::Down(0);
        None
    }

    /// The command that stops the machine came back: before it goes down,
    /// or as it comes up again.
    pub fn stopped(&mut self, worked: bool) -> Option<Act> {
        if self.stage != Stage::Stopping {
            return None;
        }
        if !worked {
            // Its links were closed for this, and would be every second.
            self.hurried = false;
            return Some(self.rouse());
        }
        self.stage = Stage::Down(0);
        None
    }

    /// A device says how the sandbox should be now, which is what ends a
    /// rest. One on its way down refuses: roused then, it would be stopped
    /// with no record of a clean end.
    pub fn told(&mut self) -> Result<Option<Act>, GoingToSleep> {
        self.idle_since = None;
        match self.stage {
            Stage::Up => Ok(None),
            Stage::Settling | Stage::Stopping => Err(GoingToSleep),
            Stage::Down(_) => {
                self.hurried = false;
                Ok(Some(self.rouse()))
            }
        }
    }

    fn stop(&mut self) -> Act {
        self.stage = Stage::Stopping;
        Act::Stop
    }

    fn rouse(&mut self) -> Act {
        self.stage = Stage::Up;
        self.idle_since = None;
        self.stayed_at = None;
        Act::Rouse
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Ms = 60_000;

    fn ways(stops_itself: bool) -> Ways {
        Ways {
            idle: Duration::from_secs(120),
            stops_itself,
            stays_awake: true,
            forgets: true,
        }
    }

    /// Looks every second from `from` until it does something, or `until`.
    fn first(rest: &mut Rest, work: &Work, ways: &Ways, from: Ms, until: Ms) -> Option<(Act, Ms)> {
        (from..until)
            .step_by(1_000)
            .find_map(|now| rest.next(work, ways, now).map(|act| (act, now)))
    }

    #[test]
    fn it_sleeps_two_minutes_after_the_last_thing_that_kept_it_up() {
        let ways = Ways {
            stays_awake: false,
            ..ways(true)
        };
        let from = 1_000 * MINUTE;
        let cases = [
            ("nothing", Work::default(), Some(2)),
            (
                "a turn",
                Work {
                    at_work: true,
                    ..Work::default()
                },
                None,
            ),
            (
                "a command left running",
                Work {
                    left_at: Some(from),
                    ..Work::default()
                },
                Some(62),
            ),
            (
                "a question it would forget",
                Work {
                    asked_at: Some(from),
                    ..Work::default()
                },
                Some(62),
            ),
            (
                "a terminal used",
                Work {
                    terminal_used_at: Some(from),
                    ..Work::default()
                },
                Some(12),
            ),
            (
                "a preview used a minute in",
                Work {
                    used_at: Some(from + MINUTE),
                    ..Work::default()
                },
                Some(3),
            ),
        ];
        for (case, work, minutes) in cases {
            let acted = first(&mut Rest::default(), &work, &ways, from, from + 90 * MINUTE);
            let expected = minutes.map(|minutes| (Act::Settle, from + minutes * MINUTE));
            assert_eq!(acted, expected, "{case}");
        }
        let keeps = Ways {
            forgets: false,
            ..ways
        };
        let asked = Work {
            asked_at: Some(from),
            ..Work::default()
        };
        let acted = first(
            &mut Rest::default(),
            &asked,
            &keeps,
            from,
            from + 90 * MINUTE,
        );
        assert_eq!(acted, Some((Act::Settle, from + 2 * MINUTE)));
    }

    /// Nothing the device says while the machine goes down has it write
    /// again: it would then stop with no record of a clean end, and every
    /// device would throw its copy of the chat away.
    #[test]
    fn told_on_its_way_down_it_refuses_and_told_after_it_rouses() {
        let ways = ways(true);
        let mut rest = Rest::default();
        let idle = Work::default();
        first(&mut rest, &idle, &ways, 0, 10 * MINUTE).unwrap();
        assert_eq!(rest.told(), Err(GoingToSleep), "settling");
        assert_eq!(rest.settled(true, &ways), Some(Act::Stop));
        assert_eq!(rest.told(), Err(GoingToSleep), "stopping");
        assert_eq!(rest.stopped(true), None);
        assert!(rest.resting());
        // It slept for a week, and nothing has told it since: it is not for
        // the clock's jump to have it stopped again under a device's feet.
        let week = 7 * 24 * 60 * MINUTE;
        assert_eq!(rest.next(&idle, &ways, week), None);
        assert_eq!(rest.told(), Ok(Some(Act::Rouse)));
        assert_eq!(
            first(&mut rest, &idle, &ways, week, week + 10 * MINUTE),
            Some((Act::Settle, week + 2 * MINUTE)),
            "it is given its two minutes again"
        );
    }

    /// Something was still being written when it first tried, or a device
    /// had news for it: the person was told that it goes to sleep, and a
    /// question would otherwise keep it up for an hour.
    #[test]
    fn told_to_sleep_it_does_whatever_comes_between() {
        let ways = ways(true);
        let mut rest = Rest::default();
        let asked = Work {
            asked_at: Some(0),
            ..Work::default()
        };
        rest.sleep_now();
        assert_eq!(rest.told(), Ok(None));
        assert_eq!(rest.next(&asked, &ways, 0), Some(Act::Settle), "news");
        assert_eq!(rest.settled(false, &ways), Some(Act::Rouse));
        assert_eq!(rest.next(&asked, &ways, 1), Some(Act::Settle), "a write");
    }

    /// Told to sleep, it leaves a question behind but not a turn, and is as
    /// slow as ever to sleep after it was woken.
    #[test]
    fn told_to_sleep_it_waits_only_for_what_is_at_work() {
        let ways = ways(true);
        let mut rest = Rest::default();
        let asked = Work {
            asked_at: Some(0),
            ..Work::default()
        };
        let turn = Work {
            at_work: true,
            ..asked.clone()
        };
        rest.sleep_now();
        rest.next(&turn, &ways, 1_000);
        assert!(!rest.resting());
        assert_eq!(rest.next(&asked, &ways, 2_000), Some(Act::Settle));
        rest.settled(true, &ways);
        rest.stopped(true);
        rest.told().unwrap();
        assert_ne!(rest.next(&asked, &ways, 3_000), Some(Act::Settle));
    }

    #[test]
    fn asked_to_sleep_early_it_does_only_where_it_has_been_idle() {
        let ways = Ways {
            idle: Duration::from_secs(15 * 60),
            ..ways(true)
        };
        let mut rest = Rest::default();
        let working = Work {
            at_work: true,
            ..Work::default()
        };
        let idle = Work::default();
        assert_eq!(rest.next(&idle, &ways, 0), None);
        rest.sleep_early();
        assert_eq!(rest.next(&idle, &ways, MINUTE - 1), None);
        assert_eq!(rest.next(&idle, &ways, MINUTE), None, "it was asked once");
        rest.sleep_early();
        rest.next(&working, &ways, 2 * MINUTE);
        assert!(!rest.resting());
        rest.next(&idle, &ways, 3 * MINUTE);
        rest.sleep_early();
        assert_eq!(rest.next(&idle, &ways, 4 * MINUTE), Some(Act::Settle));
    }

    #[test]
    fn a_stop_that_fails_rouses_it_and_one_that_does_nothing_is_tried_again() {
        let ways = ways(true);
        let idle = Work::default();
        let mut rest = Rest::default();
        first(&mut rest, &idle, &ways, 0, 10 * MINUTE).unwrap();
        rest.settled(true, &ways);
        assert_eq!(rest.stopped(false), Some(Act::Rouse));
        assert!(!rest.resting());

        first(&mut rest, &idle, &ways, 0, 10 * MINUTE).unwrap();
        rest.settled(true, &ways);
        rest.stopped(true);
        let again = first(&mut rest, &idle, &ways, 0, 10 * MINUTE);
        assert_eq!(again.map(|(act, _)| act), Some(Act::Stop));

        // One a device stops waits for it.
        let ways = super::Ways {
            stops_itself: false,
            ..ways
        };
        let mut rest = Rest::default();
        first(&mut rest, &idle, &ways, 0, 10 * MINUTE).unwrap();
        assert_eq!(rest.settled(true, &ways), None);
        assert_eq!(first(&mut rest, &idle, &ways, 0, 60 * MINUTE), None);
        assert!(rest.resting());
    }

    #[test]
    fn it_keeps_itself_up_while_busy_and_not_while_idle() {
        let ways = ways(true);
        let mut rest = Rest::default();
        let working = Work {
            at_work: true,
            ..Work::default()
        };
        let stays = (0..30 * MINUTE)
            .step_by(1_000)
            .filter(|now| rest.next(&working, &ways, *now) == Some(Act::StayAwake))
            .count();
        assert_eq!(stays, 6);
        let after = first(&mut rest, &Work::default(), &ways, 30 * MINUTE, 40 * MINUTE);
        assert_eq!(after, Some((Act::Settle, 32 * MINUTE)));
    }
}
