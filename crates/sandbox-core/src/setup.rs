//! How a repository is set up once, so that every later sandbox starts
//! ready: what the device that carries a setup does next, and what a task
//! does about one.
//!
//! A setup goes by trials. Each is a fresh machine no agent was ever on,
//! which runs a script and shows that the project works; the disk of one that
//! does is cleaned and kept as the copy later sandboxes are made from. The
//! first trial is of what is known: the script the person's devices have, or
//! the repository's own. Where that is nothing, or does not do, a chat works
//! a script out, and each it offers gets a trial, until one does or
//! [`TRIES`] did not.
//!
//! What was decided is in the shared list ([`Run`]), and what is there is
//! looked at ([`Seen`]); nothing else is remembered, so a device that
//! restarts anywhere carries on. One device carries a setup from its first
//! step to its last, and no other takes it over.

use serde::{Deserialize, Serialize};

use crate::device::Ms;
use crate::provider::{ProviderError, RunOutput};

/// What is run on a trial's machine for [`Next::Save`], before its disk is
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
        _ => Err(ProviderError::Busy {
            retry_after: None,
            said: said.lines().last().unwrap_or("it was not cleaned").into(),
        }),
    }
}

/// How many of the chat's scripts may fail before tasks start with what
/// works.
pub const TRIES: u32 = 3;
/// How many machines of one setup may be lost under it.
pub const LOSSES: u32 = 3;
/// How long after a copy was made, or was last tried to be, another is made
/// for a repository whose packages have changed since.
pub const REFRESH: Ms = 24 * 60 * 60_000;

/// A sandbox's id.
pub type Id = [u8; 16];

/// A trial: a fresh machine that shows whether a script does.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Trial {
    pub sandbox: Id,
    /// Which of the chat's scripts it tries, counted from one. Zero for what
    /// is known without the chat.
    pub of: u32,
    /// It passed, and its disk is being cleaned and kept.
    pub passed: bool,
}

/// What the chat is still to be told.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum News {
    Passed,
    /// Why, in the words of whatever failed.
    Failed(String),
    /// Its agent stopped with nothing offered and nothing asked.
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ended {
    /// There is a copy to start from.
    Ready,
    /// Tasks start on a bare machine, and are told what did not work.
    GaveUp,
}

/// One repository's setup, under way or as it ended: what the shared list
/// has of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Run {
    /// The sandbox whose chat works the script out, once one does.
    pub chat: Option<Id>,
    pub trial: Option<Trial>,
    /// What is known without the chat had its trial.
    pub looked: bool,
    /// The newest of the chat's scripts that had its trial.
    pub tried: u32,
    /// Of the chat's scripts, how many failed.
    pub failures: u32,
    /// Machines lost under a trial, which says nothing of the script.
    pub losses: u32,
    pub news: Option<News>,
    /// The chat's agent was told once that it stopped too soon, and has
    /// offered nothing since.
    pub nudged: bool,
    /// There is an older copy to go on with, so what fails is left for the
    /// person to ask about.
    pub refreshes: bool,
    pub ended: Option<Ended>,
    /// Why it was given up, or what failed last.
    pub said: String,
}

/// What a trial's sandbox says came of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Outcome {
    /// Nothing says how the repository is set up.
    NoScript,
    Failed(String),
    /// The repository could not be had at all, so no script would do.
    NoRepository(String),
    Passed,
}

/// The trial's sandbox, as this device sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OfTrial {
    /// It is not in the list yet.
    #[default]
    Unmade,
    /// It is on its way, or at it, or asleep with an answer.
    Unheard,
    Said(Outcome),
    /// Its disk is kept.
    Kept,
    /// Something of the person's is on its disk where it should not be.
    Unclean(String),
    /// Its machine is gone, or never took what it was told.
    Lost(String),
}

