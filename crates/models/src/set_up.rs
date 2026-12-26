//! Setting a repository up, carried from step to step by one device that may
//! stop between any two things it does.
//!
//! What decides is the real [`Run`]. The device keeps nothing over a stop but
//! the shared list, which holds that, so each step here reads it afresh and
//! does one thing: what it does may be done and not written down. Around it
//! are the machines that try scripts, each of which may be lost, the chat
//! that works one out, which its person may delete, and the task that waits.
//!
//! The agent in the chat may offer scripts that never work, or stop at any
//! moment with nothing offered. Everything else ends by itself, so a path on
//! which nothing more can happen is one on which the setup is over, or the
//! device waits for nothing.

use std::collections::BTreeMap;

use sandbox_core::setup::{
    Ended, Id, LOSSES, News, Next, OfChat, OfTrial, Outcome, Run, Seen, Start, TRIES, start,
};

use crate::{Machine, Property};

/// A mistake put in on purpose, which the checker must find.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Plant {
    /// A task that waits goes by whether anything is tried at the moment.
    StartsBetweenTrials,
    /// A disk is kept though a secret was found on it.
    KeepsUnclean,
    /// A machine is made before it is written down which one.
    MakesUnwritten,
}

/// A setup's life within its bounds: how often each thing may happen, all
/// told.
#[derive(Clone, Debug)]
pub struct SetUpLife {
    /// The device stops, between two steps or halfway through one.
    pub stops: u8,
    /// A trial's machine is lost.
    pub lost: u8,
    /// Scripts the chat's agent offers.
    pub offers: u8,
    /// The person deletes the chat.
    pub deletes: bool,
    /// There is a copy already, which is made afresh.
    pub refreshes: bool,
    pub plant: Option<Plant>,
}

impl SetUpLife {
    pub fn ci() -> Self {
        Self {
            stops: 2,
            lost: 4,
            offers: 5,
            deletes: true,
            refreshes: false,
            plant: None,
        }
    }

    pub fn nightly() -> Self {
        Self {
            stops: 3,
            lost: 5,
            offers: 6,
            ..Self::ci()
        }
    }

    fn planted(&self, plant: Plant) -> bool {
        self.plant == Some(plant)
    }
}

