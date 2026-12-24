//! What every core says about one step: how long it may work, and what it
//! reports at the step's end. One definition for the daemon, agent, supervisor,
//! relay and path cores, whose drivers report them the same way.

use std::fmt;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

/// How long one step may run on a processor before it is reported. Time
/// spent waiting for one, or for the drive, is not counted: it is the
/// machine's load, which no change to a step cures ([`DumpReason::Waited`]
/// reports it when it is long).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StepBudget {
    pub micros: u64,
}

impl StepBudget {
    /// The daemon's: one step delays every other input for its duration,
    /// and a tenth of a second is a stall a person notices. A full ingest
    /// batch at the performance budget's ceiling of 100 µs a frame takes
    /// about 26 ms, so a step past this is doing something no step should.
    pub const DAEMON: StepBudget = StepBudget { micros: 100_000 };
    /// The agent process's: a step stands between the provider and its
    /// journal.
    pub const AGENT: StepBudget = StepBudget { micros: 10_000 };
    /// The supervisor's: it decides rarely and never under load.
    pub const SUPERVISOR: StepBudget = StepBudget { micros: 10_000 };
    /// No step is timed at all, for a run that must be a function of
    /// its inputs alone: a checker, a simulator, a replay.
    pub const UNLIMITED: StepBudget = StepBudget { micros: u64::MAX };
}

impl Default for StepBudget {
    fn default() -> Self {
        Self::DAEMON
    }
}

/// One cheap invariant a core checks at the end of every step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Check {
    /// A stable token naming the check, `<core>.<name>`: what dumps, reports
    /// and usage events group by, so rewording the sentence does not split
    /// one check's history in two. Lowercase letters, digits, `_` and `.`.
    pub id: &'static str,
    /// The invariant, as the sentence it checks, for people.
    pub sentence: &'static str,
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.sentence)
    }
}

/// A cheap invariant that failed: which one, and what it saw.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Violation {
    pub invariant: Check,
    /// The values that broke it.
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.invariant.sentence, self.detail)
    }
}

/// What a core reports at the end of a step. Only a broken invariant is
/// worth a dump: a step's state and inputs don't say why it was slow, and
/// writing them takes the drive from a machine that may be short of it. A
/// driver logs the other two.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DumpReason {
    /// A cheap invariant failed at the end of a step.
    Violation(Violation),
    /// A step worked longer than its budget.
    OverBudget { slow: SlowStep, budget: StepBudget },
    /// A step within its budget took [`WAITED`] or longer to end: it waited
    /// for the processor or the drive.
    Waited(SlowStep),
}

/// How long a step took, and of what.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlowStep {
    /// From its start to its end.
    pub took_micros: u64,
    /// Of that, how long it ran on a processor, where the system says.
    pub worked_micros: Option<u64>,
    /// The kind of input the step took, when the core names its inputs.
    pub input: Option<&'static str>,
}

/// How long a step may wait before its driver says so: long enough to have
/// held up an answer someone waits for.
const WAITED: Duration = Duration::from_secs(1);

impl DumpReason {
    /// The check that broke, or `None` for a slow step.
    pub fn check(&self) -> Option<Check> {
        match self {
            DumpReason::Violation(violation) => Some(violation.invariant),
            DumpReason::OverBudget { .. } | DumpReason::Waited(_) => None,
        }
    }
}

impl fmt::Display for DumpReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DumpReason::Violation(violation) => write!(f, "an invariant failed: {violation}"),
            DumpReason::OverBudget { slow, budget } => {
                write!(f, "{slow}, over its budget of {} µs", budget.micros)
            }
            DumpReason::Waited(slow) => slow.fmt(f),
        }
    }
}

impl fmt::Display for SlowStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.input {
            Some(input) => write!(f, "{} {input} step", article(input))?,
            None => f.write_str("a step")?,
        }
        write!(f, " took {} µs", self.took_micros)?;
        match self.worked_micros {
            Some(worked) => write!(f, ", {worked} µs of it working"),
            None => Ok(()),
        }
    }
}

/// The article an input kind's name takes in a sentence.
fn article(word: &str) -> &'static str {
    match word.chars().next() {
        Some('A' | 'E' | 'I' | 'O' | 'U' | 'a' | 'e' | 'i' | 'o' | 'u') => "an",
        _ => "a",
    }
}

/// When a step began, by each clock it is judged by.
#[derive(Clone, Copy, Debug)]
pub struct StepStart {
    budget: StepBudget,
    /// None under [`StepBudget::UNLIMITED`].
    clocks: Option<Clocks>,
}

#[derive(Clone, Copy, Debug)]
struct Clocks {
    at: Instant,
    /// Runs on through a sleep, which the monotonic clock may count part
    /// of: when it moved on further than that one did, the step's time was
    /// the machine's absence and not a wait.
    wall: SystemTime,
    /// How long the thread had run on a processor, where the system says.
    worked: Option<Duration>,
}

/// How much further the wall clock may move than the monotonic one across
/// a step before the step is taken to have spanned a sleep: well above the
/// two clocks' drift and an NTP slew over one step, and well below any
/// sleep.
const SLEPT_MARGIN: Duration = Duration::from_secs(1);