/// The chat's sandbox, as this device sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OfChat {
    #[default]
    Unmade,
    Unheard,
    /// The person deleted it, its machine is gone, or it could not get the
    /// repository.
    Gone,
    Said {
        /// The newest script it offered, counted from one.
        offered: u32,
        /// Its agent has ended its turn since it was last told anything,
        /// with nothing offered and nothing asked of the person.
        stopped: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Seen {
    pub trial: OfTrial,
    pub chat: OfChat,
}

/// What the device that carries a setup does now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Write this in the list. A sandbox it names is made after, so that one
    /// is never there with nothing to account for it.
    Keep(Box<Run>),
    MakeTrial(Trial),
    /// With what is wrong with what is known. Then ask [`Run::told`].
    MakeChat(Id, Option<News>),
    /// Have this sandbox up until it has said how it stands.
    Hear(Id),
    /// Clean the trial's disk and keep it as the copy.
    Save(Id),
    /// Tell the chat, and then ask [`Run::told`].
    Tell(Id, News),
    /// Nothing, until something changes.
    Rest,
}

impl Run {
    /// A setup that begins with what is known. `chat` is the one that worked
    /// the script out before and is still there: it hears what is wrong with
    /// it now.
    pub fn begin(chat: Option<Id>, tried: u32, refreshes: bool) -> Run {
        Run {
            chat,
            tried,
            refreshes,
            ..Run::default()
        }
    }

    pub fn is_under_way(&self) -> bool {
        self.ended.is_none()
    }

    /// What to do now. `fresh` is the id of the next sandbox made for it.
    pub fn next(&self, seen: &Seen, fresh: Id) -> Next {
        if let Some(trial) = &self.trial {
            return self.of_trial(trial, &seen.trial, fresh);
        }
        // What is known comes first, whoever worked it out.
        if !self.looked {
            return self.tries(0, fresh);
        }
        let Some(chat) = self.chat else {
            return match self.ended {
                Some(_) => Next::Rest,
                None => self.keep(|run| run.chat = Some(fresh)),
            };
        };
        match (seen.chat, &self.news) {
            (OfChat::Unmade, news) => Next::MakeChat(chat, news.clone()),
            (OfChat::Gone, _) if self.ended.is_some() => match self.news {
                Some(_) => self.keep(|run| run.news = None),
                None => Next::Rest,
            },
            (OfChat::Gone, _) => self.keep(|run| {
                run.news = None;
                run.gives_up("the chat that worked it out is gone");
            }),
            (_, Some(news)) => Next::Tell(chat, news.clone()),
            (OfChat::Said { offered, .. }, None) if offered > self.tried => {
                self.tries(offered, fresh)
            }
            // Over: what the chat offers after is tried when it is heard of.
            (_, None) if self.ended.is_some() => Next::Rest,
            (OfChat::Unheard, None) => Next::Hear(chat),
            (OfChat::Said { stopped: false, .. }, None) => Next::Rest,
            (OfChat::Said { stopped: true, .. }, None) if self.nudged => {
                self.keep(|run| run.gives_up("its agent stopped before it worked"))
            }
            (OfChat::Said { stopped: true, .. }, None) => self.keep(|run| {
                run.nudged = true;
                run.news = Some(News::Stopped);
            }),
        }
    }

    /// The chat has been told what [`Next::Tell`] says.
    pub fn told(&self) -> Run {
        Run {
            news: None,
            ..self.clone()
        }
    }