/// A machine that tries a script.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Trial {
    of: u32,
    /// What it says, once it has.
    came: Option<Outcome>,
    /// The setup wrote a secret somewhere on its disk.
    leaks: bool,
    is_lost: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Chat {
    offered: u32,
    /// The newest script it was told of.
    answered: u32,
    /// Its agent has something to do.
    works: bool,
    deleted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct State {
    run: Run,
    trials: BTreeMap<Id, Trial>,
    chat: Option<(Id, Chat)>,
    /// The disks that were kept, by the machine each was of.
    copies: BTreeMap<Id, Trial>,
    /// The list has one that later sandboxes start from.
    has_copy: bool,
    ids: u8,
    started: Option<Start>,
    /// It started though it was to wait, or from a copy that is not there.
    started_early: bool,
    trials_made: u8,
    /// The device waits for something of the world.
    rests: bool,
    chats_made: u8,
    stops: u8,
    lost: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// The device does what is next, and writes that it did.
    Acts,
    /// It does it, and stops before it wrote so.
    ActsAndStops,
    TrialSays(Id, Outcome, bool),
    TrialLost(Id),
    ChatOffers,
    ChatStops,
    ChatDeleted,
    /// The task that waits looks whether it may start.
    TaskLooks,
}

fn fresh(state: &State) -> Id {
    [state.ids + 1; 16]
}

impl SetUpLife {
    fn seen(&self, s: &State) -> Seen {
        let trial = s.run.trial.as_ref().map(|trial| trial.sandbox);
        let trial = trial.map(|id| match s.trials.get(&id) {
            None => OfTrial::Unmade,
            Some(trial) if trial.is_lost => OfTrial::Lost("lost".into()),
            Some(Trial { came: None, .. }) => OfTrial::Unheard,
            Some(Trial {
                came: Some(came), ..
            }) => OfTrial::Said(came.clone()),
        });
        let chat = match (&s.run.chat, &s.chat) {
            (Some(id), Some((there, chat))) if id == there => match chat.deleted {
                true => OfChat::Gone,
                false => OfChat::Said {
                    offered: chat.offered,
                    stopped: !chat.works && chat.offered <= chat.answered,
                },
            },
            _ => OfChat::Unmade,
        };
        Seen {
            trial: trial.unwrap_or_default(),
            chat,
        }
    }

    /// One thing done. `writes` is whether the device is there to write it.
    fn acts(&self, s: &mut State, writes: bool) -> bool {
        let next = s.run.next(&self.seen(s), fresh(s));
        // Whatever the setup goes by no more is deleted first.
        let current = s.run.trial.as_ref().map(|trial| trial.sandbox);
        s.trials.retain(|id, _| Some(*id) == current);
        s.rests = matches!(next, Next::Rest | Next::Hear(_));
        match next {
            Next::Rest | Next::Hear(_) => return writes,
            Next::Keep(run) => {
                let made = run.trial.as_ref().map(|trial| (trial.sandbox, trial.of));
                if self.planted(Plant::MakesUnwritten)
                    && let Some((id, of)) = made
                {
                    s.trials.entry(id).or_insert_with(|| Trial::new(of));
                }
                if !writes {
                    s.ids += u8::from(self.planted(Plant::MakesUnwritten));
                    return self.planted(Plant::MakesUnwritten);
                }
                if [made.map(|(id, _)| id), run.chat].contains(&Some(fresh(s))) {
                    s.ids += 1;
                }
                s.run = *run;
            }
            Next::MakeTrial(trial) => {
                s.trials_made += 1;
                s.trials.insert(trial.sandbox, Trial::new(trial.of));
            }
            Next::MakeChat(id, _) => {
                s.chats_made += 1;
                let chat = Chat {
                    offered: 0,
                    answered: 0,
                    works: true,
                    deleted: false,
                };
                s.chat = Some((id, chat));
                if writes {
                    s.run = s.run.told();
                }
            }
            Next::Tell(_, news) => {
                if let Some((_, chat)) = &mut s.chat {
                    // Told the same twice, it hears it once.
                    let is_new = chat.answered < s.run.tried || news == News::Stopped;
                    chat.answered = chat.answered.max(s.run.tried);
                    chat.works |= is_new && news != News::Passed;
                }
                if writes {
                    s.run = s.run.told();
                }
            }
            Next::Save(id) => {
                let trial = s.trials[&id].clone();
                let of = match trial {
                    _ if s.copies.contains_key(&id) => OfTrial::Kept,
                    Trial { is_lost: true, .. } => OfTrial::Lost("lost".into()),
                    Trial { leaks: true, .. } if !self.planted(Plant::KeepsUnclean) => {
                        OfTrial::Unclean("a secret".into())
                    }
                    trial => {
                        s.copies.insert(id, trial);
                        OfTrial::Kept
                    }
                };
                if writes {
                    s.has_copy |= of == OfTrial::Kept;
                    let seen = Seen {
                        trial: of,
                        ..Seen::default()
                    };
                    let Next::Keep(run) = s.run.next(&seen, fresh(s)) else {
                        unreachable!("what came of keeping a disk is written");
                    };
                    if run.trial.is_some() {
                        s.ids += 1;
                    }
                    s.run = *run;
                }
            }
        }
        true
    }

    fn alone(s: &mut State) {
        s.rests = false;
    }
}

impl Trial {
    fn new(of: u32) -> Trial {
        Trial {
            of,
            came: None,
            leaks: false,
            is_lost: false,
        }
    }
}

impl Machine for SetUpLife {
    type State = State;
    type Action = Action;

    fn init(&self) -> State {
        State {
            run: Run::begin(None, 0, self.refreshes),
            trials: BTreeMap::new(),
            chat: None,
            copies: BTreeMap::new(),
            has_copy: self.refreshes,
            ids: 0,
            started: None,
            started_early: false,
            trials_made: 0,
            rests: false,
            chats_made: 0,
            stops: 0,
            lost: 0,
        }
    }

    fn actions(&self, s: &State, out: &mut Vec<Action>) {
        if !s.rests {
            out.push(Action::Acts);
            if s.stops < self.stops {
                out.push(Action::ActsAndStops);
            }
        }
        for (id, trial) in &s.trials {
            if trial.is_lost {
                continue;
            }
            if trial.came.is_none() {
                let mut says = |came, leaks| out.push(Action::TrialSays(*id, came, leaks));
                says(Outcome::Passed, false);
                says(Outcome::Passed, true);
                says(Outcome::Failed("no".into()), false);
                if trial.of == 0 {
                    says(Outcome::NoScript, false);
                }
                says(Outcome::NoRepository("no".into()), false);
            }
            if s.lost < self.lost && !s.copies.contains_key(id) {
                out.push(Action::TrialLost(*id));
            }
        }
        if let Some((_, chat)) = &s.chat
            && !chat.deleted
        {
            if chat.works {
                out.push(Action::ChatStops);
                if chat.offered < u32::from(self.offers) {
                    out.push(Action::ChatOffers);
                }
            }
            if self.deletes {
                out.push(Action::ChatDeleted);
            }
        }
        if s.started.is_none() {
            out.push(Action::TaskLooks);
        }
    }

    fn next(&self, state: &State, action: &Action) -> Option<State> {
        let mut s = state.clone();
        match action {
            Action::Acts => {
                self.acts(&mut s, true).then_some(())?;
            }
            Action::ActsAndStops => {
                s.stops += 1;
                self.acts(&mut s, false).then_some(())?;
                // It looks again as it starts.
                Self::alone(&mut s);
            }
            Action::TrialSays(id, came, leaks) => {
                let trial = s.trials.get_mut(id)?;
                (trial.came, trial.leaks) = (Some(came.clone()), *leaks);
                Self::alone(&mut s);
            }
            Action::TrialLost(id) => {
                s.trials.get_mut(id)?.is_lost = true;
                s.lost += 1;
                Self::alone(&mut s);
            }
            Action::ChatOffers => {
                let (_, chat) = s.chat.as_mut()?;
                chat.offered += 1;
                chat.works = false;
                Self::alone(&mut s);
            }
            Action::ChatStops => {
                s.chat.as_mut()?.1.works = false;
                Self::alone(&mut s);
            }
            Action::ChatDeleted => {
                s.chat.as_mut()?.1.deleted = true;
                Self::alone(&mut s);
            }
            Action::TaskLooks => {
                let how = match self.planted(Plant::StartsBetweenTrials) {
                    true if s.run.trial.is_none() => Start::Regardless,
                    _ => start(Some(&s.run), s.has_copy, false),
                };
                (how != Start::Wait).then_some(())?;
                s.started = Some(how);
                s.started_early = match how {
                    Start::FromCopy => !s.has_copy,
                    _ => s.run.ended != Some(Ended::GaveUp),
                };
            }
        }
        Some(s)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always(
                "a task starts only once its repository's setup passed or was given up",
                |_, s: &State| !s.started_early,
            ),
            Property::always(
                "a disk is kept only of a machine that passed, with no secret on it",
                |_, s: &State| {
                    let sound = |trial: &Trial| trial.came == Some(Outcome::Passed) && !trial.leaks;
                    s.copies.values().all(sound)
                },
            ),
            Property::always(
                "no more than one machine tries a script at a time",
                |_, s: &State| s.trials.len() <= 1,
            ),
            Property::always(
                "a setup is given up once as many scripts failed as may",
                |_, s: &State| !s.run.is_under_way() || s.run.failures < TRIES,
            ),
            Property::always(
                "no machine is made again for a script that has had its trials",
                |_, s: &State| {
                    let offered = s.chat.as_ref().map_or(0, |(_, chat)| chat.offered);
                    u32::from(s.trials_made) < 1 + offered + LOSSES
                },
            ),
            Property::always("one chat works a setup out", |_, s: &State| {
                s.chats_made <= 1
            }),
            Property::eventually("a setup ends", |_, s: &State| {
                !s.run.is_under_way() && s.started.is_some()
            }),
            Property::sometimes("a repository's own script sets it up", |_, s: &State| {
                s.run.ended == Some(Ended::Ready) && s.chat.is_none()
            }),
            Property::sometimes(
                "a script that a chat offered sets it up",
                |m: &Self, s: &State| {
                    m.refreshes
                        || s.run.ended == Some(Ended::Ready) && s.run.tried > 0 && s.has_copy
                },
            ),
            Property::sometimes("a setup is given up", |m: &Self, s: &State| {
                m.refreshes || s.run.ended == Some(Ended::GaveUp)
            }),
        ]
    }
}
