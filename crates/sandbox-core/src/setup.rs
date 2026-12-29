//! How a repository's setup becomes the disk new sandboxes start from, at one
//! provider.
//!
//! An agent works out the script in its own chat, and its person says yes.
//! Its disk can't be the one that is copied: it has the person's sign-ins and
//! the agent's half-done work on it. So a machine no agent is on runs setup
//! once, has the person's things taken off its disk again, and that is kept.
//!
//! The next copy starts from the last where it can ([`Copy::is_brought_on`]):
//! a script skips what is there, so what changed since costs seconds.
//!
//! What was decided is in the shared list ([`Run`]), and what is there is
//! looked at ([`Seen`]); nothing else is remembered, so whichever device is on
//! carries on.

use serde::{Deserialize, Serialize};

use crate::device::Ms;

/// What is run on the machine for [`Next::Save`], before its disk is
/// kept: it takes everything of the person's off it. Run again, it goes on
/// where it was.
pub const CLEAN: &str = "amux internal sandbox clean";

/// How many machines of one run may be lost under it.
pub const LOSSES: u32 = 3;
/// How long after a copy was last tried to be made another is, where the
/// default branch has moved on.
pub const REFRESH: Ms = 24 * 60 * 60_000;
/// How long copies are made from copies. Whatever a script no longer installs
/// stays on them until then.
pub const CLEAN_WITHIN: Ms = 30 * 24 * 60 * 60_000;
/// How long the device that makes a copy may be out of reach before another
/// goes on with it.
pub const AWAY: Ms = 20_000;

/// A sandbox's id.
pub type Id = [u8; 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ended {
    /// There is a copy to start from.
    Ready,
    /// The script does not work, and what was used before is used on.
    Failed,
    /// No machine lasted, or none could be kept, which says nothing of the
    /// script.
    Lost,
}

/// The machine that no agent is on.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Clean {
    pub sandbox: Id,
    /// Setup ran, and its disk is being cleaned and kept.
    pub ran: bool,
}

/// One making of a copy, under way or as it ended: what the shared list has
/// of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Run {
    pub machine: Option<Clean>,
    pub losses: u32,
    pub ended: Option<Ended>,
    /// Why it did not work.
    pub said: String,
    /// A chat is to be told if it does not work.
    pub tells: bool,
}

/// What new sandboxes start from now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copy {
    /// A hash of the script that set it up.
    pub script: String,
    /// When the last one was made that came from no other, and how often that
    /// was brought on since.
    pub clean_at: Ms,
    pub updates: u32,
    /// What that one began as, where the provider says so.
    pub base: Option<String>,
}

/// How things are as the next copy is begun.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Begun<'a> {
    /// A hash of the script it is made with.
    pub script: &'a str,
    /// The last one tried here was not kept.
    pub has_failed: bool,
    /// What a new machine begins as here, where the provider says so.
    pub base: Option<&'a str>,
    /// How often a copy may be brought on here.
    pub updates: Option<u32>,
    /// When something the person shares was last taken away from sandboxes.
    pub taken_away_at: Option<Ms>,
    pub now: Ms,
}

impl Copy {
    /// Whether the next copy is this one with the latest default branch and
    /// its script run again. Else it is made on a new machine.
    pub fn is_brought_on(&self, begun: &Begun<'_>) -> bool {
        let is_newer = self
            .base
            .as_deref()
            .zip(begun.base)
            .is_some_and(|(was, is)| was != is);
        self.script == begun.script
            && !begun.has_failed
            && !is_newer
            && begun.updates.is_none_or(|most| self.updates < most)
            && begun.taken_away_at.is_none_or(|at| at < self.clean_at)
            && begun.now < self.clean_at + CLEAN_WITHIN
    }
}

/// The machine, as this device sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Seen {
    /// It is not in the list yet.
    #[default]
    Unmade,
    /// It is on its way, or at it, or asleep with an answer.
    Unheard,
    Ran,
    Failed(String),
    /// Its disk is kept.
    Kept,
    /// It is gone, or never took what it was told.
    Lost(String),
    /// Setup ran there, and its provider does not keep its disk. Another
    /// machine would come to the same.
    Unkept(String),
}

/// What the device that carries it does now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Write this in the list. A machine it names is made after, so that one
    /// is never there with nothing to account for it.
    Keep(Box<Run>),
    Make(Id),
    /// Have it up until it has said what came of setup.
    Hear(Id),
    /// Clean its disk and keep it as the copy.
    Save(Id),
    /// Tell the chat that proposed it why it does not work, and then ask
    /// [`Run::told`].
    Tell(String),
    Rest,
}

impl Run {
    pub fn is_under_way(&self) -> bool {
        self.ended.is_none()
    }

