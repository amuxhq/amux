//! The golden harness: recorded or authored facts in, an emission golden,
//! explicit outcomes and the interpreter invariants out.
//!
//! A fixture is a JSON file:
//!
//! ```json
//! {
//!   "about": "what this fixture shows",
//!   "spec": { "agent_id": "a1", "created_at_ms": 1000, "initial_prompt": "fix it",
//!             "provider_args": ["--effort", "low"] },
//!   "recording": { "path": "corpus.jsonl", "format": "claude_io" },
//!   "events": [
//!     { "tick": 1500 },
//!     { "fact": { "channel": "stream", "json": { "type": "ready" } } },
//!     { "input": { "id": "p1", "prompt": { "text": "hello" } },
//!       "expect": { "reply": "accepted", "phase": "WORKING" } },
//!     { "child_input": { "child": "a1b2", "id": "ans1",
//!                        "answer": { "ask": "k", "answer": { "allow": {} } } } },
//!     { "agent_message": { "envelope": "e1", "from": "reviewer", "text": "look" } },
//!     { "rename": { "name": "loud-heron" } },
//!     { "git": { "branch": "fix", "base_branch": "main",
//!                "uncommitted": { "files": 1, "added": 2, "removed": 0 } } },
//!     { "checkpoint": {} }
//!   ],
//!   "end": { "queue_may_remain": false }
//! }
//! ```
//!
//! Recording events, when present, run before the authored ones; authored
//! events that must come first (what the agent process knew before the
//! provider wrote anything, inputs already accepted) go in `"prelude"`, the
//! same shape as `"events"`. The golden is the rendered emission beside the
//! fixture, `<name>.golden`; it is only written when
//! `INTERPRET_UPDATE_GOLDENS=1`, never by an ordinary run. A recorded event
//! that emitted nothing is left out of the golden; its frame number shows
//! the gap.
//!
//! A `child_input` is a person's input to one of the agent's provider
//! subagents, named by the provider's id for it (`child`) and addressed by
//! the agent id derived from it under the spec's agent; one whose body is
//! `"stop_job": {"key": …}` is the daemon's stop of one of the subagent's
//! jobs, which names no kind. A subagent's part
//! of a step prints after the agent's own, each line under `agent
//! sub-<first eight hex digits of its id>`.
//!
//! Each item line ends with the turn it was written in (`turn=3`) when it
//! was written in one, and each turn record the step carries prints on a
//! line of its own (`turn 3 open …`, `turn 3 ended completed …`).
//!
//! Besides the golden and the expectations, every run checks the invariants
//! ([`check_invariants`]) and the checkpoint property: resuming from a
//! checkpoint taken after any prefix of the events and running the rest
//! yields the same items and final snapshot as the uninterrupted run, and a
//! resume re-emits only known keys at their current content.

mod turns;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use prost::Message as _;
use serde::Deserialize;
use serde_json::Value;
use wire::{
    AgentSpec, ClaudeAnswer, CodexAnswer, Envelope, Input, Item, Phase, PromptInput,
    SendInputResponse, SendQueuedNow, Sender, SessionEvent, Snapshot, Step, WithdrawQueued,
    claude_answer, claude_input, codex_input, send_input_response, sender, session_event,
};

pub use self::turns::TurnCoverage;
use crate::serde_pb::{from_hex, to_hex};
use crate::{
    Channel, Checkpoint, Effect, Event, Fact, Interpreter, KeyUse, decode_checkpoint,
    encode_checkpoint,
};

/// The label prefix of an event read from a recording.
const RECORDED: &str = "recorded ";

/// Set to 1 to write goldens instead of comparing against them.
pub const UPDATE_GOLDENS_ENV: &str = "INTERPRET_UPDATE_GOLDENS";

/// What a fixture allows to be left over when its events run out.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndRules {
    /// The fixture ends with prompts still queued on purpose.
    #[serde(default)]
    pub queue_may_remain: bool,
    /// The fixture ends mid-stream on purpose (a recording cut short).
    #[serde(default)]
    pub streams_may_remain: bool,
    /// The fixture ends with a turn still running on purpose.
    #[serde(default)]
    pub turn_may_remain: bool,
}

