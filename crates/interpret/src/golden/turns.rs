//! The turn invariants every run of every fixture meets, read from the
//! steps alone as the daemon reads them: each turn's record, opened then
//! ended, and the turn each item was first written in. The same reading
//! counts what a run's turns are made of, for the recordings' summary.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use wire::{Append, Item, Step};

use super::{EndRules, subagent_name};
use crate::Interpreter;

/// What one run's turns are made of, and every turn invariant it broke.
#[derive(Clone, Debug, Default)]
pub struct TurnCoverage {
    /// The agent's own turns.
    pub turns: usize,
    /// Its provider subagents' turns: one per run.
    pub subagent_turns: usize,
    /// The agent's own items, by key.
    pub items: usize,
    /// Those first written between turns.
    pub loose: usize,
    /// The agent's own turns by what their first item is: a person's
    /// prompt, an agent's message, a background job's notification, or
    /// anything else (the provider began on its own).
    pub by_prompt: usize,
    pub by_message: usize,
    pub by_notification: usize,
    pub by_provider: usize,
    /// Turns that ended with no item at all.
    pub empty: usize,
    /// Steer items written into a turn.
    pub steers: usize,
    /// Turns whose end record names what opened them.
    pub named: usize,
    /// The loose items by arm, and the first items of the turns the
    /// provider began on its own by arm: where a kind's stamps go astray.
    pub loose_arms: BTreeMap<String, usize>,
    pub provider_arms: BTreeMap<String, usize>,
    /// Each broken invariant, with the frame it broke in.
    pub violations: Vec<String>,
}

impl TurnCoverage {
    pub fn add(&mut self, other: &TurnCoverage) {
        self.turns += other.turns;
        self.subagent_turns += other.subagent_turns;
        self.items += other.items;
        self.loose += other.loose;
        self.by_prompt += other.by_prompt;
        self.by_message += other.by_message;
        self.by_notification += other.by_notification;
        self.by_provider += other.by_provider;
        self.empty += other.empty;
        self.steers += other.steers;
        self.named += other.named;
        for (arm, count) in &other.loose_arms {
            *self.loose_arms.entry(arm.clone()).or_default() += count;
        }
        for (arm, count) in &other.provider_arms {
            *self.provider_arms.entry(arm.clone()).or_default() += count;
        }
    }
}

/// The item arms the summary and the checks read, as every kind's
/// [`Interpreter::describe_item`] names them.
const PROMPT: &str = "prompt";
const AGENT_MESSAGE: &str = "agent_message";
const TASK: &str = "task";
const STEER: &str = "steer";

/// Whether a kind's provider answers a background job's end with a turn of
/// its own, so the job's result always belongs to a turn: Claude does.
/// Codex runs no turn for it, so the item that says how a command it ran on
/// in the background ended is written between turns when none runs.
fn answers_job_ends(kind: wire::Kind) -> bool {
    matches!(
        kind,
        wire::Kind::ClaudePty | wire::Kind::ClaudeSdk | wire::Kind::Unspecified
    )
}

/// One agent's turns over a run: its own, or one provider subagent's.
#[derive(Default)]
struct Ledger {
    last_id: u64,
    open: Option<u64>,
    opened: BTreeSet<u64>,
    /// Each ended turn, with the frame its end record came in.
    ended: BTreeMap<u64, usize>,
    /// The turn each key was first written in, 0 for none, and its arm.
    stamps: HashMap<String, u64>,
    arms: HashMap<String, String>,
    /// Each turn's first item: its key and arm.
    first: BTreeMap<u64, (String, String)>,
    /// What each end record named as the turn's opener, with where.
    openers: Vec<(u64, String, String)>,
    /// The keys still streaming.
    streaming: BTreeSet<String>,
    steers: usize,
}