    fn of_trial(&self, trial: &Trial, seen: &OfTrial, fresh: Id) -> Next {
        let of = trial.of;
        match seen {
            OfTrial::Kept => self.keep(|run| {
                run.trial = None;
                run.tried = run.tried.max(of);
                run.ended = Some(Ended::Ready);
                run.said.clear();
                // A chat hears of its own scripts alone.
                run.news = (of > 0).then_some(News::Passed);
            }),
            OfTrial::Unclean(said) => self.keep(|run| run.fails(of, said)),
            OfTrial::Lost(said) => self.keep(|run| {
                run.losses += 1;
                if run.losses < LOSSES {
                    run.trial = Some(Trial::new(fresh, of));
                } else {
                    run.cannot_try(of, said);
                }
            }),
            // It passed once: it is not asked again, and its daemon may be
            // gone.
            _ if trial.passed => Next::Save(trial.sandbox),
            OfTrial::Unmade => Next::MakeTrial(trial.clone()),
            OfTrial::Unheard => Next::Hear(trial.sandbox),
            OfTrial::Said(Outcome::Passed) => self.keep(|run| {
                run.trial = Some(Trial {
                    passed: true,
                    ..trial.clone()
                });
            }),
            OfTrial::Said(Outcome::NoScript) => self.keep(|run| {
                run.trial = None;
                run.said = "nothing in it says how it is set up".to_owned();
            }),
            OfTrial::Said(Outcome::Failed(said)) => self.keep(|run| run.fails(of, said)),
            OfTrial::Said(Outcome::NoRepository(said)) => self.keep(|run| run.cannot_try(of, said)),
        }
    }

    fn keep(&self, change: impl FnOnce(&mut Run)) -> Next {
        let mut run = self.clone();
        change(&mut run);
        Next::Keep(Box::new(run))
    }

    fn tries(&self, of: u32, fresh: Id) -> Next {
        self.keep(|run| {
            run.trial = Some(Trial::new(fresh, of));
            run.looked = true;
            run.nudged = false;
        })
    }

    /// The script `of` did not do.
    fn fails(&mut self, of: u32, said: &str) {
        self.trial = None;
        self.said = said.to_owned();
        self.tried = self.tried.max(of);
        self.news = Some(News::Failed(said.to_owned()));
        if of > 0 {
            self.failures += 1;
        }
        if self.refreshes && of == 0 {
            self.news = None;
            self.ended = Some(Ended::Ready);
        } else if self.failures >= TRIES {
            self.gives_up(said);
        }
    }

    /// The script `of` had no fair trial, and another would go the same way.
    /// It counts as tried, or its chat, which may outlive the setup, would
    /// have machines made for it without end.
    fn cannot_try(&mut self, of: u32, said: &str) {
        self.trial = None;
        self.tried = self.tried.max(of);
        self.news = (of > 0).then(|| News::Failed(said.to_owned()));
        self.gives_up(said);
    }

    /// One that was ready before stays so.
    fn gives_up(&mut self, said: &str) {
        self.said = said.to_owned();
        self.ended = self.ended.or(Some(Ended::GaveUp));
    }
}

impl Trial {
    fn new(sandbox: Id, of: u32) -> Trial {
        Trial {
            sandbox,
            of,
            passed: false,
        }
    }
}

/// What a task whose sandbox has no machine yet does about its repository's
/// setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Start {
    /// Begin a setup, and wait for it.
    Begin,
    Wait,
    /// Start from the copy at its provider.
    FromCopy,
    /// Start on a bare machine, because the setup was given up.
    Regardless,
    /// Start on a bare machine: the person said so.
    Bare,
}

/// Every task starts by this and by nothing else, so none starts before the
/// setup passed, was given up or was skipped. `has_copy` is of the provider
/// the task is on.
pub fn start(run: Option<&Run>, has_copy: bool, skipped: bool) -> Start {
    match run {
        _ if skipped => Start::Bare,
        _ if has_copy => Start::FromCopy,
        Some(run) if run.is_under_way() => Start::Wait,
        Some(run) if run.ended == Some(Ended::GaveUp) => Start::Regardless,
        // It was set up at another provider, or the copy here is gone.
        _ => Start::Begin,
    }
}

