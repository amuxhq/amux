//! What the pretend provider does with each call: a function of what it
//! holds, the call and the time. What a machine *is* belongs to whoever
//! carries out the [`Effect`]s: a real daemon in a folder, or a host of a
//! simulated net.
//!
//! It is as awkward as the real ones. A stop takes a while, and a start
//! during it calls it off. A name asked for again answers the machine that
//! is there, and is refused when anything else about the request differs. A
//! machine that slept too long wakes with no memory, under a new boot. And
//! any answer can be lost, or a call take effect long after the caller gave
//! up on it.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use sandbox_core::provider::{
    CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef, Power,
    ProviderError, SavedCopy, Size,
};

/// What makes one pretend provider unlike another.
#[derive(Clone, Debug)]
pub struct Traits {
    pub facts: Facts,
    /// How long between a stop and the machine being asleep.
    pub stopping: Duration,
    /// How long a machine takes to come up on its disk alone. Until then it
    /// is a stock machine, with nothing of its person's on it.
    pub starting: Duration,
    /// Whether that one runs what it is given, as one reached around the
    /// provider's own way to run things does.
    pub runs_early: bool,
    /// How long after a script is done that is answered.
    pub answering: Duration,
    /// How many may be awake at once.
    pub most_awake: usize,
    /// How many starts the plan has in how long, where it counts them: one
    /// refused for want of a place too, though not one over this.
    pub starts_within: Option<(usize, Duration)>,
}

/// A call, as the provider hears it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    List,
    Create {
        name: MachineName,
        from: From,
        size: Size,
        repository: String,
    },
    Start {
        id: MachineRef,
        size: Size,
    },
    Stop {
        id: MachineRef,
    },
    Delete {
        id: MachineRef,
    },
    SetDeadline {
        id: MachineRef,
        from_now: Duration,
    },
    /// May something be run on it: the caller runs it on a yes.
    Run {
        id: MachineRef,
    },
    SaveCopy {
        id: MachineRef,
        name: CopyName,
    },
    DeleteCopy {
        id: CopyRef,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Listing(Listing),
    Machine(Machine),
    Copy(SavedCopy),
    Done,
}

/// What is to happen to the machines themselves, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Make a disk: empty, or another's copied.
    Make {
        id: MachineRef,
        from: Option<CopyRef>,
    },
    /// Its processes stop where they are, and keep their memory.
    Freeze {
        id: MachineRef,
    },
    Thaw {
        id: MachineRef,
    },
    /// Its processes die, with nothing flushed that was not.
    Kill {
        id: MachineRef,
    },
    /// It comes up on its disk alone, as boot number `boot`.
    Boot {
        id: MachineRef,
        boot: u32,
    },
    /// Its disk is put aside, and a stock machine stands in its place.
    Stock {
        id: MachineRef,
    },
    /// Its own disk is back.
    Restore {
        id: MachineRef,
    },
    Erase {
        id: MachineRef,
    },
    /// Save its disk.
    Copy {
        id: MachineRef,
        copy: CopyRef,
    },
    EraseCopy {
        copy: CopyRef,
    },
}

/// What goes wrong with the next call it is meant for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The request never arrives.
    NeverHeard,
    /// It is done, and the answer is lost.
    AnswerLost,
    /// The caller gives up, and it is done this much later.
    Late(Duration),
    /// A list from just before: what sleeps is said to run.
    Behind,
    /// It will not do this, however often it is asked.
    Refused,
}

/// Which call a [`Fault`] is meant for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    List,
    Create,
    Start,
    Stop,
    Delete,
    SetDeadline,
    Run,
    SaveCopy,
    DeleteCopy,
}

impl Call {
    pub fn verb(&self) -> Verb {
        match self {
            Call::List => Verb::List,
            Call::Create { .. } => Verb::Create,
            Call::Start { .. } => Verb::Start,
            Call::Stop { .. } => Verb::Stop,
            Call::Delete { .. } => Verb::Delete,
            Call::SetDeadline { .. } => Verb::SetDeadline,
            Call::Run { .. } => Verb::Run,
            Call::SaveCopy { .. } => Verb::SaveCopy,
            Call::DeleteCopy { .. } => Verb::DeleteCopy,
        }
    }
}