impl Ledger {
    /// One step's part for this agent, at frame `index`, described by `at`.
    fn take<I: Interpreter>(
        &mut self,
        (index, at): (usize, &str),
        items: &[Item],
        appends: &[Append],
        turns: &[wire::Turn],
        out: &mut Vec<String>,
    ) {
        let open_before = self.open;
        let recorded: BTreeSet<u64> = turns.iter().map(|turn| turn.id).collect();
        let mut ended_here = Vec::new();
        for turn in turns {
            let id = turn.id;
            if turn.ended_at_ms.is_none() {
                if self.open == Some(id) {
                    continue;
                }
                if self.opened.contains(&id) {
                    out.push(format!("{at}: turn {id} opened again"));
                    continue;
                }
                if id != self.last_id + 1 {
                    out.push(format!(
                        "{at}: turn {id} opened after turn {}: ids rise by one from 1",
                        self.last_id
                    ));
                }
                if let Some(running) = self.open {
                    out.push(format!(
                        "{at}: turn {id} opened while turn {running} was running"
                    ));
                }
                self.open = Some(id);
                self.opened.insert(id);
                self.last_id = self.last_id.max(id);
            } else {
                if self.ended.contains_key(&id) {
                    out.push(format!("{at}: turn {id} ended twice"));
                    continue;
                }
                if !self.opened.contains(&id) {
                    out.push(format!("{at}: turn {id} ended without being opened"));
                    self.opened.insert(id);
                    self.last_id = self.last_id.max(id);
                }
                if turn.outcome == wire::TurnOutcome::Unspecified as i32 {
                    out.push(format!("{at}: turn {id} ended with no outcome"));
                }
                if self.open == Some(id) {
                    self.open = None;
                }
                self.ended.insert(id, index);
                ended_here.push(id);
                if let Some(opener) = turn.opened_by.first() {
                    self.openers.push((id, opener.clone(), at.to_owned()));
                }
            }
        }
        // Every turn the step had running at some moment: an item it
        // writes belongs to one of them, or to none.
        let running: BTreeSet<u64> = open_before.into_iter().chain(recorded.clone()).collect();
        let ended_before = |ledger: &Self, turn: u64| {
            turn != 0 && ledger.ended.get(&turn).is_some_and(|&ended| ended < index)
        };
        for item in items {
            let view = I::describe_item(&item.body);
            match self.stamps.get(&item.key).copied() {
                None => {
                    self.stamps.insert(item.key.clone(), item.turn);
                    self.arms.insert(item.key.clone(), view.arm.clone());
                    if item.turn != 0 {
                        if !running.contains(&item.turn) {
                            out.push(format!(
                                "{at}: {} is stamped turn {}, which is not running",
                                item.key, item.turn
                            ));
                        }
                        self.first
                            .entry(item.turn)
                            .or_insert_with(|| (item.key.clone(), view.arm.clone()));
                        if view.arm == STEER {
                            self.steers += 1;
                        }
                    } else {
                        if let Some(turn) = open_before
                            && !recorded.contains(&turn)
                        {
                            out.push(format!(
                                "{at}: {} is written between turns while turn {turn} runs",
                                item.key
                            ));
                        }
                        if view.arm == TASK && answers_job_ends(I::KIND) {
                            out.push(format!(
                                "{at}: background task item {} belongs to no turn",
                                item.key
                            ));
                        }
                    }
                }
                Some(first) if ended_before(self, first) => out.push(format!(
                    "{at}: {} of turn {first} is written again after the turn ended",
                    item.key
                )),
                Some(0) if item.turn != 0 => out.push(format!(
                    "{at}: {}, written between turns, is written again in turn {}",
                    item.key, item.turn
                )),
                Some(_) => {}
            }
            if view.complete {
                self.streaming.remove(&item.key);
            } else {
                self.streaming.insert(item.key.clone());
            }
        }
        for append in appends {
            if let Some(&first) = self.stamps.get(&append.key)
                && ended_before(self, first)
            {
                out.push(format!(
                    "{at}: {} of turn {first} is appended to after the turn ended",
                    append.key
                ));
            }
        }
        for turn in ended_here {
            for key in &self.streaming {
                if self.stamps.get(key) == Some(&turn) {
                    out.push(format!(
                        "{at}: turn {turn} ended with {key} still streaming"
                    ));
                }
            }
        }
    }

    /// What the run left: a turn still running, and openers that are not
    /// their turn's first item.
    fn finish(&self, who: &str, end: &EndRules, out: &mut Vec<String>) {
        if let Some(turn) = self.open
            && !end.turn_may_remain
        {
            out.push(format!(
                "{who}turn {turn} is still running when the run ends"
            ));
        }
        for (turn, opener, at) in &self.openers {
            let first = self.first.get(turn).map(|(key, _)| key.as_str());
            if first != Some(opener.as_str()) {
                out.push(format!(
                    "{at}: turn {turn} was opened by {opener}, but its first item is {}",
                    first.unwrap_or("none")
                ));
            }
        }
    }
}

/// Reads the turns of one run's steps, the first being the initial frame;
/// `label` names each frame in a violation.
pub(super) fn check_turns<I: Interpreter>(
    steps: &[&Step],
    label: impl Fn(usize) -> String,
    end: &EndRules,
) -> TurnCoverage {
    let mut coverage = TurnCoverage::default();
    let mut out = Vec::new();
    let mut own = Ledger::default();
    let mut agents = BTreeMap::<Vec<u8>, Ledger>::new();
    for (index, step) in steps.iter().enumerate() {
        let at = label(index);
        own.take::<I>(
            (index, &at),
            &step.items,
            &step.appends,
            &step.turns,
            &mut out,
        );
        for part in &step.agents {
            let at = format!("{at}: subagent {}", subagent_name(&part.agent_id));
            agents.entry(part.agent_id.clone()).or_default().take::<I>(
                (index, &at),
                &part.items,
                &part.appends,
                &part.turns,
                &mut out,
            );
        }
    }
    own.finish("", end, &mut out);
    for (agent, ledger) in &agents {
        ledger.finish(
            &format!("subagent {}: ", subagent_name(agent)),
            end,
            &mut out,
        );
        coverage.subagent_turns += ledger.opened.len();
    }
    coverage.turns = own.opened.len();
    coverage.items = own.stamps.len();
    for (key, _) in own.stamps.iter().filter(|(_, turn)| **turn == 0) {
        coverage.loose += 1;
        *coverage
            .loose_arms
            .entry(own.arms[key].clone())
            .or_default() += 1;
    }
    coverage.steers = own.steers;
    coverage.named = own.openers.len();
    for turn in &own.opened {
        match own.first.get(turn).map(|(_, arm)| arm.as_str()) {
            None => coverage.empty += 1,
            Some(PROMPT) => coverage.by_prompt += 1,
            Some(AGENT_MESSAGE) => coverage.by_message += 1,
            Some(TASK) => coverage.by_notification += 1,
            Some(arm) => {
                coverage.by_provider += 1;
                *coverage.provider_arms.entry(arm.to_owned()).or_default() += 1;
            }
        }
    }
    coverage.violations = out;
    coverage
}
