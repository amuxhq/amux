//! The kind-neutral state every interpreter composes: the person's queue, the
//! ask list, the set of accepted but unconsumed agent messages, working_on,
//! the turn counter, and the items still open for streaming. It also owns
//! step assembly, so phase derivation and "a change forces a snapshot" are
//! written once.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use prost::Message as _;
use serde::{Deserialize, Serialize};
/// amux's own tools. A send is drawn as the message it sent, never as a
/// tool call; an attach answers with the attachment's element, which its
/// step carries as the attachment, never as text.
pub use wire::AMUX_TOOL_SERVER;
use wire::agent_status::Line;
use wire::{
    ATTACH_TOOL, AgentMessage, AgentSpec, Append, Attachment, Envelope, Item, MESSAGE_TOOL, Notice,
    Phase, PromptInput, QueuedInput, Refusal, Rejected, Sender, Snapshot, Step, TurnReport,
    WORKING_ON_TOOL, bootstrap, child_report, envelope, sender,
};

use crate::checks::{self, Watch};
use crate::requests::Requests;
use crate::subagent::{Native, Subagent, subagent_id};
use crate::usage::Usage;
use crate::{Effect, Stepped, reply, serde_pb};

/// How many inputs an agent remembers having accepted: some days of a
/// person's, in 4 KB of its checkpoint.
const REMEMBERED: usize = 256;

/// An open ask as the shared list needs to see it. Implemented by the
/// per-kind ask messages.
pub trait OpenAsk: prost::Message + prost::Name + Default + Clone + PartialEq {
    fn key(&self) -> &str;
    fn item_key(&self) -> &str;
}

impl OpenAsk for wire::ClaudeAsk {
    fn key(&self) -> &str {
        &self.key
    }
    fn item_key(&self) -> &str {
        &self.item_key
    }
}

impl OpenAsk for wire::CodexAsk {
    fn key(&self) -> &str {
        &self.key
    }
    fn item_key(&self) -> &str {
        &self.item_key
    }
}

impl OpenAsk for wire::AcpAsk {
    fn key(&self) -> &str {
        &self.key
    }
    fn item_key(&self) -> &str {
        &self.item_key
    }
}

/// The person's queue: prompts waiting for the provider to go idle, in
/// arrival order, whichever client sent them. Nothing is edited in place;
/// an edit is a withdraw and a new prompt.
///
/// An entry sent into the running turn stays in place marked `steer` until
/// its reflection lands. It is in the provider's hands by then: it cannot be
/// withdrawn or sent again, and it is never submitted from here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Queue {
    #[serde(with = "serde_pb::msgs")]
    entries: Vec<QueuedInput>,
}

impl Queue {
    pub fn push(&mut self, entry: QueuedInput) {
        self.entries.push(entry);
    }

    /// Removes the waiting entry with this input id; false when it is not
    /// waiting.
    pub fn withdraw(&mut self, input_id: &[u8]) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|entry| entry.steer || entry.input_id != input_id);
        self.entries.len() != before
    }

    /// The oldest waiting entry, removed.
    pub fn pop(&mut self) -> Option<QueuedInput> {
        let at = self.entries.iter().position(|entry| !entry.steer)?;
        Some(self.entries.remove(at))
    }

    /// Marks the waiting entry with this input id as sent into the running
    /// turn and returns it; None when it is not waiting.
    pub fn steer(&mut self, input_id: &[u8]) -> Option<QueuedInput> {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| !entry.steer && entry.input_id == input_id)?;
        entry.steer = true;
        Some(entry.clone())
    }

    /// Returns a steered entry to waiting: the provider refused it.
    pub fn unsteer(&mut self, input_id: &[u8]) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.steer && entry.input_id == input_id)
        {
            entry.steer = false;
        }
    }

    /// Removes and returns the oldest steered entry that `matches`: its
    /// reflection landed.
    pub fn take_steered(&mut self, matches: impl Fn(&QueuedInput) -> bool) -> Option<QueuedInput> {
        let at = self
            .entries
            .iter()
            .position(|entry| entry.steer && matches(entry))?;
        Some(self.entries.remove(at))
    }

    /// Forgets every steered entry: the provider will not reflect them.
    pub fn drop_steered(&mut self) {
        self.entries.retain(|entry| !entry.steer);
    }

    pub fn has_steered(&self) -> bool {
        self.entries.iter().any(|entry| entry.steer)
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, input_id: &[u8]) -> bool {
        self.entries.iter().any(|entry| entry.input_id == input_id)
    }

    pub fn entries(&self) -> &[QueuedInput] {
        &self.entries
    }
}

/// The open asks, in the order they opened. Opened and closed only by
/// provider facts, or by an answer this interpreter sent: never by a timer,
/// a quiet period, or anything downstream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "", deserialize = ""))]
pub struct Asks<A: OpenAsk> {
    #[serde(with = "serde_pb::msgs")]
    open: Vec<A>,
}

impl<A: OpenAsk> Default for Asks<A> {
    fn default() -> Self {
        Self { open: Vec::new() }
    }
}

impl<A: OpenAsk> Asks<A> {
    /// Opens an ask, or replaces the open one with the same key.
    pub fn open(&mut self, ask: A) {
        match self.open.iter_mut().find(|open| open.key() == ask.key()) {
            Some(open) => *open = ask,
            None => self.open.push(ask),
        }
    }

    pub fn close(&mut self, key: &str) -> Option<A> {
        let at = self.open.iter().position(|open| open.key() == key)?;
        Some(self.open.remove(at))
    }

    /// Closes every ask whose item is `item_key`: a tool result or a later
    /// message closes the asks that pointed at the call.
    pub fn close_for_item(&mut self, item_key: &str) -> Vec<A> {
        let (closed, open) = std::mem::take(&mut self.open)
            .into_iter()
            .partition(|ask| !item_key.is_empty() && ask.item_key() == item_key);
        self.open = open;
        closed
    }

    pub fn close_all(&mut self) -> Vec<A> {
        std::mem::take(&mut self.open)
    }

    pub fn get(&self, key: &str) -> Option<&A> {
        self.open.iter().find(|open| open.key() == key)
    }

    pub fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    pub fn open_asks(&self) -> &[A] {
        &self.open
    }
}

/// The per-agent turn counter, and each turn's record as the interpreter
/// writes it. A turn begins when a prompt is submitted or drawn ahead of a
/// provider still starting, an agent message is handed to an idle provider
/// or the provider reports one starting, and ends on the provider's turn-end
/// fact, or when amux knows it cannot go on (the provider exited, or a new
/// incarnation began); an ask is mid-turn.
///
/// Its id is the agent's own counter, from 1 and never reused, so the
/// counter outlives the incarnation. Each turn's record is written when it
/// opens, again in each step an input joins it (its opener, a steer), so the
/// running turn's record names what it was opened and steered by and a
/// reader that joins it late draws its prompt from the record, and whole
/// when it ends; every item written while it runs carries its id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TurnCounter {
    last_id: u64,
    current: Option<OpenTurn>,
    /// The records written in the step in hand, in the order they happened,
    /// for the step to carry. Empty between steps, where checkpoints are
    /// taken.
    #[serde(skip)]
    records: Vec<wire::Turn>,
    /// The keys of the turns that ended in the step in hand. The step may
    /// still write them, since the store files a turn's end after the
    /// step's items of that turn; from the next step on they are
    /// [`Self::ended`]'s.
    #[serde(skip)]
    ending: Vec<String>,
    /// The keys of the turns that ended lately, so one written again is
    /// seen: a finished turn never changes.
    #[serde(default, skip_serializing_if = "checks::Recent::is_empty")]
    ended: checks::Recent,
    /// The keys written between turns since the last turn ended. One
    /// written again once a turn runs is still loose, as the store keeps the
    /// stamp a key was first committed with: the start's boundary drawn
    /// above a first prompt is filled in after that prompt's turn began.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    loose: BTreeSet<String>,
}

/// The turn running, as it is collected for its end record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenTurn {
    pub id: u64,
    pub started_at_ms: i64,
    /// The input items that opened it, oldest first; the first is its first
    /// item.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opened_by: Vec<String>,
    /// The inputs delivered into it while it ran, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steers: Vec<String>,
    /// Its newest stretch of the agent's reply, oldest first: the keys the
    /// kind noted as complete replies, with nothing written between them
    /// but thinking and what no client draws.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answer: Vec<String>,
    /// The items holding what it presented to the person outside its reply,
    /// oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presented: Vec<String>,
    /// Something other than the reply was written since the answer's
    /// newest key, so the next reply starts a new stretch. The stretch
    /// stands until then: a turn that ends on a call answers with the words
    /// before it.
    #[serde(default)]
    answer_closed: bool,
    /// The question a person replied to instead of answering, which is the
    /// turn's answer: the interpreter interrupts the turn to send the
    /// reply, and the turn reads as completed.
    #[serde(default)]
    replied: Option<String>,
    /// The key of its first item.
    #[serde(default)]
    first: Option<String>,
    /// The keys of every item written in it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    keys: BTreeSet<String>,
    /// How long the provider measured it to work, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    measured_ms: Option<u64>,
    /// How long it has waited for the person to answer something, but for
    /// the wait it may be in now.
    #[serde(default)]
    waited_ms: i64,
    /// Since when it waits for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waits_since_ms: Option<i64>,
    /// A turn of the chat this agent continues, drawn as its history
    /// ([`Shared::past_turn_begins`]): the agent did none of its work.
    #[serde(default)]
    past: bool,
    /// What a fleet row says of it: its newest item with anything to say,
    /// by its key, and what that is.
    #[serde(default)]
    line: Option<(String, Line)>,
    /// The keys of its items the row has said, so one written again after a
    /// newer (a long command that ends) does not come back.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    lines: BTreeSet<String>,
}

impl OpenTurn {
    fn new(id: u64, started_at_ms: i64) -> Self {
        Self {
            id,
            started_at_ms,
            opened_by: Vec::new(),
            steers: Vec::new(),
            answer: Vec::new(),
            presented: Vec::new(),
            answer_closed: false,
            replied: None,
            first: None,
            keys: BTreeSet::new(),
            measured_ms: None,
            waited_ms: 0,
            waits_since_ms: None,
            past: false,
            line: None,
            lines: BTreeSet::new(),
        }
    }

    /// The item `key` of this turn has `line` for a row to say; whether it
    /// is the turn's newest.
    fn says(&mut self, key: String, line: Line) -> bool {
        let newest = self.line.as_ref().is_some_and(|(held, _)| *held == key);
        if !newest && !self.lines.insert(key.clone()) {
            return false;
        }
        self.line = Some((key, line));
        true
    }

    /// How long it had worked at `now_ms`: neither longer than its provider
    /// measured, nor any of the time it waited for the person, which some
    /// providers count.
    fn worked_ms(&self, now_ms: i64) -> u64 {
        let ran = now_ms - self.started_at_ms - self.waited(now_ms);
        let ran = u64::try_from(ran).unwrap_or(0);
        self.measured_ms.map_or(ran, |measured| measured.min(ran))
    }

    /// How long it had waited for the person at `now_ms`.
    fn waited(&self, now_ms: i64) -> i64 {
        let waits = self.waits_since_ms.map_or(0, |since| now_ms - since);
        self.waited_ms + waits.max(0)
    }

    /// The key of its first item: an input a kind just wrote opened the
    /// turn when it is this.
    pub fn first(&self) -> Option<&str> {
        self.first.as_deref()
    }
}

/// Whether an item of the kind numbered `kind`, read from its body, ends
/// the stretch of reply written before it: anything but the agent's words
/// to the person, its thinking, and what no client draws. The reply before
/// it is then not the turn's last stretch if more follows. The test kind
/// writes Claude's bodies under no kind.
pub(crate) fn breaks_reply(kind: i32, body: &[u8]) -> bool {
    match wire::Kind::try_from(kind) {
        Ok(wire::Kind::Codex) => codex_breaks_reply(body),
        Ok(wire::Kind::Acp) => acp_breaks_reply(body),
        _ => claude_breaks_reply(body),
    }
}

/// Whether an item of the kind numbered `kind`, read from its body, is a
/// change to files that is done.
fn changed_files(kind: i32, body: &[u8]) -> bool {
    let done = |state: i32| state == wire::ToolState::Succeeded as i32;
    match wire::Kind::try_from(kind) {
        Ok(wire::Kind::Codex) => {
            use wire::codex_item::Kind;
            let kind = wire::CodexItem::decode(body).ok().and_then(|it| it.kind);
            matches!(kind, Some(Kind::Work(work)) if done(work.state)
                && matches!(work.of, Some(wire::work::Of::FileChange(_))))
        }
        Ok(wire::Kind::Acp) => {
            use wire::acp_item::Kind;
            let kind = wire::AcpItem::decode(body).ok().and_then(|it| it.kind);
            matches!(kind, Some(Kind::Tool(tool)) if done(tool.state) && !tool.diffs.is_empty())
        }
        _ => {
            use wire::claude_item::Kind;
            use wire::claude_tool_input::Of;
            let kind = wire::ClaudeItem::decode(body).ok().and_then(|it| it.kind);
            matches!(kind, Some(Kind::Tool(tool)) if done(tool.state)
                && matches!(tool.input.as_ref().and_then(|input| input.of.as_ref()), Some(Of::Edit(_))))
        }
    }
}

fn claude_breaks_reply(body: &[u8]) -> bool {
    use wire::claude_item::Kind;
    use wire::claude_tool_input::Of;
    let Ok(item) = wire::ClaudeItem::decode(body) else {
        return true;
    };
    match item.kind {
        Some(Kind::Message(_) | Kind::Thinking(_)) => false,
        Some(Kind::Tool(tool)) => !matches!(
            tool.input.as_ref().and_then(|input| input.of.as_ref()),
            Some(Of::TaskList(_))
        ),
        _ => true,
    }
}

fn codex_breaks_reply(body: &[u8]) -> bool {
    use wire::codex_item::Kind;
    let Ok(item) = wire::CodexItem::decode(body) else {
        return true;
    };
    !matches!(
        item.kind,
        Some(Kind::Message(_) | Kind::Reasoning(_) | Kind::SafetyCheck(_))
    )
}

fn acp_breaks_reply(body: &[u8]) -> bool {
    use wire::acp_item::Kind;
    let Ok(item) = wire::AcpItem::decode(body) else {
        return true;
    };
    match item.kind {
        Some(Kind::Message(_) | Kind::Thought(_)) => false,
        // A question tool's call is drawn by its ask's row.
        Some(Kind::Tool(tool)) => tool.ask_item_key.is_empty(),
        _ => true,
    }
}

impl TurnCounter {
    /// The running turn's id, starting one if none is running: its open
    /// record goes in the step.
    pub fn begin(&mut self, now_ms: i64) -> u64 {
        if let Some(turn) = &self.current {
            return turn.id;
        }
        self.last_id += 1;
        self.current = Some(OpenTurn::new(self.last_id, now_ms));
        self.records.push(wire::Turn {
            id: self.last_id,
            started_at_ms: now_ms,
            ..Default::default()
        });
        self.last_id
    }

    pub fn current(&self) -> Option<&OpenTurn> {
        self.current.as_ref()
    }

    /// A complete reply under `key`: it joins the answer's stretch, or
    /// starts a new one when something else was written since.
    pub fn note_message(&mut self, key: &str) {
        if let Some(turn) = &mut self.current {
            if std::mem::take(&mut turn.answer_closed) {
                turn.answer.clear();
            }
            if !turn.answer.iter().any(|held| held == key) {
                turn.answer.push(key.to_owned());
            }
        }
    }

    /// The provider measured the running turn to have worked `duration_ms`.
    pub(crate) fn measured(&mut self, duration_ms: u64) {
        if let Some(turn) = &mut self.current {
            turn.measured_ms = Some(duration_ms);
        }
    }

    /// Whether the running turn waits for the person from now on.
    pub(crate) fn waits(&mut self, waits: bool, now_ms: i64) {
        let Some(turn) = &mut self.current else {
            return;
        };
        match (waits, turn.waits_since_ms) {
            (true, None) => turn.waits_since_ms = Some(now_ms),
            (false, Some(since)) => {
                turn.waited_ms += (now_ms - since).max(0);
                turn.waits_since_ms = None;
            }
            _ => {}
        }
    }

    /// The input item `key` opened the running turn; false when none runs.
    pub(crate) fn opened_by(&mut self, key: &str) -> bool {
        let Some(turn) = &mut self.current else {
            return false;
        };
        if !turn.opened_by.iter().any(|held| held == key) {
            turn.opened_by.push(key.to_owned());
            self.restate();
        }
        true
    }

    /// The input item `key` was delivered into the running turn.
    pub(crate) fn steered(&mut self, key: &str) {
        if let Some(turn) = &mut self.current
            && !turn.steers.iter().any(|held| held == key)
        {
            turn.steers.push(key.to_owned());
            self.restate();
        }
    }

    /// The item `key` of the running turn holds something presented to the
    /// person.
    pub(crate) fn presented(&mut self, key: &str) {
        if let Some(turn) = &mut self.current
            && !turn.presented.iter().any(|held| held == key)
        {
            turn.presented.push(key.to_owned());
            self.restate();
        }
    }

    /// Writes the running turn's record again with the items it now
    /// names: in place of one this step already wrote for it, so a turn
    /// opened by a prompt in one step has one open record.
    fn restate(&mut self) {
        let Some(turn) = &self.current else { return };
        let written = self
            .records
            .iter_mut()
            .rev()
            .find(|record| record.id == turn.id && record.ended_at_ms.is_none());
        match written {
            Some(record) => {
                record.opened_by.clone_from(&turn.opened_by);
                record.steers.clone_from(&turn.steers);
                record.presented.clone_from(&turn.presented);
            }
            None => self.records.push(wire::Turn {
                id: turn.id,
                started_at_ms: turn.started_at_ms,
                opened_by: turn.opened_by.clone(),
                steers: turn.steers.clone(),
                presented: turn.presented.clone(),
                ..Default::default()
            }),
        }
    }

    /// A person replied to the question `key` instead of answering it.
    pub(crate) fn replied_instead(&mut self, key: &str) {
        if let Some(turn) = &mut self.current {
            turn.replied = Some(key.to_owned());
        }
    }

    /// The stamp of an item under `key` written now that the step does not
    /// already hold: the running turn's id, which takes the key, or 0
    /// between turns and for a key first written between them.
    pub(crate) fn stamp(&mut self, key: &str, breaks_reply: impl FnOnce() -> bool) -> u64 {
        let Some(turn) = &mut self.current else {
            self.loose.insert(key.to_owned());
            return 0;
        };
        if self.loose.contains(key) {
            return 0;
        }
        if turn.keys.insert(key.to_owned()) {
            turn.first.get_or_insert_with(|| key.to_owned());
            if !turn.answer.is_empty() && breaks_reply() {
                turn.answer_closed = true;
            }
        }
        turn.id
    }

    /// Whether `key` is an item of a turn that ended before the step in
    /// hand.
    pub(crate) fn was_ended(&self, key: &str) -> bool {
        self.ended.contains(key)
    }