#[derive(Clone, Debug)]
struct Held {
    name: MachineName,
    /// What it was created with: the same name with anything else is refused.
    from: From,
    size: Size,
    repository: String,
    state: State,
    boot: u32,
    deadline: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Until then, a stock machine.
    Starting(Duration),
    Running,
    /// Until then.
    Stopping(Duration),
    /// Since then.
    Asleep(Duration),
}

/// The pretend provider. Times are since whenever its keeper counts from.
#[derive(Clone, Debug)]
pub struct Rules {
    traits: Traits,
    machines: BTreeMap<MachineRef, Held>,
    copies: BTreeMap<CopyRef, CopyName>,
    made: u32,
    faults: VecDeque<(Verb, Fault)>,
    late: Vec<(Duration, Call)>,
    /// The key was revoked, the account is out of credit, or it is down.
    refusing: Option<ProviderError>,
    /// The most memory one machine may have, in GB.
    largest: Option<u32>,
    /// Every machine ever made, to be held against how many should have been.
    pub created: Vec<MachineName>,
    /// Which machine each start that counts was of, and when it was asked for.
    pub starts: Vec<(MachineName, Duration)>,
    /// How often its machines were listed.
    pub looks: usize,
}

fn lost() -> ProviderError {
    ProviderError::busy("no answer")
}

impl Rules {
    pub fn new(traits: Traits) -> Rules {
        Rules {
            traits,
            machines: BTreeMap::new(),
            copies: BTreeMap::new(),
            made: 0,
            faults: VecDeque::new(),
            late: Vec::new(),
            refusing: None,
            largest: None,
            created: Vec::new(),
            starts: Vec::new(),
            looks: 0,
        }
    }

    pub fn traits(&self) -> &Traits {
        &self.traits
    }

    pub fn facts(&self) -> &Facts {
        &self.traits.facts
    }

    /// The next call that is `verb` goes wrong as `fault` says. Several for
    /// one verb go wrong one after another.
    pub fn go_wrong(&mut self, verb: Verb, fault: Fault) {
        self.faults.push_back((verb, fault));
    }

    /// Whether every call that is `verb` and was to go wrong was made.
    pub fn went_wrong(&self, verb: Verb) -> bool {
        self.faults.iter().all(|(of, _)| *of != verb)
    }

    /// So many may be awake at once from now on.
    pub fn allows(&mut self, most_awake: usize) {
        self.traits.most_awake = most_awake;
    }

    /// The account may have no machine with more memory than this.
    pub fn allows_memory(&mut self, gb: u32) {
        self.largest = Some(gb);
    }

    /// What a script came to is told this much after it ended.
    pub fn answers_after(&mut self, answering: Duration) {
        self.traits.answering = answering;
    }

    /// Every call is refused with `error`, until none.
    pub fn refuse(&mut self, error: Option<ProviderError>) {
        self.refusing = error;
    }

    /// The size the machine called `name` runs at.
    pub fn size(&self, name: &MachineName) -> Option<Size> {
        Some(self.machines[&self.id(name)?].size)
    }

    /// How many machines are not asleep.
    pub fn awake(&self) -> usize {
        let states = self.machines.values().map(|held| held.state);
        states
            .filter(|state| !matches!(state, State::Asleep(_)))
            .count()
    }

    /// The machine called `name`, however it is.
    pub fn id(&self, name: &MachineName) -> Option<MachineRef> {
        self.machines
            .iter()
            .find(|(_, held)| held.name == *name)
            .map(|(id, _)| id.clone())
    }

    /// Takes a machine away as the person does in the provider's console,
    /// or the provider does by accident.
    pub fn vanish(&mut self, id: &MachineRef) -> Vec<Effect> {
        match self.machines.remove(id) {
            Some(_) => vec![
                Effect::Kill { id: id.clone() },
                Effect::Erase { id: id.clone() },
            ],
            None => Vec::new(),
        }
    }