/// An authored input, in the vocabulary fixtures write. Each kind maps it
/// to its own input arm in [`Interpreter::fixture_input`].
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FixtureInput {
    Prompt {
        text: String,
    },
    Withdraw {
        target: String,
    },
    /// Send a queued prompt into the running turn.
    SendNow {
        target: String,
    },
    Interrupt {},
    Clear {},
    /// `answer` is the kind's answer in JSON: for Claude `{"allow": {}}`,
    /// `{"allow": {"scope": 1}}`, `{"deny": {"note": "…", "stop": true}}`,
    /// `{"approve_plan": {}}`, `{"approve_plan": {"switching": true}}`,
    /// `{"send_back": {"note": "…"}}`,
    /// `{"selected": [0, [1, 2], "typed", null], "notes": ["…", null]}`
    /// (one entry per question: an index, indices, a typed answer, or null
    /// to skip; a lone `"note"` goes on the last question), `{"reply":
    /// {"text": "…", "selected": [...]}}` to reply instead,
    /// `{"form": {"action": "accept", "content": {…}}}`,
    /// `{"link": {"action": "decline"}}`; for Codex
    /// `{"decision": "approve"}` answers an approval, and so does a
    /// question, form, link, `{"plan": {"choice": "start"}}` or
    /// `{"plan": {"choice": "keep_planning", "note": "…"}}`, or
    /// `{"grant": {"read": […], "write": […], "network": true,
    /// "for_session": true}}`.
    Answer {
        ask: String,
        #[serde(default)]
        answer: Value,
    },
    /// Change the model; null restores the launch model.
    Model {
        #[serde(default)]
        model: Option<String>,
    },
    /// A permission by the value the catalogue offers.
    Permission {
        value: String,
    },
    /// A mode by the value the catalogue offers.
    Mode {
        value: String,
    },
    Effort {
        #[serde(default)]
        effort: Option<String>,
    },
    /// Stop one background job by its key: a command, or, sent to a
    /// provider subagent, the subagent itself.
    StopJob {
        key: String,
    },
    /// An encoded Input, hex, for arms the vocabulary above does not name.
    Raw {
        hex: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    #[serde(default)]
    #[allow(dead_code)]
    about: String,
    #[serde(default)]
    spec: FixtureSpec,
    recording: Option<Recording>,
    /// Recordings of the agent's later incarnations, each read after the
    /// one before it ended and the agent was reincarnated.
    #[serde(default)]
    incarnations: Vec<Recording>,
    #[serde(default)]
    prelude: Vec<Value>,
    #[serde(default)]
    events: Vec<Value>,
    #[serde(default)]
    end: EndRules,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureSpec {
    agent_id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    created_at_ms: i64,
    #[serde(default)]
    parent: bool,
    initial_prompt: Option<String>,
    /// The provider arguments the daemon resolved, as a recording's spawn
    /// passed them.
    #[serde(default)]
    provider_args: Vec<String>,
    /// Nobody chose the agent's name, so its provider titles it.
    #[serde(default)]
    unnamed: bool,
    /// The agent program's id, for a kind that runs more than one (ACP).
    #[serde(default)]
    provider: String,
    /// The settings the agent was created with.
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
    /// The session of the chat from outside amux the agent continues.
    continues: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    path: String,
    format: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expect {
    /// Phase in the newest snapshot after this event.
    phase: Option<String>,
    /// accepted | queued | rejected:<REFUSAL> [detail], for this event's input.
    reply: Option<String>,
    /// Input ids queued in the newest snapshot, in order; a steered entry
    /// reads `<id>(steered)`.
    queue: Option<Vec<String>>,
    /// Open ask keys in the newest snapshot, in order.
    asks: Option<Vec<String>>,
    /// Envelope ids of agent messages still pending after this event.
    pending: Option<Vec<String>>,
    /// working_on in the newest snapshot; null for none.
    #[serde(default, deserialize_with = "present")]
    working_on: Option<Value>,
    /// false, or {"turn_id": n, "last_message_key": "k"}: the turn this
    /// event's step reports ended, and the newest key of its record's
    /// answer ("" for none).
    turn_end: Option<Value>,
    /// Item keys this event emitted, in order.
    items: Option<Vec<String>>,
    /// Effect lines this event produced, rendered as in the golden.
    effects: Option<Vec<String>>,
    /// This event emitted nothing to the journal.
    silent: Option<bool>,
}

/// Keeps an explicit JSON null distinct from an absent key.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

#[allow(clippy::large_enum_variant)]
enum Action {
    Event(Event),
    Checkpoint,
    /// The agent's next incarnation starts from the state the last one
    /// left.
    Reincarnate,
}

struct Scripted {
    label: String,
    action: Action,
    expect: Option<Expect>,
}

struct Frame {
    label: String,
    step: Step,
    effects: Vec<Effect>,
    /// The pending agent-message set after this frame.
    pending: Vec<Vec<u8>>,
    /// The check the step broke, if any.
    broken: Option<crate::checks::Violation>,
}

/// What [`run_golden`] found.
#[derive(Debug)]
pub struct GoldenReport {
    pub fixture: PathBuf,
    /// The emission as rendered now.
    pub rendered: String,
    /// The committed golden, if any.
    pub golden: Option<String>,
    /// The golden was rewritten because updates were requested.
    pub updated: bool,
    /// Broken invariants and checkpoint-property failures.
    pub violations: Vec<String>,
    /// Unmet expectations, fixture errors and golden mismatches.
    pub failures: Vec<String>,
}

impl GoldenReport {
    pub fn is_ok(&self) -> bool {
        self.violations.is_empty() && self.failures.is_empty()
    }

    /// Panics with everything wrong, for use in tests.
    #[track_caller]
    pub fn assert_ok(&self) {
        if self.is_ok() {
            return;
        }
        let mut message = format!("{} failed\n", self.fixture.display());
        for violation in &self.violations {
            let _ = writeln!(message, "  invariant: {violation}");
        }
        for failure in &self.failures {
            let _ = writeln!(message, "  {failure}");
        }
        panic!("{message}");
    }

    fn fail(fixture: &Path, failure: String) -> Self {
        Self {
            fixture: fixture.to_owned(),
            rendered: String::new(),
            golden: None,
            updated: false,
            violations: Vec::new(),
            failures: vec![failure],
        }
    }
}

/// Commits interpreter steps the way the owning daemon does: an order once
/// per new key, a revision per record: what a replay's steps read as in a
/// client's session.
#[derive(Clone, Default)]
pub struct Committer {
    pub revision: u64,
    next_order: u64,
    /// Each key's order and the turn it was first written in, both kept
    /// from its first commit.
    orders: HashMap<String, (u64, u64)>,
    revisions: HashMap<String, u64>,
}

impl Committer {
    /// The agent's own part of a step, as the daemon files it under the
    /// agent. Its subagents' parts go to a committer of their own each
    /// ([`Committer::commit_agent`]), as the daemon files each under its
    /// subagent with orders and revisions of its own.
    pub fn commit(&mut self, step: &Step) -> Vec<SessionEvent> {
        self.commit_parts(&step.items, &step.appends, step.snapshot.as_ref())
    }

    /// One provider subagent's part of a step, under the subagent.
    pub fn commit_agent(&mut self, part: &wire::AgentStep) -> Vec<SessionEvent> {
        self.commit_parts(&part.items, &part.appends, part.snapshot.as_ref())
    }

    fn commit_parts(
        &mut self,
        items: &[Item],
        appends: &[wire::Append],
        snapshot: Option<&Snapshot>,
    ) -> Vec<SessionEvent> {
        let event = |of| SessionEvent { of: Some(of) };
        let mut out = Vec::new();
        for item in items {
            self.revision += 1;
            let (order, turn) = *self.orders.entry(item.key.clone()).or_insert_with(|| {
                self.next_order += 1;
                (self.next_order, item.turn)
            });
            self.revisions.insert(item.key.clone(), self.revision);
            let mut item = item.clone();
            item.order = order;
            item.turn = turn;
            item.revision = self.revision;
            out.push(event(session_event::Of::Item(item)));
        }
        for append in appends {
            self.revision += 1;
            let base = self
                .revisions
                .insert(append.key.clone(), self.revision)
                .unwrap_or(0);
            let mut append = append.clone();
            append.base_revision = base;
            append.revision = self.revision;
            out.push(event(session_event::Of::Append(append)));
        }
        if let Some(snapshot) = snapshot {
            self.revision += 1;
            let mut snapshot = snapshot.clone();
            snapshot.revision = self.revision;
            out.push(event(session_event::Of::Snapshot(snapshot)));
        }
        out
    }
}

/// One fixture event as the interpreter answered it: the input it carried,
/// if any, the step it emitted and the verdicts it replied.
#[derive(Clone, Debug)]
pub struct Replayed {
    pub label: String,
    pub input: Option<Input>,
    pub step: Step,
    pub replies: Vec<(Vec<u8>, SendInputResponse)>,
    /// The catalogue this frame wrote, with its hash, when it wrote one.
    pub catalogue: Option<(Vec<u8>, wire::Catalogue)>,
    /// The check the step broke, if any.
    pub broken: Option<crate::checks::Violation>,
}

/// Runs one fixture through interpreter `I` and returns its emission, frame
/// by frame, the initial frame first: what the view goldens replay through
/// the session model.
pub fn replay<I: Interpreter>(fixture: &Path) -> Result<Vec<Replayed>, String> {
    let text =
        std::fs::read_to_string(fixture).map_err(|error| format!("read fixture: {error}"))?;
    let parsed: Fixture =
        serde_json::from_str(&text).map_err(|error| format!("parse fixture: {error}"))?;
    let script = script::<I>(fixture, &parsed)?;
    let spec = spec::<I>(&parsed.spec);
    let frames = execute::<I>(&spec, &script, None)?;
    let mut inputs = script.iter().filter_map(|scripted| match &scripted.action {
        Action::Event(Event::Input(input)) => Some((scripted.label.as_str(), input.clone())),
        _ => None,
    });
    let mut next_input = inputs.next();
    Ok(frames
        .into_iter()
        .map(|frame| {
            let input = match &next_input {
                Some((label, _)) if *label == frame.label => next_input
                    .take()
                    .map(|(_, input)| input)
                    .inspect(|_| next_input = inputs.next()),
                _ => None,
            };
            let replies = frame
                .effects
                .iter()
                .filter_map(|effect| match effect {
                    Effect::Reply { input_id, verdict } => {
                        Some((input_id.clone(), verdict.clone()))
                    }
                    _ => None,
                })
                .collect();
            let named = named_catalogue(&frame.step);
            let catalogue = frame.effects.iter().find_map(|effect| match effect {
                Effect::WriteBlob { hash, bytes } if Some(hash.as_slice()) == named => Some((
                    hash.clone(),
                    wire::Catalogue::decode(bytes.as_slice()).unwrap_or_default(),
                )),
                _ => None,
            });
            Replayed {
                label: frame.label,
                input,
                step: frame.step,
                replies,
                catalogue,
                broken: frame.broken,
            }
        })
        .collect())
}

/// A fixture as the events it feeds an interpreter, for tests that drive
/// one themselves.
pub struct FixtureScript {
    pub spec: AgentSpec,
    /// Each event with its label, in order; `None` is a checkpoint the
    /// fixture takes there.
    pub events: Vec<(String, Option<Event>)>,
}

/// Reads one fixture for interpreter `I` without running it.
pub fn fixture_script<I: Interpreter>(fixture: &Path) -> Result<FixtureScript, String> {
    let text =
        std::fs::read_to_string(fixture).map_err(|error| format!("read fixture: {error}"))?;
    let parsed: Fixture =
        serde_json::from_str(&text).map_err(|error| format!("parse fixture: {error}"))?;
    let events = script::<I>(fixture, &parsed)?
        .into_iter()
        .map(|scripted| {
            let event = match scripted.action {
                Action::Event(event) => Some(event),
                Action::Checkpoint | Action::Reincarnate => None,
            };
            (scripted.label, event)
        })
        .collect();
    Ok(FixtureScript {
        spec: spec::<I>(&parsed.spec),
        events,
    })
}

/// Runs a fixture's events through interpreter `I` until one emits a step
/// `until` accepts, and returns the state at that point with the fixture's
/// spec; None when no step does. For tests that take a fixture to a moment
/// and drive the interpreter on from there.
pub fn run_until<I: Interpreter>(
    fixture: &Path,
    until: impl Fn(&Step) -> bool,
) -> Result<Option<(I::State, AgentSpec)>, String> {
    let script = fixture_script::<I>(fixture)?;
    let (mut state, _) = I::initial(&script.spec);
    for (_, event) in script.events {
        let Some(event) = event else {
            continue;
        };
        if until(&I::step(&mut state, event).step) {
            return Ok(Some((state, script.spec)));
        }
    }
    Ok(None)
}

/// Runs one fixture through interpreter `I` and reads its turns: what they
/// are made of, and every turn invariant the run broke.
pub fn turn_coverage<I: Interpreter>(fixture: &Path) -> Result<TurnCoverage, String> {
    let text =
        std::fs::read_to_string(fixture).map_err(|error| format!("read fixture: {error}"))?;
    let parsed: Fixture =
        serde_json::from_str(&text).map_err(|error| format!("parse fixture: {error}"))?;
    let script = script::<I>(fixture, &parsed)?;
    let frames = execute::<I>(&spec::<I>(&parsed.spec), &script, None)?;
    let steps: Vec<&Step> = frames.iter().map(|frame| &frame.step).collect();
    Ok(turns::check_turns::<I>(
        &steps,
        |index| format!("frame {index} ({})", frames[index].label),
        &parsed.end,
    ))
}

/// Runs one fixture through interpreter `I` and checks its golden, its
/// expectations, the invariants and the checkpoint property. With
/// [`UPDATE_GOLDENS_ENV`] set to 1 it writes the golden instead of
/// comparing against it.
pub fn run_golden<I: Interpreter>(fixture: &Path) -> GoldenReport {
    let update = std::env::var(UPDATE_GOLDENS_ENV).is_ok_and(|value| value == "1");
    golden_run::<I>(fixture, update)
}

/// [`run_golden`], told whether to write the golden rather than read the
/// switch: a test of the comparison itself compares even while the goldens
/// are being re-recorded.
pub(crate) fn golden_run<I: Interpreter>(fixture: &Path, update: bool) -> GoldenReport {
    let text = match std::fs::read_to_string(fixture) {
        Ok(text) => text,
        Err(error) => return GoldenReport::fail(fixture, format!("read fixture: {error}")),
    };
    let parsed: Fixture = match serde_json::from_str(&text) {
        Ok(parsed) => parsed,
        Err(error) => return GoldenReport::fail(fixture, format!("parse fixture: {error}")),
    };
    let script = match script::<I>(fixture, &parsed) {
        Ok(script) => script,
        Err(error) => return GoldenReport::fail(fixture, error),
    };
    let spec = spec::<I>(&parsed.spec);

    let mut report = GoldenReport {
        fixture: fixture.to_owned(),
        rendered: String::new(),
        golden: None,
        updated: false,
        violations: Vec::new(),
        failures: Vec::new(),
    };

    let frames = match execute::<I>(&spec, &script, None) {
        Ok(frames) => frames,
        Err(error) => return GoldenReport::fail(fixture, error),
    };
    report.rendered = render::<I>(&frames);

    let steps = frames
        .iter()
        .map(|frame| frame.step.clone())
        .collect::<Vec<_>>();
    report.violations = check_invariants::<I>(&steps, &parsed.end);
    // The checks the live agent judges every step by.
    report
        .violations
        .extend(frames.iter().enumerate().filter_map(|(index, frame)| {
            let broken = frame.broken.as_ref()?;
            Some(format!(
                "frame {index} ({}): {}: {}",
                frame.label, broken.invariant.id, broken.detail
            ))
        }));
    report.violations.extend(check_resumes(&frames));
    report.failures = check_expectations::<I>(&frames, &script);

    // The checkpoint property, at every prefix of a short script and at the
    // telling ones of a long one.
    let whole = merge(&frames);
    for at in checkpoint_points(&script) {
        match execute::<I>(&spec, &script, Some(at)) {
            Ok(resumed) => {
                if let Some(problem) = check_resumes(&resumed).into_iter().next() {
                    report
                        .violations
                        .push(format!("checkpoint after event {at}: {problem}"));
                }
                if let Some(difference) = whole.difference(&merge(&resumed)) {
                    report.violations.push(format!(
                        "resuming from a checkpoint after event {at} diverges: {difference}"
                    ));
                }
            }
            Err(error) => report
                .violations
                .push(format!("checkpoint after event {at}: {error}")),
        }
    }

    let golden_path = fixture.with_extension("golden");
    if update {
        match std::fs::write(&golden_path, &report.rendered) {
            Ok(()) => report.updated = true,
            Err(error) => report.failures.push(format!("write golden: {error}")),
        }
        report.golden = Some(report.rendered.clone());
    } else {
        match std::fs::read_to_string(&golden_path) {
            Ok(golden) => {
                if golden != report.rendered {
                    report.failures.push(format!(
                        "emission differs from {}:\n{}",
                        golden_path.display(),
                        first_difference(&golden, &report.rendered)
                    ));
                }
                report.golden = Some(golden);
            }
            Err(_) => report.failures.push(format!(
                "no golden at {}; review the emission and write it with {UPDATE_GOLDENS_ENV}=1",
                golden_path.display()
            )),
        }
    }
    report
}

fn spec<I: Interpreter>(spec: &FixtureSpec) -> AgentSpec {
    AgentSpec {
        name_given: !spec.unnamed,
        agent_id: spec
            .agent_id
            .as_deref()
            .unwrap_or("agent")
            .as_bytes()
            .to_vec(),
        kind: I::KIND as i32,
        name: spec.name.clone(),
        created_at_ms: spec.created_at_ms,
        incarnation: 1,
        provider_args: spec.provider_args.clone(),
        provider: spec.provider.clone(),
        config: (spec.model.is_some() || spec.effort.is_some() || spec.mode.is_some()).then(|| {
            wire::EffectiveConfig {
                settings: Some(wire::AgentSettings {
                    model: spec.model.clone(),
                    effort: spec.effort.clone(),
                    mode: spec.mode.clone(),
                    ..Default::default()
                }),
                ..Default::default()
            }
        }),
        parent: spec.parent.then(|| wire::AgentRef {
            host_id: b"parent-host".to_vec(),
            agent_id: b"parent".to_vec(),
        }),
        fork: spec.continues.as_ref().map(|session| wire::ForkFrom {
            session: session.clone(),
            outside: true,
            ..Default::default()
        }),
        bootstrap: spec.initial_prompt.as_ref().map(|text| wire::Bootstrap {
            of: Some(wire::bootstrap::Of::Prompt(wire::PromptSubmission {
                input_id: b"initial".to_vec(),
                prompt: Some(prompt(text)),
                ..Default::default()
            })),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn script<I: Interpreter>(fixture: &Path, parsed: &Fixture) -> Result<Vec<Scripted>, String> {
    let host = spec::<I>(&parsed.spec).agent_id;
    let mut script = Vec::new();
    for (index, value) in parsed.prelude.iter().enumerate() {
        script.push(
            scripted::<I>(&host, value).map_err(|error| format!("prelude {index}: {error}"))?,
        );
    }
    let recordings = parsed
        .recording
        .iter()
        .map(|recording| (false, recording))
        .chain(
            parsed
                .incarnations
                .iter()
                .map(|recording| (true, recording)),
        );
    for (reincarnate, recording) in recordings {
        if reincarnate {
            script.push(Scripted {
                label: format!("reincarnate for {}", recording.format),
                action: Action::Reincarnate,
                expect: None,
            });
        }
        let path = fixture
            .parent()
            .unwrap_or(Path::new("."))
            .join(&recording.path);
        let bytes = std::fs::read(&path)
            .map_err(|error| format!("read recording {}: {error}", path.display()))?;
        for (index, event) in I::recording(&recording.format, &bytes)?
            .into_iter()
            .enumerate()
        {
            // A recording names a subagent by the provider's id for it.
            let event = match event {
                Event::ChildInput {
                    agent_id,
                    input_id,
                    of,
                } => Event::ChildInput {
                    agent_id: crate::subagent_id(&host, &String::from_utf8_lossy(&agent_id)),
                    input_id,
                    of,
                },
                event => event,
            };
            script.push(Scripted {
                label: format!("{RECORDED}{index}: {}", event_label(&event)),
                action: Action::Event(event),
                expect: None,
            });
        }
    }
    for (index, value) in parsed.events.iter().enumerate() {
        script
            .push(scripted::<I>(&host, value).map_err(|error| format!("event {index}: {error}"))?);
    }
    Ok(script)
}

/// One authored event. `host` is the fixture's agent id, under which a
/// `child_input` names its subagent by the provider's id for it.
fn scripted<I: Interpreter>(host: &[u8], value: &Value) -> Result<Scripted, String> {
    let Value::Object(object) = value else {
        return Err("an event is an object".into());
    };
    let mut action_keys = object
        .keys()
        .filter(|key| !matches!(key.as_str(), "expect" | "note"));
    let (Some(key), None) = (action_keys.next(), action_keys.next()) else {
        return Err(format!("an event has exactly one action: {value}"));
    };
    let body = &object[key];
    let expect = object
        .get("expect")
        .map(|expect| serde_json::from_value::<Expect>(expect.clone()))
        .transpose()
        .map_err(|error| format!("expect: {error}"))?;
    let label = format!("{key} {body}");
    let action = match key.as_str() {
        "tick" => Action::Event(Event::Tick {
            at_ms: body.as_i64().ok_or("tick takes milliseconds")?,
        }),
        "fact" => Action::Event(Event::Fact(fact(body)?)),
        "input" => Action::Event(Event::Input(input_of::<I>(body)?)),
        "child_input" => {
            let mut body = body
                .as_object()
                .cloned()
                .ok_or("a child input is an object")?;
            let child = body
                .remove("child")
                .and_then(|child| child.as_str().map(str::to_owned))
                .ok_or("a child input names its subagent by the provider's id, `child`")?;
            // A stop is the daemon's, which names no kind; any other input
            // is a person's, of the agent's kind.
            let (input_id, of) = match body.get("stop_job") {
                Some(stop) => {
                    let id = body
                        .get("id")
                        .and_then(Value::as_str)
                        .ok_or("a child input has a string id")?;
                    let key = stop
                        .get("key")
                        .and_then(Value::as_str)
                        .ok_or("a child's stop_job names its job's key")?;
                    (
                        id.as_bytes().to_vec(),
                        wire::child_input::Of::StopJob(wire::StopJob {
                            key: key.to_owned(),
                        }),
                    )
                }
                None => {
                    let input = input_of::<I>(&Value::Object(body))?;
                    (input.input_id.clone(), wire::child_input::Of::Input(input))
                }
            };
            Action::Event(Event::ChildInput {
                agent_id: crate::subagent_id(host, &child),
                input_id,
                of,
            })
        }
        "agent_message" => Action::Event(Event::AgentMessage(agent_message(body)?)),
        "rename" => Action::Event(Event::Rename {
            name: body
                .get("name")
                .and_then(Value::as_str)
                .ok_or("rename takes a name")?
                .to_owned(),
        }),
        "provider_exit" => Action::Event(Event::ProviderExit {
            code: body
                .get("code")
                .and_then(Value::as_i64)
                .map(|code| code as i32),
            signal: body
                .get("signal")
                .and_then(Value::as_i64)
                .map(|signal| signal as i32),
        }),
        "daemon_lost" => Action::Event(Event::DaemonLost),
        "exiting" => {
            let word = body.as_str().ok_or("exiting takes a cause")?;
            let cause = wire::ExitCause::from_str_name(&format!(
                "EXIT_CAUSE_{}",
                word.to_ascii_uppercase().replace(' ', "_")
            ))
            .ok_or_else(|| format!("no exit cause is named {word}"))?;
            Action::Event(Event::Exiting(wire::IncarnationEnd {
                cause: cause as i32,
                detail: None,
                ..Default::default()
            }))
        }
        "stop" => Action::Event(Event::StopRequested),
        "signed_in" => Action::Event(Event::SignedIn),
        "git" => Action::Event(Event::Git(git_of(body)?)),
        "checkpoint" => Action::Checkpoint,
        "reincarnate" => Action::Reincarnate,
        other => return Err(format!("unknown action {other:?}")),
    };
    Ok(Scripted {
        label,
        action,
        expect,
    })
}

/// A repository's facts as a fixture writes them; null outside one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureGit {
    branch: Option<String>,
    base_branch: Option<String>,
    uncommitted: Option<FixtureTotals>,
    on_branch: Option<FixtureTotals>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureTotals {
    files: u32,
    added: u32,
    removed: u32,
}

fn git_of(body: &Value) -> Result<Option<wire::Git>, String> {
    let Some(git) = serde_json::from_value::<Option<FixtureGit>>(body.clone())
        .map_err(|error| format!("git: {error}"))?
    else {
        return Ok(None);
    };
    let totals = |totals: Option<FixtureTotals>| {
        totals.map(|totals| wire::ChangeTotals {
            files: totals.files,
            added: totals.added,
            removed: totals.removed,
        })
    };
    Ok(Some(wire::Git {
        checkout: None,
        branch: git.branch,
        base_branch: git.base_branch,
        uncommitted: totals(git.uncommitted),
        on_branch: totals(git.on_branch),
        pushed: false,
    }))
}

/// A hash's first four bytes, which tell catalogues apart in a golden.
fn short_hash(hash: &[u8]) -> String {
    crate::to_hex(&hash[..hash.len().min(4)])
}

/// A snapshot's repository facts in a golden.
fn git_label(git: &wire::Git) -> String {
    let totals = |totals: &Option<wire::ChangeTotals>| {
        totals.as_ref().map_or("-".to_owned(), |totals| {
            format!("{}f+{}-{}", totals.files, totals.added, totals.removed)
        })
    };
    format!(
        "git(branch={} base={} uncommitted={} on_branch={})",
        git.branch.as_deref().unwrap_or("-"),
        git.base_branch.as_deref().unwrap_or("-"),
        totals(&git.uncommitted),
        totals(&git.on_branch)
    )
}

fn fact(body: &Value) -> Result<Fact, String> {
    let channel =
        serde_json::from_value::<Channel>(body.get("channel").cloned().unwrap_or_default())
            .map_err(|error| format!("fact channel: {error}"))?;
    let payload = match (body.get("json"), body.get("text")) {
        (Some(json), None) => serde_json::to_vec(json).expect("json serializes"),
        (None, Some(Value::String(text))) => text.clone().into_bytes(),
        _ => return Err("a fact has either json or text".into()),
    };
    Ok(Fact { channel, payload })
}

fn input_of<I: Interpreter>(body: &Value) -> Result<Input, String> {
    let mut object = body.as_object().cloned().ok_or("an input is an object")?;
    let id = object
        .remove("id")
        .and_then(|id| id.as_str().map(str::to_owned))
        .ok_or("an input has a string id")?;
    let input: FixtureInput =
        serde_json::from_value(Value::Object(object)).map_err(|error| format!("input: {error}"))?;
    let input_id = id.into_bytes();
    match &input {
        FixtureInput::Raw { hex } => {
            let bytes = from_hex(hex)?;
            let mut decoded = Input::decode(bytes.as_slice()).map_err(|error| error.to_string())?;
            decoded.input_id = input_id;
            Ok(decoded)
        }
        other => I::fixture_input(input_id, other)
            .ok_or_else(|| format!("{:?} has no input for {other:?}", I::KIND)),
    }
}

/// An agent message as its daemon hands it over: the envelope with the
/// sender the daemon set.
fn agent_message(body: &Value) -> Result<Envelope, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Message {
        envelope: String,
        #[serde(default)]
        from: String,
        text: String,
    }
    let message: Message =
        serde_json::from_value(body.clone()).map_err(|error| format!("agent_message: {error}"))?;
    Ok(Envelope {
        id: message.envelope.into_bytes(),
        from: Some(Sender {
            value: Some(sender::Value::Agent(wire::AgentSender {
                agent: Some(wire::AgentRef {
                    host_id: b"host".to_vec(),
                    agent_id: message.from.clone().into_bytes(),
                }),
                name: message.from,
            })),
        }),
        to: None,
        body: Some(wire::envelope::Body::Message(wire::MessageBody {
            text: message.text,
            attachments: Vec::new(),
        })),
        cannot_answer: false,
    })
}

fn prompt(text: &str) -> PromptInput {
    PromptInput {
        text: text.to_owned(),
        attachments: Vec::new(),
        experimental: Default::default(),
    }
}

/// A queue entry as goldens and expectations name it: its input id, marked
/// when it was sent into the running turn and awaits its reflection.
fn queue_label(entry: &wire::QueuedInput) -> String {
    if entry.steer {
        format!("{}(steered)", display_id(&entry.input_id))
    } else {
        display_id(&entry.input_id)
    }
}

fn send_now(target: &str) -> SendQueuedNow {
    SendQueuedNow {
        queued_input_id: target.as_bytes().to_vec(),
    }
}

fn withdraw(target: &str) -> WithdrawQueued {
    WithdrawQueued {
        queued_input_id: target.as_bytes().to_vec(),
    }
}

fn claude_answer(ask: &str, answer: &Value) -> Option<ClaudeAnswer> {
    let text = |value: &Value, key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let of = if let Some(allow) = answer.get("allow") {
        claude_answer::Of::Permission(wire::PermissionAnswer {
            of: Some(wire::permission_answer::Of::Allow(wire::PermissionAllow {
                scope: allow
                    .get("scope")
                    .and_then(Value::as_u64)
                    .map(|scope| scope as u32),
            })),
        })
    } else if let Some(deny) = answer.get("deny") {
        claude_answer::Of::Permission(wire::PermissionAnswer {
            of: Some(wire::permission_answer::Of::Deny(wire::PermissionDeny {
                note: text(deny, "note"),
                stop: deny.get("stop").and_then(Value::as_bool).unwrap_or(false),
            })),
        })
    } else if let Some(approve) = answer.get("approve_plan") {
        // `switching` agrees to the switch the ask offers.
        let switching = approve
            .get("switching")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        claude_answer::Of::Plan(wire::PlanAnswer {
            choice: if switching {
                wire::PlanChoice::StartSwitching
            } else {
                wire::PlanChoice::Start
            } as i32,
            note: None,
        })
    } else if answer.get("selected").is_some() {
        claude_answer::Of::Question(question_answer(answer))
    } else if let Some(reply) = answer.get("reply") {
        claude_answer::Of::Reply(reply_instead(reply))
    } else if let Some(link) = answer.get("link") {
        claude_answer::Of::Link(wire::LinkAnswer {
            action: wire::FormAction::from_str_name(&format!(
                "FORM_ACTION_{}",
                text(link, "action").to_uppercase()
            ))? as i32,
        })
    } else if let Some(form) = answer.get("form") {
        claude_answer::Of::Form(wire::FormAnswer {
            action: wire::FormAction::from_str_name(&format!(
                "FORM_ACTION_{}",
                text(form, "action").to_uppercase()
            ))? as i32,
            content_json: form
                .get("content")
                .map(|content| content.to_string().into_bytes())
                .unwrap_or_default(),
        })
    } else {
        let send_back = answer.get("send_back")?;
        claude_answer::Of::Plan(wire::PlanAnswer {
            choice: wire::PlanChoice::KeepPlanning as i32,
            note: Some(text(send_back, "note")).filter(|note| !note.is_empty()),
        })
    };
    Some(ClaudeAnswer {
        ask_key: ask.to_owned(),
        of: Some(of),
    })
}

/// The shared fixture vocabulary as a Claude input.
pub fn claude_input(input_id: Vec<u8>, input: &FixtureInput) -> Option<Input> {
    use claude_input::Of;
    let of = match input {
        FixtureInput::Prompt { text } => Of::Prompt(prompt(text)),
        FixtureInput::Withdraw { target } => Of::Withdraw(withdraw(target)),
        FixtureInput::SendNow { target } => Of::SendNow(send_now(target)),
        FixtureInput::Interrupt {} => Of::Interrupt(wire::Interrupt {}),
        FixtureInput::Clear {} => Of::Clear(wire::Clear {}),
        FixtureInput::Answer { ask, answer } => Of::Answer(claude_answer(ask, answer)?),
        FixtureInput::Model { model } => Of::Model(wire::SetModel {
            model: model.clone(),
        }),
        FixtureInput::Permission { value } => Of::Permission(wire::SetPermission {
            value: value.clone(),
        }),
        FixtureInput::Mode { value } => Of::Mode(wire::SetMode {
            value: value.clone(),
        }),
        FixtureInput::Effort { effort } => Of::Effort(wire::SetEffort {
            effort: effort.clone(),
        }),
        FixtureInput::StopJob { key } => Of::StopJob(wire::StopJob { key: key.clone() }),
        FixtureInput::Raw { .. } => return None,
    };
    Some(Input::new(input_id, wire::ClaudeInput { of: Some(of) }))
}

/// The shared fixture vocabulary as a Codex input.
pub fn codex_input(input_id: Vec<u8>, input: &FixtureInput) -> Option<Input> {
    use codex_input::Of;
    let of = match input {
        FixtureInput::Prompt { text } => Of::Prompt(prompt(text)),
        FixtureInput::Withdraw { target } => Of::Withdraw(withdraw(target)),
        FixtureInput::SendNow { target } => Of::SendNow(send_now(target)),
        FixtureInput::Interrupt {} => Of::Interrupt(wire::Interrupt {}),
        FixtureInput::Answer { ask, answer } => Of::Answer(codex_answer(ask, answer)?),
        FixtureInput::Model { model } => Of::Model(wire::SetModel {
            model: model.clone(),
        }),
        FixtureInput::Effort { effort } => Of::Effort(wire::SetEffort {
            effort: effort.clone(),
        }),
        FixtureInput::Permission { value } => Of::Permission(wire::SetPermission {
            value: value.clone(),
        }),
        FixtureInput::Mode { value } => Of::Mode(wire::SetMode {
            value: value.clone(),
        }),
        FixtureInput::StopJob { key } => Of::StopJob(wire::StopJob { key: key.clone() }),
        FixtureInput::Clear {} | FixtureInput::Raw { .. } => return None,
    };
    Some(Input::new(input_id, wire::CodexInput { of: Some(of) }))
}

/// An ACP input. An answer is `{"option": "<option id>"}` for a
/// permission, `{"form": {"action": "accept", "content": {…}}}`,
/// `{"link": {"action": "decline"}}`, or `{"reply": {"text": "…"}}`.
pub fn acp_input(input_id: Vec<u8>, input: &FixtureInput) -> Option<Input> {
    use wire::acp_input::Of;
    let of = match input {
        FixtureInput::Prompt { text } => Of::Prompt(prompt(text)),
        FixtureInput::Withdraw { target } => Of::Withdraw(withdraw(target)),
        FixtureInput::SendNow { target } => Of::SendNow(send_now(target)),
        FixtureInput::Interrupt {} => Of::Interrupt(wire::Interrupt {}),
        FixtureInput::Answer { ask, answer } => Of::Answer(acp_answer(ask, answer)?),
        FixtureInput::Model { model } => Of::Model(wire::SetModel {
            model: model.clone(),
        }),
        FixtureInput::Effort { effort } => Of::Effort(wire::SetEffort {
            effort: effort.clone(),
        }),
        FixtureInput::Mode { value } => Of::Mode(wire::SetMode {
            value: value.clone(),
        }),
        FixtureInput::Clear {}
        | FixtureInput::Permission { .. }
        | FixtureInput::StopJob { .. }
        | FixtureInput::Raw { .. } => return None,
    };
    Some(Input::new(input_id, wire::AcpInput { of: Some(of) }))
}

fn acp_answer(ask: &str, answer: &Value) -> Option<wire::AcpAnswer> {
    use wire::acp_answer::Of;
    let action = |value: &Value| {
        wire::FormAction::from_str_name(&format!(
            "FORM_ACTION_{}",
            value
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_uppercase()
        ))
        .map(|action| action as i32)
    };
    let of = if let Some(option) = answer.get("option").and_then(Value::as_str) {
        Of::Option(wire::AcpOptionAnswer {
            option_id: option.to_owned(),
        })
    } else if let Some(reply) = answer.get("reply") {
        Of::Reply(reply_instead(reply))
    } else if let Some(link) = answer.get("link") {
        Of::Link(wire::LinkAnswer {
            action: action(link)?,
        })
    } else {
        let form = answer.get("form")?;
        Of::Form(wire::FormAnswer {
            action: action(form)?,
            content_json: form
                .get("content")
                .map(|content| content.to_string().into_bytes())
                .unwrap_or_default(),
        })
    };
    Some(wire::AcpAnswer {
        ask_key: ask.to_owned(),
        of: Some(of),
    })
}

/// One response per question: an option index, a list of indices for a
/// multi-select, a string for a typed answer, or null for a skip. `notes`
/// holds each question's note (null for none); a lone `note` goes on the
/// last question.
fn question_responses(answer: &Value) -> Vec<wire::QuestionResponse> {
    let selected = answer
        .get("selected")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let notes = answer
        .get("notes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let last = selected.len().saturating_sub(1);
    selected
        .iter()
        .enumerate()
        .map(|(at, choice)| wire::QuestionResponse {
            selected: match choice {
                Value::Array(indices) => indices
                    .iter()
                    .filter_map(Value::as_u64)
                    .map(|index| index as u32)
                    .collect(),
                other => other
                    .as_u64()
                    .map(|index| vec![index as u32])
                    .unwrap_or_default(),
            },
            other: choice.as_str().map(str::to_owned),
            note: notes
                .get(at)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| {
                    (at == last)
                        .then(|| answer.get("note").and_then(Value::as_str))
                        .flatten()
                        .map(str::to_owned)
                }),
        })
        .collect()
}

fn question_answer(answer: &Value) -> wire::QuestionAnswer {
    wire::QuestionAnswer {
        answers: question_responses(answer),
    }
}

/// `{"reply": {"text": "…", "selected": [...]}}`: the person's words, with
/// the answers so far in the question vocabulary.
fn reply_instead(reply: &Value) -> wire::ReplyInstead {
    wire::ReplyInstead {
        text: reply
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        answers_so_far: question_responses(reply),
    }
}

fn codex_answer(ask: &str, answer: &Value) -> Option<CodexAnswer> {
    use wire::codex_answer::Of;
    let action = |value: &Value| {
        wire::FormAction::from_str_name(&format!(
            "FORM_ACTION_{}",
            value
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_uppercase()
        ))
        .map(|action| action as i32)
    };
    let of = if let Some(decision) = answer.get("decision").and_then(Value::as_str) {
        Of::Approve(wire::CodexApprovalAnswer {
            decision: wire::CodexDecision::from_str_name(&format!(
                "CODEX_DECISION_{}",
                decision.to_uppercase()
            ))? as i32,
        })
    } else if answer.get("selected").is_some() {
        Of::Question(question_answer(answer))
    } else if let Some(reply) = answer.get("reply") {
        Of::Reply(reply_instead(reply))
    } else if let Some(link) = answer.get("link") {
        Of::Link(wire::LinkAnswer {
            action: action(link)?,
        })
    } else if let Some(form) = answer.get("form") {
        Of::Form(wire::FormAnswer {
            action: action(form)?,
            content_json: form
                .get("content")
                .map(|content| content.to_string().into_bytes())
                .unwrap_or_default(),
        })
    } else if let Some(plan) = answer.get("plan") {
        let choice = plan
            .get("choice")
            .and_then(Value::as_str)
            .unwrap_or_default();
        Of::Plan(wire::PlanAnswer {
            choice: wire::PlanChoice::from_str_name(&format!(
                "PLAN_CHOICE_{}",
                choice.to_uppercase()
            ))? as i32,
            note: plan.get("note").and_then(Value::as_str).map(str::to_owned),
        })
    } else {
        let grant = answer.get("grant")?;
        let paths = |key: &str| {
            grant
                .get(key)
                .and_then(Value::as_array)
                .map(|paths| {
                    paths
                        .iter()
                        .filter_map(|path| path.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        Of::Grant(wire::GrantAnswer {
            read: paths("read"),
            write: paths("write"),
            network: grant
                .get("network")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            for_session: grant
                .get("for_session")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    };
    Some(CodexAnswer {
        ask_key: ask.to_owned(),
        of: Some(of),
    })
}

/// Runs the script. With `checkpoint_at`, the state is written, read back
/// and resumed before event `checkpoint_at`, as a restart would.
fn execute<I: Interpreter>(
    spec: &AgentSpec,
    script: &[Scripted],
    checkpoint_at: Option<usize>,
) -> Result<Vec<Frame>, String> {
    let mut spec = spec.clone();
    let (mut state, first) = I::initial(&spec);
    let mut frames = vec![Frame {
        label: "initial".into(),
        step: first,
        effects: Vec::new(),
        pending: I::pending_messages(&state),
        broken: None,
    }];
    let round_trip = |state: &I::State| -> Result<(I::State, Step), String> {
        let bytes = encode_checkpoint(state);
        let decoded: I::State = decode_checkpoint(&bytes)
            .map_err(|error| format!("checkpoint does not decode: {error}"))?;
        Ok(decoded.resume())
    };
    for (index, scripted) in script.iter().enumerate() {
        if checkpoint_at == Some(index) {
            let (resumed, step) = round_trip(&state)?;
            state = resumed;
            frames.push(Frame {
                label: "resume".into(),
                step,
                effects: Vec::new(),
                pending: I::pending_messages(&state),
                broken: None,
            });
        }
        match &scripted.action {
            Action::Event(event) => {
                let stepped = I::step(&mut state, event.clone());
                frames.push(Frame {
                    label: scripted.label.clone(),
                    step: stepped.step,
                    effects: stepped.effects,
                    pending: I::pending_messages(&state),
                    broken: stepped.broken,
                });
            }
            Action::Checkpoint => {
                let (resumed, step) = round_trip(&state)?;
                state = resumed;
                frames.push(Frame {
                    label: "resume".into(),
                    step,
                    effects: Vec::new(),
                    pending: I::pending_messages(&state),
                    broken: None,
                });
            }
            Action::Reincarnate => {
                spec.incarnation += 1;
                let (next, step) = I::reincarnate(round_trip(&state)?.0, &spec);
                state = next;
                frames.push(Frame {
                    label: "reincarnate".into(),
                    step,
                    effects: Vec::new(),
                    pending: I::pending_messages(&state),
                    broken: None,
                });
            }
        }
    }
    if checkpoint_at == Some(script.len()) {
        let (_, step) = round_trip(&state)?;
        frames.push(Frame {
            label: "resume".into(),
            step,
            effects: Vec::new(),
            pending: I::pending_messages(&state),
            broken: None,
        });
    }
    Ok(frames)
}

/// Scripts up to this many events are checked from a checkpoint after
/// every prefix.
const CHECK_EVERY_PREFIX: usize = 96;

/// How many prefixes of a long script are checked besides those around
/// something other than a fact: each check runs the whole script again, so
/// checking every prefix of a recording of hundreds of streamed chunks
/// takes minutes and finds nothing the samples do not.
const SAMPLED_PREFIXES: usize = 48;

/// The prefixes a checkpoint is taken after. A short script: every one. A
/// long one: its first [`SAMPLED_PREFIXES`] / 2, then evenly spaced ones up
/// to the same number again, the end, and both sides of every event that
/// is not a provider fact (an input, an agent message, a stop, an exit, a
/// reincarnation), where the queue, the asks and the turn change hands.
fn checkpoint_points(script: &[Scripted]) -> Vec<usize> {
    let len = script.len();
    if len <= CHECK_EVERY_PREFIX {
        return (0..=len).collect();
    }
    let head = SAMPLED_PREFIXES / 2;
    let stride = (len - head).div_ceil(SAMPLED_PREFIXES - head).max(1);
    let mut points: std::collections::BTreeSet<usize> = (0..head).collect();
    points.extend((head..len).step_by(stride));
    points.insert(len);
    for (index, scripted) in script.iter().enumerate() {
        if !matches!(
            scripted.action,
            Action::Event(Event::Fact(_) | Event::Tick { .. })
        ) {
            points.insert(index);
            points.insert(index + 1);
        }
    }
    points.into_iter().collect()
}

/// The invariants every interpreter's journal obeys, over the steps of one
/// run in order, the first being the initial frame.
pub fn check_invariants<I: Interpreter>(steps: &[Step], end: &EndRules) -> Vec<String> {
    let mut violations = Vec::new();
    match steps.first() {
        None => violations.push("no initial frame".to_owned()),
        Some(first) => {
            match &first.snapshot {
                None => violations.push("the first frame is not a Snapshot".to_owned()),
                Some(snapshot) => {
                    if snapshot.phase() != Phase::Starting {
                        violations.push(format!(
                            "the first Snapshot's phase is {}, not STARTING",
                            phase_name(snapshot.status().phase)
                        ));
                    }
                    if snapshot.body != I::unknown_snapshot() {
                        violations.push(
                            "the first Snapshot's body is not every field at its unknown"
                                .to_owned(),
                        );
                    }
                }
            }
            if !first.items.is_empty() || !first.appends.is_empty() {
                violations.push("the first frame carries items".to_owned());
            }
        }
    }

    let mut own = Ledger::default();
    let mut agents = BTreeMap::<&[u8], Lifetime>::new();
    let mut last_snapshot: Option<&Snapshot> = None;
    for (index, step) in steps.iter().enumerate() {
        let at = format!("frame {index}");
        own.take::<I>(&at, &step.items, &step.appends, &mut violations);
        if let Some(snapshot) = &step.snapshot {
            own.asks_point_at_items::<I>(&at, snapshot, &mut violations);
            last_snapshot = Some(snapshot);
        }
        for part in &step.agents {
            let name = subagent_name(&part.agent_id);
            let at = format!("frame {index}: subagent {name}");
            let lifetime = agents.entry(part.agent_id.as_slice()).or_default();
            if part.start.is_some() {
                lifetime.running = true;
            } else if !lifetime.running {
                violations.push(if lifetime.ended {
                    format!("{at} has a part after its end and no new start")
                } else {
                    format!("{at} has a part before its start")
                });
            }
            lifetime
                .ledger
                .take::<I>(&at, &part.items, &part.appends, &mut violations);
            if let Some(snapshot) = &part.snapshot {
                lifetime
                    .ledger
                    .asks_point_at_items::<I>(&at, snapshot, &mut violations);
            }
            if part.end.is_some() {
                if !lifetime.ledger.open.is_empty() {
                    violations.push(format!(
                        "{at} ended with streams that never ended: {}",
                        std::mem::take(&mut lifetime.ledger.open)
                            .into_iter()
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                lifetime.running = false;
                lifetime.ended = true;
            }
        }
    }

    if let Some(snapshot) = last_snapshot
        && !end.queue_may_remain
        && !snapshot.queue.is_empty()
    {
        violations.push(format!(
            "the queue did not drain: {}",
            snapshot
                .queue
                .iter()
                .map(|entry| display_id(&entry.input_id))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !end.streams_may_remain {
        if !own.open.is_empty() {
            violations.push(format!(
                "streams never ended with a final item: {}",
                own.open.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        for (agent, lifetime) in &agents {
            if !lifetime.ledger.open.is_empty() {
                violations.push(format!(
                    "subagent {}: streams never ended with a final item: {}",
                    subagent_name(agent),
                    lifetime
                        .ledger
                        .open
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
    }
    let steps: Vec<&Step> = steps.iter().collect();
    violations
        .extend(turns::check_turns::<I>(&steps, |index| format!("frame {index}"), end).violations);
    violations
}

/// One agent's item keys over a run: the arm each key first had, and the
/// keys still open. The agent's own and each subagent's are apart, since
/// a key is unique only within one agent's chat.
#[derive(Default)]
struct Ledger {
    arms: BTreeMap<String, String>,
    open: BTreeSet<String>,
}

impl Ledger {
    /// One step's items and appends for this agent; `at` says where, in
    /// each violation.
    fn take<I: Interpreter>(
        &mut self,
        at: &str,
        items: &[Item],
        appends: &[wire::Append],
        violations: &mut Vec<String>,
    ) {
        let mut in_step = BTreeSet::new();
        for item in items {
            if !in_step.insert(item.key.as_str()) {
                violations.push(format!("{at}: key {} twice in one step", item.key));
            }
            let view = I::describe_item(&item.body);
            match self.arms.get(&item.key) {
                Some(arm) if *arm != view.arm => violations.push(format!(
                    "{at}: key {} changed from {arm} to {}",
                    item.key, view.arm
                )),
                Some(_) => {
                    if !view.complete && !self.open.contains(&item.key) {
                        violations.push(format!(
                            "{at}: key {} reopened after its final item",
                            item.key
                        ));
                    }
                }
                None => {
                    self.arms.insert(item.key.clone(), view.arm.clone());
                }
            }
            if view.complete {
                self.open.remove(&item.key);
            } else {
                self.open.insert(item.key.clone());
            }
        }
        for append in appends {
            if !self.arms.contains_key(&append.key) {
                violations.push(format!("{at}: append to unknown key {}", append.key));
            } else if !self.open.contains(&append.key) {
                violations.push(format!(
                    "{at}: append to {} after its final item",
                    append.key
                ));
            }
        }
    }

    fn asks_point_at_items<I: Interpreter>(
        &self,
        at: &str,
        snapshot: &Snapshot,
        violations: &mut Vec<String>,
    ) {
        for (ask, item_key) in I::describe_snapshot(snapshot).asks {
            if !item_key.is_empty() && !self.arms.contains_key(&item_key) {
                violations.push(format!(
                    "{at}: open ask {ask} points at {item_key}, which has no item"
                ));
            }
        }
    }
}

/// A provider subagent over a run: its items, and where it is in its run.
/// A part needs a start before it unless the subagent is running; an end
/// stops it running until a start continues it.
#[derive(Default)]
struct Lifetime {
    ledger: Ledger,
    running: bool,
    ended: bool,
}

/// A resume re-emits only keys readers already have, at the content they
/// already hold, for the agent and for each of its subagents, and starts
/// and ends nothing.
fn check_resumes(frames: &[Frame]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut view = View::default();
    for frame in frames {
        if frame.label == "resume" {
            view.own
                .check_resumed("", &frame.step.items, &frame.step.appends, &mut problems);
            if frame.step.snapshot.is_none() {
                problems.push("resume emitted no snapshot".to_owned());
            }
            for part in &frame.step.agents {
                let name = format!("subagent {}: ", subagent_name(&part.agent_id));
                match view.agents.get(&part.agent_id) {
                    None => problems.push(format!("resume emitted unknown {name}")),
                    Some(held) => {
                        held.check_resumed(&name, &part.items, &part.appends, &mut problems)
                    }
                }
                if part.start.is_some() || part.end.is_some() {
                    problems.push(format!("{name}resume started or ended it"));
                }
            }
        }
        view.apply(&frame.step);
    }
    problems
}

/// What a reader holding every committed record would have: for the agent
/// and for each provider subagent, items merged by key with appends
/// applied, and the newest snapshot; and each subagent's newest start and
/// end.
#[derive(Default)]
struct View {
    own: Part,
    agents: BTreeMap<Vec<u8>, Part>,
}

#[derive(Default, PartialEq)]
struct Part {
    items: BTreeMap<String, Item>,
    snapshot: Option<Snapshot>,
    start: Option<wire::NativeStart>,
    end: Option<wire::IncarnationEnd>,
}

impl Part {
    fn apply(&mut self, items: &[Item], appends: &[wire::Append], snapshot: Option<&Snapshot>) {
        for item in items {
            self.items.insert(item.key.clone(), item.clone());
        }
        for append in appends {
            if let Some(item) = self.items.get_mut(&append.key) {
                item.text.push_str(&append.text);
            }
        }
        if let Some(snapshot) = snapshot {
            self.snapshot = Some(Snapshot {
                at_ms: 0,
                ..snapshot.clone()
            });
        }
    }

    fn check_resumed(
        &self,
        name: &str,
        items: &[Item],
        appends: &[wire::Append],
        problems: &mut Vec<String>,
    ) {
        for item in items {
            match self.items.get(&item.key) {
                None => problems.push(format!("{name}resume emitted unknown key {}", item.key)),
                Some(held) if held != item => problems.push(format!(
                    "{name}resume re-emitted {} with different content",
                    item.key
                )),
                Some(_) => {}
            }
        }
        if !appends.is_empty() {
            problems.push(format!("{name}resume emitted appends"));
        }
    }

    fn difference(&self, other: &Part) -> Option<String> {
        let keys = self
            .items
            .keys()
            .chain(other.items.keys())
            .collect::<BTreeSet<_>>();
        for key in keys {
            match (self.items.get(key), other.items.get(key)) {
                (Some(a), Some(b)) if a == b => {}
                (Some(_), Some(_)) => return Some(format!("item {key} differs")),
                (Some(_), None) => return Some(format!("item {key} missing")),
                (None, _) => return Some(format!("extra item {key}")),
            }
        }
        if self.snapshot != other.snapshot {
            return Some("the final snapshot differs".to_owned());
        }
        if self.start != other.start || self.end != other.end {
            return Some("its start or end differs".to_owned());
        }
        None
    }
}

impl View {
    fn apply(&mut self, step: &Step) {
        self.own
            .apply(&step.items, &step.appends, step.snapshot.as_ref());
        for part in &step.agents {
            let held = self.agents.entry(part.agent_id.clone()).or_default();
            held.apply(&part.items, &part.appends, part.snapshot.as_ref());
            if part.start.is_some() {
                held.start.clone_from(&part.start);
                held.end = None;
            }
            if part.end.is_some() {
                held.end.clone_from(&part.end);
            }
        }
    }

    fn difference(&self, other: &View) -> Option<String> {
        if let Some(difference) = self.own.difference(&other.own) {
            return Some(difference);
        }
        let agents = self
            .agents
            .keys()
            .chain(other.agents.keys())
            .collect::<BTreeSet<_>>();
        for agent in agents {
            let name = subagent_name(agent);
            match (self.agents.get(agent), other.agents.get(agent)) {
                (Some(a), Some(b)) => {
                    if let Some(difference) = a.difference(b) {
                        return Some(format!("subagent {name}: {difference}"));
                    }
                }
                (Some(_), None) => return Some(format!("subagent {name} missing")),
                (None, _) => return Some(format!("extra subagent {name}")),
            }
        }
        None
    }
}

fn merge(frames: &[Frame]) -> View {
    let mut view = View::default();
    for frame in frames {
        view.apply(&frame.step);
    }
    view
}

fn check_expectations<I: Interpreter>(frames: &[Frame], script: &[Scripted]) -> Vec<String> {
    let mut failures = Vec::new();
    let mut snapshot: Option<Snapshot> = frames[0].step.snapshot.clone();
    // frames[0] is the initial frame; frames[n + 1] answers script[n].
    for (index, (scripted, frame)) in script.iter().zip(&frames[1..]).enumerate() {
        if let Some(latest) = &frame.step.snapshot {
            snapshot = Some(latest.clone());
        }
        let Some(expect) = &scripted.expect else {
            continue;
        };
        let mut fail = |what: &str, expected: String, got: String| {
            if expected != got {
                failures.push(format!(
                    "event {index} ({}): {what} expected {expected}, got {got}",
                    scripted.label
                ));
            }
        };
        let current = snapshot.clone().unwrap_or_default();
        if let Some(phase) = &expect.phase {
            fail(
                "phase",
                phase.clone(),
                phase_name(current.status().phase).to_owned(),
            );
        }
        if let Some(reply) = &expect.reply {
            let replies = frame
                .effects
                .iter()
                .filter_map(|effect| match effect {
                    Effect::Reply { verdict, .. } => Some(verdict_name(verdict)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            fail(
                "reply",
                format!("[{reply}]"),
                format!("[{}]", replies.join(", ")),
            );
        }
        if let Some(queue) = &expect.queue {
            fail(
                "queue",
                format!("{queue:?}"),
                format!(
                    "{:?}",
                    current.queue.iter().map(queue_label).collect::<Vec<_>>()
                ),
            );
        }
        if let Some(asks) = &expect.asks {
            fail(
                "asks",
                format!("{asks:?}"),
                format!(
                    "{:?}",
                    I::describe_snapshot(&current)
                        .asks
                        .into_iter()
                        .map(|(key, _)| key)
                        .collect::<Vec<_>>()
                ),
            );
        }
        if let Some(pending) = &expect.pending {
            fail(
                "pending",
                format!("{pending:?}"),
                format!(
                    "{:?}",
                    frame
                        .pending
                        .iter()
                        .map(|id| display_id(id))
                        .collect::<Vec<_>>()
                ),
            );
        }
        if let Some(working_on) = &expect.working_on {
            fail(
                "working_on",
                working_on.to_string(),
                current
                    .status()
                    .working_on
                    .as_ref()
                    .map_or(Value::Null, |text| Value::String(text.clone()))
                    .to_string(),
            );
        }
        if let Some(turn_end) = &expect.turn_end {
            let got = frame
                .step
                .report
                .as_ref()
                .map_or(Value::Bool(false), |report| {
                    let answer = frame
                        .step
                        .turns
                        .iter()
                        .find(|turn| turn.id == report.turn_id)
                        .and_then(|turn| turn.answer.last())
                        .map_or("", String::as_str);
                    serde_json::json!({ "turn_id": report.turn_id, "last_message_key": answer })
                });
            fail("turn_end", turn_end.to_string(), got.to_string());
        }
        if let Some(items) = &expect.items {
            fail(
                "items",
                format!("{items:?}"),
                format!(
                    "{:?}",
                    frame
                        .step
                        .items
                        .iter()
                        .map(|item| &item.key)
                        .collect::<Vec<_>>()
                ),
            );
        }
        if let Some(effects) = &expect.effects {
            fail(
                "effects",
                format!("{effects:?}"),
                format!(
                    "{:?}",
                    frame
                        .effects
                        .iter()
                        .map(|effect| render_effect(effect, named_catalogue(&frame.step)))
                        .collect::<Vec<_>>()
                ),
            );
        }
        if let Some(silent) = expect.silent {
            fail(
                "silent",
                silent.to_string(),
                is_silent(&frame.step).to_string(),
            );
        }
    }
    failures
}

/// The emission of a run.
fn render<I: Interpreter>(frames: &[Frame]) -> String {
    let mut out = String::new();
    let mut carried = Carried::default();
    let mut pending: &[Vec<u8>] = &[];
    for (index, frame) in frames.iter().enumerate() {
        let pending_changed = frame.pending != pending;
        pending = &frame.pending;
        let silent = frame.effects.is_empty() && is_silent(&frame.step) && !pending_changed;
        if silent && frame.label.starts_with(RECORDED) {
            continue;
        }
        render_frame::<I>(
            &mut out,
            &mut carried,
            (index, &frame.label),
            &frame.step,
            &frame.effects,
            pending_changed.then_some(&frame.pending),
        );
    }
    out
}

/// Journaled steps in the emission goldens' format, one `## <index> <label>`
/// frame per step numbered from `first`, so a journal reads beside a replay
/// of the facts behind it. A journal records neither effects nor the
/// pending agent-message set, so neither is printed.
pub fn render_steps<'a, I: Interpreter>(
    first: usize,
    steps: impl IntoIterator<Item = (&'a str, &'a Step)>,
) -> String {
    let mut out = String::new();
    let mut carried = Carried::default();
    for (index, (label, step)) in steps.into_iter().enumerate() {
        render_frame::<I>(
            &mut out,
            &mut carried,
            (first + index, label),
            step,
            &[],
            None,
        );
    }
    out
}

/// One item as an emission golden prints it, from `item <key>` on.
pub fn render_item<I: Interpreter>(item: &Item) -> String {
    let view = I::describe_item(&item.body);
    format!(
        "item {} {} {}{} at={} text={}{}{}{}",
        item.key,
        view.arm,
        if view.complete { "final" } else { "open" },
        if item.input_id.is_empty() {
            String::new()
        } else {
            format!(" input={}", display_id(&item.input_id))
        },
        item.at_ms,
        Value::String(item.text.clone()),
        if item.attachments.is_empty() {
            String::new()
        } else {
            format!(" attachments={}", item.attachments.len())
        },
        if view.text.is_empty() {
            String::new()
        } else {
            format!(" {}", view.text)
        },
        if item.turn == 0 {
            String::new()
        } else {
            format!(" turn={}", item.turn)
        }
    )
}

/// A turn record as an emission golden prints it, from `turn <id>` on:
/// when it opened and, while it runs, what opened and steered it so far;
/// for its end how and when it ended, what opened it, its steers, its
/// answer, the failure's words, how long the provider measured it to work
/// and the incarnation end it exited under.
fn render_turn(turn: &wire::Turn) -> String {
    let keys = |keys: &[String]| format!("[{}]", keys.join(","));
    let Some(ended_at_ms) = turn.ended_at_ms else {
        let mut open = format!("turn {} open at={}", turn.id, turn.started_at_ms);
        if !turn.opened_by.is_empty() {
            open.push_str(&format!(" opened_by={}", keys(&turn.opened_by)));
        }
        if !turn.steers.is_empty() {
            open.push_str(&format!(" steers={}", keys(&turn.steers)));
        }
        if !turn.presented.is_empty() {
            open.push_str(&format!(" presented={}", keys(&turn.presented)));
        }
        return open;
    };
    let outcome = wire::TurnOutcome::try_from(turn.outcome).map_or("?".to_owned(), |outcome| {
        outcome
            .as_str_name()
            .trim_start_matches("TURN_OUTCOME_")
            .to_lowercase()
    });
    let body = wire::TurnBody::decode(turn.body.as_slice()).unwrap_or_default();
    format!(
        "turn {} ended {outcome} at={ended_at_ms} started={} opened_by={} steers={} answer={}{}{}{}{}",
        turn.id,
        turn.started_at_ms,
        keys(&turn.opened_by),
        keys(&turn.steers),
        keys(&turn.answer),
        match turn.presented.is_empty() {
            true => String::new(),
            false => format!(" presented={}", keys(&turn.presented)),
        },
        body.duration_ms
            .map(|ms| format!(" measured={ms}"))
            .unwrap_or_default(),
        if body.detail.is_empty() {
            String::new()
        } else {
            format!(" detail={}", Value::String(body.detail))
        },
        turn.exit
            .as_ref()
            .map(|end| format!(" exit={}", incarnation_end(end)))
            .unwrap_or_default()
    )
}

fn is_silent(step: &Step) -> bool {
    step.items.is_empty()
        && step.appends.is_empty()
        && step.snapshot.is_none()
        && step.report.is_none()
        && step.agents.is_empty()
        && step.turns.is_empty()
        && step.accepted.is_empty()
}

/// What a rendering carries from frame to frame: repository facts and the
/// catalogue are printed when a snapshot changes them, not on every
/// snapshot that carries them on.
#[derive(Default)]
struct Carried<'a> {
    git: Option<&'a wire::Git>,
    catalogue: Option<&'a Vec<u8>>,
    title: Option<&'a str>,
    line: Option<&'a wire::agent_status::Line>,
    settings: Option<&'a wire::AgentSettings>,
    capabilities: Option<&'a wire::AgentCapabilities>,
    /// What each provider subagent's own parts carry, by its agent id.
    agents: BTreeMap<Vec<u8>, Carried<'a>>,
}

fn render_frame<'a, I: Interpreter>(
    out: &mut String,
    carried: &mut Carried<'a>,
    (index, label): (usize, &str),
    step: &'a Step,
    effects: &[Effect],
    pending: Option<&Vec<Vec<u8>>>,
) {
    let _ = writeln!(out, "## {index} {label}");
    for effect in effects {
        let _ = writeln!(
            out,
            "effect {}",
            render_effect(effect, named_catalogue(step))
        );
    }
    render_part::<I>(
        out,
        carried,
        "",
        &step.items,
        &step.appends,
        step.snapshot.as_ref(),
    );
    if let Some(pending) = pending {
        let _ = writeln!(
            out,
            "pending [{}]",
            pending
                .iter()
                .map(|id| display_id(id))
                .collect::<Vec<_>>()
                .join(",")
        );
    }
    if !step.accepted.is_empty() {
        let _ = writeln!(
            out,
            "accepted [{}]",
            step.accepted
                .iter()
                .map(|id| display_id(id))
                .collect::<Vec<_>>()
                .join(",")
        );
    }
    if let Some(usage) = &step.usage {
        let _ = writeln!(out, "{}", crate::usage::describe(usage));
    }
    for turn in &step.turns {
        let _ = writeln!(out, "{}", render_turn(turn));
    }
    if let Some(report) = &step.report {
        let last = if report.last { " last" } else { "" };
        let _ = writeln!(out, "report {}{last}", report.turn_id);
    }
    if let Some(end) = &step.incarnation_end {
        let _ = writeln!(out, "incarnation_end {}", incarnation_end(end));
    }
    for part in &step.agents {
        render_agent_part::<I>(out, carried, part);
    }
}

/// One provider subagent's part of a step, each line under `agent
/// sub-<id>`: its start (the provider's id for it and its title), its
/// items, appends and snapshot as the agent's own
/// are printed, and its end.
fn render_agent_part<'a, I: Interpreter>(
    out: &mut String,
    carried: &mut Carried<'a>,
    part: &'a wire::AgentStep,
) {
    let prefix = format!("agent {} ", subagent_name(&part.agent_id));
    if let Some(start) = &part.start {
        let _ = writeln!(
            out,
            "{prefix}start child={} title={:?}",
            start.provider_child_id, start.title
        );
    }
    let own = carried.agents.entry(part.agent_id.clone()).or_default();
    render_part::<I>(
        out,
        own,
        &prefix,
        &part.items,
        &part.appends,
        part.snapshot.as_ref(),
    );
    for turn in &part.turns {
        let _ = writeln!(out, "{prefix}{}", render_turn(turn));
    }
    if let Some(end) = &part.end {
        let _ = writeln!(out, "{prefix}end {}", incarnation_end(end));
    }
}

/// One agent's items, appends and snapshot, each line after `prefix`.
fn render_part<'a, I: Interpreter>(
    out: &mut String,
    carried: &mut Carried<'a>,
    prefix: &str,
    items: &'a [Item],
    appends: &'a [wire::Append],
    snapshot: Option<&'a Snapshot>,
) {
    for item in items {
        let _ = writeln!(out, "{prefix}{}", render_item::<I>(item));
    }
    for append in appends {
        let _ = writeln!(
            out,
            "{prefix}append {} {}",
            append.key,
            Value::String(append.text.clone())
        );
    }
    let Some(snapshot) = snapshot else {
        return;
    };
    let status = snapshot.status();
    if status.git.as_ref() != carried.git {
        carried.git = status.git.as_ref();
        let label = carried.git.map_or("git none".to_owned(), git_label);
        let _ = writeln!(out, "{prefix}snapshot {label}");
    }
    if snapshot.catalogue.as_ref() != carried.catalogue {
        carried.catalogue = snapshot.catalogue.as_ref();
        let label = carried
            .catalogue
            .map_or("-".to_owned(), |hash| short_hash(hash));
        let _ = writeln!(out, "{prefix}snapshot catalogue {label}");
    }
    if status.title.as_deref() != carried.title {
        carried.title = status.title.as_deref();
        let _ = writeln!(
            out,
            "{prefix}snapshot title {:?}",
            carried.title.unwrap_or("-")
        );
    }
    if status.line.as_ref() != carried.line {
        carried.line = status.line.as_ref();
        let label = match carried.line {
            Some(wire::agent_status::Line::Said(words)) => format!("said {words:?}"),
            Some(wire::agent_status::Line::Step(step)) if step.code => {
                format!("step `{}`", step.words)
            }
            Some(wire::agent_status::Line::Step(step)) => format!("step {:?}", step.words),
            None => "says nothing".to_owned(),
        };
        let _ = writeln!(out, "{prefix}snapshot {label}");
    }
    if status.settings.as_ref() != carried.settings {
        carried.settings = status.settings.as_ref();
        let label = carried.settings.map_or("none".to_owned(), |settings| {
            let or_unknown = |value: &Option<String>| value.clone().unwrap_or_else(|| "?".into());
            format!(
                "model={} effort={} permission={} mode={}",
                or_unknown(&settings.model),
                or_unknown(&settings.effort),
                or_unknown(&settings.permission),
                or_unknown(&settings.mode),
            )
        });
        let _ = writeln!(out, "{prefix}snapshot settings {label}");
    }
    if snapshot.capabilities.as_deref() != carried.capabilities {
        carried.capabilities = snapshot.capabilities.as_deref();
        let label = carried
            .capabilities
            .map_or("none".to_owned(), describe_capabilities);
        let _ = writeln!(out, "{prefix}snapshot capabilities {label}");
    }
    let _ = writeln!(
        out,
        "{prefix}snapshot {} queue=[{}] working_on={} at={} conversation={} model_name={} sign_in={} background={} {}",
        phase_name(status.phase),
        snapshot
            .queue
            .iter()
            .map(queue_label)
            .collect::<Vec<_>>()
            .join(","),
        status
            .working_on
            .as_ref()
            .map_or("-".to_owned(), |text| Value::String(text.clone())
                .to_string()),
        snapshot.at_ms,
        snapshot.conversation.as_deref().unwrap_or("?"),
        crate::describe::describe_model_name(snapshot.model_name.as_deref()),
        describe_sign_in(snapshot.sign_in.as_ref()),
        crate::shared::describe_jobs(snapshot.jobs.as_ref()),
        I::describe_snapshot(snapshot).text
    );
    if let Some(notice) = &snapshot.status().notice {
        let _ = writeln!(out, "{prefix}notice {}", crate::notice::describe(notice));
    }
}

/// What an agent can do, as a golden prints it: each ability it has.
fn describe_capabilities(capabilities: &wire::AgentCapabilities) -> String {
    let abilities = [
        ("stops_job", capabilities.stops_job),
        ("resumable", capabilities.resumable),
        ("sends_now", capabilities.sends_now),
        ("images", capabilities.images),
        (
            "passes_unknown_commands",
            capabilities.passes_unknown_commands,
        ),
        ("forks", capabilities.forks),
    ];
    abilities
        .iter()
        .filter(|(_, has)| *has)
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The sign-in as a golden prints it: its state, account and words, or
/// `?` while unknown.
fn describe_sign_in(sign_in: Option<&wire::SignIn>) -> String {
    let Some(sign_in) = sign_in else {
        return "?".to_owned();
    };
    match wire::SignInState::try_from(sign_in.state).unwrap_or_default() {
        wire::SignInState::Unspecified => "?".to_owned(),
        state => format!(
            "{} {}{}",
            state.as_str_name().trim_start_matches("SIGN_IN_STATE_"),
            crate::describe::or_dash(&sign_in.account),
            if sign_in.message.is_empty() {
                String::new()
            } else {
                format!(" {}", crate::describe::clip(&sign_in.message, 60))
            }
        ),
    }
}

/// A cause by its name without the prefix, then its own words quoted.
fn incarnation_end(end: &wire::IncarnationEnd) -> String {
    format!(
        "{}{}{}",
        wire::ExitCause::try_from(end.cause).map_or("?", |cause| cause
            .as_str_name()
            .trim_start_matches("EXIT_CAUSE_")),
        end.detail
            .as_ref()
            .map(|detail| format!(" {detail:?}"))
            .unwrap_or_default(),
        crate::describe::describe_status(end)
    )
}

/// The catalogue hash a step's snapshot names: the blob it wrote under that
/// hash is its catalogue, rendered as one.
fn named_catalogue(step: &Step) -> Option<&[u8]> {
    step.snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.catalogue.as_deref())
}

/// A mode as a catalogue offers it: its value, and for the mode that plans
/// how it sits beside the permissions.
fn describe_mode(mode: &wire::OfferedMode) -> String {
    if !mode.plans {
        return mode.value.clone();
    }
    let mut marks = vec!["plans".to_owned()];
    if mode.holds_permission {
        marks.push("holds".to_owned());
    }
    if !mode.after_permission.is_empty() {
        marks.push(format!("after={}", mode.after_permission));
    }
    if !mode.not_planning.is_empty() {
        marks.push(format!("else={}", mode.not_planning));
    }
    format!("{}{{{}}}", mode.value, marks.join(" "))
}

fn render_effect(effect: &Effect, catalogue: Option<&[u8]>) -> String {
    match effect {
        Effect::ProviderWrite(bytes) => format!("write {}", display_bytes(bytes)),
        Effect::ReadPicture { path, .. } => format!("read_picture {path:?}"),
        Effect::Reply { input_id, verdict } => {
            format!("reply {} {}", display_id(input_id), verdict_name(verdict))
        }
        Effect::Inject { id, .. } => format!("inject {}", display_id(id)),
        Effect::CodexTurnInput {
            request,
            attachments,
        }
        | Effect::AcpPrompt {
            request,
            attachments,
            ..
        } => format!(
            "write {} attachments={}",
            display_bytes(request),
            attachments.len()
        ),
        Effect::WriteBlob { hash, bytes } if catalogue != Some(hash.as_slice()) => format!(
            "blob {} {} bytes",
            crate::to_hex(&hash[..hash.len().min(4)]),
            bytes.len()
        ),
        Effect::WriteBlob { hash, bytes } => {
            let catalogue = wire::Catalogue::decode(bytes.as_slice()).unwrap_or_default();
            format!(
                "catalogue {} models=[{}] commands={}{} permissions=[{}] modes=[{}]",
                short_hash(hash),
                crate::describe::describe_models(&catalogue.models),
                crate::describe::describe_commands(&catalogue.commands),
                if catalogue.skills.is_empty() {
                    String::new()
                } else {
                    format!(" skills={}", catalogue.skills.len())
                },
                catalogue
                    .permissions
                    .iter()
                    .map(|permission| permission.value.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
                catalogue
                    .modes
                    .iter()
                    .map(describe_mode)
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
        Effect::Exit { cause } => format!("exit {}", Value::String(cause.clone())),
        Effect::Unstarted { why } => format!("unstarted {}", Value::String(why.clone())),
        Effect::Key(KeyUse::Do { request, keys, .. }) => format!(
            "key do {} keys=[{}]",
            display_id(&request.request_id),
            keys.keys()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(",")
        ),
        Effect::Key(KeyUse::Tell { request_id, said }) => {
            let (Ok(text) | Err(text)) = said;
            format!(
                "key tell {} {}{}",
                display_id(request_id),
                if said.is_ok() { "" } else { "error " },
                Value::String(text.clone())
            )
        }
        Effect::Key(KeyUse::End { request_id, .. }) => {
            format!("key end {}", display_id(request_id))
        }
        Effect::Key(KeyUse::EndForTools) => "key end_for_tools".into(),
        Effect::Log { line } => format!("log {}", Value::String(line.clone())),
        Effect::ProviderSession { id } => format!("session {}", Value::String(id.clone())),
        Effect::UserMessage {
            uuid,
            text,
            attachments,
        } => format!(
            "user {uuid} {}{}",
            Value::String(text.clone()),
            if attachments.is_empty() {
                String::new()
            } else {
                format!(" attachments={}", attachments.len())
            }
        ),
    }
}

fn verdict_name(verdict: &SendInputResponse) -> String {
    match &verdict.of {
        Some(send_input_response::Of::Accepted(accepted)) if accepted.queued => "queued".into(),
        Some(send_input_response::Of::Accepted(_)) => "accepted".into(),
        Some(send_input_response::Of::Rejected(rejected)) => {
            let refusal = wire::Refusal::try_from(rejected.refusal).map_or("?", |refusal| {
                refusal.as_str_name().trim_start_matches("REFUSAL_")
            });
            match &rejected.detail {
                Some(detail) => format!("rejected:{refusal} {detail}"),
                None => format!("rejected:{refusal}"),
            }
        }
        None => "empty".into(),
    }
}

fn phase_name(phase: i32) -> &'static str {
    Phase::try_from(phase).map_or("INVALID", |phase| {
        phase.as_str_name().trim_start_matches("PHASE_")
    })
}

fn event_label(event: &Event) -> String {
    match event {
        Event::Fact(fact) => format!("fact {:?} {}", fact.channel, summary(&fact.payload)),
        Event::Input(input) => format!("input {}", display_id(&input.input_id)),
        Event::ChildInput {
            agent_id, input_id, ..
        } => format!(
            "child_input {} {}",
            subagent_name(agent_id),
            display_id(input_id)
        ),
        Event::AgentMessage(envelope) => format!("agent_message {}", display_id(&envelope.id)),
        Event::Request(news) => {
            use wire::request_news::Of;
            let (what, id) = match news {
                Of::Made(made) => (
                    "made",
                    made.request
                        .as_ref()
                        .map_or(&[][..], |request| &request.request_id),
                ),
                Of::Answered(answered) => ("answered", &answered.request_id[..]),
                Of::Stopped(stopped) => ("stopped", &stopped.id[..]),
                Of::Done(done) => ("done", &done.request_id[..]),
                Of::Dropped(dropped) => ("dropped", &dropped.id[..]),
            };
            format!("request {what} {}", display_id(id))
        }
        Event::Rename { name } => format!("rename {name:?}"),
        Event::Tick { at_ms } => format!("tick {at_ms}"),
        Event::ProviderExit { code, signal } => match signal {
            Some(signal) => format!("provider_exit {code:?} signal {signal}"),
            None => format!("provider_exit {code:?}"),
        },
        Event::DaemonLost => "daemon_lost".into(),
        Event::Exiting(exiting) => format!("exiting {}", incarnation_end(exiting)),
        Event::StopRequested => "stop".into(),
        Event::SignedIn => "signed_in".into(),
        Event::Picture { item, picture } => match picture {
            Some(picture) => format!("picture {item} {:?}", picture.name),
            None => format!("picture {item} none"),
        },
        Event::Git(None) => "git none".into(),
        Event::Git(Some(git)) => git_label(git),
    }
}

/// A recorded fact in a golden: the fields that say what it is, since
/// recorded payloads are long.
fn summary(payload: &[u8]) -> String {
    const NAMING: [&str; 5] = ["type", "subtype", "uuid", "tool_use_id", "method"];
    if let Ok(Value::Object(object)) = serde_json::from_slice::<Value>(payload) {
        let named = NAMING
            .iter()
            .filter_map(|field| match object.get(*field) {
                Some(Value::String(text)) => Some(format!("{field}={text}")),
                _ => None,
            })
            .collect::<Vec<_>>();
        if !named.is_empty() {
            return named.join(" ");
        }
    }
    let text = display_bytes(payload);
    match text.char_indices().nth(80) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

/// An id as fixtures write it: text when printable, else hex.
fn display_id(bytes: &[u8]) -> String {
    if !bytes.is_empty() && bytes.iter().all(|byte| (0x21..0x7f).contains(byte)) {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        format!("0x{}", to_hex(bytes))
    }
}

/// A provider subagent as goldens name it: `sub-` and its id's first eight
/// hex digits, the name its row is given.
fn subagent_name(agent_id: &[u8]) -> String {
    format!("sub-{}", to_hex(&agent_id[..agent_id.len().min(4)]))
}

fn display_bytes(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => Value::String(text.to_owned()).to_string(),
        Err(_) => format!("0x{}", to_hex(bytes)),
    }
}

fn first_difference(golden: &str, rendered: &str) -> String {
    let golden_lines = golden.lines().collect::<Vec<_>>();
    let rendered_lines = rendered.lines().collect::<Vec<_>>();
    let at = golden_lines
        .iter()
        .zip(&rendered_lines)
        .position(|(a, b)| a != b)
        .unwrap_or(golden_lines.len().min(rendered_lines.len()));
    format!(
        "  line {}\n  golden:   {}\n  rendered: {}",
        at + 1,
        golden_lines.get(at).unwrap_or(&"<end>"),
        rendered_lines.get(at).unwrap_or(&"<end>")
    )
}