    /// Ends the running turn at `now_ms` as `outcome`, with the failure's
    /// words or the incarnation end it exited under: its end record goes in
    /// the step, whole. The turn as it ran and its record are returned;
    /// None when none ran.
    pub(crate) fn end(
        &mut self,
        now_ms: i64,
        outcome: wire::TurnOutcome,
        detail: Option<String>,
        exit: Option<wire::IncarnationEnd>,
    ) -> Option<(OpenTurn, wire::Turn)> {
        let mut turn = self.current.take()?;
        let outcome = match turn.replied.take() {
            Some(question) if outcome == wire::TurnOutcome::Interrupted => {
                turn.answer = vec![question];
                wire::TurnOutcome::Completed
            }
            Some(question) if outcome == wire::TurnOutcome::Completed => {
                turn.answer = vec![question];
                outcome
            }
            _ => outcome,
        };
        let body = wire::TurnBody {
            detail: detail.unwrap_or_default(),
            duration_ms: match turn.waited(now_ms) {
                0 => turn.measured_ms,
                _ => Some(turn.worked_ms(now_ms)),
            },
        };
        let record = wire::Turn {
            id: turn.id,
            started_at_ms: turn.started_at_ms,
            ended_at_ms: Some(now_ms.max(turn.started_at_ms)),
            outcome: outcome as i32,
            opened_by: turn.opened_by.clone(),
            steers: turn.steers.clone(),
            answer: turn.answer.clone(),
            presented: turn.presented.clone(),
            body: if body == wire::TurnBody::default() {
                Vec::new()
            } else {
                body.encode_to_vec()
            },
            exit,
            ..Default::default()
        };
        self.records.push(record.clone());
        self.ending.extend(std::mem::take(&mut turn.keys));
        self.loose.clear();
        Some((turn, record))
    }

    /// The records written in the step in hand, for the step; the keys of
    /// a turn it ended count as ended from the next step on.
    pub(crate) fn take_records(&mut self) -> (Vec<wire::Turn>, Vec<String>) {
        let ending = std::mem::take(&mut self.ending);
        for key in &ending {
            self.ended.remember(key);
        }
        (std::mem::take(&mut self.records), ending)
    }

    /// Forgets the keys of ended turns, at the end of the step that ended
    /// them: a provider subagent's run is one turn, and what is written for
    /// it after its end is outside its run, which its own check sees.
    pub(crate) fn forget_ended(&mut self) {
        self.ended = checks::Recent::default();
    }
}

/// An item as an interpreter builds it; the envelope's agent, kind and
/// producer version are filled in by [`Shared::item`].
#[derive(Clone, Debug, Default)]
pub struct ItemDraft {
    pub key: String,
    pub text: String,
    pub attachments: Vec<Attachment>,
    /// The attachments are something the agent presented to the person
    /// outside its reply, which its turn keeps in view.
    pub presents: bool,
    pub input_id: Vec<u8>,
    /// A person sent it to this agent ([`Shared::from_person`]).
    pub from_person: bool,
    /// The per-kind item message, encoded.
    pub body: Vec<u8>,
    /// The provider's own timestamp. When absent: the time an open item
    /// was first emitted, so a stream keeps the moment it started, else the
    /// interpreter's clock. A kind re-emitting a completed item (a tool
    /// call's result) passes the time it started.
    pub at_ms: Option<i64>,
    /// No append will follow. Anything not complete stays open, and a
    /// resume re-emits it in full.
    pub complete: bool,
    /// The turn it belongs to when that is not the one running as it is
    /// first written: a boundary drawn above a prompt that went in before
    /// the provider started sits between turns (0). None for everything
    /// else, which belongs to the turn running when it is first written,
    /// or to none.
    pub turn: Option<u64>,
}

/// Bytes an agent presented as an attachment of its reply: an image or a
/// file named `name`, referenced by the blob its write stores.
pub(crate) fn presented(
    image: bool,
    name: &str,
    mime: &str,
    bytes: Vec<u8>,
) -> (Attachment, Effect) {
    use sha2::Digest as _;

    let hash = sha2::Sha256::digest(&bytes).to_vec();
    let blob = attachments::blob_ref(hash.clone(), name.to_owned(), mime.to_owned(), &bytes);
    let attachment = Attachment {
        of: Some(if image {
            wire::attachment::Of::Image(blob)
        } else {
            wire::attachment::Of::File(blob)
        }),
        ..Default::default()
    };
    (attachment, Effect::WriteBlob { hash, bytes })
}

/// Base64 as a provider writes it in a content block, decoded.
pub(crate) fn base64_bytes(data: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(data).ok()
}

/// A finished reply that may already hold placeholders for what the agent
/// presented beside its words, each with its attachment in order: the
/// elements in the words between them become placeholders and attachments
/// too ([`parse_reply`]), each kept in its place among the others.
pub fn parse_reply_between(text: &str, attachments: &[Attachment]) -> (String, Vec<Attachment>) {
    let mut out = String::with_capacity(text.len());
    let mut all = Vec::new();
    let mut presented = attachments.iter();
    for (at, words) in text.split(attachments::PLACEHOLDER).enumerate() {
        if at > 0 {
            out.push(attachments::PLACEHOLDER);
            all.extend(presented.next().cloned());
        }
        let (words, found) = parse_reply(words.to_owned());
        out.push_str(&words);
        all.extend(found);
    }
    // Attachments with no placeholder left, which a well-formed item never
    // has, stay listed rather than lost.
    all.extend(presented.cloned());
    (out, all)
}

/// A finished reply's text and attachments. The attach tool answers a model
/// with an attachment element to put in its reply; each element that
/// parses becomes the placeholder and an attachment, so clients draw the
/// file where the model put it and fetch its bytes by hash. An element that
/// does not parse stays text as written, and a reply with none is returned
/// untouched.
pub fn parse_reply(text: String) -> (String, Vec<Attachment>) {
    let parsed = attachments::parse(&text);
    if parsed.positioned.attachments.is_empty() {
        return (text, Vec::new());
    }
    (parsed.positioned.text, parsed.positioned.attachments)
}

/// One step's output as it is assembled.
#[derive(Debug, Default)]
pub struct Emit {
    pub(crate) step: Step,
    effects: Vec<Effect>,
}

impl Emit {
    pub fn effect(&mut self, effect: Effect) {
        self.effects.push(effect);
    }

    pub fn effects(&self) -> &[Effect] {
        &self.effects
    }

    /// Leaves out the verdicts since `from`, which are of a message that
    /// nobody sent.
    pub(crate) fn answers_nobody(&mut self, from: usize) {
        let since = self.effects.split_off(from);
        let since = since.into_iter();
        self.effects
            .extend(since.filter(|effect| !matches!(effect, Effect::Reply { .. })));
    }

    pub fn items(&self) -> &[Item] {
        &self.step.items
    }

    /// Says the agent's program took a model a person picked, for its
    /// host to keep for the next new agent of the program.
    pub fn picked_model(&mut self, model: String) {
        self.step.picked.get_or_insert_default().model = Some(model);
    }

    /// Says the agent's program took an effort a person picked.
    pub fn picked_effort(&mut self, effort: String) {
        self.step.picked.get_or_insert_default().effort = Some(effort);
    }

    /// Says the agent's program took a permission a person picked.
    pub fn picked_permission(&mut self, permission: String) {
        self.step.picked.get_or_insert_default().permission = Some(permission);
    }

    /// Makes this step the incarnation's last, saying why it ended: the
    /// daemon reads the cause from the journal and puts it on the row.
    pub fn end_incarnation(&mut self, end: wire::IncarnationEnd) {
        self.step.incarnation_end = Some(end);
    }
}

/// How much of a running command's output an item keeps: the newest
/// output up to twice this, then the last this much again.
pub const OUTPUT_CAP: usize = 64 * 1024;

/// What extending a command's output did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Sent as an append.
    Appended,
    /// The kept text was cut, dropping this many bytes from its front; the
    /// caller sends the item whole.
    Cut { dropped: u64 },
    /// The item is not open; the caller sends it whole.
    NotOpen,
}

/// Where to cut output longer than twice [`OUTPUT_CAP`] so the last cap's
/// worth stays: just after the first line break in it, else at the first
/// character boundary. Zero when the text is short enough to keep whole.
pub fn output_cut(text: &str) -> usize {
    if text.len() <= 2 * OUTPUT_CAP {
        return 0;
    }
    let from = text.len() - OUTPUT_CAP;
    match text.as_bytes()[from..]
        .iter()
        .position(|byte| *byte == b'\n')
    {
        Some(at) if from + at + 1 < text.len() => from + at + 1,
        _ => (from..=text.len())
            .find(|at| text.is_char_boundary(*at))
            .unwrap_or(text.len()),
    }
}

/// Where to cut a text longer than twice [`OUTPUT_CAP`] so its first cap's
/// worth stays: just after the last line break in it, else at the last
/// character boundary. The text's length when it is short enough to keep
/// whole.
pub(crate) fn head_cut(text: &str) -> usize {
    if text.len() <= 2 * OUTPUT_CAP {
        return text.len();
    }
    let end = (0..=OUTPUT_CAP)
        .rev()
        .find(|at| text.is_char_boundary(*at))
        .unwrap_or(0);
    match text[..end].rfind('\n') {
        Some(at) if at > 0 => at + 1,
        _ => end,
    }
}

/// One agent's items and appends in the step in hand, with the items it
/// holds open: the agent's own, or one of its provider subagents'. Both
/// follow the same rules, so both are written here.
pub(crate) struct Lane<'p> {
    pub(crate) open: &'p mut BTreeMap<String, Item>,
    pub(crate) items: &'p mut Vec<Item>,
    pub(crate) appends: &'p mut Vec<Append>,
    pub(crate) watch: &'p mut Watch,
    /// The turns of the agent these are, which stamp each item.
    pub(crate) turns: &'p mut TurnCounter,
    /// The subagent these are, None for the agent's own. Item keys are
    /// unique within one agent's chat only, so the keys the checks remember
    /// closing are kept apart per agent.
    pub(crate) scope: Option<&'p [u8]>,
}

impl Lane<'_> {
    /// The key the checks remember an item by.
    fn watched(&self, key: &str) -> String {
        match self.scope {
            None => key.to_owned(),
            Some(agent) => format!("{}/{key}", serde_pb::to_hex(agent)),
        }
    }

    pub(crate) fn item(&mut self, kind: i32, now_ms: i64, draft: ItemDraft) {
        let at_ms = draft
            .at_ms
            .unwrap_or_else(|| self.open.get(&draft.key).map_or(now_ms, |open| open.at_ms));
        self.turn_written(&draft.key);
        // An item keeps the turn it was first written in, as the store
        // keeps it: one the step already holds, or one still streaming, is
        // stamped as it was.
        let held = self
            .items
            .iter()
            .find(|held| held.key == draft.key)
            .or_else(|| self.open.get(&draft.key))
            .map(|held| held.turn);
        let turn = match (draft.turn, held) {
            (Some(turn), _) | (None, Some(turn)) => turn,
            (None, None) => self
                .turns
                .stamp(&draft.key, || breaks_reply(kind, &draft.body)),
        };
        if draft.presents && turn != 0 {
            self.turns.presented(&draft.key);
        }
        let item = Item {
            key: draft.key,
            order: 0,
            revision: 0,
            input_id: draft.input_id,
            text: draft.text,
            attachments: draft.attachments,
            kind,
            body: draft.body,
            at_ms,
            turn,
            from_person: draft.from_person,
        };
        let watched = self.watched(&item.key);
        if draft.complete {
            self.open.remove(&item.key);
            self.watch.closed(&watched);
        } else {
            if !self.open.contains_key(&item.key) && self.watch.was_closed(&watched) {
                self.watch.broke(
                    checks::ITEM_BEFORE_OPEN,
                    "an item was opened again after its final state",
                );
            }
            self.open.insert(item.key.clone(), item.clone());
        }
        // A step's items commit before its appends, and a key appears once
        // per step: this full state supersedes anything the step already
        // holds for the key.
        self.appends.retain(|append| append.key != item.key);
        match self.items.iter_mut().find(|held| held.key == item.key) {
            Some(held) => *held = item,
            None => self.items.push(item),
        }
    }

    /// Notes a write to `key` when it is an item of a turn that already
    /// ended.
    fn turn_written(&mut self, key: &str) {
        if self.turns.was_ended(key) {
            self.watch.broke(
                checks::TURN_ITEM_AFTER_END,
                format!("{key} was written after its turn ended"),
            );
        }
    }

    pub(crate) fn append(&mut self, key: &str, text: &str) -> bool {
        if !self.open.contains_key(key) {
            return false;
        }
        self.turn_written(key);
        let Some(item) = self.open.get_mut(key) else {
            return false;
        };
        item.text.push_str(text);
        if let Some(held) = self.items.iter_mut().find(|held| held.key == key) {
            held.text.push_str(text);
            return true;
        }
        self.appends.push(Append {
            key: key.to_owned(),
            base_revision: 0,
            revision: 0,
            text: text.to_owned(),
        });
        true
    }

    pub(crate) fn append_output(&mut self, key: &str, text: &str) -> Output {
        let Some(item) = self.open.get_mut(key) else {
            return Output::NotOpen;
        };
        if item.text.len() + text.len() <= 2 * OUTPUT_CAP {
            self.append(key, text);
            return Output::Appended;
        }
        item.text.push_str(text);
        let dropped = output_cut(&item.text);
        item.text.drain(..dropped);
        Output::Cut {
            dropped: dropped as u64,
        }
    }
}

/// Everything kind-neutral an interpreter holds. Every field is checkpointed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "", deserialize = ""))]
pub struct Shared<A: OpenAsk> {
    #[serde(with = "serde_pb::bytes")]
    agent: Vec<u8>,
    /// The wire Kind's integer.
    kind: i32,
    now_ms: i64,
    /// The provider accepts input.
    started: bool,
    /// A turn is running: submitted, or reported by the provider.
    busy: bool,
    queue: Queue,
    /// No provider has taken input in this incarnation yet.
    fresh: bool,
    /// The incarnation's first prompt, given before the provider could take
    /// it with nothing ahead of it. It is already the first turn and is
    /// drawn as sent; only the write to the provider waits.
    #[serde(with = "serde_pb::opt_msg")]
    opening: Option<QueuedInput>,
    /// The input id of the prompt drawn ahead of its write, so neither the
    /// write nor the provider's record of it draws a second row.
    drawn_early: Option<Vec<u8>>,
    asks: Asks<A>,
    /// Agent messages the provider accepted and has not yet consumed, by
    /// envelope id. A one-shot agent does not exit while this is non-empty.
    #[serde(with = "serde_pb::bytes_set")]
    pending_messages: BTreeSet<Vec<u8>>,
    /// The newest inputs and agent messages accepted, by id, oldest first
    /// and at most [`REMEMBERED`]. Whoever sent one and lost the answer
    /// sends it again under its id: it is accepted again, and nothing more
    /// is done for it.
    #[serde(default, with = "serde_pb::bytes_vec")]
    accepted_ids: Vec<Vec<u8>>,
    /// Agent messages accepted and not yet given to the provider, oldest
    /// first: one that came before the provider took input, the one the
    /// incarnation begins with among them. Their rows are still to be drawn,
    /// and they outlast the incarnation if its provider never takes them.
    #[serde(default, with = "serde_pb::msgs")]
    waiting_messages: Vec<Envelope>,
    /// The agent messages accepted since the last step was written, by
    /// envelope id, for that step's `accepted`: what the daemon answers
    /// their senders by, as a message's row waits for the turn that takes
    /// it.
    #[serde(skip)]
    accepted: Vec<Vec<u8>>,
    #[serde(default)]
    usage: Usage,
    working_on: Option<String>,
    /// What a person reads the agent as, when it is not the name.
    title: Option<String>,
    /// Where the agent works, which its row names files from.
    #[serde(default)]
    folder: String,
    /// The first line of the newest words the agent wrote to the person, in
    /// whichever turn: what its row says once no turn runs.
    #[serde(default)]
    said: Option<String>,
    /// Nobody chose the name, so the provider's title stands in for it.
    provider_titles: bool,
    /// The newest title a person gave the conversation through the
    /// provider's own command for it (Claude's `/rename`).
    /// Claude writes it again as the conversation goes on and at each
    /// resume; only a new one is news, so a rename in amux stays.
    person_title: Option<String>,
    /// Why the turn now over could not finish, from the provider's own
    /// failure, until the next turn starts.
    #[serde(with = "serde_pb::opt_msg")]
    trouble: Option<wire::BlockedNotice>,
    /// The newest plan's own title; a plan ask points at it.
    plan_title: String,
    turn: TurnCounter,
    /// Prompts handed to the provider and not yet reflected, oldest first:
    /// the reflection FIFO.
    #[serde(with = "serde_pb::bytes_vec")]
    submitted: Vec<Vec<u8>>,
    /// Items emitted and not complete, at their full current state.
    #[serde(with = "serde_pb::msg_map")]
    open_items: BTreeMap<String, Item>,
    /// The last snapshot emitted, so a step emits one only when it changed.
    #[serde(with = "serde_pb::opt_msg")]
    last_snapshot: Option<Snapshot>,
    /// The repository facts the agent process last read.
    #[serde(with = "serde_pb::opt_msg")]
    git: Option<wire::Git>,
    /// What the provider runs in the background, as its interpreter last
    /// tracked it; None until the provider says.
    #[serde(with = "serde_pb::opt_msg")]
    jobs: Option<wire::BackgroundJobs>,
    /// The hash of the catalogue last written; None until the provider
    /// says what it offers.
    catalogue: Option<Vec<u8>>,
    /// The agent is being stopped: the turn the stop cuts short ends
    /// stopped, however the provider words its end.
    stopping: bool,
    /// The incarnation is on its way out, stopped or with its daemon lost:
    /// nothing more is handed to the provider from the queue, so what waits
    /// there stays for the next incarnation rather than going to a
    /// provider about to be closed.
    leaving: bool,
    /// The provider ended with no turn under way, closed by a suspension or
    /// gone of its own accord: the agent reads idle, not starting, until its
    /// next incarnation. A restart of the machine that cut the provider off
    /// reads it so, and suspends it rather than continuing a turn.
    #[serde(default)]
    ended_idle: bool,
    /// The provider will not open its session until the person signs in:
    /// the agent reads idle, waiting on them, not starting, though it takes
    /// no prompt yet, and what is sent waits in the queue.
    #[serde(default)]
    awaiting_sign_in: bool,
    /// What the provider process holds that ending it would lose: its
    /// scheduled wake-ups, a grant for its session, and a turn it owes.
    #[serde(default)]
    held: Held,
    /// When the agent last finished a turn and went idle; None before its
    /// first, and while a turn runs.
    #[serde(default)]
    idle_since_ms: Option<i64>,
    /// Housekeeping amux started on its own while the agent was idle is
    /// under way: no turn of anybody's, but the provider is busy with it,
    /// so the queue waits and the agent reads as working.
    #[serde(default)]
    housekeeping: bool,
    /// Housekeeping already ran in this idle stretch; the next turn ends it.
    #[serde(default)]
    housekept: bool,
    /// The provider subagents running in this agent's provider process, by
    /// the provider's id for each. A checkpoint with none writes none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    subagents: BTreeMap<String, Native<A>>,
    /// Each provider subagent's turns, by the provider's id for it: one per
    /// run. Kept past the subagent's end, so a continuation's turn takes
    /// the next id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    subagent_turns: BTreeMap<String, TurnCounter>,
    /// What the agent can do, as its snapshot says: fixed by the kind for
    /// Claude and Codex, and for an ACP agent set by its interpreter from
    /// what the agent's program said. None until then.
    #[serde(default, with = "serde_pb::opt_msg")]
    capabilities: Option<wire::AgentCapabilities>,
    /// What the kind last said of the session that every kind says the same
    /// way, for the snapshot's envelope.
    #[serde(default)]
    reported: Reported,
    /// The input id of the prompt this incarnation was resumed with to
    /// carry on a turn its machine's restart cut short, which nobody sent.
    #[serde(default, with = "serde_pb::opt_bytes")]
    continued: Option<Vec<u8>>,
    /// When the chat setup brought in was last used, until the agent first
    /// reads idle: it has been since then.
    #[serde(default)]
    last_used_ms: Option<i64>,
    /// The input id of the first prompt when another agent started this
    /// one and wrote it. The provider reads it as any prompt, so only its
    /// row's `from_person` tells.
    #[serde(default, with = "serde_pb::opt_bytes")]
    agents_prompt: Option<Vec<u8>>,
    /// It has a parent, which waits for it.
    #[serde(default)]
    pub(crate) has_parent: bool,
    /// What it asked its person to allow, and what it may do with a key.
    #[serde(default)]
    pub(crate) requests: Requests,
    /// What the checks after every step watch.
    watch: Watch,
}