    /// Asks the provider for something at `now`.
    pub fn ask(
        &mut self,
        now: Duration,
        call: &Call,
    ) -> (Result<Answer, ProviderError>, Vec<Effect>) {
        let mut effects = self.pass(now);
        if let Some(error) = &self.refusing {
            return (Err(error.clone()), effects);
        }
        let at = self
            .faults
            .iter()
            .position(|(verb, _)| *verb == call.verb());
        match at.and_then(|at| self.faults.remove(at)) {
            Some((_, Fault::NeverHeard)) => (Err(lost()), effects),
            Some((_, Fault::AnswerLost)) => {
                let _ = self.do_it(now, call, &mut effects);
                (Err(lost()), effects)
            }
            Some((_, Fault::Refused)) => {
                let said = "its label is too long".to_owned();
                (Err(ProviderError::Refused { said, plan: None }), effects)
            }
            Some((_, Fault::Late(by))) => {
                self.late.push((now + by, call.clone()));
                (Err(lost()), effects)
            }
            Some((_, Fault::Behind)) => {
                let mut answer = self.do_it(now, call, &mut effects);
                if let Ok(Answer::Listing(listing)) = &mut answer {
                    for machine in &mut listing.machines {
                        (machine.power, machine.asleep_since) = (Power::Running, None);
                    }
                }
                (answer, effects)
            }
            None => {
                let answer = self.do_it(now, call, &mut effects);
                (answer, effects)
            }
        }
    }

    /// When something next happens by itself.
    pub fn next(&self) -> Option<Duration> {
        let machines = self.machines.values().filter_map(|held| match held.state {
            State::Stopping(until) | State::Starting(until) => Some(until),
            State::Running => held.deadline,
            State::Asleep(_) => None,
        });
        machines.chain(self.late.iter().map(|(at, _)| *at)).min()
    }

    /// What has happened by itself by `now`, in the order it did.
    pub fn pass(&mut self, now: Duration) -> Vec<Effect> {
        let mut effects = Vec::new();
        // A machine starts and stops at most twice over in one go, and a
        // late call is made once.
        let most = 3 * self.machines.len() + 4 * self.late.len() + 1;
        let mut passed = 0;
        while let Some(at) = self.next().filter(|at| *at <= now) {
            passed += 1;
            assert!(passed <= most, "something stays due: {self:?}");
            if let Some(first) = self.late.iter().position(|(due, _)| *due == at) {
                let (_, call) = self.late.remove(first);
                let _ = self.do_it(at, &call, &mut effects);
                continue;
            }
            for (id, held) in &mut self.machines {
                match held.state {
                    State::Starting(until) if until == at => {
                        held.state = State::Running;
                        effects.push(Effect::Restore { id: id.clone() });
                    }
                    State::Stopping(until) if until == at => {
                        held.state = State::Asleep(at);
                        effects.push(Effect::Freeze { id: id.clone() });
                    }
                    State::Running if held.deadline == Some(at) => {
                        held.deadline = None;
                        held.state = State::Stopping(at + self.traits.stopping);
                    }
                    _ => {}
                }
            }
        }
        effects
    }

    fn machine(&self, id: &MachineRef, held: &Held) -> Machine {
        let (power, said) = match held.state {
            State::Starting(_) => (Power::Starting, "provisioning"),
            State::Running => (Power::Running, "running"),
            State::Stopping(_) => (Power::Stopping, "archiving"),
            State::Asleep(_) => (Power::Asleep, "archived"),
        };
        Machine {
            id: id.clone(),
            name: held.name.clone(),
            power,
            said: said.into(),
            made_at: None,
            asleep_since: None,
            takes: None,
            repository: held.repository.clone(),
            ran_out: false,
        }
    }

    /// Refuses when one more machine awake would be too many.
    fn room(&mut self, name: &MachineName, size: Size, now: Duration) -> Result<(), ProviderError> {
        if let Some(gb) = self.largest.filter(|gb| size.memory_gb > *gb) {
            return Err(ProviderError::Refused {
                said: format!("memory can't be higher than {gb} GB"),
                plan: None,
            });
        }
        if let Some((most, within)) = self.traits.starts_within {
            let lately = self.starts.iter().map(|(_, at)| *at);
            let lately = lately.filter(|at| *at + within > now);
            if let Some(first) = lately.clone().next().filter(|_| lately.count() >= most) {
                return Err(ProviderError::StartsUsed {
                    retry_after: first + within - now,
                    said: format!("you used all {most} starts"),
                });
            }
        }
        self.starts.push((name.clone(), now));
        if self.awake() < self.traits.most_awake {
            return Ok(());
        }
        Err(ProviderError::TooManyAwake {
            said: format!("only {} may run at once", self.traits.most_awake),
        })
    }