/// Whether a new copy is made, now that a task on the default branch found
/// the packages changed since the one there is was made at `made_at`. The
/// last try to began at `began_at`.
pub fn is_refresh_due(run: Option<&Run>, made_at: Ms, began_at: Ms, now: Ms) -> bool {
    !run.is_some_and(Run::is_under_way) && made_at.max(began_at) + REFRESH <= now
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Id = [1; 16];
    const CHAT: Id = [200; 16];

    /// A device carrying a setup, and what it would find. Everything it
    /// decides is read from `run` and `seen` afresh, as after a restart.
    struct Carried {
        run: Run,
        seen: Seen,
        ids: u8,
        did: Vec<String>,
    }

    impl Carried {
        fn new(run: Run) -> Self {
            Carried {
                run,
                seen: Seen::default(),
                ids: 0,
                did: Vec::new(),
            }
        }

        /// Goes on until it waits for something, and answers what for.
        fn goes_on(&mut self) -> Next {
            for _ in 0..50 {
                self.ids += 1;
                let next = self.run.next(&self.seen, [self.ids; 16]);
                match next {
                    Next::Keep(run) => {
                        if run.trial.as_ref().map(|it| it.sandbox)
                            != self.run.trial.as_ref().map(|it| it.sandbox)
                        {
                            self.seen.trial = OfTrial::Unmade;
                        }
                        assert_ne!(*run, self.run, "it writes what is there");
                        self.run = *run;
                    }
                    Next::MakeTrial(trial) => {
                        self.did.push(format!("try {}", trial.of));
                        self.seen.trial = OfTrial::Unheard;
                    }
                    Next::MakeChat(_, news) => {
                        self.did.push(match news {
                            Some(News::Failed(said)) => format!("chat about {said}"),
                            _ => "chat".into(),
                        });
                        self.run = self.run.told();
                        self.seen.chat = OfChat::Said {
                            offered: 0,
                            stopped: false,
                        };
                    }
                    Next::Tell(_, news) => {
                        self.did.push(match news {
                            News::Passed => "passed".into(),
                            News::Failed(said) => format!("failed: {said}"),
                            News::Stopped => "go on".into(),
                        });
                        if let OfChat::Said { stopped, .. } = &mut self.seen.chat {
                            *stopped = false;
                        }
                        self.run = self.run.told();
                    }
                    waits => return waits,
                }
            }
            panic!("it goes on for ever: {:?}", self.did);
        }

        fn trial_says(&mut self, outcome: Outcome) -> Next {
            self.seen.trial = OfTrial::Said(outcome);
            self.goes_on()
        }

        fn chat_offers(&mut self, offered: u32) -> Next {
            self.seen.chat = OfChat::Said {
                offered,
                stopped: false,
            };
            self.goes_on()
        }

        fn is_kept(&mut self) -> Next {
            self.seen.trial = OfTrial::Kept;
            self.goes_on()
        }
    }

    fn failed(said: &str) -> Outcome {
        Outcome::Failed(said.into())
    }

    #[test]
    fn a_repository_that_says_how_is_only_tried() {
        let mut it = Carried::new(Run::default());
        assert_eq!(it.goes_on(), Next::Hear(LOOK));
        assert_eq!(it.trial_says(Outcome::Passed), Next::Save(LOOK));
        assert_eq!(it.is_kept(), Next::Rest);
        assert_eq!(it.did, ["try 0"]);
        assert_eq!(it.run.ended, Some(Ended::Ready));
        assert_eq!(it.run.chat, None);
    }

    #[test]
    fn a_chat_works_it_out_and_hears_what_failed() {
        let mut it = Carried::new(Run::default());
        it.goes_on();
        assert_eq!(it.trial_says(Outcome::NoScript), Next::Rest);
        assert!(it.run.chat.is_some());
        assert!(matches!(it.chat_offers(1), Next::Hear(_)));
        assert_eq!(it.trial_says(failed("no psql")), Next::Rest);
        assert!(matches!(it.chat_offers(2), Next::Hear(_)));
        assert!(matches!(it.trial_says(Outcome::Passed), Next::Save(_)));
        assert_eq!(start(Some(&it.run), false, false), Start::Wait);
        assert_eq!(it.is_kept(), Next::Rest);
        assert_eq!(
            it.did,
            [
                "try 0",
                "chat",
                "try 1",
                "failed: no psql",
                "try 2",
                "passed"
            ]
        );
        assert_eq!(it.run.ended, Some(Ended::Ready));
    }

    /// Three scripts of the chat's fail. Tasks start, and one more script
    /// that a person helped it to is still tried.
    #[test]
    fn it_gives_up_after_three_and_takes_what_comes_after() {
        let mut it = Carried::new(Run::default());
        it.goes_on();
        // Its own script does not count: the chat has had no try yet.
        it.trial_says(failed("old"));
        assert_eq!(it.did, ["try 0", "chat about old"]);
        for script in 1..=TRIES {
            assert_eq!(it.run.ended, None);
            it.chat_offers(script);
            it.trial_says(failed("no psql"));
        }
        assert_eq!(it.run.ended, Some(Ended::GaveUp));
        assert_eq!(it.run.said, "no psql");
        assert_eq!(start(Some(&it.run), false, false), Start::Regardless);
        assert_eq!(it.goes_on(), Next::Rest);
        it.chat_offers(4);
        it.trial_says(Outcome::Passed);
        it.is_kept();
        assert_eq!(it.did.last().unwrap(), "passed");
        assert_eq!(start(Some(&it.run), true, false), Start::FromCopy);
    }

    /// An agent that ends its turn with nothing offered leaves every task
    /// waiting for nobody.
    #[test]
    fn an_agent_that_stops_is_told_to_go_on_once() {
        let stopped = OfChat::Said {
            offered: 0,
            stopped: true,
        };
        let mut it = Carried::new(Run::default());
        it.goes_on();
        it.trial_says(Outcome::NoScript);
        it.seen.chat = stopped;
        assert_eq!(it.goes_on(), Next::Rest);
        assert_eq!(it.did.last().unwrap(), "go on");
        assert_eq!(it.run.ended, None);
        it.seen.chat = stopped;
        it.goes_on();
        assert_eq!(it.run.ended, Some(Ended::GaveUp));
    }

    #[test]
    fn tasks_start_when_the_chat_or_the_repository_is_gone() {
        let mut it = Carried::new(Run::default());
        it.goes_on();
        it.trial_says(Outcome::NoScript);
        it.seen.chat = OfChat::Gone;
        assert_eq!(it.goes_on(), Next::Rest);
        assert_eq!(it.run.ended, Some(Ended::GaveUp));

        let mut it = Carried::new(Run::default());
        it.goes_on();
        let gone = Outcome::NoRepository("not found".into());
        assert_eq!(it.trial_says(gone), Next::Rest);
        assert_eq!(it.run.ended, Some(Ended::GaveUp));
        assert_eq!(it.did, ["try 0"], "no agent is asked to set up nothing");
    }

    /// A machine lost under a trial says nothing of the script, and a
    /// provider that loses every one is not asked for ever.
    #[test]
    fn a_lost_machine_is_made_again_a_few_times() {
        let mut it = Carried::new(Run::default());
        for _ in 0..LOSSES {
            assert!(matches!(it.goes_on(), Next::Hear(_)));
            it.seen.trial = OfTrial::Lost("boat no longer has it".into());
        }
        assert_eq!(it.goes_on(), Next::Rest);
        assert_eq!(it.did, ["try 0"; LOSSES as usize]);
        assert_eq!((it.run.failures, it.run.ended), (0, Some(Ended::GaveUp)));
    }

    /// A chat outlives the setup it was for. What it offered last is not
    /// tried over and over when nothing can try it, and it hears so.
    #[test]
    fn a_script_nothing_can_try_is_not_tried_for_ever() {
        let mut it = Carried::new(Run::default());
        it.goes_on();
        it.trial_says(Outcome::NoScript);
        it.chat_offers(1);
        for _ in 0..LOSSES {
            assert!(matches!(it.goes_on(), Next::Hear(_)));
            it.seen.trial = OfTrial::Lost("boat no longer has it".into());
        }
        assert_eq!(it.goes_on(), Next::Rest);
        it.chat_offers(2);
        let gone = Outcome::NoRepository("GitHub does not have it".into());
        assert_eq!(it.trial_says(gone), Next::Rest);
        assert_eq!(
            it.did[2..],
            [
                "try 1",
                "try 1",
                "try 1",
                "failed: boat no longer has it",
                "try 2",
                "failed: GitHub does not have it",
            ]
        );
        assert_eq!((it.run.failures, it.run.ended), (0, Some(Ended::GaveUp)));
    }

    /// A script that leaves the person's sign-in on the disk has failed like
    /// any other, though everything worked.
    #[test]
    fn a_disk_that_does_not_come_clean_is_no_copy() {
        let mut it = Carried::new(Run::default());
        it.goes_on();
        it.trial_says(Outcome::NoScript);
        it.chat_offers(1);
        it.trial_says(Outcome::Passed);
        it.seen.trial = OfTrial::Unclean("GitHub's sign-in in ~/.npmrc".into());
        it.goes_on();
        assert_eq!(
            it.did.last().unwrap(),
            "failed: GitHub's sign-in in ~/.npmrc"
        );
        assert_eq!((it.run.failures, it.run.ended), (1, None));
    }

    /// A copy made afresh in the background starts no agent on the person's
    /// plan when it fails, and tasks go on with the old one.
    #[test]
    fn a_refresh_that_fails_leaves_everything_as_it_was() {
        let mut it = Carried::new(Run::begin(Some(CHAT), 2, true));
        it.seen.chat = OfChat::Said {
            offered: 2,
            stopped: true,
        };
        assert!(matches!(it.goes_on(), Next::Hear(_)));
        it.trial_says(failed("moved"));
        assert_eq!(it.goes_on(), Next::Rest);
        assert_eq!(it.did, ["try 0"]);
        assert_eq!(it.run.ended, Some(Ended::Ready));
        const DAY: Ms = REFRESH;
        assert!(!is_refresh_due(Some(&it.run), DAY, 9 * DAY, 10 * DAY - 1));
        assert!(is_refresh_due(Some(&it.run), DAY, 9 * DAY, 10 * DAY));
        assert!(!is_refresh_due(Some(&Run::default()), 0, 0, 10 * DAY));
    }

    /// At another provider what is known is tried there, and the chat that
    /// worked it out hears if it does not do.
    #[test]
    fn what_is_known_is_tried_before_the_chat_that_worked_it_out_is_asked() {
        let mut it = Carried::new(Run::begin(Some(CHAT), 2, false));
        it.seen.chat = OfChat::Unheard;
        assert!(matches!(it.goes_on(), Next::Hear(_)));
        assert_eq!(it.did, ["try 0"]);
        it.trial_says(failed("no docker"));
        assert_eq!(it.did, ["try 0", "failed: no docker"]);
        assert_eq!(it.goes_on(), Next::Hear(CHAT));
        assert!(matches!(it.chat_offers(3), Next::Hear(_)));
    }

    #[test]
    fn a_task_starts_by_what_there_is() {
        let run = |ended| Run {
            ended,
            ..Run::default()
        };
        let (ready, gave_up) = (run(Some(Ended::Ready)), run(Some(Ended::GaveUp)));
        for (run, has_copy, skipped, starts) in [
            (None, false, false, Start::Begin),
            (Some(&run(None)), false, false, Start::Wait),
            (Some(&run(None)), false, true, Start::Bare),
            // Being set up again, or refreshed.
            (Some(&run(None)), true, false, Start::FromCopy),
            (Some(&ready), true, false, Start::FromCopy),
            (Some(&ready), false, false, Start::Begin),
            (Some(&gave_up), false, false, Start::Regardless),
            (Some(&gave_up), true, false, Start::FromCopy),
        ] {
            let found = start(run, has_copy, skipped);
            assert_eq!(found, starts, "{run:?} {has_copy} {skipped}");
        }
    }
}