    /// What to do now. `fresh` is the id of the next machine made for it.
    pub fn next(&self, seen: &Seen, fresh: Id) -> Next {
        match self.ended {
            Some(Ended::Failed) if self.tells => return Next::Tell(self.said.clone()),
            Some(_) => return Next::Rest,
            None => {}
        }
        let Some(machine) = &self.machine else {
            return self.keep(|run| run.machine = Some(Clean::new(fresh)));
        };
        match seen {
            Seen::Kept => self.keep(|run| run.ends(Ended::Ready, "")),
            Seen::Failed(said) => self.keep(|run| run.ends(Ended::Failed, said)),
            Seen::Unkept(said) => self.keep(|run| run.ends(Ended::Lost, said)),
            Seen::Lost(said) => self.keep(|run| {
                run.losses += 1;
                match run.losses < LOSSES {
                    true => run.machine = Some(Clean::new(fresh)),
                    false => run.ends(Ended::Lost, said),
                }
            }),
            // It is not asked again, and its daemon may be gone.
            _ if machine.ran => Next::Save(machine.sandbox),
            Seen::Unmade => Next::Make(machine.sandbox),
            Seen::Unheard => Next::Hear(machine.sandbox),
            Seen::Ran => self.keep(|run| {
                run.machine = Some(Clean {
                    ran: true,
                    ..machine.clone()
                });
            }),
        }
    }

    /// The chat has been told what [`Next::Tell`] says.
    pub fn told(&self) -> Run {
        Run {
            tells: false,
            ..self.clone()
        }
    }

    fn keep(&self, change: impl FnOnce(&mut Run)) -> Next {
        let mut run = self.clone();
        change(&mut run);
        Next::Keep(Box::new(run))
    }

    fn ends(&mut self, how: Ended, said: &str) {
        self.machine = None;
        self.ended = Some(how);
        self.said = said.to_owned();
    }
}

impl Clean {
    fn new(sandbox: Id) -> Clean {
        Clean {
            sandbox,
            ran: false,
        }
    }
}