    fn do_it(
        &mut self,
        now: Duration,
        call: &Call,
        effects: &mut Vec<Effect>,
    ) -> Result<Answer, ProviderError> {
        match call {
            Call::List => {
                self.looks += 1;
                Ok(Answer::Listing(Listing {
                    machines: self
                        .machines
                        .iter()
                        .map(|(id, held)| self.machine(id, held))
                        .collect(),
                    copies: self
                        .copies
                        .iter()
                        .map(|(id, name)| SavedCopy {
                            id: id.clone(),
                            name: name.clone(),
                            idle_since: None,
                            disk_bytes: None,
                        })
                        .collect(),
                }))
            }
            Call::Create {
                name,
                from,
                size,
                repository,
            } => {
                if let Some(id) = self.id(name) {
                    let held = &self.machines[&id];
                    if held.from != *from || held.size != *size {
                        return Err(ProviderError::busy(format!(
                            "{name} was asked for with something else"
                        )));
                    }
                    return Ok(Answer::Machine(self.machine(&id, held)));
                }
                self.room(name, *size, now)?;
                let copy = match from {
                    From::Base => None,
                    From::Copy(copy) if self.copies.contains_key(copy) => Some(copy.clone()),
                    From::Copy(_) => return Err(ProviderError::Gone),
                };
                self.made += 1;
                let id = MachineRef(format!("m{}", self.made));
                self.created.push(name.clone());
                effects.push(Effect::Make {
                    id: id.clone(),
                    from: copy,
                });
                effects.push(Effect::Boot {
                    id: id.clone(),
                    boot: 1,
                });
                let held = Held {
                    name: name.clone(),
                    from: from.clone(),
                    size: *size,
                    repository: repository.clone(),
                    state: State::Running,
                    boot: 1,
                    deadline: self.traits.facts.deadline.map(|ahead| now + ahead),
                };
                let machine = self.machine(&id, &held);
                self.machines.insert(id, held);
                Ok(Answer::Machine(machine))
            }
            Call::Start { id, size } => {
                let held = self.machines.get(id).ok_or(ProviderError::Gone)?;
                let (name, state) = (held.name.clone(), held.state);
                if let State::Asleep(_) = state {
                    self.room(&name, *size, now)?;
                }
                let deadline = self.traits.facts.deadline.map(|ahead| now + ahead);
                let memory = self.traits.facts.memory;
                let resizes = self.traits.facts.resizes;
                let held = self.machines.get_mut(id).ok_or(ProviderError::Gone)?;
                // Another size takes a machine that is down, and its memory
                // does not last through that.
                let resized = matches!(state, State::Asleep(_)) && resizes && held.size != *size;
                if resized {
                    held.size = *size;
                }
                match state {
                    State::Running | State::Starting(_) => return Ok(Answer::Done),
                    // Called off before anything stopped.
                    State::Stopping(_) => {}
                    State::Asleep(since)
                        if !resized && memory.is_none_or(|kept| now - since <= kept) =>
                    {
                        effects.push(Effect::Thaw { id: id.clone() });
                    }
                    State::Asleep(_) => {
                        held.boot += 1;
                        effects.push(Effect::Kill { id: id.clone() });
                        effects.push(Effect::Boot {
                            id: id.clone(),
                            boot: held.boot,
                        });
                        if !self.traits.starting.is_zero() {
                            effects.push(Effect::Stock { id: id.clone() });
                            held.state = State::Starting(now + self.traits.starting);
                            held.deadline = deadline;
                            return Ok(Answer::Done);
                        }
                    }
                }
                held.state = State::Running;
                held.deadline = deadline;
                Ok(Answer::Done)
            }
            Call::Stop { id } => {
                let stopping = self.traits.stopping;
                let held = self.machines.get_mut(id).ok_or(ProviderError::Gone)?;
                match held.state {
                    State::Running => held.state = State::Stopping(now + stopping),
                    State::Starting(_) => {
                        return Err(ProviderError::busy("it is starting"));
                    }
                    State::Stopping(_) | State::Asleep(_) => {}
                }
                Ok(Answer::Done)
            }
            Call::Delete { id } => {
                effects.extend(self.vanish(id));
                Ok(Answer::Done)
            }
            Call::SetDeadline { id, from_now } => {
                let held = self.machines.get_mut(id).ok_or(ProviderError::Gone)?;
                held.deadline = Some(now + *from_now);
                Ok(Answer::Done)
            }
            Call::Run { id } => match self.machines.get(id).ok_or(ProviderError::Gone)?.state {
                State::Running => Ok(Answer::Done),
                State::Starting(_) if self.traits.runs_early => Ok(Answer::Done),
                State::Starting(_) | State::Stopping(_) | State::Asleep(_) => {
                    Err(ProviderError::busy("it is not running"))
                }
            },
            Call::SaveCopy { id, name } => {
                if !self.machines.contains_key(id) {
                    return Err(ProviderError::Gone);
                }
                let copy = CopyRef(format!("c-{}", name.0));
                if self.copies.insert(copy.clone(), name.clone()).is_none() {
                    effects.push(Effect::Copy {
                        id: id.clone(),
                        copy: copy.clone(),
                    });
                }
                Ok(Answer::Copy(SavedCopy {
                    id: copy,
                    name: name.clone(),
                    idle_since: None,
                    disk_bytes: None,
                }))
            }
            Call::DeleteCopy { id } => {
                if self.copies.remove(id).is_some() {
                    effects.push(Effect::EraseCopy { copy: id.clone() });
                }
                Ok(Answer::Done)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);
    const SIZE: Size = Size {
        cpus: 2,
        memory_gb: 4,
    };

    fn rules() -> Rules {
        Rules::new(crate::like_boat())
    }

    fn create(name: &str) -> Call {
        Call::Create {
            name: MachineName(name.into()),
            from: From::Base,
            size: SIZE,
            repository: String::new(),
        }
    }

    fn made(rules: &mut Rules, at: Duration, name: &str) -> MachineRef {
        match rules.ask(at, &create(name)).0 {
            Ok(Answer::Machine(machine)) => machine.id,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_create_whose_answer_was_lost_is_found_by_asking_again() {
        let mut rules = rules();
        rules.go_wrong(Verb::Create, Fault::AnswerLost);
        assert!(rules.ask(S, &create("amux-a")).0.is_err());
        made(&mut rules, S * 2, "amux-a");
        assert_eq!(rules.created.len(), 1);
        let bigger = Call::Create {
            name: MachineName("amux-a".into()),
            from: From::Base,
            size: Size {
                cpus: 8,
                memory_gb: 16,
            },
            repository: String::new(),
        };
        assert!(
            rules.ask(S * 3, &bigger).0.is_err(),
            "asked for differently"
        );
    }

    /// A start that comes while it stops calls the stop off, and one that
    /// comes too late for its memory boots it anew.
    #[test]
    fn a_stop_is_slow_and_memory_does_not_last() {
        let mut rules = rules();
        let id = made(&mut rules, S, "amux-a");
        let stop = Call::Stop { id: id.clone() };
        let start = Call::Start {
            id: id.clone(),
            size: SIZE,
        };
        let stopping = rules.traits.stopping;
        rules.ask(S, &stop).0.unwrap();
        assert_eq!(
            rules.ask(S + stopping / 2, &start),
            (Ok(Answer::Done), vec![])
        );

        rules.ask(S * 100, &stop).0.unwrap();
        let asleep = S * 100 + stopping;
        assert_eq!(rules.pass(asleep), [Effect::Freeze { id: id.clone() }]);
        assert_eq!(
            rules.ask(asleep + S, &start).1,
            [Effect::Thaw { id: id.clone() }]
        );

        rules.ask(S * 200, &stop).0.unwrap();
        let later = S * 200 + stopping + rules.traits.facts.memory.unwrap() + S;
        let (_, effects) = rules.ask(later, &start);
        let boot = Effect::Boot {
            id: id.clone(),
            boot: 2,
        };
        let kill = Effect::Kill { id: id.clone() };
        let stock = Effect::Stock { id: id.clone() };
        assert_eq!(effects[1..], [kill, boot, stock]);
        let back = later + rules.traits.starting;
        assert_eq!(rules.pass(back), [Effect::Restore { id }]);
    }

    #[test]
    fn a_late_delete_takes_a_machine_started_since() {
        let mut rules = rules();
        let id = made(&mut rules, S, "amux-a");
        rules.go_wrong(Verb::Delete, Fault::Late(S * 5));
        assert!(
            rules
                .ask(S * 2, &Call::Delete { id: id.clone() })
                .0
                .is_err()
        );
        assert!(rules.pass(S * 6).is_empty());
        assert_eq!(rules.pass(S * 7).last(), Some(&Effect::Erase { id }));
    }
}