/// What a kind says of its session that every kind says the same way,
/// for [`Shared::report`]. Each value is absent while unknown.
#[derive(Clone, Debug, Default)]
pub struct Report<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub permission: Option<&'a str>,
    pub mode: Option<&'a str>,
    /// The running model as a person reads it.
    pub model_name: Option<String>,
    pub sign_in: Option<wire::SignIn>,
    /// The provider's id for the conversation.
    pub conversation: Option<&'a str>,
    /// How full the context window is; unknown until the provider says.
    pub context: Option<wire::ContextMeter>,
    /// The provider's tool servers and how each stands.
    pub tool_servers: Vec<wire::ToolServer>,
}

/// The last [`Report`], as the snapshot's envelope says it.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Reported {
    #[serde(default, with = "serde_pb::opt_msg")]
    settings: Option<wire::AgentSettings>,
    #[serde(default)]
    model_name: Option<String>,
    #[serde(default, with = "serde_pb::opt_msg")]
    sign_in: Option<wire::SignIn>,
    #[serde(default)]
    conversation: Option<String>,
    #[serde(default, with = "serde_pb::opt_msg")]
    context: Option<wire::ContextMeter>,
    #[serde(default, with = "serde_pb::msgs")]
    tool_servers: Vec<wire::ToolServer>,
}

/// What a provider process holds that a kill and resume would lose or cut
/// short, beyond its background jobs. Each process starts holding nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Held {
    /// A background job ended between turns, and the provider reports it
    /// in a turn of its own that has not started yet.
    turn_owed: bool,
    /// The wake-ups it has scheduled and not yet run, by the provider's id
    /// for each, or one amux gives it.
    wakeups: BTreeMap<String, Wakeup>,
    /// amux answered an ask with a grant that lasts for the provider's
    /// session, which no resume restores.
    session_grant: bool,
}

/// A wake-up a provider scheduled for itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wakeup {
    /// It runs again after each firing until it is cancelled.
    pub recurring: bool,
    /// When it fires next, as the provider said; none when it did not.
    pub at_ms: Option<i64>,
}

/// The start boundary a kind drew above an incarnation's first prompt
/// before its provider started, which the provider's own start fills in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct EarlyBoundary {
    pub key: String,
    /// The `BoundaryKind` it was drawn as.
    pub kind: i32,
}

impl EarlyBoundary {
    /// The key to write the start's boundary on, when it is not the kind
    /// already drawn there.
    pub fn refill(self, kind: wire::BoundaryKind) -> Option<String> {
        (self.kind != kind as i32).then_some(self.key)
    }
}

impl<A: OpenAsk> Shared<A> {
    /// The state an agent starts from: its queue seeded from the spawn's
    /// prompt, the clock at the spec's creation time.
    pub fn new(spec: &AgentSpec, kind: wire::Kind) -> Self {
        let mut shared = Self {
            agent: spec.agent_id.clone(),
            kind: kind as i32,
            now_ms: spec.created_at_ms,
            started: false,
            busy: false,
            queue: Queue::default(),
            fresh: true,
            opening: None,
            drawn_early: None,
            asks: Asks::default(),
            pending_messages: BTreeSet::new(),
            accepted_ids: Vec::new(),
            waiting_messages: Vec::new(),
            accepted: Vec::new(),
            usage: Usage::default(),
            working_on: None,
            title: spec.title.clone(),
            folder: spec.folder.clone(),
            said: None,
            provider_titles: !spec.name_given,
            person_title: None,
            trouble: None,
            plan_title: String::new(),
            turn: TurnCounter::default(),
            submitted: Vec::new(),
            open_items: BTreeMap::new(),
            last_snapshot: None,
            // What the host read as it made the agent, until the agent
            // reads its own.
            git: spec.checkout.clone().map(|checkout| wire::Git {
                checkout: Some(Box::new(checkout)),
                ..Default::default()
            }),
            jobs: None,
            catalogue: None,
            stopping: false,
            leaving: false,
            ended_idle: false,
            awaiting_sign_in: false,
            held: Held::default(),
            idle_since_ms: None,
            housekeeping: false,
            housekept: false,
            subagents: BTreeMap::new(),
            subagent_turns: BTreeMap::new(),
            capabilities: wire::AgentCapabilities::fixed(kind),
            reported: Reported::default(),
            continued: None,
            last_used_ms: spec.fork.as_ref().and_then(|fork| fork.last_used_at_ms),
            agents_prompt: None,
            has_parent: spec.parent.is_some(),
            requests: Requests::default(),
            watch: Watch::default(),
        };
        shared.bootstrap(spec);
        shared
    }

    /// Carries this state into the agent's next incarnation under `spec`:
    /// the clock moves on, and a prompt the spec brings (a resume or wake
    /// with a prompt, or a parent's message) is taken as a new agent's is.
    pub fn reincarnate(&mut self, spec: &AgentSpec) {
        // A turn the last incarnation left running ended with it: its
        // process was gone before the interpreter saw it exit, and a new
        // provider process cannot carry on the old one's work. So did the
        // run of each subagent it never ended.
        if self
            .close_turn(wire::TurnOutcome::Exited, None, None)
            .is_some()
        {
            self.busy = false;
        }
        let now_ms = self.now_ms;
        for turns in self.subagent_turns.values_mut() {
            turns.end(now_ms, wire::TurnOutcome::Exited, None, None);
        }
        self.submitted_lost();
        self.stopping = false;
        self.leaving = false;
        self.ended_idle = false;
        // The row's word, which a rename while the agent was not running
        // has changed.
        self.title.clone_from(&spec.title);
        self.provider_titles = !spec.name_given;
        // A new provider process runs nothing in the background yet, and
        // holds nothing the last one did.
        self.set_jobs(Vec::new());
        self.held = Held::default();
        // Nor any subagent of the last one. One that process never ended
        // takes the end of its incarnation, which the journal holds.
        self.subagents.clear();
        // A kind whose agents are all alike says again what this build's
        // agents of it can do; an ACP agent's interpreter says it from the
        // new process's handshake.
        if let Some(fixed) = wire::Kind::try_from(self.kind)
            .ok()
            .and_then(wire::AgentCapabilities::fixed)
        {
            self.capabilities = Some(fixed);
        }
        self.now_ms = self.now_ms.max(spec.created_at_ms);
        self.fresh = true;
        self.has_parent = spec.parent.is_some();
        for envelope in self.requests.process_starts(&spec.open_requests) {
            self.message_accepted(envelope);
        }
        self.bootstrap(spec);
    }

    /// The incarnation's first input, from its spec, taken as the same input
    /// arriving while the provider starts is: an agent's message waits for
    /// the provider, a prompt with nothing ahead of it opens the
    /// incarnation, and any other prompt joins the queue. One already held,
    /// as a spec built again for the same input is, is not taken twice.
    fn bootstrap(&mut self, spec: &AgentSpec) {
        let Some(bootstrap) = &spec.bootstrap else {
            return;
        };
        let submission = match &bootstrap.of {
            Some(bootstrap::Of::AgentMessage(envelope)) => {
                // Being the first input is its acceptance, which the first
                // step says.
                if self.message_known(&envelope.id) {
                    self.accepted.push(envelope.id.clone());
                } else {
                    self.message_accepted(envelope.clone());
                }
                return;
            }
            Some(bootstrap::Of::Prompt(submission)) => submission,
            None => return,
        };
        let Some(entry) = queued_from_submission(submission) else {
            return;
        };
        if self.accepted_ids.contains(&entry.input_id) {
            return;
        }
        self.remember(&entry.input_id);
        if submission.continuation {
            self.continued = Some(submission.input_id.clone());
        }
        let from = bootstrap.prompt_from.as_ref();
        if from.is_some() && !is_person(from) {
            self.agents_prompt = Some(submission.input_id.clone());
        }
        if self.opens(&entry) {
            self.opening = Some(entry);
        } else {
            self.queue.push(entry);
        }
    }

    /// The item body of the prompt `input_id` names: a continuation when it
    /// is the one this incarnation was resumed with, which nobody sent.
    pub fn prompt(&self, input_id: &[u8]) -> wire::Prompt {
        wire::Prompt {
            continuation: self.continued.as_deref() == Some(input_id),
            ..Default::default()
        }
    }

    /// Whether a person sent `entry` to this agent, so its row is one of
    /// theirs: not another agent's message, the first prompt of an agent another
    /// agent started, or amux's own continuation.
    pub fn from_person(&self, entry: &QueuedInput) -> bool {
        is_person(entry.sender.as_ref())
            && ![&self.continued, &self.agents_prompt]
                .iter()
                .any(|id| id.as_ref() == Some(&entry.input_id))
    }

    /// The first journal frame: a Snapshot, phase starting, the body at the
    /// kind's explicit unknowns.
    pub fn initial_step(&mut self, unknown_body: Vec<u8>) -> Step {
        let mut emit = Emit::default();
        self.flush_turns(&mut emit);
        self.snapshot_into(&mut emit, unknown_body, None, true);
        emit.step
    }

    /// Finishes a step: appends a Snapshot if anything a client draws from
    /// it changed, and judges the step by every interpreter's checks.
    pub fn finish(&mut self, mut emit: Emit, body: Vec<u8>, notice: Option<Notice>) -> Stepped {
        for effect in &emit.effects {
            if let Effect::Reply { input_id, verdict } = effect
                && matches!(verdict.of, Some(wire::send_input_response::Of::Accepted(_)))
                // An answer to a request goes by the request's id, and so does
                // the message that says what came of it, which is yet to come.
                && !self.requests.is_doing(input_id)
            {
                self.remember(input_id);
            }
        }
        self.settle_subagents(&mut emit);
        self.turn.waits(!self.asks.is_empty(), self.now_ms);
        self.flush_turns(&mut emit);
        self.snapshot_into(&mut emit, body, notice, false);
        self.judge(&emit);
        let mut items = emit.step.items.iter();
        Stepped {
            changed_files: items.any(|item| changed_files(item.kind, &item.body)),
            step: emit.step,
            effects: emit.effects,
            broken: self.watch.finish(),
        }
    }

    /// Moves what the step learned of the account and the turn records it
    /// wrote into it: the agent's own, and
    /// a subagent's that was not written with its part (the end of a run
    /// its incarnation never ended). An item of a turn that ended here is
    /// final by the step's end.
    fn flush_turns(&mut self, emit: &mut Emit) {
        emit.step.accepted.append(&mut self.accepted);
        emit.step.usage = self.usage.take(self.now_ms);
        let (records, ending) = self.turn.take_records();
        emit.step.turns.extend(records);
        if let Some(key) = ending.iter().find(|key| self.open_items.contains_key(*key)) {
            self.watch.broke(
                checks::TURN_ITEM_AFTER_END,
                format!("{key} is still streaming when its turn ended"),
            );
        }
        for (child, turns) in &mut self.subagent_turns {
            let (records, _) = turns.take_records();
            // A subagent's run is one turn, so its counter would carry the
            // keys of everything it wrote in every checkpoint from its end
            // on. A write after its run ended is the run's own check's.
            turns.forget_ended();
            if !records.is_empty() {
                let agent = subagent_id(&self.agent, child);
                crate::subagent::part(emit, &agent).turns.extend(records);
            }
        }
    }

    /// The checks that read the whole step; the others are judged where
    /// the step does what they watch.
    fn judge(&mut self, emit: &Emit) {
        if self.watch.exited {
            if self.turn.current().is_some() {
                self.watch
                    .broke(checks::EXIT_LEFT_OPEN, "a turn is still running");
            }
            if !self.open_items.is_empty() {
                let detail = format!("{} items are still streaming", self.open_items.len());
                self.watch.broke(checks::EXIT_LEFT_OPEN, detail);
            }
        }
        for effect in &emit.effects {
            if let Effect::Reply { input_id, verdict } = effect
                && matches!(verdict.of, Some(wire::send_input_response::Of::Accepted(_)))
                && self
                    .watch
                    .answers
                    .iter()
                    .any(|(answer, open)| answer == input_id && !open)
            {
                self.watch.broke(
                    checks::CLOSED_ASK_ANSWERED,
                    "an answer to an ask that was not open was accepted",
                );
            }
        }
        if emit
            .step
            .appends
            .iter()
            .any(|append| !self.open_items.contains_key(&append.key))
        {
            self.watch.broke(
                checks::ITEM_BEFORE_OPEN,
                "an append names an item that is not open",
            );
        }
    }

    /// What is open and pending, by key, for the agent's record; `arm`
    /// reads an item body's arm.
    pub fn structure(&self, arm: impl Fn(&[u8]) -> String) -> crate::shape::Structure {
        crate::shape::Structure {
            open_items: self
                .open_items
                .iter()
                .map(|(key, item)| (key.clone(), arm(&item.body)))
                .collect(),
            queue: self
                .queue
                .entries()
                .iter()
                .map(|entry| entry.input_id.clone())
                .collect(),
            asks: self
                .asks
                .open_asks()
                .iter()
                .map(|ask| (ask.key().to_owned(), ask.item_key().to_owned()))
                .collect(),
            submitted: self.submitted.clone(),
            pending_messages: self.pending_messages.iter().cloned().collect(),
            turn: self.turn.current().map(|turn| turn.id),
            phase: self.phase() as i32,
        }
    }

    /// A tool's result arrived for a call this interpreter never saw, so it
    /// has nowhere to go: the call's fact was missed or misread. `fact`
    /// names the kind of fact the result came in.
    pub fn result_without_call(&mut self, fact: &str) {
        self.watch.broke(
            checks::TOOL_RESULT_WITHOUT_CALL,
            format!("a result in {fact} for a call it never saw"),
        );
    }

    /// The step a resume starts with: every open item in full on its known
    /// key, and the snapshot. At-least-once; downstream dedupes by key.
    pub fn resume_step(&mut self, body: Vec<u8>) -> Step {
        let mut emit = Emit::default();
        emit.step.items = self.open_items.values().cloned().collect();
        // A running subagent's open items and snapshot, as the agent's own:
        // no start, since its row already exists.
        for native in self.subagents.values() {
            let part = wire::AgentStep {
                agent_id: native.agent.clone(),
                items: native.open_items.values().cloned().collect(),
                snapshot: native.last_snapshot.clone(),
                ..wire::AgentStep::default()
            };
            if !part.items.is_empty() || part.snapshot.is_some() {
                emit.step.agents.push(part);
            }
        }
        self.flush_turns(&mut emit);
        let notice = self
            .last_snapshot
            .as_ref()
            .and_then(|last| last.status().notice.as_deref().cloned());
        self.snapshot_into(&mut emit, body, notice, true);
        emit.step
    }

    fn snapshot_into(
        &mut self,
        emit: &mut Emit,
        body: Vec<u8>,
        notice: Option<Notice>,
        force: bool,
    ) {
        let phase = self.phase() as i32;
        let last = self.last_snapshot.as_ref().map(Snapshot::status);
        // Since when is stamped only when the phase changes; streamed output
        // and every other change within a phase keep the earlier stamp.
        let phase_since_ms = match last {
            Some(last) if last.phase == phase => last.phase_since_ms,
            // A chat setup brings in has been idle since it was last used,
            // and is listed so from the start. Anything done in it ends
            // that.
            _ => match self.last_used_ms {
                Some(at_ms) if phase == Phase::Starting as i32 => at_ms,
                _ => {
                    let last_used_ms = self.last_used_ms.take();
                    last_used_ms
                        .filter(|_| phase == Phase::Idle as i32)
                        .unwrap_or(self.now_ms)
                }
            },
        };
        let status = wire::AgentStatus {
            phase,
            phase_since_ms,
            // Only what the agent declared: a prompt is the person's or
            // the parent's words, never something to show the fleet.
            working_on: self.working_on.clone(),
            git: self.git.clone(),
            background_jobs: self.job_count() as u32,
            title: self.title.clone(),
            settings: self.reported.settings.clone(),
            newest_job_at_ms: self.newest_job_at_ms(),
            notice: notice.map(Box::new),
            line: self.line(),
        };
        let snapshot = Snapshot {
            revision: 0,
            queue: self.queue.entries.clone(),
            kind: self.kind,
            body,
            at_ms: self.now_ms,
            status: Some(Box::new(status)),
            catalogue: self.catalogue.clone(),
            capabilities: self.capabilities.map(Box::new),
            model_name: self.reported.model_name.clone(),
            sign_in: Some(
                self.reported
                    .sign_in
                    .clone()
                    .unwrap_or_else(crate::unknown::sign_in),
            ),
            conversation: self.reported.conversation.clone(),
            jobs: Some(self.all_jobs()),
            context: Some(
                self.reported
                    .context
                    .unwrap_or_else(crate::unknown::context_meter),
            ),
            tool_servers: self.reported.tool_servers.clone(),
            approvals: self.requests.said(),
            experimental: Default::default(),
        };
        // The context meter moves with nearly every reply the provider
        // writes. It rides on a snapshot something else calls for; a
        // working agent's is otherwise written only once it has moved far
        // enough to read differently. An agent that is not working writes
        // every change, so a turn's end leaves the meter exact.
        let changed = self.last_snapshot.as_ref().is_none_or(|last| {
            let apart_from_meter = Snapshot {
                at_ms: snapshot.at_ms,
                context: snapshot.context,
                ..last.clone()
            } != snapshot;
            apart_from_meter
                || match (last.context, snapshot.context) {
                    (Some(last), Some(now)) if phase == Phase::Working as i32 => {
                        meter_moved(&last, &now)
                    }
                    (last, now) => last != now,
                }
        });
        if force || changed {
            self.last_snapshot = Some(snapshot.clone());
            emit.step.snapshot = Some(snapshot);
        }
    }

    /// Says on the snapshot's envelope what every kind says of its session
    /// the same way: its model, effort, permission and mode by its
    /// catalogue's values, the model's name as a person reads it, its sign-in, the
    /// provider's id for its conversation, its context meter and its tool
    /// servers.
    pub fn report(&mut self, said: Report<'_>) {
        let known =
            |value: Option<&str>| value.filter(|value| !value.is_empty()).map(str::to_owned);
        let settings = wire::AgentSettings {
            model: known(said.model),
            effort: known(said.effort),
            permission: known(said.permission),
            mode: known(said.mode),
        };
        self.reported = Reported {
            settings: (!settings.is_none()).then_some(settings),
            model_name: said.model_name,
            sign_in: said.sign_in,
            conversation: known(said.conversation),
            context: said.context,
            tool_servers: said.tool_servers,
        };
    }

    /// Says what the agent can do from now on, on its next snapshot.
    pub fn set_capabilities(&mut self, capabilities: wire::AgentCapabilities) {
        self.capabilities = Some(capabilities);
    }

    /// Needs-you whenever an ask is open; starting until the provider
    /// accepts input; working while a turn runs; idle otherwise.
    pub fn phase(&self) -> Phase {
        if !self.asks.is_empty() {
            Phase::NeedsYou
        } else if !self.started && !self.ended_idle && !self.awaiting_sign_in {
            Phase::Starting
        } else if self.busy || self.housekeeping {
            Phase::Working
        } else {
            Phase::Idle
        }
    }

    // --- provider subagents ---------------------------------------------

