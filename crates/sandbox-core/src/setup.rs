//! How a repository's setup becomes the disk new sandboxes start from.
//!
//! An agent works out the script in its own chat, and its person says yes.
//! Its disk can't be the one that is copied: it has the person's sign-ins and
//! the agent's half-done work on it. So one device has a clean machine made
//! that runs setup once, takes the person's things off its disk again and
//! keeps that.
//!
//! What was decided is in the shared list ([`Run`]), and what is there is
//! looked at ([`Seen`]); nothing else is remembered, so a device that
//! restarts anywhere carries on.

use serde::{Deserialize, Serialize};

use crate::device::Ms;
use crate::provider::{ProviderError, RunOutput};

/// What is run on the clean machine for [`Next::Save`], before its disk is
/// kept: it takes everything of the person's off it, and looks through the
/// whole disk for what is left of that. Run again, it goes on where it was.
pub const CLEAN: &str = "amux internal sandbox clean";
/// How that exits where something is left, with what and where on its standard
/// error.
pub const UNCLEAN: i32 = 3;

/// What came of [`CLEAN`]: why the disk may not be kept, if it may not.
pub fn cleaned(ran: &RunOutput) -> Result<Option<String>, ProviderError> {
    let said = String::from_utf8_lossy(&ran.stderr).trim().to_owned();
    match ran.exit_code {
        0 => Ok(None),
        UNCLEAN => Ok(Some(said)),
        _ => Err(ProviderError::busy(
            said.lines().last().unwrap_or("it was not cleaned"),
        )),
    }
}

/// How many machines of one run may be lost under it.
pub const LOSSES: u32 = 3;
/// How long after a copy was last tried to be made another is, for a
/// repository whose packages have changed since.
pub const REFRESH: Ms = 24 * 60 * 60_000;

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

/// The clean machine.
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
    /// A chat proposed the script, and is to be told if that does not work.
    pub tells: bool,
}

/// The clean machine, as this device sees it.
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
    /// Something of the person's is on its disk where it should not be.
    Unclean(String),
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
            Seen::Failed(said) | Seen::Unclean(said) => {
                self.keep(|run| run.ends(Ended::Failed, said))
            }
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

/// Whether a copy is made, now that a task on the default branch had to run
/// setup itself. The last one was tried to be made at `began_at`.
pub fn is_refresh_due(run: Option<&Run>, began_at: Ms, now: Ms) -> bool {
    run.is_none_or(|run| !run.is_under_way() && began_at + REFRESH <= now)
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
    fn one_that_does_not_or_leaves_a_secret_is_told_to_its_chat_once() {
        let fails = |_| vec![Seen::Failed("no psql".into())];
        let (run, did) = carried(proposed(), fails);
        assert_eq!((run.ended, &*run.said), (Some(Ended::Failed), "no psql"));
        assert_eq!(did, ["make", "tell no psql"]);
        let leaks = |_| vec![Seen::Ran, Seen::Unclean("a key".into())];
        let (run, did) = carried(proposed(), leaks);
        assert_eq!(run.ended, Some(Ended::Failed));
        assert_eq!(did, ["make", "save", "tell a key"]);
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
    fn a_copy_is_made_afresh_once_a_day_and_one_at_a_time() {
        assert!(is_refresh_due(None, 0, 5));
        let under_way = Run::default();
        assert!(!is_refresh_due(Some(&under_way), 0, 9 * REFRESH));
        let over = Run {
            ended: Some(Ended::Failed),
            ..Run::default()
        };
        assert!(!is_refresh_due(Some(&over), 10, REFRESH));
        assert!(is_refresh_due(Some(&over), 10, REFRESH + 10));
    }
}