/// Whether a copy is made for a sandbox that started from what the default
/// branch has moved on from, or from no copy (`has_none`). The last one was
/// tried to be made at `began_at`.
pub fn is_due(run: Option<&Run>, began_at: Ms, has_none: bool, now: Ms) -> bool {
    run.is_none_or(|run| match run.ended {
        None => false,
        // It is gone, or of another size than new machines have now.
        Some(Ended::Ready) if has_none => true,
        Some(_) => began_at + REFRESH <= now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Carries a run to its end, with `seen` saying what comes of the n-th
    /// machine once it was made. Every step is read from the run afresh, as
    /// after a restart. Answers what was done.
    fn carried(mut run: Run, seen: impl Fn(u8) -> Vec<Seen>) -> (Run, Vec<String>) {
        let (mut did, mut now, mut made) = (Vec::new(), Seen::Unmade, 0);
        let mut later = Vec::new();
        for id in 1..50 {
            match run.next(&now, [id; 16]) {
                Next::Keep(next) => {
                    let other = next.machine.as_ref().map(|it| it.sandbox)
                        != run.machine.as_ref().map(|it| it.sandbox);
                    if other {
                        now = Seen::Unmade;
                    }
                    run = *next;
                }
                Next::Make(_) => {
                    made += 1;
                    did.push("make".into());
                    later = seen(made);
                    now = later.remove(0);
                }
                Next::Hear(_) | Next::Save(_) => {
                    did.push(if now == Seen::Unheard { "hear" } else { "save" }.into());
                    now = later.remove(0);
                }
                Next::Tell(said) => {
                    did.push(format!("tell {said}"));
                    run = run.told();
                }
                Next::Rest => return (run, did),
            }
        }
        panic!("it goes on without end: {did:?}");
    }

    fn proposed() -> Run {
        Run {
            tells: true,
            ..Run::default()
        }
    }

    #[test]
    fn a_script_that_works_is_run_once_and_its_disk_kept() {
        let works = |_| vec![Seen::Unheard, Seen::Ran, Seen::Kept];
        let (run, did) = carried(proposed(), works);
        assert_eq!(run.ended, Some(Ended::Ready));
        assert_eq!(did, ["make", "hear", "save"]);
        assert_eq!(run.machine, None);
    }

    #[test]
    fn one_that_does_not_is_told_to_its_chat_once() {
        let fails = |_| vec![Seen::Failed("no psql".into())];
        let (run, did) = carried(proposed(), fails);
        assert_eq!((run.ended, &*run.said), (Some(Ended::Failed), "no psql"));
        assert_eq!(did, ["make", "tell no psql"]);
        // One the repository has itself was nobody's to propose.
        let (_, did) = carried(Run::default(), fails);
        assert_eq!(did, ["make"]);
    }

    #[test]
    fn lost_machines_are_made_again_but_not_without_end() {
        let once = |n| match n {
            1 => vec![Seen::Lost("gone".into())],
            // Lost as its disk was being kept.
            2 => vec![Seen::Ran, Seen::Lost("gone".into())],
            _ => vec![Seen::Ran, Seen::Kept],
        };
        let (run, _) = carried(proposed(), once);
        assert_eq!(run.ended, Some(Ended::Ready));
        let (run, did) = carried(proposed(), |_| vec![Seen::Lost("gone".into())]);
        assert_eq!(run.ended, Some(Ended::Lost));
        assert_eq!(did, ["make"; LOSSES as usize]);
    }

    /// The script worked, and running it again would come to the same.
    #[test]
    fn a_disk_its_provider_does_not_keep_costs_one_machine() {
        let refused = |_| vec![Seen::Ran, Seen::Unkept("its name is too long".into())];
        let (run, did) = carried(proposed(), refused);
        assert_eq!(did, ["make", "save"]);
        assert_eq!(
            (run.ended, &*run.said),
            (Some(Ended::Lost), "its name is too long")
        );
    }

    #[test]
    fn a_copy_is_made_once_a_day_at_most_and_one_at_a_time() {
        assert!(is_due(None, 0, true, 5));
        let under_way = Run::default();
        assert!(!is_due(Some(&under_way), 0, true, 9 * REFRESH));
        let over = |how| Run {
            ended: Some(how),
            ..Run::default()
        };
        for how in [Ended::Ready, Ended::Failed, Ended::Lost] {
            assert!(!is_due(Some(&over(how)), 10, false, REFRESH), "{how:?}");
            assert!(is_due(Some(&over(how)), 10, false, REFRESH + 10), "{how:?}");
        }
        // One that was made and is there no more says nothing against another.
        assert!(is_due(Some(&over(Ended::Ready)), 10, true, 11));
        assert!(!is_due(Some(&over(Ended::Failed)), 10, true, 11));
    }

    /// Every reason to begin anew is one by itself.
    #[test]
    fn a_copy_is_brought_on_unless_something_asks_for_a_clean_one() {
        const DAY: Ms = REFRESH;
        let copy = Copy {
            script: "install".into(),
            clean_at: 10 * DAY,
            updates: 5,
            base: Some("image 1".into()),
        };
        let usual = Begun {
            script: "install",
            has_failed: false,
            base: Some("image 1"),
            updates: Some(6),
            taken_away_at: Some(9 * DAY),
            now: 39 * DAY,
        };
        let table = [
            ("the usual", usual.clone(), true),
            (
                "another script",
                Begun {
                    script: "install more",
                    ..usual.clone()
                },
                false,
            ),
            (
                "the last update failed",
                Begun {
                    has_failed: true,
                    ..usual.clone()
                },
                false,
            ),
            (
                "a newer image",
                Begun {
                    base: Some("image 2"),
                    ..usual.clone()
                },
                false,
            ),
            (
                "a provider that does not say what its machines begin as",
                Begun {
                    base: None,
                    ..usual.clone()
                },
                true,
            ),
            (
                "as deep as the provider goes",
                Begun {
                    updates: Some(5),
                    ..usual.clone()
                },
                false,
            ),
            (
                "a provider with no end to that",
                Begun {
                    updates: None,
                    ..usual.clone()
                },
                true,
            ),
            (
                "a file taken away since",
                Begun {
                    taken_away_at: Some(10 * DAY),
                    ..usual.clone()
                },
                false,
            ),
            (
                "a month old",
                Begun {
                    now: 40 * DAY,
                    ..usual.clone()
                },
                false,
            ),
        ];
        for (what, begun, is_brought_on) in table {
            assert_eq!(copy.is_brought_on(&begun), is_brought_on, "{what}");
        }
    }

    /// Used every day at a provider that takes six updates: a clean one is due
    /// each week, and one a month where there is no such end.
    #[test]
    fn a_chain_of_copies_ends() {
        let made = |updates: Option<u32>| {
            let mut copy = Copy::default();
            let mut clean = Vec::new();
            for day in 1..=60 {
                let now = day * REFRESH;
                let begun = Begun {
                    updates,
                    now,
                    ..Begun::default()
                };
                if day > 1 && copy.is_brought_on(&begun) {
                    copy.updates += 1;
                } else {
                    clean.push(day);
                    copy = Copy {
                        clean_at: now,
                        ..Copy::default()
                    };
                }
            }
            clean
        };
        assert_eq!(made(Some(6)), [1, 8, 15, 22, 29, 36, 43, 50, 57]);
        assert_eq!(made(None), [1, 31]);
    }
}