    /// The view of the provider subagent the provider calls
    /// `provider_child_id`, scoped to the step in hand: what is written
    /// through it is that subagent's part of the step. See
    /// [`Subagent`]. A subagent this state has no record of running (one
    /// not started yet, or ended) gets a fresh record, which its
    /// [`Subagent::start`] begins.
    pub fn subagent<'a>(
        &'a mut self,
        emit: &'a mut Emit,
        provider_child_id: &str,
    ) -> Subagent<'a, A> {
        let agent = subagent_id(&self.agent, provider_child_id);
        self.subagents
            .entry(provider_child_id.to_owned())
            .or_insert_with(|| Native::new(agent.clone()));
        let turns = self
            .subagent_turns
            .entry(provider_child_id.to_owned())
            .or_default();
        Subagent {
            natives: &mut self.subagents,
            child: provider_child_id.to_owned(),
            agent,
            watch: &mut self.watch,
            turns,
            emit,
            kind: self.kind,
            now_ms: self.now_ms,
        }
    }

    /// This agent's own id: the call agent of a subagent it started itself.
    pub fn agent_id(&self) -> &[u8] {
        &self.agent
    }

    /// The agent id of the provider subagent `provider_child_id` of this
    /// agent, whether or not it runs: what the call row that starts or
    /// continues it carries.
    pub fn subagent_id(&self, provider_child_id: &str) -> Vec<u8> {
        subagent_id(&self.agent, provider_child_id)
    }

    /// The provider's id for the running subagent whose agent id is
    /// `agent_id`, the one a person's input addressed to it names; None for
    /// a subagent not running.
    pub fn subagent_child(&self, agent_id: &[u8]) -> Option<&str> {
        self.subagents
            .iter()
            .find(|(_, native)| native.started && native.agent == agent_id)
            .map(|(child, _)| child.as_str())
    }

    /// The open asks of the running subagent `provider_child_id`, read
    /// without taking its view: an interpreter that keeps its own record
    /// of an ask finds here which agent holds it. None for a subagent not
    /// running.
    pub fn subagent_asks(&self, provider_child_id: &str) -> Option<&Asks<A>> {
        self.subagents
            .get(provider_child_id)
            .filter(|native| native.started)
            .map(|native| &native.asks)
    }

    /// Whether the subagent `provider_child_id` has started and not ended.
    pub fn subagent_running(&self, provider_child_id: &str) -> bool {
        self.subagents
            .get(provider_child_id)
            .is_some_and(|native| native.started)
    }

    /// The provider's ids of the subagents running, in their order.
    pub fn running_subagents(&self) -> impl Iterator<Item = &str> {
        self.subagents
            .iter()
            .filter(|(_, native)| native.started)
            .map(|(child, _)| child.as_str())
    }

    /// What every step's end does for subagents. A step that ends the
    /// incarnation ends every subagent still running, for the same cause:
    /// the provider process that ran them is going. A record made for a
    /// subagent that never started is dropped, as is a part that holds
    /// nothing.
    fn settle_subagents(&mut self, emit: &mut Emit) {
        if let Some(end) = emit.step.incarnation_end.clone() {
            let running: Vec<String> = self.running_subagents().map(str::to_owned).collect();
            for child in running {
                self.subagent(emit, &child)
                    .end(crate::subagent::RunEnd::with_host(end.clone()));
            }
        }
        self.subagents.retain(|_, native| native.started);
        self.subagent_turns
            .retain(|_, turns| *turns != TurnCounter::default());
        emit.step.agents.retain(|part| {
            part.start.is_some()
                || !part.items.is_empty()
                || !part.appends.is_empty()
                || part.snapshot.is_some()
                || part.end.is_some()
                || !part.turns.is_empty()
        });
    }

    // --- repository ------------------------------------------------------

    /// Publishes the branch and change totals on the next snapshot; a step
    /// emits one only when they changed.
    pub fn set_git(&mut self, git: Option<wire::Git>) {
        self.git = git;
    }

    // --- catalogue -------------------------------------------------------

    /// Hashes the encoded catalogue. A changed hash asks the agent process
    /// to write the bytes as a blob before the step is journaled and
    /// publishes the new hash on the snapshot; an unchanged one does
    /// nothing.
    pub fn set_catalogue(&mut self, emit: &mut Emit, catalogue: wire::Catalogue) {
        use sha2::Digest as _;
        let bytes = catalogue.encode_to_vec();
        let hash = sha2::Sha256::digest(&bytes).to_vec();
        if self.catalogue.as_ref() == Some(&hash) {
            return;
        }
        self.catalogue = Some(hash.clone());
        emit.effect(Effect::WriteBlob { hash, bytes });
    }

    // --- background jobs -------------------------------------------------

    /// Replaces the list of jobs the provider runs in the background.
    pub fn set_jobs(&mut self, jobs: Vec<wire::BackgroundJob>) {
        self.jobs = Some(wire::BackgroundJobs { known: true, jobs });
    }

    /// The provider's jobs: the explicit unknown until the interpreter has
    /// set them.
    pub fn jobs(&self) -> wire::BackgroundJobs {
        self.jobs
            .clone()
            .unwrap_or_else(crate::unknown::background_jobs)
    }

    /// Those and the commands amux runs for the agent, for the snapshot.
    fn all_jobs(&self) -> wire::BackgroundJobs {
        let mut all = self.jobs();
        all.jobs.extend(self.requests.jobs());
        all.known |= !all.jobs.is_empty();
        all
    }

    /// When the last of its jobs began.
    fn newest_job_at_ms(&self) -> i64 {
        let provider = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        let provider = provider.map(|job| job.started_at_ms);
        let ours = self.requests.jobs().map(|job| job.started_at_ms);
        provider.chain(ours).max().unwrap_or_default()
    }

    fn job_count(&self) -> usize {
        self.jobs.as_ref().map_or(0, |jobs| jobs.jobs.len()) + self.requests.jobs().count()
    }

    // --- what the provider holds -------------------------------------------

    /// What the agent's process holds that ending it would lose or cut
    /// short. Jobs not yet known count as none.
    pub fn holds(&self) -> crate::Holds {
        crate::Holds {
            background_jobs: self.jobs.as_ref().map_or(0, |jobs| jobs.jobs.len()),
            requests: self.requests.open().doing,
            subagents: 0,
            turn_owed: self.held.turn_owed,
            wakeups: self.held.wakeups.len(),
            session_grant: self.held.session_grant,
            unresumable: false,
        }
    }

    /// A background job ended while no turn ran, and the provider reports
    /// its end in a turn it starts itself, as Claude does: until that
    /// turn starts the agent is not idle. Nothing while a turn runs, which
    /// takes the report into itself.
    pub fn turn_owed(&mut self) {
        if !self.busy {
            self.held.turn_owed = true;
        }
    }

    /// The provider scheduled a wake-up for itself, under `id`.
    pub fn wakeup_scheduled(&mut self, id: String, wakeup: Wakeup) {
        self.held.wakeups.insert(id, wakeup);
    }

    /// A wake-up ran for the last time or was cancelled.
    pub fn wakeup_gone(&mut self, id: &str) {
        self.held.wakeups.remove(id);
    }

    /// The wake-ups known to be pending, by id.
    pub fn wakeups(&self) -> &BTreeMap<String, Wakeup> {
        &self.held.wakeups
    }

    /// amux sent the provider a grant that lasts for its session: it is
    /// held until the process ends.
    pub fn granted_for_session(&mut self) {
        self.held.session_grant = true;
    }

    // --- clock -----------------------------------------------------------

    /// The interpreter's clock: the newest tick. It never runs backwards,
    /// so durations between two items are never negative.
    pub fn tick(&mut self, at_ms: i64) {
        self.now_ms = self.now_ms.max(at_ms);
    }

    pub fn now_ms(&self) -> i64 {
        self.now_ms
    }

    // --- items -----------------------------------------------------------

    /// Emits an item at its full current state.
    pub fn item(&mut self, emit: &mut Emit, draft: ItemDraft) {
        let opens = self.opens_early(&draft);
        if opens {
            self.turn.begin(self.now_ms);
        }
        let opener = opens.then(|| draft.key.clone());
        let (kind, now_ms) = (self.kind, self.now_ms);
        let line = crate::line::of(&self.folder, kind, &draft);
        let key = line.is_some().then(|| draft.key.clone());
        self.lane(emit).item(kind, now_ms, draft);
        if let Some(key) = opener {
            self.turn.opened_by(&key);
        }
        if let (Some(line), Some(key)) = (line, key) {
            self.says(emit, key, line);
        }
    }

    /// The item `key`, just written, has `line` for the agent's row to say.
    /// One of a turn that ended, written again, is no news.
    fn says(&mut self, emit: &Emit, key: String, line: Line) {
        if self.turn.was_ended(&key) {
            return;
        }
        let of = |item: &Item| item.key == key && item.turn != 0;
        let in_turn = emit.step.items.iter().any(of);
        let said = match &line {
            Line::Said(said) => Some(said.clone()),
            Line::Step(_) => None,
        };
        let newest = match &mut self.turn.current {
            Some(turn) if in_turn => turn.says(key, line),
            _ => true,
        };
        if newest && said.is_some() {
            self.said = said;
        }
    }

    /// What the agent's row says it last did or said.
    fn line(&self) -> Option<Line> {
        match self.turn.current() {
            Some(turn) if !turn.past => turn.line.as_ref().map(|(_, line)| line.clone()),
            // Housekeeping, which is no turn and says nothing.
            _ if self.phase() == Phase::Working => None,
            _ => self.said.clone().map(Line::Said),
        }
    }

    /// Whether `draft` is the row of the first prompt handed out to be
    /// drawn before its provider can take it ([`Self::opening_to_draw`]),
    /// with no turn running. Its turn begins with that row, so the prompt
    /// is the turn's opener rather than loose above it, and the turn's time
    /// counts the provider's start, which the person waits through too. It
    /// begins with the row rather than at the hand-out because each kind
    /// draws the start's boundary above the prompt first, and that boundary
    /// is between turns. The agent is busy only once the provider takes
    /// the prompt ([`Self::next_queued`]), whose begin finds this turn
    /// running.
    fn opens_early(&self, draft: &ItemDraft) -> bool {
        self.turn.current().is_none()
            && !draft.input_id.is_empty()
            && self.drawn_early(&draft.input_id)
            && self
                .opening
                .as_ref()
                .is_some_and(|opening| opening.input_id == draft.input_id)
    }

    /// Extends the text of an open item. False, and nothing emitted, when
    /// the key is not open: the caller emits a full item instead.
    pub fn append(&mut self, emit: &mut Emit, key: &str, text: &str) -> bool {
        self.lane(emit).append(key, text)
    }

    /// Extends a running command's output. Past twice [`OUTPUT_CAP`] the
    /// kept text is cut to its last cap's worth, at a line boundary, and
    /// nothing is emitted: the caller sends the item again whole, with the
    /// bytes dropped in its body, and appends continue from there.
    pub fn append_output(&mut self, emit: &mut Emit, key: &str, text: &str) -> Output {
        self.lane(emit).append_output(key, text)
    }

    /// The agent's own part of the step, for its items and appends.
    fn lane<'p>(&'p mut self, emit: &'p mut Emit) -> Lane<'p> {
        Lane {
            open: &mut self.open_items,
            items: &mut emit.step.items,
            appends: &mut emit.step.appends,
            watch: &mut self.watch,
            turns: &mut self.turn,
            scope: None,
        }
    }

    pub fn open_item(&self, key: &str) -> Option<&Item> {
        self.open_items.get(key)
    }

    /// The keys of the items still open whose key starts with `prefix`.
    pub fn open_keys(&self, prefix: &str) -> Vec<String> {
        self.open_items
            .range(prefix.to_owned()..)
            .map(|(key, _)| key)
            .take_while(|key| key.starts_with(prefix))
            .cloned()
            .collect()
    }

    // --- inputs ----------------------------------------------------------

    /// An input the agent accepted before is accepted again and goes no
    /// further, whatever became of it since: its sender never saw the first
    /// answer. True when the kind must do nothing more.
    pub fn input_repeated(&mut self, emit: &mut Emit, input_id: &[u8]) -> bool {
        let repeated = self.accepted_ids.iter().any(|id| id == input_id);
        if repeated {
            emit.effect(Effect::Reply {
                input_id: input_id.to_vec(),
                verdict: reply::repeated(self.queue.contains(input_id)),
            });
        }
        repeated
    }

    fn remember(&mut self, id: &[u8]) {
        if id.is_empty() || self.accepted_ids.iter().any(|held| held == id) {
            return;
        }
        if self.accepted_ids.len() == REMEMBERED {
            self.accepted_ids.remove(0);
        }
        self.accepted_ids.push(id.to_vec());
    }

    /// The provider went with prompts it was given and never took: they are
    /// as if never sent, and may be sent again.
    fn submitted_lost(&mut self) {
        let steered = self.queue.entries().iter().filter(|entry| entry.steer);
        let mut lost = std::mem::take(&mut self.submitted);
        lost.extend(steered.map(|entry| entry.input_id.clone()));
        self.queue.drop_steered();
        self.accepted_ids.retain(|id| !lost.contains(id));
    }

    pub fn accept(&mut self, emit: &mut Emit, input_id: &[u8], queued: bool) {
        emit.effect(Effect::Reply {
            input_id: input_id.to_vec(),
            verdict: reply::accepted(queued),
        });
    }

    /// A refusal is a reply and nothing else: no item, no snapshot change.
    pub fn reject(&mut self, emit: &mut Emit, input_id: &[u8], refusal: Refusal) {
        emit.effect(Effect::Reply {
            input_id: input_id.to_vec(),
            verdict: reply::rejected(refusal),
        });
    }

    /// [`Self::reject`] with the refusal's own words.
    pub fn refuse(&mut self, emit: &mut Emit, input_id: &[u8], rejected: Rejected) {
        emit.effect(Effect::Reply {
            input_id: input_id.to_vec(),
            verdict: reply::refused(rejected),
        });
    }

    /// The provider takes the next prompt: started, no turn, no ask, and
    /// no steered prompt still waiting to be reflected (the provider may
    /// run it as a turn of its own, which a new submission must not
    /// overtake).
    pub(crate) fn ready(&self) -> bool {
        self.started
            && !self.leaving
            && !self.busy
            && !self.housekeeping
            && self.asks.is_empty()
            && !self.queue.has_steered()
    }

    /// Refuses a prompt holding an attachment this build cannot read, and
    /// says so: the kind stops here, before the prompt changes anything.
    /// The client puts the words back in the composer with the reason.
    pub fn refuse_unreadable(
        &mut self,
        emit: &mut Emit,
        input_id: &[u8],
        prompt: &PromptInput,
    ) -> bool {
        if attachments::all_readable(&prompt.attachments) {
            return false;
        }
        self.refuse(
            emit,
            input_id,
            Rejected {
                refusal: Refusal::Unsupported as i32,
                detail: Some(attachments::UNREADABLE.to_owned()),
            },
        );
        true
    }

    /// A person's prompt from any client. Submitted now when the provider
    /// is idle and nothing is queued ahead of it (returned, so the kind
    /// writes it to the provider), else queued; replies either way.
    pub fn admit_prompt(
        &mut self,
        emit: &mut Emit,
        input_id: &[u8],
        prompt: PromptInput,
    ) -> Option<QueuedInput> {
        let entry = QueuedInput {
            input_id: input_id.to_vec(),
            text: prompt.text,
            attachments: prompt.attachments,
            steer: false,
            sender: Some(person()),
            continuation: false,
            experimental: prompt.experimental,
        };
        if self.ready() && self.queue.is_empty() {
            self.mark_submitted(&entry.input_id);
            self.accept(emit, input_id, false);
            Some(entry)
        } else if self.opens(&entry) {
            self.opening = Some(entry);
            self.accept(emit, input_id, false);
            None
        } else {
            self.queue.push(entry);
            self.accept(emit, input_id, true);
            None
        }
    }

    /// Whether a prompt is the incarnation's first turn although its
    /// provider cannot take it yet: nothing is ahead of it, so it is not waiting
    /// behind anything a person would call a queue. A command is left to
    /// queue, as the row it draws is the provider's to say.
    fn opens(&self, entry: &QueuedInput) -> bool {
        self.fresh
            && !self.leaving
            && self.asks.is_empty()
            && self.opening.is_none()
            && self.queue.is_empty()
            && !entry.text.trim_start().starts_with(['/', '!'])
    }

    /// The first prompt still to be drawn, once: the kind writes its row at
    /// the end of a step, the first frame being a bare snapshot. A spawn's
    /// prompt is drawn by the agent's first event, ahead of the provider
    /// taking input, and its row begins its turn ([`Self::item`]).
    pub fn opening_to_draw(&mut self) -> Option<QueuedInput> {
        let opening = self.opening.as_ref()?;
        if self.drawn_early.as_ref() == Some(&opening.input_id) {
            return None;
        }
        self.drawn_early = Some(opening.input_id.clone());
        Some(opening.clone())
    }

    /// Whether this prompt's row was drawn before it reached the provider.
    pub fn drawn_early(&self, input_id: &[u8]) -> bool {
        self.drawn_early.as_deref() == Some(input_id)
    }

    /// A first prompt is waiting for its provider to take input.
    pub fn has_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// The prompt the provider takes next, when it is idle: the kind writes
    /// it. Call whenever the provider may have become idle.
    pub fn next_queued(&mut self) -> Option<QueuedInput> {
        if !self.ready() {
            return None;
        }
        let entry = self.opening.take().or_else(|| self.queue.pop())?;
        self.mark_submitted(&entry.input_id);
        Some(entry)
    }

    fn mark_submitted(&mut self, input_id: &[u8]) {
        self.submitted.push(input_id.to_vec());
        self.busy = true;
        // Any turn takes the report of a job that ended before it, and
        // ends the idle stretch, its housekeeping with it.
        self.held.turn_owed = false;
        self.idle_since_ms = None;
        self.housekept = false;
        self.turn.begin(self.now_ms);
        // A turn that never reaches the model, as a local command's
        // doesn't, starts no provider turn to clear this.
        self.trouble = None;
    }

    /// The input id of the oldest submitted prompt the provider has not yet
    /// reflected; the reflection's item carries it.
    pub fn reflect_prompt(&mut self) -> Option<Vec<u8>> {
        (!self.submitted.is_empty()).then(|| self.submitted.remove(0))
    }

    /// The submitted prompt with this input id has been reflected: true
    /// when it was awaiting its reflection.
    pub fn reflect_prompt_id(&mut self, input_id: &[u8]) -> bool {
        let at = self.submitted.iter().position(|id| id == input_id);
        at.map(|at| self.submitted.remove(at)).is_some()
    }

    /// The provider is at work on what it was given, or done with it: a
    /// provider that reflects no prompt says it took them so.
    pub fn prompts_taken(&mut self) {
        self.submitted.clear();
    }

    pub fn awaiting_reflection(&self) -> &[Vec<u8>] {
        &self.submitted
    }

    /// Withdraws a queued prompt; refused as `REFUSAL_NOT_QUEUED` if it already left
    /// the queue.
    pub fn withdraw(&mut self, emit: &mut Emit, input_id: &[u8], target: &[u8]) {
        // amux's own continuation is nobody's to take back.
        let continued = self
            .queue
            .entries()
            .iter()
            .any(|entry| entry.continuation && entry.input_id == target);
        if continued {
            self.reject(emit, input_id, Refusal::Unsupported);
        } else if self.queue.withdraw(target) {
            self.accept(emit, input_id, false);
        } else {
            self.reject(emit, input_id, Refusal::NotQueued);
        }
    }

    /// Sends a queued prompt into the running turn: marked steered and
    /// returned, so the kind hands it to the provider's steering path.
    /// Rejected not queued if it is not waiting in the queue, and
    /// unsupported if no turn is `running` or the entry is an agent's
    /// message, which only ever arrives through its own channel, or amux's
    /// own continuation, which nobody sent.
    pub fn send_now(
        &mut self,
        emit: &mut Emit,
        input_id: &[u8],
        target: &[u8],
        running: bool,
    ) -> Option<QueuedInput> {
        let Some(waiting) = self
            .queue
            .entries()
            .iter()
            .find(|entry| !entry.steer && entry.input_id == target)
        else {
            self.reject(emit, input_id, Refusal::NotQueued);
            return None;
        };
        if !running || !is_person(waiting.sender.as_ref()) || waiting.continuation {
            self.reject(emit, input_id, Refusal::Unsupported);
            return None;
        }
        let entry = self.queue.steer(target);
        self.accept(emit, input_id, false);
        entry
    }

    /// The reflection of a steered prompt landed: its entry leaves the
    /// queue and is returned.
    pub fn steer_reflected(
        &mut self,
        matches: impl Fn(&QueuedInput) -> bool,
    ) -> Option<QueuedInput> {
        self.queue.take_steered(matches)
    }

    /// The provider refused a steered prompt: it waits again.
    pub fn steer_refused(&mut self, input_id: &[u8]) {
        self.queue.unsteer(input_id);
    }

    /// Steered prompts the provider will not reflect any more (the turn was
    /// interrupted, the conversation cleared or the provider exited): they
    /// leave the queue.
    pub fn steers_lost(&mut self) {
        self.queue.drop_steered();
    }

    pub fn queue(&self) -> &Queue {
        &self.queue
    }

    // --- notice ----------------------------------------------------------

    /// The provider failed in a way the turn can't go past. The first
    /// failure names it: one that follows, such as the turn's own error
    /// result, is its consequence. It says nothing until the turn is over,
    /// because a provider may carry on after an error it reported.
    /// The provider said it is signed in again, so a turn it stopped for want
    /// of that no longer stands. Only this report lifts it: a sign-in state
    /// or a usage reading held from before the failure says nothing of it.
    pub fn signed_in(&mut self) {
        if matches!(
            self.trouble
                .as_ref()
                .and_then(|trouble| trouble.why.as_ref()),
            Some(wire::blocked_notice::Why::SignedOut(_))
        ) {
            self.trouble = None;
        }
    }

    /// The provider refused to start until the person signs in, or (false)
    /// has started after all: see the field.
    pub fn awaiting_sign_in(&mut self, waiting: bool) {
        self.awaiting_sign_in = waiting;
    }

    pub fn stopped_by(&mut self, why: wire::BlockedNotice) {
        self.trouble.get_or_insert(why);
    }

    pub fn plan_written(&mut self, text: &str) {
        self.plan_title = crate::notice::plan_title(text);
    }

    /// What the agent wants of the person: its head ask, which `ask` projects
    /// with how many others are open and the newest plan's title, else the
    /// failure that ended its turn.
    pub fn notice(&self, ask: impl FnOnce(&A, u32, &str) -> Notice) -> Option<Notice> {
        let open = self.asks.open_asks();
        if let Some(head) = open.first() {
            return Some(ask(head, open.len() as u32 - 1, &self.plan_title));
        }
        self.trouble
            .clone()
            .filter(|_| !self.busy)
            .map(|why| Notice {
                of: Some(wire::notice::Of::Blocked(why)),
            })
    }

    // --- asks ------------------------------------------------------------

    pub fn open_ask(&mut self, ask: A) {
        self.asks.open(ask);
    }

    pub fn close_ask(&mut self, key: &str) -> Option<A> {
        self.asks.close(key)
    }

    pub fn close_asks_for_item(&mut self, item_key: &str) -> Vec<A> {
        self.asks.close_for_item(item_key)
    }

    pub fn close_all_asks(&mut self) -> Vec<A> {
        self.asks.close_all()
    }

    pub fn asks(&self) -> &Asks<A> {
        &self.asks
    }

    /// The stale-answer rule. An answer to an open ask closes it and hands
    /// it back, so the kind writes the answer and accepts. An answer to an
    /// ask that is not open is refused as `REFUSAL_CLOSED_ASK` and writes nothing.
    pub fn answer(&mut self, emit: &mut Emit, input_id: &[u8], ask_key: &str) -> Option<A> {
        let ask = self.asks.close(ask_key);
        self.watch.answers.push((input_id.to_vec(), ask.is_some()));
        if ask.is_none() {
            self.reject(emit, input_id, Refusal::ClosedAsk);
        }
        ask
    }

    // --- agent messages --------------------------------------------------

    /// An agent message is accepted: it waits for the kind to give it to the
    /// provider ([`Self::messages_to_hand`]), and is in the pending set until
    /// the carrier's consumption point. The step says it was accepted
    /// whenever its row is drawn.
    pub fn message_accepted(&mut self, envelope: Envelope) {
        self.pending_messages.insert(envelope.id.clone());
        self.remember(&envelope.id);
        self.accepted.push(envelope.id.clone());
        self.waiting_messages.push(envelope);
    }

    /// The messages waiting for the provider, once it takes input, for the
    /// kind to hand over and draw. None for a provider about to be closed:
    /// they wait for the next one, as the queue does.
    pub fn messages_to_hand(&mut self) -> Vec<Envelope> {
        if !self.started || self.leaving {
            return Vec::new();
        }
        std::mem::take(&mut self.waiting_messages)
    }

    /// Puts the waiting messages in the queue among the person's prompts,
    /// for a kind whose provider has no other way to be given one. Each
    /// stays waiting until its entry is submitted.
    pub fn queue_messages(&mut self) {
        for envelope in &self.waiting_messages {
            if !self.queue.contains(&envelope.id) {
                self.queue.push(QueuedInput {
                    input_id: envelope.id.clone(),
                    text: words(envelope),
                    attachments: attachments(envelope).to_vec(),
                    sender: envelope.from.clone(),
                    ..Default::default()
                });
            }
        }
    }

    /// The waiting message a queue entry is of, no longer waiting.
    pub fn take_message(&mut self, envelope_id: &[u8]) -> Option<Envelope> {
        let mut waiting = self.waiting_messages.iter();
        let at = waiting.position(|envelope| envelope.id == envelope_id)?;
        Some(self.waiting_messages.remove(at))
    }

    /// The kind handed an agent message to the provider. An idle provider
    /// runs it as a turn at once, as it does a handed prompt, so the turn
    /// begins here as a submission's does, and the provider's own turn
    /// start finds it open: a stop arriving before that start must find
    /// the turn running and cancel it the provider's way. A message handed
    /// while a turn runs joins that turn and changes nothing.
    pub fn message_handed(&mut self) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.idle_since_ms = None;
        self.housekept = false;
        self.turn.begin(self.now_ms);
    }

    /// The carrier consumed the message. False if it was not pending.
    pub fn message_consumed(&mut self, envelope_id: &[u8]) -> bool {
        self.pending_messages.remove(envelope_id)
    }

    /// The provider would not take the message, so no turn answers it. What it
    /// told of is over with it, unless a turn runs, whose end closes that.
    pub fn message_refused(&mut self, envelope_id: &[u8]) {
        self.message_consumed(envelope_id);
        if !self.busy {
            self.close_read_requests();
        }
    }

    fn close_read_requests(&mut self) {
        let unread = &self.pending_messages;
        self.requests.turn_ended(|came_of| unread.contains(came_of));
    }

    /// An agent message this incarnation already took, pending or consumed,
    /// is accepted again and goes no further: the daemon hands a message
    /// over again when it never saw the first answer (its patience ran out,
    /// or it restarted and adopted this process), and the parent must see
    /// it once. True when the kind must do nothing more.
    pub fn message_repeated(&mut self, emit: &mut Emit, envelope_id: &[u8]) -> bool {
        if !self.message_known(envelope_id) {
            return false;
        }
        self.accepted.push(envelope_id.to_vec());
        let pending = self.pending_messages.contains(envelope_id);
        self.accept(emit, envelope_id, pending);
        true
    }

    fn message_known(&self, envelope_id: &[u8]) -> bool {
        self.pending_messages.contains(envelope_id)
            || self.accepted_ids.iter().any(|id| id == envelope_id)
    }

    pub fn pending_messages(&self) -> &BTreeSet<Vec<u8>> {
        &self.pending_messages
    }

    // --- provider and turn state ----------------------------------------

    /// The provider accepts input.
    pub fn provider_started(&mut self) {
        self.started = true;
        self.fresh = false;
    }

    pub fn is_started(&self) -> bool {
        self.started
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// The provider reports a turn running; idempotent with a submission.
    pub fn turn_started(&mut self) -> u64 {
        self.busy = true;
        self.trouble = None;
        self.held.turn_owed = false;
        self.idle_since_ms = None;
        self.housekept = false;
        self.turn.begin(self.now_ms)
    }

    /// A complete assistant text item: the turn's newest message so far,
    /// which joins its answer's stretch or starts a new one.
    pub fn note_message(&mut self, key: &str) {
        self.turn.note_message(key);
    }

    /// The provider's own measure of how long the running turn worked,
    /// where it reports one. The turn's line reads it in place of the
    /// interval between the interpreter's first and last sight of the
    /// turn, which runs long when the provider's rows reach it late.
    pub fn turn_measured(&mut self, duration_ms: u64) {
        self.turn.measured(duration_ms);
    }

    /// The input item written under `key` opened the running turn: a
    /// person's prompt, an agent's message or a background job's
    /// notification. Write it after the turn begins, so it is the turn's
    /// first item. Naming one with no turn running breaks the opener's
    /// check.
    pub fn opened_by(&mut self, key: &str) {
        if !self.turn.opened_by(key) {
            self.watch.broke(
                checks::TURN_OPENER_FIRST,
                format!("{key} was named an opener with no turn running"),
            );
        }
    }

    /// The input item written under `key` was delivered into the running
    /// turn: a steer.
    pub fn steered(&mut self, key: &str) {
        self.turn.steered(key);
    }

    /// The person replied to the question written under `key` instead of
    /// answering it, and the kind interrupts the turn to send the reply:
    /// the turn ends completed, however the provider words its end, with
    /// the question as its answer.
    pub fn replied_instead(&mut self, key: &str) {
        self.turn.replied_instead(key);
    }

    /// The provider account the agent works on, and what it used of it.
    pub fn usage(&mut self) -> &mut Usage {
        &mut self.usage
    }

    /// When the limits the provider stated as spent are over.
    pub fn blocked_until(&self) -> Option<i64> {
        self.usage.blocked_until()
    }

    pub fn turn(&self) -> Option<&OpenTurn> {
        self.turn.current()
    }

    /// The provider reports the turn over, ended as `outcome`, with the
    /// failure's words when it failed: the step carries the turn's end
    /// record and its report, and the record is returned. None when no turn
    /// was running.
    pub fn turn_ended(
        &mut self,
        emit: &mut Emit,
        outcome: wire::TurnOutcome,
        detail: Option<String>,
    ) -> Option<wire::Turn> {
        if self.busy {
            self.idle_since_ms = Some(self.now_ms);
        }
        self.busy = false;
        let stopping = std::mem::take(&mut self.stopping);
        let outcome = match outcome {
            wire::TurnOutcome::Completed => outcome,
            _ if stopping => wire::TurnOutcome::Stopped,
            _ => outcome,
        };
        let why = detail.clone();
        let turn = self.close_turn(outcome, detail, None)?;
        let failed = turn.outcome() == wire::TurnOutcome::Failed;
        let failure = why.filter(|_| failed).unwrap_or_default();
        emit.step.report = Some(TurnReport {
            turn_id: turn.id,
            // Marked by the agent process, which alone knows whether the
            // incarnation exits after this turn.
            last: false,
            waits: false,
            failure,
        });
        Some(turn)
    }

    /// Ends the running turn as `outcome`, judging its opener: its end
    /// record is the step's. None when none ran.
    fn close_turn(
        &mut self,
        outcome: wire::TurnOutcome,
        detail: Option<String>,
        exit: Option<wire::IncarnationEnd>,
    ) -> Option<wire::Turn> {
        let running = self.turn.current();
        let worked = running.map_or(0, |turn| {
            match (turn.waited(self.now_ms), turn.measured_ms) {
                (0, Some(measured)) => measured,
                _ => turn.worked_ms(self.now_ms),
            }
        });
        let (turn, record) = self.turn.end(self.now_ms, outcome, detail, exit)?;
        if !turn.past {
            self.usage.worked(worked);
            opener_first(&mut self.watch, &turn);
            self.close_read_requests();
        }
        Some(record)
    }

    /// A turn the chat had before this agent continued it begins, as its
    /// history is drawn while the provider starts. What is written until
    /// [`Self::past_turn_ends`] is filed under its record, as a turn's own
    /// items are, and that is all it does: the agent is not working, and
    /// its end is no report, no usage and nobody's news.
    pub fn past_turn_begins(&mut self, started_at_ms: i64) {
        self.turn.begin(started_at_ms);
        if let Some(turn) = &mut self.turn.current {
            turn.past = true;
        }
    }

    /// The turn [`Self::past_turn_begins`] began ended, when and as the
    /// provider says.
    pub fn past_turn_ends(
        &mut self,
        ended_at_ms: i64,
        outcome: wire::TurnOutcome,
        detail: Option<String>,
    ) {
        if self.turn.current().is_some_and(|turn| turn.past) {
            self.turn.end(ended_at_ms, outcome, detail, None);
        }
    }

    /// The daemon asked the agent to stop: the turn the kind now cancels
    /// ends as stopped, however the provider words its end. Set whether or
    /// not a turn is known to run.
    pub fn stop_requested(&mut self) {
        self.stopping = true;
        self.leaving();
    }

    /// The incarnation is on its way out: the daemon stopped it, or was
    /// lost past the grace. The turn running may finish, but nothing more
    /// is handed from the queue: the provider is closed at that turn's end,
    /// and an input handed to it then would be lost with it.
    pub fn leaving(&mut self) {
        self.leaving = true;
    }

    /// What began as a turn was a local command (one that runs no model
    /// turn): nothing runs any more. Its record was
    /// written when it began, so it ends completed, but no report is
    /// written: no model turn happened, and no parent hears of it.
    pub fn turn_abandoned(&mut self) {
        self.busy = false;
        self.close_turn(wire::TurnOutcome::Completed, None, None);
    }

    /// The provider is gone as the incarnation ends for `end`: no turn runs
    /// and nothing is submitted. A turn an agent's stop cut short ends
    /// stopped, as the person's stop it is, and a turn cut short otherwise
    /// ends as exited with no report (the daemon reports the incarnation
    /// failed) and carries the end, which clients word as they word a turn
    /// the store ends for a killed process. A suspension, or the provider's own end
    /// once it had started with no turn under way and no provider subagent
    /// running, leaves the agent idle rather than starting, so its row says
    /// whether work was cut off. A subagent still running is the agent's
    /// work under way, as it is to the one-shot rule and to suspension.
    /// Called before the interpreter ends its subagents.
    pub fn provider_exited_as(&mut self, end: &wire::IncarnationEnd) -> Option<wire::Turn> {
        use wire::ExitCause;
        let own =
            end.cause == ExitCause::ProviderExited as i32 || end.cause == ExitCause::Quit as i32;
        let idle = self.started && !self.busy && self.running_subagents().next().is_none();
        self.requests.process_ends(end.cause);
        let open = if end.cause == ExitCause::Stopped as i32 {
            self.exited(wire::TurnOutcome::Stopped, None)
        } else {
            self.exited(wire::TurnOutcome::Exited, Some(end.clone()))
        };
        self.ended_idle = end.cause == ExitCause::Suspended as i32 || own && idle && open.is_none();
        open
    }

    /// When housekeeping may start, `after_ms` past `from_ms` (the kind's
    /// own clock for it, such as its last request): the agent finished a
    /// turn and nothing has happened since, nobody waits on it, nothing is
    /// queued or in flight, and no housekeeping ran in this stretch yet.
    /// None while any of that is not so.
    pub fn idle_wake(&self, from_ms: i64, after_ms: i64) -> Option<i64> {
        let idle = self.started
            && !self.leaving
            && !self.busy
            && !self.housekeeping
            && !self.housekept
            && self.asks.is_empty()
            && self.queue.is_empty()
            && self.opening.is_none()
            && self.pending_messages.is_empty();
        self.idle_since_ms.filter(|_| idle)?;
        Some(from_ms.saturating_add(after_ms))
    }

    /// Housekeeping starts: the queue waits until it ends.
    pub fn housekeeping_started(&mut self) {
        self.housekeeping = true;
        self.housekept = true;
    }

    /// The housekeeping under way is over, however it ended.
    pub fn housekeeping_ended(&mut self) {
        self.housekeeping = false;
    }

    pub fn is_housekeeping(&self) -> bool {
        self.housekeeping
    }

    /// When the agent last finished a turn and went idle; None before its
    /// first, and while a turn runs.
    pub fn idle_since_ms(&self) -> Option<i64> {
        self.idle_since_ms
    }

    /// The provider is gone: no turn runs and nothing is submitted. The
    /// turn it cut short ends with `outcome` and the incarnation's `end`.
    fn exited(
        &mut self,
        outcome: wire::TurnOutcome,
        end: Option<wire::IncarnationEnd>,
    ) -> Option<wire::Turn> {
        self.watch.exited = true;
        self.started = false;
        // A clean exit stops its jobs; a provider killed alone may orphan
        // them, but nothing reports on them any more either way. What else
        // it held ends with it.
        self.set_jobs(Vec::new());
        self.held = Held::default();
        self.busy = false;
        self.housekeeping = false;
        self.idle_since_ms = None;
        self.submitted_lost();
        // A message the provider was given went with it: delivered, never
        // sent again. One still waiting is the next provider's.
        let waiting = &self.waiting_messages;
        let given = |id: &Vec<u8>| waiting.iter().all(|envelope| envelope.id != *id);
        self.pending_messages.extract_if(.., given).for_each(drop);
        self.close_turn(outcome, None, end)
    }

    /// A one-shot agent may exit: no turn running, nothing queued, no
    /// accepted agent message waiting to be consumed.
    pub fn quiescent(&self) -> bool {
        !self.busy
            && !self.housekeeping
            && self.queue.is_empty()
            && self.opening.is_none()
            && self.pending_messages.is_empty()
    }

    // --- title -----------------------------------------------------------

    /// Whether a title from the provider is still wanted.
    pub fn wants_title(&self) -> bool {
        self.provider_titles && self.title.is_none()
    }

    /// The title the provider gave the conversation. A name somebody chose
    /// outranks it.
    pub fn provider_titled(&mut self, title: &str) {
        if self.provider_titles {
            self.title = shown_title(title).or(self.title.take());
        }
    }

    /// The chat this agent continues from outside amux came with no title:
    /// it goes by the first words of `from`, as it would in the list of
    /// chats to continue.
    pub fn past_chat_titled(&mut self, from: &[Option<&str>]) {
        if self.wants_title() {
            self.title = shown_title(&chat_title(from));
        }
    }

    /// A title a person gave through the provider's own command for it.
    pub fn person_titled(&mut self, title: &str) {
        let title = shown_title(title);
        if title.is_some() && title != self.person_title {
            self.person_title.clone_from(&title);
            self.title = title;
        }
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// What the provider's own record should call the conversation;
    /// None while a title is still to come.
    pub fn thread_name(&self, name: &str) -> Option<String> {
        self.title
            .clone()
            .or_else(|| (!self.provider_titles).then(|| name.to_owned()))
    }

    /// The agent was renamed: the name is what shows from now on.
    pub fn renamed(&mut self) {
        self.title = None;
        self.provider_titles = false;
    }

    // --- working_on ------------------------------------------------------

    /// Set from the set_working_on tool call; never cleared automatically.
    pub fn set_working_on(&mut self, working_on: Option<String>) {
        self.working_on = working_on
            .map(|text| without_terminal_codes(&text))
            .filter(|text| !text.trim().is_empty());
    }

    pub fn working_on(&self) -> Option<&str> {
        self.working_on.as_deref()
    }
}

/// The opener check on a turn as it ended: the first input named as its
/// opener is the first item written in it.
pub(crate) fn opener_first(watch: &mut Watch, turn: &OpenTurn) {
    if let Some(opener) = turn.opened_by.first()
        && turn.first.as_ref() != Some(opener)
    {
        watch.broke(
            checks::TURN_OPENER_FIRST,
            format!(
                "turn {} was opened by {opener}, but its first item is {}",
                turn.id,
                turn.first.as_deref().unwrap_or("none")
            ),
        );
    }
}

/// What a person's prompt says the conversation is about, for its provider
/// to title: the prompt, or a command's arguments (`/goal` and the plan it
/// is given), or nothing for a bare command such as `/clear`.
pub fn titled_by(prompt: &str) -> Option<&str> {
    let prompt = prompt.trim();
    let about = match prompt.strip_prefix('/') {
        Some(command) => command
            .split_once(char::is_whitespace)
            .map_or("", |(_, arguments)| arguments.trim()),
        None => prompt,
    };
    (!about.is_empty()).then_some(about)
}

/// The longest title made of a chat's own words, in characters.
const TITLE_CHARS: usize = 80;

/// What a chat made outside amux is called: the first line of the first of
/// `from` that has one, or nothing.
pub fn chat_title(from: &[Option<&str>]) -> String {
    let line = from
        .iter()
        .flatten()
        .flat_map(|text| text.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    match line.char_indices().nth(TITLE_CHARS) {
        Some((cut, _)) => format!("{}…", line[..cut].trim_end()),
        None => line.to_owned(),
    }
}

fn shown_title(title: &str) -> Option<String> {
    let title = without_terminal_codes(title);
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

/// Text an agent or its provider wrote, as a wire field carries it: without
/// the colour, cursor and link codes a terminal program writes (CSI and OSC
/// sequences, in their escaped and their one-character C1 forms, and the
/// other escapes) or any other control character but a newline and a tab.
/// Clients print these fields as they are, `amux ls` straight to a
/// terminal, so every field made of a provider's or an agent's words goes
/// through this one cleaner.
pub fn without_terminal_codes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    // CSI: parameters and intermediates, then one final byte.
    let csi = |chars: &mut std::iter::Peekable<std::str::Chars>| {
        for c in chars.by_ref() {
            if ('\u{40}'..='\u{7e}').contains(&c) {
                break;
            }
        }
    };
    // OSC: up to BEL or ST, in either form.
    let osc = |chars: &mut std::iter::Peekable<std::str::Chars>| {
        while let Some(c) = chars.next() {
            if c == '\u{7}' || c == '\u{9c}' {
                break;
            }
            if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                chars.next();
                break;
            }
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => csi(&mut chars),
                Some(']') => osc(&mut chars),
                // A two-character escape.
                _ => {}
            },
            '\u{9b}' => csi(&mut chars),
            '\u{9d}' => osc(&mut chars),
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The working_on a status tool call declares: `{"working_on": string |
/// null}`. None when the arguments are not a status call's.
pub fn status_working_on(arguments_json: &[u8]) -> Option<Option<String>> {
    let value: serde_json::Value = serde_json::from_slice(arguments_json).ok()?;
    match value.get("working_on")? {
        serde_json::Value::Null => Some(None),
        serde_json::Value::String(text) => Some(Some(text.clone())),
        _ => None,
    }
}

/// Whether a tool-server call is amux's status tool.
/// A call's first string argument: the one fact a tool-server call's row
/// shows.
pub(crate) fn first_string(arguments: &serde_json::Value) -> String {
    arguments
        .as_object()
        .and_then(|object| object.values().find_map(serde_json::Value::as_str))
        .unwrap_or_default()
        .to_owned()
}

/// What a call to amux's own tool that starts an agent or stops a subagent
/// says of it, from the arguments the tool was given and what it has
/// answered so far. None for any other tool.
pub(crate) fn amux_subagent(
    tool: &str,
    arguments: &serde_json::Value,
    answer: &str,
) -> Option<wire::AmuxSubagentCall> {
    let action = match tool {
        wire::START_TOOL => wire::AmuxSubagentAction::Start,
        wire::START_TOP_LEVEL_TOOL => wire::AmuxSubagentAction::StartTopLevel,
        wire::STOP_TOOL => wire::AmuxSubagentAction::Stop,
        _ => return None,
    };
    let given = |field: &str| {
        arguments
            .get(field)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    // A start may leave the name to amux; its answer then names the child,
    // as `{"name", "id"}` or, where the provider hands on the tool result
    // whole, inside that result's text.
    let answered = || {
        let answer: serde_json::Value = serde_json::from_str(answer).ok()?;
        let answer = match answer["content"][0]["text"].as_str() {
            Some(text) => serde_json::from_str(text).ok()?,
            None => answer,
        };
        answer["name"].as_str().map(str::to_owned)
    };
    let name = given("name");
    Some(wire::AmuxSubagentCall {
        action: action as i32,
        name: if name.is_empty() {
            answered().unwrap_or_default()
        } else {
            name
        },
        host: given("host"),
        provider: given("agent"),
    })
}

pub fn is_status_tool(server: &str, tool: &str) -> bool {
    server == AMUX_TOOL_SERVER && tool == WORKING_ON_TOOL
}

/// Whether a tool-server call is amux's attach tool.
pub fn is_attach_tool(server: &str, tool: &str) -> bool {
    server == AMUX_TOOL_SERVER && tool == ATTACH_TOOL
}

/// Whether a tool-server call is amux's send tool.
pub fn is_send_tool(server: &str, tool: &str) -> bool {
    server == AMUX_TOOL_SERVER && tool == MESSAGE_TOOL
}

/// Where a send tool call has got to.
#[derive(Clone, Copy, Debug)]
pub enum SendOutcome<'a> {
    Running,
    /// It returned this text: `{"id": "<hex envelope id>"}` when the
    /// recipient's provider has the message, with `"can_answer": false` where
    /// the recipient's sandbox does not reach this agent.
    Returned(&'a str),
    /// It failed, was refused or never ran, with this text.
    Failed(&'a str),
}

impl<'a> SendOutcome<'a> {
    /// From a tool call's state and the text it returned.
    pub fn of(state: wire::ToolState, text: &'a str) -> Self {
        match state {
            wire::ToolState::Unspecified | wire::ToolState::Pending | wire::ToolState::Running => {
                Self::Running
            }
            wire::ToolState::Succeeded => Self::Returned(text),
            _ => Self::Failed(text),
        }
    }
}

/// A send tool call as the agent-message item it is drawn as: the text it
/// sent and the body naming the recipient and the send's state. The item
/// stays on the call's own key.
pub fn sent_message(arguments_json: &[u8], outcome: SendOutcome<'_>) -> (String, AgentMessage) {
    let arguments: serde_json::Value =
        serde_json::from_slice(arguments_json).unwrap_or(serde_json::Value::Null);
    let field = |name: &str| {
        arguments
            .get(name)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let mut body = AgentMessage {
        kind: wire::EnvelopeKind::Message as i32,
        to: field("to"),
        send_state: wire::SendState::Sending as i32,
        ..Default::default()
    };
    match outcome {
        SendOutcome::Running => {}
        SendOutcome::Returned(result) => {
            let answer = serde_json::from_str::<serde_json::Value>(result).unwrap_or_default();
            let id = answer["id"].as_str().map(serde_pb::from_hex);
            if matches!(id, Some(Ok(_))) {
                body.send_state = wire::SendState::Sent as i32;
                body.cannot_answer = answer["can_answer"] == false;
            } else {
                body.send_state = wire::SendState::Rejected as i32;
                body.rejection = result.to_owned();
            }
        }
        SendOutcome::Failed(reason) => {
            body.send_state = wire::SendState::Rejected as i32;
            body.rejection = reason.to_owned();
        }
    }
    (field("text"), body)
}

/// Tool servers as goldens print them: each name and its status, in
/// brackets.
pub(crate) fn describe_servers(servers: &[wire::ToolServer]) -> String {
    let servers = servers
        .iter()
        .map(|server| {
            let status = wire::ToolServerStatus::try_from(server.status)
                .map_or("?", |status| status.as_str_name());
            format!("{}:{status}", server.name)
        })
        .collect::<Vec<_>>();
    format!("[{}]", servers.join(","))
}

/// A background job list as goldens print it: `?` while unknown, else each
/// job as the key of the item that started it, its command and start time.
#[cfg(any(test, feature = "golden"))]
pub(crate) fn describe_jobs(jobs: Option<&wire::BackgroundJobs>) -> String {
    match jobs {
        Some(jobs) if jobs.known => format!(
            "[{}]",
            jobs.jobs
                .iter()
                .map(|job| format!(
                    "{}:{}@{}",
                    if job.item_key.is_empty() {
                        "-"
                    } else {
                        &job.item_key
                    },
                    serde_json::Value::String(job.command.clone()),
                    job.started_at_ms
                ))
                .collect::<Vec<_>>()
                .join(",")
        ),
        _ => "?".into(),
    }
}

pub(crate) fn describe_plan_ask(plan: &wire::PlanAsk) -> String {
    let mut out = format!(
        "plan:[{}]",
        plan.choices()
            .map(|choice| choice.as_str_name())
            .collect::<Vec<_>>()
            .join(",")
    );
    if !plan.switch_permission.is_empty() {
        out.push_str(&format!(" switch={}", plan.switch_permission));
    }
    out
}

pub(crate) fn describe_plan(plan: &wire::Plan) -> String {
    let mut out = plan.verdict().as_str_name().to_owned();
    if !plan.permission.is_empty() {
        out.push_str(&format!(" to={}", plan.permission));
    }
    if let Some(note) = &plan.note {
        out.push_str(&format!(" note={note:?}"));
    }
    out
}

/// An agent-message body as the goldens print it; a sent one adds its
/// recipient and how the send went.
pub(crate) fn describe_agent_message(message: &AgentMessage) -> String {
    let mut out = String::new();
    if message.send_state != wire::SendState::Unspecified as i32 {
        out.push_str(&format!(
            "to={:?} {}",
            message.to,
            message
                .send_state()
                .as_str_name()
                .trim_start_matches("SEND_STATE_")
        ));
        if !message.rejection.is_empty() {
            out.push_str(&format!(" rejection={:?}", message.rejection));
        }
    }
    out
}

/// The kind-neutral key for an agent message's item.
pub fn agent_message_key(envelope_id: &[u8]) -> String {
    format!("agent-message:{}", serde_pb::to_hex(envelope_id))
}

/// The words an agent message brings its recipient's provider, before any
/// label: a message's text, a child's last message when its turn ended, or
/// how its incarnation ended, which an exit report carries as data and is
/// worded here, for a model.
pub fn words(envelope: &Envelope) -> String {
    match &envelope.body {
        Some(envelope::Body::Message(message)) => message.text.clone(),
        Some(envelope::Body::Report(report)) => match &report.end {
            Some(child_report::End::TurnEnded(turn)) => turn.text.clone(),
            Some(child_report::End::Exited(exited)) => ended_words(exited.ended.as_ref()),
            None => String::new(),
        },
        Some(envelope::Body::Outcome(outcome)) => outcome.text.clone(),
        None => String::new(),
    }
}

/// A message's attachments, referencing blobs its recipient's daemon
/// brought into the recipient's directory; a report has none.
pub fn attachments(envelope: &Envelope) -> &[Attachment] {
    match &envelope.body {
        Some(envelope::Body::Message(message)) => &message.attachments,
        _ => &[],
    }
}

/// An agent message as its recipient's model reads it, labelled with its
/// sender and what it is: `[agent <name> finished its turn]` before a
/// child's report (or how else its turn ended: stopped, interrupted or
/// failed before it finished), `[agent <name> stopped: <cause>]` for an
/// incarnation that exited, and `[message from agent <name>]` before
/// anything else an agent sends, which also says where no answer can come of
/// it. The provider's own channel carries only
/// text, so without the label a model takes another agent's words for its
/// person's. A message from no agent is its own text.
pub(crate) fn carried(envelope: &Envelope) -> String {
    let text = words(envelope);
    let from = match envelope.from.as_ref().and_then(|from| from.value.as_ref()) {
        Some(sender::Value::Agent(agent)) if !agent.name.is_empty() => {
            format!("agent {}", agent.name)
        }
        Some(sender::Value::Agent(_)) => "another agent".to_owned(),
        _ => return text,
    };
    let end = match &envelope.body {
        Some(envelope::Body::Report(report)) => report.end.as_ref(),
        _ => None,
    };
    match end {
        Some(child_report::End::TurnEnded(turn)) if turn.waits => format!(
            "[{from} waits for its person to allow what it asked for. It goes on by itself then, \
             and reports again]\n{text}"
        ),
        Some(child_report::End::TurnEnded(turn)) => {
            let ended = match wire::TurnOutcome::try_from(turn.outcome) {
                Ok(wire::TurnOutcome::Stopped) => "was stopped before it finished",
                Ok(wire::TurnOutcome::Interrupted) => "was interrupted before it finished its turn",
                Ok(wire::TurnOutcome::Failed) => "failed before it finished its turn",
                _ => "finished its turn",
            };
            format!("[{from} {ended}]\n{text}")
        }
        Some(child_report::End::Exited(_)) => format!("[{from} stopped: {text}]"),
        None if envelope.cannot_answer => {
            format!("[message from {from}, which you can't answer from this sandbox]\n{text}")
        }
        None => format!("[message from {from}]\n{text}"),
    }
}

/// Whether `sender` is a person.
pub(crate) fn is_person(sender: Option<&Sender>) -> bool {
    let value = sender.and_then(|sender| sender.value.as_ref());
    matches!(value, Some(sender::Value::Person(_)))
}

/// How a child's incarnation ended, as its parent's model reads it: the
/// cause, then its own words when it has any ("the provider exited: exit
/// code 1"). A cause this build does not know reads as a plain end.
fn ended_words(end: Option<&wire::IncarnationEnd>) -> String {
    use wire::ExitCause;
    let cause = end.map_or(Ok(ExitCause::Unspecified), |end| {
        ExitCause::try_from(end.cause)
    });
    let words = match cause {
        Ok(ExitCause::Finished) => "finished",
        Ok(ExitCause::Stopped) => "stopped",
        Ok(ExitCause::Killed) => "killed",
        Ok(ExitCause::Quit) => "quit",
        Ok(ExitCause::ProviderExited) => "the provider exited",
        Ok(ExitCause::DaemonLost | ExitCause::EndedWhileAway) => "ended while its daemon was away",
        Ok(ExitCause::Orphaned) => "ended while waiting for an answer nobody could give",
        Ok(ExitCause::CouldNotStart) => "could not start",
        Ok(ExitCause::DirectoryFailed) => "its directory failed",
        Ok(ExitCause::EndedUnexpectedly) => "ended unexpectedly",
        // Only an agent without a parent suspends, so no parent reads this.
        Ok(ExitCause::Suspended) => "suspended",
        Ok(ExitCause::Unspecified) | Err(_) => "ended",
    };
    match end.and_then(wire::IncarnationEnd::words) {
        Some(detail) => format!("{words}: {detail}"),
        None => words.to_owned(),
    }
}

/// The body every kind's agent-message item carries.
pub fn agent_message_body(envelope: &Envelope) -> AgentMessage {
    let kind = match &envelope.body {
        Some(envelope::Body::Message(_)) => wire::EnvelopeKind::Message,
        Some(envelope::Body::Report(report)) => match &report.end {
            Some(child_report::End::TurnEnded(turn)) if turn.waits => wire::EnvelopeKind::Waits,
            Some(child_report::End::TurnEnded(turn)) => match turn.outcome() {
                wire::TurnOutcome::Failed => wire::EnvelopeKind::Failed,
                wire::TurnOutcome::Stopped | wire::TurnOutcome::Interrupted => {
                    wire::EnvelopeKind::Stopped
                }
                _ => wire::EnvelopeKind::Finished,
            },
            Some(child_report::End::Exited(_)) => wire::EnvelopeKind::Failed,
            None => wire::EnvelopeKind::Unspecified,
        },
        Some(envelope::Body::Outcome(_)) => wire::EnvelopeKind::Outcome,
        None => wire::EnvelopeKind::Unspecified,
    };
    let outcome = match &envelope.body {
        // The item has its words.
        Some(envelope::Body::Outcome(outcome)) => Some(Box::new(wire::ApprovalOutcome {
            text: String::new(),
            ..(**outcome).clone()
        })),
        _ => None,
    };
    AgentMessage {
        kind: kind as i32,
        from: envelope.from.clone(),
        outcome,
        cannot_answer: envelope.cannot_answer,
        ..Default::default()
    }
}

/// The prompt an incarnation begins with, as a queue entry.
fn queued_from_submission(submission: &wire::PromptSubmission) -> Option<QueuedInput> {
    let prompt = submission.prompt.as_ref()?;
    let mut experimental = prompt.experimental.clone();
    experimental.extend(
        submission
            .experimental
            .iter()
            .map(|(k, v)| (k.clone(), v.clone())),
    );
    Some(QueuedInput {
        input_id: submission.input_id.clone(),
        text: prompt.text.clone(),
        attachments: prompt.attachments.clone(),
        steer: false,
        sender: Some(person()),
        continuation: submission.continuation,
        experimental,
    })
}

/// The sender of a person's input.
pub fn person() -> Sender {
    Sender {
        value: Some(sender::Value::Person(wire::Person::default())),
    }
}

/// The new-side line of a hunk's first added or removed line, counting
/// from the hunk's start past its leading context.
pub(crate) fn first_change<S: AsRef<str>>(new_start: u32, lines: &[S]) -> Option<u32> {
    let mut at = new_start;
    for line in lines {
        match line.as_ref().chars().next() {
            Some('+' | '-') => return Some(at.max(1)),
            Some('\\') => {}
            _ => at += 1,
        }
    }
    None
}

/// The new-side line a unified diff's first change landed on: its first
/// hunk with a change, read from the hunk's header.
pub(crate) fn patch_first_change(patch: &str) -> Option<u32> {
    let mut lines = patch.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(header) = line.strip_prefix("@@ ") else {
            continue;
        };
        let start = header
            .split_whitespace()
            .find_map(|range| range.strip_prefix('+'))
            .and_then(|range| range.split(',').next()?.parse::<u32>().ok())?;
        let mut body = Vec::new();
        while let Some(next) = lines.next_if(|next| !next.starts_with("@@ ")) {
            body.push(next);
        }
        if let Some(line) = first_change(start, &body) {
            return Some(line);
        }
    }
    None
}

/// The JSON at `path` inside `payload`, exactly as the provider wrote it;
/// None when it is absent or null. A parsed `Value` keeps object keys
/// sorted, so encoding one again loses the provider's order, and a form
/// schema's order is the order its fields are asked in.
pub(crate) fn json_as_written(payload: &[u8], path: &[&str]) -> Option<Vec<u8>> {
    let mut at: Box<serde_json::value::RawValue> = serde_json::from_slice(payload).ok()?;
    for key in path {
        let mut members: HashMap<String, Box<serde_json::value::RawValue>> =
            serde_json::from_str(at.get()).ok()?;
        at = members.remove(*key)?;
    }
    (at.get() != "null").then(|| at.get().as_bytes().to_vec())
}

/// The running model as a person reads it: the display name of the offered
/// model it was chosen as, when that entry stands for it; else of the
/// offered model whose value is its id; else its id tidied by the kind.
/// None while the model is unknown.
pub fn model_name(
    model: Option<&str>,
    chosen: Option<&str>,
    offered: &[wire::OfferedModel],
    tidy: fn(&str) -> String,
) -> Option<String> {
    let model = model.filter(|model| !model.is_empty())?;
    let named = |entry: &&wire::OfferedModel| !entry.display_name.is_empty();
    // An alias stands for the model when it is the model, or resolves to it
    // or to nothing it says.
    let chosen = chosen.and_then(|chosen| {
        offered.iter().filter(named).find(|entry| {
            entry.value == chosen
                && (entry.value == model
                    || entry.resolved_model.is_empty()
                    || entry.resolved_model == model)
        })
    });
    let by_id = || {
        offered
            .iter()
            .filter(named)
            .find(|entry| entry.value == model)
    };
    Some(match chosen.or_else(by_id) {
        Some(entry) => entry.display_name.clone(),
        None => tidy(model),
    })
}

/// What a provider subagent's chat can do: answer its asks, and stop it
/// where its parent's kind stops one job. It takes no messages, keeps no
/// settings of its own and is never resumed by amux.
pub(crate) fn subagent_capabilities(stops_job: bool) -> wire::AgentCapabilities {
    wire::AgentCapabilities {
        stops_job,
        ..wire::AgentCapabilities::default()
    }
}

/// How far a working agent's context meter moves before it is worth a
/// snapshot of its own: this many hundredths of its window, or, where the
/// provider gives no window, this many tokens.
const METER_STEP_PERCENT: u64 = 5;
const METER_STEP_TOKENS: u64 = 10_000;

/// Whether the meter reads differently enough from the last one written to
/// be written again while the agent works: it became known or unknown, its
/// window changed, or it moved a step up or down.
fn meter_moved(last: &wire::ContextMeter, now: &wire::ContextMeter) -> bool {
    if last.known != now.known || last.window_tokens != now.window_tokens {
        return true;
    }
    let moved = last.used_tokens.abs_diff(now.used_tokens);
    match now.window_tokens {
        Some(window) if window > 0 => moved.saturating_mul(100) >= window * METER_STEP_PERCENT,
        _ => moved >= METER_STEP_TOKENS,
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_command_is_titled_by_its_arguments_and_a_bare_one_not_at_all() {
        assert_eq!(titled_by("  Fix the login bug "), Some("Fix the login bug"));
        assert_eq!(
            titled_by("/goal Implement the plan in PLAN.md"),
            Some("Implement the plan in PLAN.md")
        );
        assert_eq!(
            titled_by("/goal\n  Ship the release"),
            Some("Ship the release")
        );
        assert_eq!(titled_by("/clear"), None);
        assert_eq!(titled_by("/compact   "), None);
        assert_eq!(titled_by("   "), None);
    }
    use wire::ClaudeAsk;

    use super::*;

    /// A start that left the name to amux takes it from the answer, given
    /// bare or inside a tool result's text; a name the call gave stands,
    /// and no other tool of amux's is one of these calls.
    #[test]
    fn a_subagent_call_is_read_from_its_arguments_and_its_answer() {
        use serde_json::json;
        let asked = json!({"agent": "codex", "host": "nova", "task": "t"});
        let started = |answer: &str| amux_subagent(wire::START_TOOL, &asked, answer).unwrap();
        let unanswered = started("");
        assert_eq!(unanswered.action(), wire::AmuxSubagentAction::Start);
        assert_eq!(
            (&*unanswered.name, &*unanswered.host, &*unanswered.provider),
            ("", "nova", "codex")
        );
        assert_eq!(
            started(r#"{"name":"swift-fox","id":"ab"}"#).name,
            "swift-fox"
        );
        let wrapped = json!({"content": [{"type": "text", "text": r#"{"name":"swift-fox"}"#}]});
        assert_eq!(started(&wrapped.to_string()).name, "swift-fox");
        assert_eq!(started("could not start").name, "");

        let named = json!({"name": "mine", "agent": "claude"});
        let call = amux_subagent(wire::START_TOOL, &named, r#"{"name":"other"}"#).unwrap();
        assert_eq!(call.name, "mine");
        let own = amux_subagent(wire::START_TOP_LEVEL_TOOL, &named, "").unwrap();
        assert_eq!(own.action(), wire::AmuxSubagentAction::StartTopLevel);
        assert_eq!((&*own.name, &*own.provider), ("mine", "claude"));
        let stop = amux_subagent(wire::STOP_TOOL, &json!({"name": "mine"}), "").unwrap();
        assert_eq!(stop.action(), wire::AmuxSubagentAction::Stop);
        assert_eq!((&*stop.name, &*stop.provider), ("mine", ""));
        assert_eq!(amux_subagent(wire::AGENTS_TOOL, &json!({}), ""), None);
    }

    #[test]
    fn output_is_cut_to_its_last_caps_worth_at_a_line_boundary() {
        let short = "a\n".repeat(OUTPUT_CAP);
        assert_eq!(output_cut(&short), 0, "twice the cap is kept whole");
        let lines = format!("{short}b\n");
        let cut = output_cut(&lines);
        assert!(lines.len() - cut <= OUTPUT_CAP);
        assert_eq!(&lines[cut - 1..cut], "\n", "just after a line break");
        let one_line = "é".repeat(OUTPUT_CAP + 1);
        let cut = output_cut(&one_line);
        assert!(one_line.is_char_boundary(cut));
        assert!(one_line.len() - cut <= OUTPUT_CAP);
    }

    fn shared() -> Shared<ClaudeAsk> {
        let spec = AgentSpec {
            agent_id: b"a".to_vec(),
            created_at_ms: 10,
            ..Default::default()
        };
        Shared::new(&spec, wire::Kind::Unspecified)
    }

    /// A working agent's context meter moves with nearly every reply. It is
    /// written when something else calls for a snapshot, and for itself
    /// only once it has moved a step; an agent that is not working writes
    /// every change, so the end of a turn leaves it exact.
    #[test]
    fn a_working_agents_meter_is_written_only_once_it_has_moved_a_step() {
        let mut shared = shared();
        let meter = |shared: &mut Shared<ClaudeAsk>, used_tokens: u64| {
            shared.report(Report {
                context: Some(wire::ContextMeter {
                    known: true,
                    used_tokens,
                    window_tokens: Some(200_000),
                }),
                ..Report::default()
            });
            shared
                .finish(Emit::default(), Vec::new(), None)
                .step
                .snapshot
                .map(|snapshot| snapshot.context.unwrap_or_default().used_tokens)
        };
        shared.started = true;
        shared.busy = true;
        assert_eq!(meter(&mut shared, 50_000), Some(50_000), "the first");
        assert_eq!(meter(&mut shared, 52_000), None, "a point of the window");
        assert_eq!(meter(&mut shared, 59_000), None, "under five since written");
        assert_eq!(meter(&mut shared, 60_000), Some(60_000), "five points");
        assert_eq!(meter(&mut shared, 61_000), None);
        // Something else changes: the snapshot it calls for carries the
        // meter as it stands.
        shared.set_working_on(Some("Fix the parser".into()));
        assert_eq!(meter(&mut shared, 61_500), Some(61_500));
        assert_eq!(meter(&mut shared, 20_000), Some(20_000), "a compaction");
        shared.busy = false;
        assert_eq!(meter(&mut shared, 20_100), Some(20_100), "the turn's end");
        assert_eq!(
            meter(&mut shared, 20_200),
            Some(20_200),
            "idle: each change"
        );
    }

    /// Where the provider gives no window the step is counted in tokens.
    #[test]
    fn a_meter_with_no_window_moves_a_step_in_tokens() {
        let at = |used_tokens| wire::ContextMeter {
            known: true,
            used_tokens,
            window_tokens: None,
        };
        assert!(!meter_moved(&at(1_000), &at(10_999)));
        assert!(meter_moved(&at(1_000), &at(11_000)));
        assert!(meter_moved(&at(1_000), &crate::unknown::context_meter()));
    }

    /// What an agent says it works on is printed by `amux ls` as it is, so
    /// terminal codes in it never reach the field.
    #[test]
    fn working_on_carries_no_terminal_codes() {
        let mut shared = shared();
        shared.set_working_on(Some(
            "\u{1b}]52;c;cHduZWQ=\u{7}Fix the \u{9b}2Jparser".into(),
        ));
        assert_eq!(shared.working_on(), Some("Fix the parser"));
        shared.set_working_on(Some("\u{1b}[31mSplitting\u{1b}[0m\u{8} it".into()));
        assert_eq!(shared.working_on(), Some("Splitting it"));
        shared.set_working_on(Some("\u{1b}[2J".into()));
        assert_eq!(shared.working_on(), None);
    }

    #[test]
    fn a_one_shot_agent_is_quiet_only_with_nothing_queued_running_or_pending() {
        let mut shared = shared();
        shared.provider_started();
        assert!(shared.quiescent());

        shared.message_accepted(Envelope {
            id: b"e1".to_vec(),
            ..Default::default()
        });
        assert!(!shared.quiescent(), "an accepted message is still pending");
        assert!(!shared.message_consumed(b"other"));
        assert!(shared.message_consumed(b"e1"));
        assert!(shared.quiescent());

        let mut emit = Emit::default();
        let prompt = PromptInput {
            text: "go".into(),
            ..Default::default()
        };
        assert!(
            shared
                .admit_prompt(&mut emit, b"p1", prompt.clone())
                .is_some()
        );
        assert!(!shared.quiescent(), "a turn is running");
        assert!(shared.admit_prompt(&mut emit, b"p2", prompt).is_none());
        assert_eq!(
            shared
                .turn_ended(&mut emit, wire::TurnOutcome::Completed, None)
                .map(|turn| turn.id),
            Some(1)
        );
        assert!(!shared.quiescent(), "p2 is queued");
        assert_eq!(
            shared.next_queued().map(|entry| entry.input_id),
            Some(b"p2".to_vec())
        );
        shared.turn_ended(&mut emit, wire::TurnOutcome::Completed, None);
        assert!(shared.quiescent());
    }

    /// An item body of `kind`, for the turn tests.
    fn body(kind: wire::claude_item::Kind) -> Vec<u8> {
        wire::ClaudeItem { kind: Some(kind) }.encode_to_vec()
    }

    fn text() -> Vec<u8> {
        body(wire::claude_item::Kind::Message(wire::Text {
            complete: true,
        }))
    }

    fn write(shared: &mut Shared<ClaudeAsk>, emit: &mut Emit, key: &str, body: Vec<u8>) {
        shared.item(
            emit,
            ItemDraft {
                key: key.into(),
                body,
                complete: true,
                ..Default::default()
            },
        );
    }

    fn tool() -> Vec<u8> {
        body(wire::claude_item::Kind::Tool(Default::default()))
    }

    fn ended(step: &Step) -> &wire::Turn {
        step.turns
            .iter()
            .find(|turn| turn.ended_at_ms.is_some())
            .expect("an end record")
    }

    #[test]
    fn a_submission_opens_a_turn_record_and_stamps_the_prompt() {
        let mut shared = shared();
        shared.provider_started();
        shared.tick(20);
        let mut emit = Emit::default();
        let prompt = PromptInput {
            text: "go".into(),
            ..Default::default()
        };
        assert!(shared.admit_prompt(&mut emit, b"p1", prompt).is_some());
        write(
            &mut shared,
            &mut emit,
            "prompt",
            body(wire::claude_item::Kind::Prompt(Default::default())),
        );
        shared.opened_by("prompt");
        let step = shared.finish(emit, Vec::new(), None).step;
        assert_eq!(step.items[0].turn, 1);
        // One open record, naming the prompt that opened it in the step
        // that did.
        assert_eq!(
            step.turns,
            [wire::Turn {
                id: 1,
                started_at_ms: 20,
                opened_by: vec!["prompt".into()],
                ..Default::default()
            }]
        );
        let idle = shared.finish(Emit::default(), Vec::new(), None).step;
        assert!(idle.turns.is_empty(), "a record is written once");
    }

    #[test]
    fn a_first_prompt_drawn_while_the_provider_starts_opens_its_turn() {
        let spec = AgentSpec {
            agent_id: b"a".to_vec(),
            created_at_ms: 10,
            bootstrap: Some(wire::Bootstrap {
                of: Some(bootstrap::Of::Prompt(wire::PromptSubmission {
                    input_id: b"p0".to_vec(),
                    prompt: Some(PromptInput {
                        text: "Review the parser".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                })),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut shared: Shared<ClaudeAsk> = Shared::new(&spec, wire::Kind::Unspecified);
        shared.initial_step(Vec::new());
        // As every kind draws it: the start's boundary, then the prompt.
        let mut emit = Emit::default();
        let entry = shared.opening_to_draw().expect("the spawn's prompt");
        write(
            &mut shared,
            &mut emit,
            "boundary",
            body(wire::claude_item::Kind::Boundary(Default::default())),
        );
        shared.item(
            &mut emit,
            ItemDraft {
                key: "prompt".into(),
                input_id: entry.input_id,
                body: body(wire::claude_item::Kind::Prompt(Default::default())),
                complete: true,
                ..Default::default()
            },
        );
        let drawn = shared.finish(emit, Vec::new(), None).step;
        let stamps: Vec<(&str, u64)> = drawn
            .items
            .iter()
            .map(|item| (item.key.as_str(), item.turn))
            .collect();
        assert_eq!(stamps, [("boundary", 0), ("prompt", 1)]);
        assert_eq!(
            drawn.turns,
            [wire::Turn {
                id: 1,
                started_at_ms: 10,
                opened_by: vec!["prompt".into()],
                ..Default::default()
            }]
        );
        assert!(
            !shared.is_busy(),
            "nothing runs until the provider takes it"
        );

        // The provider starts later and takes the prompt: the same turn,
        // which started when the person began to wait.
        shared.tick(50);
        shared.provider_started();
        let taken = shared.next_queued().expect("the opening is submitted");
        assert_eq!(taken.input_id, b"p0");
        assert!(shared.is_busy());
        let mut emit = Emit::default();
        write(&mut shared, &mut emit, "answer", text());
        shared.note_message("answer");
        let end = shared
            .turn_ended(&mut emit, wire::TurnOutcome::Completed, None)
            .expect("the turn ends");
        assert_eq!((end.id, end.started_at_ms), (1, 10));
        assert_eq!(end.opened_by, ["prompt"]);
        let step = shared.finish(emit, Vec::new(), None).step;
        assert_eq!(step.items[0].turn, 1);
        assert_eq!(
            step.turns.len(),
            1,
            "no second open record: {:?}",
            step.turns
        );
    }

    #[test]
    fn a_turn_end_writes_the_whole_record() {
        let mut shared = shared();
        shared.provider_started();
        shared.tick(20);
        shared.turn_started();
        let mut emit = Emit::default();
        write(
            &mut shared,
            &mut emit,
            "prompt",
            body(wire::claude_item::Kind::Prompt(Default::default())),
        );
        shared.opened_by("prompt");
        write(
            &mut shared,
            &mut emit,
            "steer",
            body(wire::claude_item::Kind::Steer(Default::default())),
        );
        shared.steered("steer");
        write(&mut shared, &mut emit, "answer", text());
        shared.note_message("answer");
        shared.tick(90);
        let turn = shared
            .turn_ended(
                &mut emit,
                wire::TurnOutcome::Failed,
                Some("overloaded".into()),
            )
            .unwrap();
        let stepped = shared.finish(emit, Vec::new(), None);
        assert_eq!(stepped.broken, None);
        let step = stepped.step;
        assert_eq!(step.turns.last(), Some(&turn));
        assert_eq!(turn.id, 1);
        assert_eq!((turn.started_at_ms, turn.ended_at_ms), (20, Some(90)));
        assert_eq!(turn.outcome, wire::TurnOutcome::Failed as i32);
        assert_eq!(turn.opened_by, ["prompt"]);
        assert_eq!(turn.steers, ["steer"]);
        assert_eq!(turn.answer, ["answer"]);
        assert_eq!(
            wire::TurnBody::decode(turn.body.as_slice()).unwrap().detail,
            "overloaded"
        );
        let report = step.report.unwrap();
        assert_eq!((report.turn_id, report.last), (1, false));
    }

    #[test]
    fn the_answer_is_the_last_stretch_of_text() {
        let mut shared = shared();
        shared.provider_started();
        shared.turn_started();
        let mut emit = Emit::default();
        write(&mut shared, &mut emit, "early", text());
        shared.note_message("early");
        write(&mut shared, &mut emit, "call", tool());
        write(&mut shared, &mut emit, "a", text());
        shared.note_message("a");
        write(
            &mut shared,
            &mut emit,
            "thinking",
            body(wire::claude_item::Kind::Thinking(Default::default())),
        );
        write(&mut shared, &mut emit, "b", text());
        shared.note_message("b");
        // A call's result is the call written again: it ends no stretch.
        write(&mut shared, &mut emit, "call", tool());
        write(&mut shared, &mut emit, "c", text());
        shared.note_message("c");
        // A call the turn ends on leaves the words before it its answer.
        write(&mut shared, &mut emit, "last call", tool());
        let turn = shared
            .turn_ended(&mut emit, wire::TurnOutcome::Completed, None)
            .unwrap();
        assert_eq!(turn.answer, ["a", "b", "c"]);
    }

    /// Writes an item of the test's own words or command, whole.
    fn wrote(shared: &mut Shared<ClaudeAsk>, key: &str, words: &str) -> Option<Line> {
        use wire::claude_item::Kind;
        let mut emit = Emit::default();
        let (body, text) = match words.strip_prefix("$ ") {
            Some(command) => (
                Kind::Tool(wire::ClaudeToolCall {
                    input: Some(wire::ClaudeToolInput {
                        subject: command.into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                "",
            ),
            None => (Kind::Message(wire::Text { complete: true }), words),
        };
        shared.item(
            &mut emit,
            ItemDraft {
                key: key.into(),
                text: text.into(),
                body: self::body(body),
                complete: true,
                ..Default::default()
            },
        );
        line(shared, emit)
    }

    /// What the row says once a step is done.
    fn line(shared: &mut Shared<ClaudeAsk>, emit: Emit) -> Option<Line> {
        shared.finish(emit, Vec::new(), None);
        let last = shared.last_snapshot.as_ref().unwrap();
        last.status().line.clone()
    }

    #[test]
    fn a_row_says_the_newest_thing_of_the_turn_and_nothing_of_an_earlier_one() {
        let said = |words: &str| Some(Line::Said(words.into()));
        let step = |words: &str| {
            let words = words.into();
            Some(Line::Step(wire::StepLine { words, code: true }))
        };
        let mut shared = shared();
        shared.provider_started();
        shared.turn_started();
        assert_eq!(
            wrote(&mut shared, "a", "First answer.\nMore."),
            said("First answer.")
        );
        let mut emit = Emit::default();
        shared.turn_ended(&mut emit, wire::TurnOutcome::Completed, None);
        assert_eq!(line(&mut shared, emit), said("First answer."));

        shared.turn_started();
        assert_eq!(
            line(&mut shared, Emit::default()),
            None,
            "it only thinks yet"
        );
        assert_eq!(wrote(&mut shared, "b", "$ cargo test"), step("cargo test"));
        assert_eq!(wrote(&mut shared, "c", "Tests pass."), said("Tests pass."));
        assert_eq!(wrote(&mut shared, "d", "$ git push"), step("git push"));
        // The first command ends after the second began: it is no news.
        assert_eq!(wrote(&mut shared, "b", "$ cargo test"), step("git push"));
        let mut emit = Emit::default();
        shared.turn_ended(&mut emit, wire::TurnOutcome::Interrupted, None);
        assert_eq!(
            line(&mut shared, emit),
            said("Tests pass."),
            "at rest, its words"
        );
    }

    #[test]
    fn a_chat_continued_from_elsewhere_says_its_last_words() {
        let mut shared = shared();
        shared.past_turn_begins(5);
        wrote(&mut shared, "past", "Merged.");
        shared.past_turn_ends(9, wire::TurnOutcome::Completed, None);
        let said = line(&mut shared, Emit::default());
        assert_eq!(said, Some(Line::Said("Merged.".into())));
    }

    #[test]
    fn a_provider_exit_mid_turn_ends_it_exited() {
        let mut shared = shared();
        shared.provider_started();
        shared.turn_started();
        let mut emit = Emit::default();
        let end = wire::IncarnationEnd {
            cause: wire::ExitCause::ProviderExited as i32,
            exit_code: Some(1),
            ..Default::default()
        };
        let turn = shared.provider_exited_as(&end).unwrap();
        assert_eq!(turn.outcome, wire::TurnOutcome::Exited as i32);
        // The end itself, which clients word: no words in the body.
        assert_eq!(turn.exit.as_ref(), Some(&end));
        assert!(turn.body.is_empty());
        assert!(
            shared
                .turn_ended(&mut emit, wire::TurnOutcome::Completed, None)
                .is_none()
        );
        let step = shared.finish(emit, Vec::new(), None).step;
        assert!(step.report.is_none(), "no parent hears of a cut turn");
        assert_eq!(ended(&step).id, 1);
        assert_eq!(shared.phase(), Phase::Starting);
    }

    #[test]
    fn a_stop_that_ends_the_provider_mid_turn_ends_it_stopped() {
        let mut shared = shared();
        shared.provider_started();
        shared.turn_started();
        shared.stop_requested();
        let end = wire::IncarnationEnd {
            cause: wire::ExitCause::Stopped as i32,
            detail: None,
            ..Default::default()
        };
        let turn = shared.provider_exited_as(&end).unwrap();
        assert_eq!(turn.outcome, wire::TurnOutcome::Stopped as i32);
        assert!(turn.body.is_empty(), "a stop has nothing more to say");
    }

    #[test]
    fn reincarnating_ends_the_turn_the_last_incarnation_left_open() {
        let mut shared = shared();
        shared.provider_started();
        shared.turn_started();
        shared.finish(Emit::default(), Vec::new(), None);
        // The process was killed: no exit reached the interpreter.
        shared.reincarnate(&AgentSpec {
            agent_id: b"a".to_vec(),
            created_at_ms: 50,
            ..Default::default()
        });
        let resumed = shared.resume_step(Vec::new());
        let turn = ended(&resumed);
        assert_eq!(
            (turn.id, turn.outcome),
            (1, wire::TurnOutcome::Exited as i32)
        );
        assert!(resumed.report.is_none());
        assert_ne!(shared.phase(), Phase::Working, "no turn runs any more");
        shared.provider_started();
        assert_eq!(
            shared.turn_started(),
            2,
            "a new process's turn is a new one"
        );
    }

    /// What a parent is told of a turn, and what its chat calls it.
    #[test]
    fn only_a_turn_that_completed_is_reported_as_finished() {
        use wire::{EnvelopeKind, TurnOutcome};
        for (outcome, kind, failure) in [
            (TurnOutcome::Completed, EnvelopeKind::Finished, ""),
            (TurnOutcome::Failed, EnvelopeKind::Failed, "no such model"),
            (TurnOutcome::Interrupted, EnvelopeKind::Stopped, ""),
            (TurnOutcome::Stopped, EnvelopeKind::Stopped, ""),
        ] {
            let mut shared = shared();
            shared.provider_started();
            shared.turn_started();
            let mut emit = Emit::default();
            let turn = shared.turn_ended(&mut emit, outcome, Some("no such model".into()));
            let report = emit.step.report.unwrap();
            assert_eq!(report.failure, failure, "{outcome:?}");
            let end = child_report::End::TurnEnded(wire::TurnEnded {
                outcome: turn.unwrap().outcome,
                ..Default::default()
            });
            let envelope = Envelope {
                body: Some(envelope::Body::Report(wire::ChildReport {
                    end: Some(end),
                    ..Default::default()
                })),
                ..Default::default()
            };
            assert_eq!(agent_message_body(&envelope).kind(), kind, "{outcome:?}");
        }
    }

    #[test]
    fn an_abandoned_turn_ends_completed_with_no_report() {
        let mut shared = shared();
        shared.provider_started();
        shared.turn_started();
        shared.turn_abandoned();
        let step = shared.finish(Emit::default(), Vec::new(), None).step;
        assert_eq!(ended(&step).outcome, wire::TurnOutcome::Completed as i32);
        assert!(step.report.is_none());
    }

    #[test]
    fn a_reply_instead_ends_the_turn_completed_with_the_question_as_answer() {
        let mut shared = shared();
        shared.provider_started();
        shared.turn_started();
        let mut emit = Emit::default();
        write(&mut shared, &mut emit, "words", text());
        shared.note_message("words");
        write(&mut shared, &mut emit, "question", tool());
        shared.replied_instead("question");
        // The interpreter interrupts the turn to send the reply.
        let turn = shared
            .turn_ended(&mut emit, wire::TurnOutcome::Interrupted, None)
            .unwrap();
        assert_eq!(turn.outcome, wire::TurnOutcome::Completed as i32);
        assert_eq!(turn.answer, ["question"]);
        assert_eq!(emit.step.report.map(|report| report.turn_id), Some(turn.id));
    }

    #[test]
    fn a_subagent_run_is_a_turn_of_its_own() {
        let mut shared = shared();
        shared.provider_started();
        let mut emit = Emit::default();
        let mut view = shared.subagent(&mut emit, "child");
        view.start(wire::NativeStart::default());
        view.item(ItemDraft {
            key: "task".into(),
            body: body(wire::claude_item::Kind::Prompt(Default::default())),
            complete: true,
            ..Default::default()
        });
        view.opened_by("task");
        view.item(ItemDraft {
            key: "reply".into(),
            body: text(),
            complete: true,
            ..Default::default()
        });
        view.note_message("reply");
        view.end(crate::subagent::RunEnd {
            end: wire::IncarnationEnd {
                cause: wire::ExitCause::Finished as i32,
                detail: None,
                ..Default::default()
            },
            outcome: wire::TurnOutcome::Completed,
        });
        let stepped = shared.finish(emit, Vec::new(), None);
        assert_eq!(stepped.broken, None);
        let step = stepped.step;
        assert!(step.turns.is_empty(), "the agent's own turns are apart");
        let part = &step.agents[0];
        assert!(part.items.iter().all(|item| item.turn == 1));
        // Opened as the run started, again naming the task that opened it,
        // and ended.
        assert_eq!(part.turns.len(), 3);
        assert_eq!(part.turns[1].opened_by, ["task"]);
        assert_eq!(part.turns[1].ended_at_ms, None);
        let turn = &part.turns[2];
        assert_eq!(turn.outcome, wire::TurnOutcome::Completed as i32);
        assert_eq!(
            (turn.opened_by.as_slice(), turn.answer.as_slice()),
            (&["task".to_owned()][..], &["reply".to_owned()][..])
        );
    }

    #[test]
    fn a_subagent_continued_opens_its_next_turn() {
        let mut shared = shared();
        shared.provider_started();
        let stopped = wire::IncarnationEnd {
            cause: wire::ExitCause::Stopped as i32,
            detail: None,
            ..Default::default()
        };
        for expected in [1, 2] {
            let mut emit = Emit::default();
            let mut view = shared.subagent(&mut emit, "child");
            view.start(wire::NativeStart::default());
            view.end(crate::subagent::RunEnd {
                end: stopped.clone(),
                outcome: wire::TurnOutcome::Stopped,
            });
            let step = shared.finish(emit, Vec::new(), None).step;
            let ids: Vec<_> = step.agents[0]
                .turns
                .iter()
                .map(|turn| (turn.id, turn.outcome))
                .collect();
            assert_eq!(
                ids,
                [(expected, 0), (expected, wire::TurnOutcome::Stopped as i32)]
            );
        }
    }

    #[test]
    fn an_item_emitted_again_after_its_turn_ended_breaks_its_check() {
        let mut shared = shared();
        shared.provider_started();
        shared.turn_started();
        let mut emit = Emit::default();
        write(&mut shared, &mut emit, "call", tool());
        shared.turn_ended(&mut emit, wire::TurnOutcome::Completed, None);
        // Written again in the end's own step: committed before the end.
        write(&mut shared, &mut emit, "call", tool());
        assert_eq!(shared.finish(emit, Vec::new(), None).broken, None);
        shared.turn_started();
        let mut emit = Emit::default();
        write(&mut shared, &mut emit, "call", tool());
        let broken = shared.finish(emit, Vec::new(), None).broken;
        assert_eq!(
            broken.map(|broken| broken.invariant),
            Some(checks::TURN_ITEM_AFTER_END)
        );
    }

    #[test]
    fn an_opener_that_is_not_its_turns_first_item_breaks_its_check() {
        let mut shared = shared();
        shared.provider_started();
        let mut emit = Emit::default();
        // The prompt drawn before its turn began is no item of the turn.
        write(
            &mut shared,
            &mut emit,
            "prompt",
            body(wire::claude_item::Kind::Prompt(Default::default())),
        );
        shared.opened_by("prompt");
        assert_eq!(
            shared
                .finish(emit, Vec::new(), None)
                .broken
                .map(|broken| broken.invariant),
            Some(checks::TURN_OPENER_FIRST),
            "an opener named with no turn running"
        );
        shared.turn_started();
        let mut emit = Emit::default();
        write(&mut shared, &mut emit, "status", text());
        write(&mut shared, &mut emit, "prompt", tool());
        shared.opened_by("prompt");
        shared.turn_ended(&mut emit, wire::TurnOutcome::Completed, None);
        assert_eq!(
            shared
                .finish(emit, Vec::new(), None)
                .broken
                .map(|broken| broken.invariant),
            Some(checks::TURN_OPENER_FIRST)
        );
    }

    #[test]
    fn since_when_moves_only_when_the_phase_changes() {
        let mut shared = shared();
        let since = |step: &Step| {
            step.snapshot
                .as_ref()
                .map(|s| (s.status().phase, s.status().phase_since_ms))
        };
        let first = shared.initial_step(Vec::new());
        assert_eq!(since(&first), Some((Phase::Starting as i32, 10)));

        shared.tick(20);
        shared.provider_started();
        let idle = shared.finish(Emit::default(), Vec::new(), None).step;
        assert_eq!(since(&idle), Some((Phase::Idle as i32, 20)));

        shared.tick(30);
        shared.turn_started();
        let mut emit = Emit::default();
        shared.item(
            &mut emit,
            ItemDraft {
                key: "t".into(),
                text: "he".into(),
                ..Default::default()
            },
        );
        let working = shared.finish(emit, Vec::new(), None).step;
        assert_eq!(since(&working), Some((Phase::Working as i32, 30)));

        shared.tick(40);
        let mut emit = Emit::default();
        assert!(shared.append(&mut emit, "t", "llo"));
        let chunk = shared.finish(emit, Vec::new(), None).step;
        assert_eq!(chunk.appends.len(), 1);
        assert_eq!(
            since(&chunk),
            None,
            "a streamed chunk publishes no snapshot"
        );

        shared.tick(50);
        shared.set_working_on(Some("elsewhere".into()));
        let same_phase = shared.finish(Emit::default(), Vec::new(), None).step;
        assert_eq!(
            since(&same_phase),
            Some((Phase::Working as i32, 30)),
            "a snapshot within the phase keeps its stamp"
        );

        shared.tick(60);
        let mut emit = Emit::default();
        shared.turn_ended(&mut emit, wire::TurnOutcome::Completed, None);
        let done = shared.finish(emit, Vec::new(), None).step;
        assert_eq!(since(&done), Some((Phase::Idle as i32, 60)));
    }

    #[test]
    fn git_facts_ride_the_snapshot_and_a_folder_outside_a_repository_has_none() {
        let mut shared = shared();
        let git = |step: &Step| step.snapshot.as_ref().map(|s| s.status().git.clone());
        assert_eq!(git(&shared.initial_step(Vec::new())), Some(None));

        let facts = wire::Git {
            branch: Some("fix".into()),
            ..Default::default()
        };
        shared.set_git(Some(facts.clone()));
        let read = shared.finish(Emit::default(), Vec::new(), None).step;
        assert_eq!(git(&read), Some(Some(facts.clone())));
        shared.set_git(Some(facts));
        let same = shared.finish(Emit::default(), Vec::new(), None).step;
        assert_eq!(git(&same), None, "the same facts publish nothing");

        shared.set_git(None);
        let gone = shared.finish(Emit::default(), Vec::new(), None).step;
        assert_eq!(git(&gone), Some(None));
    }

    #[test]
    fn an_open_ask_outranks_every_other_phase() {
        let mut shared = shared();
        shared.open_ask(ClaudeAsk {
            key: "k".into(),
            ..Default::default()
        });
        assert_eq!(shared.phase(), Phase::NeedsYou, "even while starting");
        shared.provider_started();
        shared.turn_started();
        assert_eq!(shared.phase(), Phase::NeedsYou);
        shared.close_ask("k");
        assert_eq!(shared.phase(), Phase::Working);
    }

    #[test]
    fn the_time_a_turn_waited_for_the_person_is_not_time_it_worked() {
        let ask = || ClaudeAsk {
            key: "k".into(),
            ..Default::default()
        };
        // The provider may count the wait, leave it out, or say nothing.
        for (measured, worked) in [(Some(91), 31), (Some(25), 25), (None, 31)] {
            let mut shared = shared();
            shared.provider_started();
            shared.tick(100);
            shared.turn_started();
            shared.tick(110);
            shared.open_ask(ask());
            shared.finish(Emit::default(), Vec::new(), None);
            shared.tick(170);
            shared.close_ask("k");
            shared.finish(Emit::default(), Vec::new(), None);
            shared.tick(191);
            if let Some(measured) = measured {
                shared.turn_measured(measured);
            }
            let ended = shared
                .turn_ended(&mut Emit::default(), wire::TurnOutcome::Completed, None)
                .expect("a turn ran");
            let body = wire::TurnBody::decode(ended.body.as_slice()).expect("a body");
            assert_eq!(body.duration_ms, Some(worked), "{measured:?}");
        }
    }

    /// A model that is told to answer, or waits for one, would do so for
    /// nothing where the two cannot reach each other.
    #[test]
    fn a_message_that_cannot_be_answered_says_so_on_both_sides() {
        let mut envelope = Envelope {
            from: Some(Sender {
                value: Some(sender::Value::Agent(wire::AgentSender {
                    agent: None,
                    name: "lead".into(),
                })),
            }),
            body: Some(envelope::Body::Message(wire::MessageBody {
                text: "Rebase first.".into(),
                attachments: Vec::new(),
            })),
            ..Envelope::default()
        };
        assert_eq!(
            carried(&envelope),
            "[message from agent lead]\nRebase first."
        );
        envelope.cannot_answer = true;
        assert_eq!(
            carried(&envelope),
            "[message from agent lead, which you can't answer from this sandbox]\nRebase first."
        );
        let sent = |result| {
            let to = br#"{"to": "refunds", "text": "Rebase first."}"#;
            sent_message(to, SendOutcome::Returned(result)).1
        };
        assert!(!sent(r#"{"id": "0a"}"#).cannot_answer);
        let told = sent(r#"{"id": "0a", "can_answer": false, "note": "Don't wait."}"#);
        assert!(told.cannot_answer);
        assert_eq!(told.send_state(), wire::SendState::Sent);
    }

    #[test]
    fn working_on_is_set_and_cleared_only_by_the_status_call() {
        assert_eq!(
            status_working_on(br#"{"working_on": "x"}"#),
            Some(Some("x".into()))
        );
        assert_eq!(status_working_on(br#"{"working_on": null}"#), Some(None));
        assert_eq!(status_working_on(br#"{"other": 1}"#), None);
        assert!(is_status_tool("amux", "set_working_on"));
        assert!(!is_status_tool("other", "set_working_on"));
        assert!(is_send_tool("amux", "message_agent"));
        let mut shared = shared();
        shared.set_working_on(Some("  ".into()));
        assert_eq!(shared.working_on(), None);
    }

    /// A prompt never stands in for declared work: it is the person's or
    /// the parent's words, which the fleet listing must not show. Only a
    /// declaration fills the snapshot's working_on.
    #[test]
    fn only_declared_work_reaches_the_snapshot() {
        let spec = AgentSpec {
            agent_id: b"a".to_vec(),
            bootstrap: Some(wire::Bootstrap {
                of: Some(bootstrap::Of::Prompt(wire::PromptSubmission {
                    input_id: b"p0".to_vec(),
                    prompt: Some(PromptInput {
                        text: "Run the first thing".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                })),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut shared: Shared<ClaudeAsk> = Shared::new(&spec, wire::Kind::Unspecified);
        let said = |step: &Step| {
            step.snapshot
                .as_ref()
                .and_then(|s| s.status().working_on.clone())
        };
        assert_eq!(said(&shared.initial_step(Vec::new())), None);
        shared.turn_started();
        assert_eq!(
            said(&shared.finish(Emit::default(), Vec::new(), None).step),
            None
        );
        shared.set_working_on(Some("Reviewing the parser".into()));
        assert_eq!(
            said(&shared.finish(Emit::default(), Vec::new(), None).step).as_deref(),
            Some("Reviewing the parser")
        );
    }

    #[test]
    fn json_as_written_keeps_the_providers_key_order() {
        let payload = br#"{"request":{"requested_schema":{"properties":{"title":{"type":"string"},"body":{"type":"string"},"assignee":{"type":"string"}}}}}"#;
        let schema = json_as_written(payload, &["request", "requested_schema"]).unwrap();
        assert_eq!(
            String::from_utf8(schema).unwrap(),
            r#"{"properties":{"title":{"type":"string"},"body":{"type":"string"},"assignee":{"type":"string"}}}"#
        );
        assert_eq!(json_as_written(br#"{"request":null}"#, &["request"]), None);
        assert_eq!(
            json_as_written(br#"{"request":{}}"#, &["request", "x"]),
            None
        );
    }

    #[test]
    fn an_edit_lands_on_its_first_changed_line_past_the_context() {
        assert_eq!(first_change(10, &[" a", " b", "-c", "+d"]), Some(12));
        assert_eq!(first_change(1, &["+new"]), Some(1));
        assert_eq!(first_change(0, &["-gone"]), Some(1));
        assert_eq!(first_change(4, &[" only context"]), None);
        assert_eq!(patch_first_change("@@ -1 +1 @@\n-one\n+two\n"), Some(1));
        let patch = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -7,4 +7,4 @@ fn x\n keep\n keep\n-old\n+new\n";
        assert_eq!(patch_first_change(patch), Some(9));
        assert_eq!(patch_first_change("just text\n"), None);
    }

    fn offered(value: &str, display_name: &str, resolved_model: &str) -> wire::OfferedModel {
        wire::OfferedModel {
            value: value.into(),
            display_name: display_name.into(),
            resolved_model: resolved_model.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_model_is_named_by_its_choice_then_its_id_then_tidied() {
        let offered = [
            offered("opus", "Opus", "claude-opus-5-5"),
            offered("fable", "Fable", ""),
            offered("claude-sonnet-5", "Sonnet 5 (offered)", ""),
        ];
        let name =
            |model, chosen| super::model_name(model, chosen, &offered, |id| format!("tidy {id}"));
        assert_eq!(
            name(Some("claude-opus-5-5"), Some("opus")).as_deref(),
            Some("Opus")
        );
        assert_eq!(
            name(Some("claude-fable-5-1"), Some("fable")).as_deref(),
            Some("Fable"),
            "an alias that says nothing of what it resolves to stands for the model"
        );
        assert_eq!(
            name(Some("claude-sonnet-5"), Some("opus")).as_deref(),
            Some("Sonnet 5 (offered)"),
            "a choice resolving elsewhere does not name it; the entry with its id does"
        );
        assert_eq!(
            name(Some("claude-haiku-4-5"), None).as_deref(),
            Some("tidy claude-haiku-4-5")
        );
        assert_eq!(name(None, Some("opus")), None);
    }
}