impl StepStart {
    /// A step of a core whose steps may work for `budget`, beginning now on
    /// this thread, where it also ends.
    pub fn now(budget: StepBudget) -> Self {
        Self {
            budget,
            clocks: (budget != StepBudget::UNLIMITED).then(|| Clocks {
                at: Instant::now(),
                wall: SystemTime::now(),
                worked: os::system::thread_time().ok(),
            }),
        }
    }

    /// What to report of the step that ends now, having taken `input`.
    fn slow(&self, input: Option<&'static str>) -> Option<DumpReason> {
        let clocks = self.clocks?;
        let took = clocks.at.elapsed();
        // A thread works no longer than passes: a step that was quick needs
        // no other clock read.
        if micros(took) <= self.budget.micros {
            return None;
        }
        let worked = clocks
            .worked
            .and_then(|before| os::system::thread_time().ok()?.checked_sub(before));
        self.judge(&clocks, took, worked, input)
    }

    fn judge(
        &self,
        clocks: &Clocks,
        took: Duration,
        worked: Option<Duration>,
        input: Option<&'static str>,
    ) -> Option<DumpReason> {
        let slow = SlowStep {
            took_micros: micros(took),
            worked_micros: worked.map(micros),
            input,
        };
        if slow
            .worked_micros
            .is_some_and(|worked| worked > self.budget.micros)
        {
            return Some(DumpReason::OverBudget {
                slow,
                budget: self.budget,
            });
        }
        let slept = || {
            SystemTime::now()
                .duration_since(clocks.wall)
                .is_ok_and(|wall| wall.saturating_sub(took) > SLEPT_MARGIN)
        };
        (took >= WAITED && !slept()).then_some(DumpReason::Waited(slow))
    }
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// What the step that began at `started` reports as it ends: `checked`, the
/// core's invariants after it, when they broke, and the step itself when it
/// was slow. `input` names the kind of input it took, for a core that names
/// them.
pub fn finish_step(
    started: StepStart,
    input: Option<&'static str>,
    checked: Result<(), Violation>,
) -> impl Iterator<Item = DumpReason> {
    let slow = started.slow(input);
    checked
        .err()
        .map(DumpReason::Violation)
        .into_iter()
        .chain(slow)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// What a step under the daemon's budget reports, having taken `took`
    /// and worked `worked` of it, on a wall clock that says `wall` passed.
    fn judged(took: Duration, worked: Option<Duration>, wall: Duration) -> Option<DumpReason> {
        let clocks = Clocks {
            at: Instant::now(),
            wall: SystemTime::now() - wall,
            worked: None,
        };
        let started = StepStart {
            budget: StepBudget::DAEMON,
            clocks: Some(clocks),
        };
        started.judge(&clocks, took, worked, Some("Retain"))
    }

    #[test]
    fn a_step_is_over_its_budget_by_what_it_worked_and_not_by_what_it_took() {
        let over = judged(300 * MS, Some(250 * MS), 300 * MS).unwrap();
        assert!(matches!(over, DumpReason::OverBudget { .. }), "{over:?}");
        assert_eq!(
            over.to_string(),
            "a Retain step took 300000 µs, 250000 µs of it working, over its budget of 100000 µs"
        );
        assert_eq!(judged(300 * MS, Some(3 * MS), 300 * MS), None);
        // Where the system doesn't say how long it worked, nor does this.
        assert_eq!(judged(300 * MS, None, 300 * MS), None);
    }

    #[test]
    fn a_long_wait_is_reported_as_one_unless_the_machine_slept() {
        let waited = judged(1_305 * MS, Some(3 * MS), 1_305 * MS).unwrap();
        assert!(matches!(waited, DumpReason::Waited(_)), "{waited:?}");
        assert_eq!(
            waited.to_string(),
            "a Retain step took 1305000 µs, 3000 µs of it working"
        );
        let unsaid = judged(1_305 * MS, None, 1_305 * MS).unwrap();
        assert_eq!(unsaid.to_string(), "a Retain step took 1305000 µs");
        // The wall clock moved on ten seconds further than the step's own
        // clock: the machine was away.
        assert_eq!(judged(1_305 * MS, Some(3 * MS), 11_305 * MS), None);
        // One a little ahead is the clocks' drift, and one set back during
        // the step says nothing.
        assert!(judged(1_305 * MS, None, 1_805 * MS).is_some());
        assert!(judged(1_305 * MS, None, Duration::ZERO).is_some());
    }

    #[test]
    fn a_step_ends_with_a_broken_invariant_whether_or_not_it_is_timed() {
        let broken = || {
            Err(Violation {
                invariant: Check {
                    id: "test.broken",
                    sentence: "nothing breaks",
                },
                detail: "it broke".into(),
            })
        };
        for budget in [StepBudget::DAEMON, StepBudget::UNLIMITED] {
            let reported: Vec<DumpReason> =
                finish_step(StepStart::now(budget), None, broken()).collect();
            assert!(
                matches!(&reported[..], [DumpReason::Violation(_)]),
                "{reported:?}"
            );
            assert_eq!(finish_step(StepStart::now(budget), None, Ok(())).count(), 0);
        }
    }
}
