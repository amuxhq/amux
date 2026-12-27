//! The feed: finished turns folded to what opened them, their steers, their
//! line and their answer; an opened turn's work between its line and its
//! answer; the running turn under the live run fold, its earlier work one
//! row when a chat opened on it mid-way; and only rows that draw, each
//! placed.

use std::sync::Arc;

use app_core::feed::fold::Feed;
use app_core::{
    AskRow, CallPhase, FeedCache, FoldState, Placement, Resolution, Row, RowKind, Splice,
    TurnEnding, earlier_work_id, feed, feed_changes, feed_rows, feed_with, presented_id,
    settle_fold, turn_line_id,
};
use prost::Message as _;
use ui_format::{AttachmentView, ProsePart};
use ui_state::{Msg, SessionState, Unread};
use wire::{Item, ToolState, TurnOutcome, session_event};

use crate::runs::{It, event, item};

/// A chat authored turn by turn, its records committed as the daemon
/// commits them.
struct Chat {
    state: SessionState,
    next: u64,
    revision: u64,
    /// The open turn's id; zero between turns.
    turn: u64,
    /// The newest turn's id.
    turns: u64,
    first: u64,
    /// The end the next turn to end exited under, for an exited turn.
    exit: Option<wire::IncarnationEnd>,
    /// What the next turn to end says it presented.
    presented: Vec<String>,
    /// The rows of folded turns each feed built, which the next reuses: every
    /// feed read here is checked against one built afresh.
    cache: std::cell::RefCell<FeedCache>,
}

impl Chat {
    fn new() -> Chat {
        Chat::with_snapshot(wire::Snapshot::default())
    }

    fn with_snapshot(snapshot: wire::Snapshot) -> Chat {
        let agent = wire::Agent {
            agent_id: b"agent".to_vec(),
            host_id: b"host".to_vec(),
            kind: wire::Kind::Claude as i32,
            provider: wire::agents::CLAUDE.into(),
            name: "worker".into(),
            lifecycle: wire::Lifecycle::Live as i32,
            status: wire::AgentStatus::in_phase(wire::Phase::Working),
            incarnation: 1,
            ..wire::Agent::default()
        };
        let mut state = SessionState::new(agent, crate::support::CAP);
        state.update(Msg::Connection(ui_state::Connection::Live));
        state.update(event(session_event::Of::Snapshot(wire::Snapshot {
            status: wire::AgentStatus::in_phase(wire::Phase::Working),
            ..snapshot
        })));
        state.update(event(session_event::Of::CaughtUp(wire::CaughtUp {
            revision: 0,
        })));
        Chat {
            state,
            next: 1,
            revision: 1,
            turn: 0,
            turns: 0,
            first: 0,
            exit: None,
            presented: Vec::new(),
            cache: std::cell::RefCell::default(),
        }
    }

    fn rev(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    /// The next item, filed under the open turn (none: loose).
    fn put(&mut self, item: Item) -> String {
        let key = format!("k{}", self.next);
        self.put_as(&key, item)
    }

    fn put_as(&mut self, key: &str, mut item: Item) -> String {
        item.order = self.next;
        item.key = key.to_owned();
        item.turn = self.turn;
        item.revision = self.rev();
        if self.first == 0 && self.turn != 0 {
            self.first = self.next;
        }
        self.next += 1;
        let key = item.key.clone();
        self.state.update(event(session_event::Of::Item(item)));
        key
    }

    fn add(&mut self, it: It) -> String {
        self.put(item(0, &it))
    }

    fn open(&mut self) {
        self.turns += 1;
        self.turn = self.turns;
        self.first = 0;
        let record = wire::Turn {
            id: self.turn,
            revision: self.rev(),
            started_at_ms: self.next as i64 * 1_000,
            ..wire::Turn::default()
        };
        self.send(record, Vec::new());
    }

    /// Ends the open turn, the last item written being its last.
    fn end(
        &mut self,
        outcome: TurnOutcome,
        detail: &str,
        opened_by: &[&str],
        steers: &[&str],
        answer: &[&str],
    ) {
        let body = wire::TurnBody {
            detail: detail.into(),
            duration_ms: None,
        };
        self.end_with(outcome, body, opened_by, steers, answer);
    }

    /// Ends the open turn with `body` as its record's.
    fn end_with(
        &mut self,
        outcome: TurnOutcome,
        body: wire::TurnBody,
        opened_by: &[&str],
        steers: &[&str],
        answer: &[&str],
    ) {
        let keys = |keys: &[&str]| keys.iter().map(|key| key.to_string()).collect::<Vec<_>>();
        let record = wire::Turn {
            id: self.turn,
            revision: self.rev(),
            first_order: self.first,
            last_order: self.next - 1,
            started_at_ms: self.first as i64 * 1_000,
            ended_at_ms: Some((self.next - 1) as i64 * 1_000 + 30_000),
            outcome: outcome as i32,
            opened_by: keys(opened_by),
            steers: keys(steers),
            answer: keys(answer),
            presented: std::mem::take(&mut self.presented),
            body: if body == wire::TurnBody::default() {
                Vec::new()
            } else {
                body.encode_to_vec()
            },
            exit: self.exit.take(),
        };
        let shown = record
            .opened_by
            .iter()
            .chain(&record.steers)
            .chain(&record.answer)
            .chain(&record.presented)
            .filter_map(|key| self.state.transcript().get(key))
            .map(|held| held.item.clone())
            .collect();
        self.send(record, shown);
        self.turn = 0;
    }

    fn send(&mut self, record: wire::Turn, shown: Vec<Item>) {
        self.state
            .update(event(session_event::Of::Turn(wire::TurnEntry {
                turn: Some(record),
                shown,
            })));
    }

    fn feed(&self, fold: &FoldState) -> Feed {
        let feed = feed(&self.state, fold);
        assert_drawn(&feed);
        let reused = feed_with(&self.state, fold, &mut self.cache.borrow_mut());
        assert_eq!(
            reused, feed,
            "a feed reusing folded turns' rows reads as one built afresh"
        );
        feed
    }

    fn folded(&self) -> Vec<String> {
        ids(&self.feed(&FoldState::default()))
    }

    fn opened(&self, turns: &[u64]) -> Vec<String> {
        ids(&self.feed(&opening(turns)))
    }
}

fn opening(turns: &[u64]) -> FoldState {
    FoldState {
        turns: turns.iter().copied().collect(),
        ..FoldState::default()
    }
}

fn ids(feed: &Feed) -> Vec<String> {
    feed.rows.iter().map(|row| row.id.clone()).collect()
}

fn row<'a>(feed: &'a Feed, id: &str) -> &'a Row {
    feed.rows
        .iter()
        .find(|row| row.id == id)
        .unwrap_or_else(|| panic!("no row {id} in {:?}", ids(feed)))
}

fn line(feed: &Feed, turn: u64) -> app_core::TurnLine {
    match &row(feed, &turn_line_id(turn)).kind {
        RowKind::TurnLine(line) => line.clone(),
        other => panic!("not a line: {other:?}"),
    }
}

/// The rows of a feed that carry a turn's closing words, with the words.
fn closings(feed: &Feed) -> Vec<(&str, &str)> {
    feed.rows
        .iter()
        .filter_map(|row| Some((row.id.as_str(), row.closing.as_ref()?.words.as_str())))
        .collect()
}

/// Every row of a feed draws, each id once.
fn assert_drawn(feed: &Feed) {
    let mut seen = std::collections::HashSet::new();
    for row in &feed.rows {
        assert!(seen.insert(&row.id), "{} twice", row.id);
        assert!(
            !matches!(row.kind, RowKind::Hidden),
            "{} draws nothing: {:?}",
            row.id,
            row.kind
        );
    }
}

fn steer() -> Item {
    let mut steer = item(0, &It::Prompt("and the docs"));
    steer.body = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::Steer(wire::Steer::default())),
    }
    .encode_to_vec();
    steer.from_person = true;
    steer
}

/// A message another agent sent.
fn agent_message(text: &'static str) -> Item {
    let mut message = item(0, &It::Say(text));
    message.body = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::AgentMessage(wire::AgentMessage {
            kind: wire::EnvelopeKind::Message as i32,
            ..Default::default()
        })),
    }
    .encode_to_vec();
    message
}

fn notification(description: &str, state: wire::TaskState, result: &str) -> Item {
    let mut task = item(0, &It::Say(""));
    task.text = result.into();
    task.body = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::Task(wire::ClaudeTask {
            task_id: "t1".into(),
            description: description.into(),
            state: state as i32,
        })),
    }
    .encode_to_vec();
    task
}

/// A described command with its output, failed or not.
fn command(description: &'static str, output: &str, state: ToolState) -> Item {
    let mut call = item(0, &It::Described("cargo test -p store", description));
    let mut body = wire::ClaudeItem::decode(call.body.as_slice()).unwrap();
    if let Some(wire::claude_item::Kind::Tool(tool)) = &mut body.kind {
        tool.state = state as i32;
        tool.outcome_text = output.into();
    }
    call.body = body.encode_to_vec();
    call
}

#[test]
fn a_finished_turn_folds_to_opener_steers_line_and_answer() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("fix the test"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Say("looking at the fixture"));
    chat.put(steer());
    chat.add(It::Edit("a.rs"));
    chat.add(It::Run("cargo test", 0));
    chat.add(It::Say("fixed it"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &["k4"], &["k7"]);
    assert_eq!(chat.folded(), ["k1", "k4", "turn-line:1", "k7"]);
    let feed = chat.feed(&FoldState::default());
    // A steer in a folded turn is a plain bubble.
    assert!(matches!(
        row(&feed, "k4").kind,
        RowKind::Prompt { steered: false, .. }
    ));
    let line = line(&feed, 1);
    assert_eq!(line.outcome, TurnEnding::Completed);
    assert_eq!(line.duration_ms, Some(36_000));
    assert!(!line.open && !line.loading && !line.unreachable && !line.failed);
}

/// What other agents send into a turn is part of its work: folded it draws
/// only a person's steers, and opened each message is at its place. A
/// message that opened the turn draws above its line, whoever sent it.
#[test]
fn other_agents_messages_fold_with_the_turns_work() {
    let mut chat = Chat::new();
    chat.open();
    chat.put(agent_message("start on the parser"));
    chat.add(It::Say("starting"));
    chat.put(agent_message("the lexer moved"));
    chat.put(steer());
    chat.add(It::Say("noted"));
    chat.put(agent_message("and the tests"));
    chat.add(It::Say("done"));
    let steers = ["k3", "k4", "k6"];
    chat.end(TurnOutcome::Completed, "", &["k1"], &steers, &["k7"]);
    assert_eq!(chat.folded(), ["k1", "k4", "turn-line:1", "k7"]);
    assert_eq!(
        chat.opened(&[1]),
        ["k1", "turn-line:1", "k2", "k3", "k4", "k5", "k6", "k7"]
    );
}

/// A turn whose only other items are messages from agents still opens, to
/// read them.
#[test]
fn a_turn_that_only_took_an_agents_message_opens_to_it() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("wait for the parser"));
    chat.put(agent_message("the parser is in"));
    chat.add(It::Say("it is in"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &["k2"], &["k3"]);
    assert_eq!(chat.folded(), ["k1", "turn-line:1", "k3"]);
    assert!(line(&chat.feed(&FoldState::default()), 1).work);
    assert_eq!(chat.opened(&[1]), ["k1", "turn-line:1", "k2", "k3"]);
}

/// A turn that did nothing but answer has nothing to open: its line says
/// so, and stays folded even for a reader who asks.
#[test]
fn a_turn_with_nothing_folded_under_it_has_no_work_to_open() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("hello"));
    chat.add(It::Say("hi"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &[], &["k2"]);
    chat.open();
    chat.add(It::Prompt("read it"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Say("read"));
    chat.end(TurnOutcome::Completed, "", &["k3"], &[], &["k5"]);
    let folded = chat.feed(&FoldState::default());
    assert!(!line(&folded, 1).work);
    assert!(line(&folded, 2).work);
    let opened = chat.feed(&opening(&[1, 2]));
    assert!(!line(&opened, 1).open);
    assert!(line(&opened, 2).open && line(&opened, 2).work);
}

/// Where the provider measured the turn, its line says so rather than the
/// interval between the record's times, which runs long when the
/// provider's rows reach the interpreter late.
#[test]
fn the_line_reads_the_providers_measure_of_the_turn() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Say("went"));
    let measured = wire::TurnBody {
        detail: String::new(),
        duration_ms: Some(2_165),
    };
    chat.end_with(TurnOutcome::Completed, measured, &["k1"], &[], &["k2"]);
    let feed = chat.feed(&FoldState::default());
    assert_eq!(line(&feed, 1).duration_ms, Some(2_165));
}

#[test]
fn the_line_says_how_the_turn_ended() {
    for (outcome, ending) in [
        (TurnOutcome::Completed, TurnEnding::Completed),
        (TurnOutcome::Interrupted, TurnEnding::Stopped),
        (TurnOutcome::Stopped, TurnEnding::Stopped),
        (TurnOutcome::Failed, TurnEnding::Failed),
        (TurnOutcome::Exited, TurnEnding::Exited),
        (TurnOutcome::Unspecified, TurnEnding::Ended),
    ] {
        let mut chat = Chat::new();
        chat.open();
        chat.add(It::Prompt("go"));
        chat.add(It::Say("went"));
        chat.end(outcome, "", &["k1"], &[], &["k2"]);
        let feed = chat.feed(&FoldState::default());
        // Every finished turn folds, a stopped one too.
        assert_eq!(ids(&feed), ["k1", "turn-line:1", "k2"], "{outcome:?}");
        assert_eq!(line(&feed, 1).outcome, ending, "{outcome:?}");
        assert_eq!(
            row(&feed, "turn-line:1").attention,
            ending == TurnEnding::Failed
        );
    }
}

#[test]
fn a_failed_turns_words_sit_under_its_final_message() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Say("trying"));
    chat.end(
        TurnOutcome::Failed,
        "the model is overloaded",
        &["k1"],
        &[],
        &["k2"],
    );
    let feed = chat.feed(&FoldState::default());
    assert_eq!(ids(&feed), ["k1", "turn-line:1", "k2"]);
    assert_eq!(closings(&feed), [("k2", "the model is overloaded")]);
    assert!(row(&feed, "k2").closing.as_ref().unwrap().failed);
}

#[test]
fn a_turn_that_went_as_meant_closes_with_no_words() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Say("went"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &[], &["k2"]);
    assert!(closings(&chat.feed(&FoldState::default())).is_empty());
}

/// Also with the next message already under way, as when one was queued.
#[test]
fn an_answer_that_was_cut_off_says_it_was_stopped() {
    for outcome in [TurnOutcome::Interrupted, TurnOutcome::Stopped] {
        let mut chat = Chat::new();
        chat.open();
        chat.add(It::Prompt("go"));
        chat.add(It::Read("a.rs"));
        chat.add(It::Say("the first thing to"));
        chat.end(outcome, "", &["k1"], &[], &["k3"]);
        chat.open();
        chat.add(It::Prompt("and then"));
        for fold in [FoldState::default(), opening(&[1])] {
            let feed = chat.feed(&fold);
            assert_eq!(closings(&feed), [("k3", "Stopped")], "{outcome:?}");
            assert!(!row(&feed, "k3").closing.as_ref().unwrap().failed);
        }
    }
}

/// Its line says "Stopped after", which is all there is to say.
#[test]
fn a_stopped_turn_with_no_answer_says_so_on_its_line_only() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Read("a.rs"));
    chat.end(TurnOutcome::Interrupted, "", &["k1"], &[], &[]);
    assert!(closings(&chat.feed(&FoldState::default())).is_empty());
}

/// A failed turn that ran steps and never answered carries its words on
/// its line, folded or opened: never on its last step, which is what
/// follows the line once the turn is opened.
#[test]
fn a_turn_with_no_answer_closes_under_its_line_even_opened() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Run("cargo test", 101));
    chat.end(TurnOutcome::Failed, "Invalid API key", &["k1"], &[], &[]);
    let folded = chat.feed(&FoldState::default());
    assert_eq!(closings(&folded), [("turn-line:1", "Invalid API key")]);
    let opened = chat.feed(&opening(&[1]));
    assert_eq!(ids(&opened)[..2], ["k1", "turn-line:1"]);
    assert!(ids(&opened).len() > 2, "its steps draw: {:?}", ids(&opened));
    assert_eq!(closings(&opened), [("turn-line:1", "Invalid API key")]);

    // With an answer, opened, the answer carries them below the work.
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Say("the key was refused"));
    chat.end(
        TurnOutcome::Failed,
        "Invalid API key",
        &["k1"],
        &[],
        &["k3"],
    );
    let opened = chat.feed(&opening(&[1]));
    assert_eq!(ids(&opened).last().map(String::as_str), Some("k3"));
    assert_eq!(closings(&opened), [("k3", "Invalid API key")]);
}

#[test]
fn a_turn_with_no_answer_shows_the_line_and_the_reason_only() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Run("cargo test", 101));
    chat.exit = Some(wire::IncarnationEnd::provider_exited(Some(1), None));
    chat.end(TurnOutcome::Exited, "", &["k1"], &[], &[]);
    let feed = chat.feed(&FoldState::default());
    assert_eq!(ids(&feed), ["k1", "turn-line:1"]);
    assert_eq!(line(&feed, 1).outcome, TurnEnding::Exited);
    assert_eq!(
        closings(&feed),
        [("turn-line:1", "Claude exited: exit code 1")]
    );
    assert!(!row(&feed, "turn-line:1").closing.as_ref().unwrap().failed);
}

#[test]
fn rows_in_a_finished_turn_read_settled() {
    // A killed provider leaves its turn as it was: the daemon ends it
    // exited with a call still running, an ask open, thinking and a reply
    // still being written.
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    let mut thinking = item(0, &It::Think);
    thinking.body = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::Thinking(wire::Thinking {
            complete: false,
        })),
    }
    .encode_to_vec();
    chat.put(thinking);
    chat.add(It::Running("cargo test"));
    let mut ask = item(0, &It::Say(""));
    ask.body = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::Ask(wire::AskItem {
            ask: Some(wire::ask_item::Ask::Question(wire::QuestionAsk {
                questions: vec![wire::Question {
                    question: "Which crate?".into(),
                    ..Default::default()
                }],
            })),
            closed: None,
        })),
    }
    .encode_to_vec();
    chat.put(ask);
    let mut reply = item(0, &It::Say("I was saying"));
    reply.body = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::Message(wire::Text {
            complete: false,
        })),
    }
    .encode_to_vec();
    chat.put(reply);
    // Under way, each reads as it stands.
    let feed = chat.feed(&FoldState::default());
    assert!(matches!(
        row(&feed, "k2").kind,
        RowKind::Thinking { open: true, .. }
    ));
    assert_eq!(row(&feed, "k3").call_phase(), Some(CallPhase::Running));
    assert!(matches!(
        row(&feed, "k4").kind,
        RowKind::Ask(AskRow::Questions {
            resolution: Resolution::Open,
            ..
        })
    ));
    assert!(matches!(
        row(&feed, "k5").kind,
        RowKind::Prose {
            streaming: true,
            ..
        }
    ));

    chat.end(TurnOutcome::Exited, "", &["k1"], &[], &["k5"]);
    let feed = chat.feed(&opening(&[1]));
    // The daemon's end has no words of the exit's own.
    assert_eq!(closings(&feed), [("k5", "Claude exited")]);
    assert!(matches!(
        row(&feed, "k2").kind,
        RowKind::Thinking { open: false, .. }
    ));
    let call = row(&feed, "k3");
    assert_eq!(call.call_phase(), Some(CallPhase::Cancelled));
    assert!(!call.attention);
    assert!(matches!(
        row(&feed, "k4").kind,
        RowKind::Ask(AskRow::Questions {
            resolution: Resolution::Dismissed,
            ..
        })
    ));
    assert!(matches!(
        &row(&feed, "k5").kind,
        RowKind::Prose {
            streaming: false,
            ..
        }
    ));
    // Folded, the answer it got as far as reads finished too.
    let feed = chat.feed(&FoldState::default());
    assert!(matches!(
        row(&feed, "k5").kind,
        RowKind::Prose {
            streaming: false,
            ..
        }
    ));
}

#[test]
fn an_opened_turn_draws_its_work_as_runs_between_line_and_answer() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("look"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Read("b.rs"));
    chat.add(It::Say("found something"));
    chat.put(steer());
    chat.add(It::Run("cargo test", 101));
    chat.add(It::Read("c.rs"));
    chat.add(It::Say("done"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &["k5"], &["k8"]);
    assert_eq!(
        chat.opened(&[1]),
        ["k1", "turn-line:1", "k3", "k4", "k5", "k6", "k7", "k8"],
        "each run folds to its newest step, a failure nothing redid kept in view"
    );
    let feed = chat.feed(&opening(&[1]));
    assert!(line(&feed, 1).open);
    assert!(matches!(
        row(&feed, "k5").kind,
        RowKind::Prompt { steered: true, .. }
    ));
    assert!(matches!(
        row(&feed, "k3").placement,
        Placement::Folded { .. }
    ));
    assert_eq!(row(&feed, "k6").placement, Placement::Kept);
    assert!(matches!(
        row(&feed, "k7").placement,
        Placement::Folded { kept: false, .. }
    ));

    // A run opened inside it lists every step, under the line that folds
    // it again.
    let mut fold = opening(&[1]);
    fold.runs.insert("k3".into());
    let feed = chat.feed(&fold);
    assert_eq!(
        ids(&feed),
        [
            "k1",
            "turn-line:1",
            "k2",
            "k3",
            "k4",
            "k5",
            "k6",
            "k7",
            "k8"
        ]
    );
    let Placement::Under {
        counts, open: true, ..
    } = &row(&feed, "k2").placement
    else {
        panic!("{:?}", row(&feed, "k2").placement);
    };
    assert_eq!(counts.reads, 2);
    assert_eq!(row(&feed, "k3").placement, Placement::Own);
}

#[test]
fn a_turn_opened_by_a_notification_folds_under_its_task_row() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("run the tests in the background"));
    let mut launch = command("Run the tests", "", ToolState::Succeeded);
    let mut body = wire::ClaudeItem::decode(launch.body.as_slice()).unwrap();
    if let Some(wire::claude_item::Kind::Tool(tool)) = &mut body.kind {
        tool.background = true;
    }
    launch.body = body.encode_to_vec();
    chat.put(launch);
    chat.add(It::Say("they run in the background"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &[], &["k3"]);
    chat.open();
    chat.put(notification(
        "Run the tests",
        wire::TaskState::Completed,
        "Background command \"Run the tests\" completed (exit code 0)",
    ));
    chat.add(It::Say("the tests pass"));
    chat.end(TurnOutcome::Completed, "", &["k4"], &[], &["k5"]);
    assert_eq!(
        chat.folded(),
        ["k1", "turn-line:1", "k3", "k4", "turn-line:2", "k5"]
    );
    let feed = chat.feed(&opening(&[1]));
    // The call that started it reads as started, never as finished.
    assert!(matches!(
        row(&feed, "k2").kind,
        RowKind::Background { running: false, .. }
    ));
    let RowKind::Task {
        description,
        state,
        result,
        ..
    } = &row(&feed, "k4").kind
    else {
        panic!("{:?}", row(&feed, "k4").kind);
    };
    assert_eq!(
        (description.as_str(), *state),
        ("Run the tests", app_core::CallPhase::Succeeded)
    );
    assert!(result.contains("completed (exit code 0)"));
}

/// A Codex command's background run ended after its turn: its end is an
/// item of its own, which draws as the task's result as Claude's
/// notification does, and stands apart from the steps around it.
#[test]
fn a_codex_command_ending_in_the_background_reads_as_the_tasks_result() {
    let command = |state: ToolState, exit_code: Option<i32>, text: &str| {
        let work = wire::Work {
            state: state as i32,
            started_at_ms: Some(1_000),
            ended_at_ms: exit_code.map(|_| 10_000),
            of: Some(wire::work::Of::Command(wire::CommandWork {
                command: "cargo watch".into(),
                background: true,
                exit_code,
                ..wire::CommandWork::default()
            })),
            ..wire::Work::default()
        };
        Item {
            kind: wire::Kind::Codex as i32,
            text: text.into(),
            body: wire::CodexItem {
                kind: Some(wire::codex_item::Kind::Work(work)),
            }
            .encode_to_vec(),
            ..Item::default()
        }
    };
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("watch the build"));
    chat.put_as("cmd-1", command(ToolState::Running, None, ""));
    chat.add(It::Say("it runs in the background"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &[], &["k3"]);
    chat.add(It::Prompt("and now"));
    chat.put_as(
        "ended:cmd-1",
        command(
            ToolState::Failed,
            Some(2),
            "compiling\nerror: no such file\nfailed",
        ),
    );
    let feed = chat.feed(&FoldState::default());
    let ended = row(&feed, "ended:cmd-1");
    assert_eq!(
        ended.kind,
        RowKind::Task {
            description: "cargo watch".into(),
            state: app_core::CallPhase::Failed,
            result: "compiling\nerror: no such file\nfailed".into(),
            exit_code: Some(2),
        }
    );
    assert_eq!(
        (ended.run.as_ref(), &ended.placement),
        (None, &Placement::Own)
    );
    // Its launch still reads as started.
    let feed = chat.feed(&opening(&[1]));
    assert!(matches!(
        row(&feed, "cmd-1").kind,
        RowKind::Background { running: false, .. }
    ));
}

#[test]
fn a_background_subagent_reads_as_started() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("delegate"));
    let mut call = item(0, &It::Subagent("Count to three"));
    let mut body = wire::ClaudeItem::decode(call.body.as_slice()).unwrap();
    if let Some(wire::claude_item::Kind::Tool(tool)) = &mut body.kind {
        tool.background = true;
    }
    call.body = body.encode_to_vec();
    chat.put(call);
    let feed = chat.feed(&FoldState::default());
    assert!(matches!(
        row(&feed, "k2").kind,
        RowKind::Subagent {
            background: true,
            state: app_core::CallPhase::Succeeded,
            ..
        }
    ));
}

/// A call to an agent groups with the other calls of its own turn, by the
/// turn's id, not with those since the last prompt: a turn an agent's
/// message opened has no prompt, and its one call, alone in its turn, draws
/// although the turn before held a call to another agent and is folded.
#[test]
fn a_call_in_a_turn_an_agent_message_opened_draws_apart_from_the_last_turns() {
    let call = |child: &str| {
        let mut call = item(0, &It::Subagent("survey"));
        let mut body = wire::ClaudeItem::decode(call.body.as_slice()).unwrap();
        if let Some(wire::claude_item::Kind::Tool(tool)) = &mut body.kind {
            tool.child_agent_id = child.as_bytes().to_vec();
        }
        call.body = body.encode_to_vec();
        call
    };
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("survey the first half"));
    chat.put(call("sub-1"));
    chat.add(It::Say("asked"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &[], &["k3"]);
    chat.open();
    chat.put(agent_message("look at the second half too"));
    chat.put(call("sub-2"));
    let feed = chat.feed(&FoldState::default());
    let drawn = ids(&feed);
    assert!(
        drawn.contains(&"k5".to_owned()),
        "the second turn's call: {drawn:?}"
    );
    assert!(
        row(&feed, "k5").group.is_none(),
        "one call alone is no group"
    );
}

#[test]
fn the_running_turn_draws_its_newest_step_and_any_running() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("look"));
    chat.add(It::Running("cargo build"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Read("b.rs"));
    chat.add(It::Read("c.rs"));
    let feed = chat.feed(&FoldState::default());
    assert_eq!(ids(&feed), ["k1", "k2", "k5"]);
    // The line over what the rest did goes above the oldest step shown.
    let Placement::Under {
        counts,
        open: false,
        ..
    } = &row(&feed, "k2").placement
    else {
        panic!("{:?}", row(&feed, "k2").placement);
    };
    assert_eq!(counts.reads, 2);
    assert_eq!(row(&feed, "k5").placement, Placement::Own);
    // It folds when the agent speaks again.
    chat.add(It::Say("found it"));
    assert_eq!(chat.folded(), ["k1", "k5", "k6"]);
}

#[test]
fn loose_items_draw_between_turns() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Say("went"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &[], &["k2"]);
    let mut compaction = item(0, &It::Say(""));
    compaction.body = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::Compaction(wire::Compaction {
            idle: true,
            ..Default::default()
        })),
    }
    .encode_to_vec();
    chat.put(compaction);
    chat.open();
    chat.add(It::Prompt("again"));
    chat.add(It::Say("again"));
    chat.end(TurnOutcome::Completed, "", &["k4"], &[], &["k5"]);
    assert_eq!(
        chat.folded(),
        ["k1", "turn-line:1", "k2", "k3", "k4", "turn-line:2", "k5"]
    );
}

#[test]
fn a_described_command_reads_as_its_description() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("test"));
    let output: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    chat.put(command(
        "Run the store's tests",
        &output,
        ToolState::Succeeded,
    ));
    let feed = chat.feed(&FoldState::default());
    let RowKind::Command {
        command,
        description,
        output_lines,
        output_tail,
        ..
    } = &row(&feed, "k2").kind
    else {
        panic!("{:?}", row(&feed, "k2").kind);
    };
    assert_eq!(description, "Run the store's tests");
    assert_eq!(command, "cargo test -p store");
    // The row carries how much output there is and its tail, for the step
    // opened; none of it draws in the list.
    assert_eq!(*output_lines, 40);
    assert_eq!(output_tail.last().map(String::as_str), Some("line 40"));
}

#[test]
fn the_fleet_row_names_a_running_command_by_its_description() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("test"));
    chat.put(command("Run the store's tests", "", ToolState::Running));
    let line = app_core::session_line(&chat.state);
    assert_eq!(
        line.step.map(|step| (step.words, step.code)),
        Some(("Run the store's tests".to_owned(), false))
    );
}

#[test]
fn the_feed_never_holds_a_row_that_does_not_draw() {
    let mut chat = Chat::new();
    chat.add(It::Think);
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Think);
    chat.add(It::Read("a.rs"));
    chat.add(It::Read("b.rs"));
    chat.add(It::Say("went"));
    chat.end(TurnOutcome::Interrupted, "", &["k2"], &[], &["k6"]);
    chat.open();
    chat.add(It::Prompt("next"));
    for fold in [FoldState::default(), opening(&[1]), opening(&[1, 2])] {
        // `Chat::feed` checks every row it returns.
        chat.feed(&fold);
    }
    assert_eq!(
        chat.opened(&[1]),
        ["k1", "k2", "turn-line:1", "k3", "k5", "k6", "k7"],
        "no step a folded run hides"
    );
}

#[test]
fn opening_a_turn_is_one_splice() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("look"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Read("b.rs"));
    chat.add(It::Say("found it"));
    chat.end(TurnOutcome::Completed, "", &["k1"], &[], &["k4"]);
    chat.open();
    chat.add(It::Prompt("again"));
    let folded = chat.feed(&FoldState::default());
    let opened = chat.feed(&opening(&[1]));
    let changes = feed_changes(&folded, &opened);
    assert_eq!(
        changes.splices,
        [Splice {
            after: Some("turn-line:1".into()),
            removed: vec![],
            inserted: vec!["k3".into()],
        }]
    );
    assert_eq!(changes.changed, ["turn-line:1"], "the line reads open");
    let back = feed_changes(&opened, &folded);
    assert_eq!(back.splices[0].removed, ["k3"]);

    // The running turn ending folds it: its work goes from the middle.
    let before = chat.feed(&FoldState::default());
    chat.add(It::Read("c.rs"));
    chat.add(It::Say("again"));
    let live = chat.feed(&FoldState::default());
    chat.end(TurnOutcome::Completed, "", &["k5"], &[], &["k7"]);
    let ended = chat.feed(&FoldState::default());
    assert_eq!(ids(&before), ["k1", "turn-line:1", "k4", "k5"]);
    assert_eq!(ids(&live), ["k1", "turn-line:1", "k4", "k5", "k6", "k7"]);
    let changes = feed_changes(&live, &ended);
    assert_eq!(
        changes.splices,
        [Splice {
            after: Some("k5".into()),
            removed: vec!["k6".into()],
            inserted: vec!["turn-line:2".into()],
        }]
    );
}

/// An item of the running turn's as an opening carries it.
fn at(order: u64, turn: u64, it: It) -> Item {
    Item {
        key: format!("k{order}"),
        order,
        turn,
        revision: order,
        ..item(order, &it)
    }
}

/// A chat opened mid-way through a running turn: turn 1 finished (orders
/// 1–3), then turn 2, opened by its prompt at 4, steered at 100 by `steer` or not,
/// and 300 items long, of which the opening carries its newest 24.
fn opened_mid_turn(steer: Option<Item>) -> Chat {
    opened_mid_turn_on(steer, || It::Say("more"))
}

/// The same, its newest 24 items each `newest`.
fn opened_mid_turn_on(steer: Option<Item>, newest: impl Fn() -> It) -> Chat {
    let mut chat = Chat::new();
    chat.send(
        wire::Turn {
            id: 1,
            revision: 3,
            first_order: 1,
            last_order: 3,
            started_at_ms: 1_000,
            ended_at_ms: Some(3_000),
            outcome: TurnOutcome::Completed as i32,
            opened_by: vec!["k1".into()],
            answer: vec!["k3".into()],
            ..wire::Turn::default()
        },
        vec![at(1, 1, It::Prompt("first")), at(3, 1, It::Say("done"))],
    );
    let mut shown = vec![at(4, 2, It::Prompt("go on"))];
    let mut steers = Vec::new();
    if let Some(mut steer) = steer {
        (steer.key, steer.order, steer.turn, steer.revision) = ("k100".into(), 100, 2, 100);
        shown.push(steer);
        steers.push("k100".to_owned());
    }
    chat.send(
        wire::Turn {
            id: 2,
            revision: 400,
            first_order: 4,
            last_order: 300,
            started_at_ms: 4_000,
            opened_by: vec!["k4".into()],
            steers,
            ..wire::Turn::default()
        },
        shown,
    );
    for order in 277..=300 {
        chat.state
            .update(event(session_event::Of::Item(at(order, 2, newest()))));
    }
    chat
}

fn earlier(feed: &Feed, turn: u64) -> (bool, bool, bool, bool) {
    match &row(feed, &earlier_work_id(turn)).kind {
        RowKind::EarlierWork {
            open,
            loading,
            unreachable,
            failed,
            ..
        } => (*open, *loading, *unreachable, *failed),
        other => panic!("not the earlier work: {other:?}"),
    }
}

fn keys(orders: std::ops::RangeInclusive<u64>) -> Vec<String> {
    orders.map(|order| format!("k{order}")).collect()
}

/// A chat that opens on a running turn draws its prompt, one row for the
/// work it does not hold, and its newest items; a steer from that work
/// draws above the row as a plain bubble.
#[test]
fn a_chat_opened_mid_turn_draws_its_prompt_earlier_work_and_newest_items() {
    let chat = opened_mid_turn(None);
    let folded = chat.feed(&FoldState::default());
    let mut expected = vec!["k1", "turn-line:1", "k3", "k4", "earlier-work:2"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    expected.extend(keys(277..=300));
    assert_eq!(ids(&folded), expected);
    assert_eq!(earlier(&folded, 2), (false, false, false, false));

    let chat = opened_mid_turn(Some(steer()));
    let folded = chat.feed(&FoldState::default());
    assert_eq!(
        ids(&folded)[3..6],
        ["k4", "k100", "earlier-work:2"],
        "the steer sits with the prompt"
    );
    assert!(matches!(
        row(&folded, "k100").kind,
        RowKind::Prompt { steered: false, .. }
    ));

    let chat = opened_mid_turn(Some(agent_message("the parser is in")));
    assert_eq!(
        chat.folded(),
        expected,
        "another agent's message is among the earlier work"
    );
}

/// Expanding the earlier work leaves every row on screen where it is: the
/// row reads open and loading, and each page's rows go in under it, above
/// the newest items. Closed again, the chat is as it opened.
#[test]
fn expanding_earlier_work_inserts_between_the_prompt_and_the_newest_items() {
    let mut chat = opened_mid_turn(None);
    let folded = chat.feed(&FoldState::default());
    let open = opening(&[2]);
    let opened = chat.feed(&open);
    let changes = feed_changes(&folded, &opened);
    assert!(changes.splices.is_empty(), "{:?}", changes.splices);
    assert_eq!(changes.changed, ["earlier-work:2"]);
    assert_eq!(earlier(&opened, 2), (true, true, false, false));

    let epoch = chat.state.epoch();
    let page = |orders: std::ops::RangeInclusive<u64>| Msg::TurnItems {
        turn: 2,
        items: orders
            .map(|order| at(order, 2, It::Say("earlier")))
            .collect(),
        done: false,
        epoch,
    };
    chat.state.update(page(5..=150));
    let first = chat.feed(&open);
    let changes = feed_changes(&opened, &first);
    assert_eq!(
        changes.splices,
        [Splice {
            after: Some("earlier-work:2".into()),
            removed: vec![],
            inserted: keys(5..=150),
        }]
    );
    assert!(changes.changed.is_empty(), "{:?}", changes.changed);

    chat.state.update(page(151..=276));
    let whole = chat.feed(&open);
    let changes = feed_changes(&first, &whole);
    assert_eq!(
        changes.splices,
        [Splice {
            after: Some("k150".into()),
            removed: vec![],
            inserted: keys(151..=276),
        }]
    );
    assert_eq!(changes.changed, ["earlier-work:2"], "it stops loading");
    assert_eq!(earlier(&whole, 2), (true, false, false, false));
    assert_eq!(chat.state.transcript().check(), Ok(()));

    // New items keep arriving at the bottom.
    chat.state
        .update(event(session_event::Of::Item(at(301, 2, It::Say("newer")))));
    assert_eq!(ids(&chat.feed(&open)).last().unwrap(), "k301");

    // Closed, its earlier work goes back into the gap: the chat reads as
    // an opening on it would.
    chat.state.update(Msg::TurnClosed { turn: 2 });
    let closed = chat.feed(&FoldState::default());
    let mut expected = vec!["k1", "turn-line:1", "k3", "k4", "earlier-work:2"]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
    expected.extend(keys(278..=301));
    assert_eq!(ids(&closed), expected);
    assert_eq!(chat.state.transcript().check(), Ok(()));
}

/// A run the earlier work cuts can't count its steps, so it says it is cut
/// and every client words it without numbers; once that work is read in,
/// the run is whole and counts again. A run that begins after the agent
/// spoke is not cut.
#[test]
fn a_run_the_earlier_work_cuts_is_not_counted() {
    // The newest items start with a run of reads that the gap cuts.
    let mut chat = opened_mid_turn_on(None, || It::Read("c.rs"));
    for (order, it) in [
        (301, It::Read("a.rs")),
        (302, It::Think),
        (303, It::Read("b.rs")),
        (304, It::Say("now the build")),
        (305, It::Run("make", 0)),
        (306, It::Say("done")),
    ] {
        chat.state
            .update(event(session_event::Of::Item(at(order, 2, it))));
    }
    let gap_below = |feed: &Feed, key: &str| row(feed, key).run.as_ref().unwrap().gap_below;
    let folded = chat.feed(&FoldState::default());
    assert!(gap_below(&folded, "k303"), "{:?}", row(&folded, "k303").run);
    assert!(!gap_below(&folded, "k305"));

    let epoch = chat.state.epoch();
    chat.state.update(Msg::TurnItems {
        turn: 2,
        items: (5..=276)
            .map(|order| at(order, 2, It::Say("earlier")))
            .collect(),
        done: true,
        epoch,
    });
    assert_eq!(chat.state.transcript().running_gap(), None);
    let whole = chat.feed(&opening(&[2]));
    assert!(!gap_below(&whole, "k303"));
}

/// A thought is timed from the item before it, so the first one under the
/// earlier work has no time while that item is not held, rather than the time
/// since the turn's prompt; it has one once that work is read in.
#[test]
fn a_thought_under_the_earlier_work_is_not_timed_from_the_prompt() {
    let mut chat = opened_mid_turn_on(None, || It::Think);
    let took = |feed: &Feed, key: &str| match row(feed, key).kind {
        RowKind::Thinking { duration_ms, .. } => duration_ms,
        ref other => panic!("not a thought: {other:?}"),
    };
    let folded = chat.feed(&FoldState::default());
    assert_eq!(took(&folded, "k277"), None);
    assert_eq!(took(&folded, "k278"), Some(1_000));

    let epoch = chat.state.epoch();
    chat.state.update(Msg::TurnItems {
        turn: 2,
        items: (5..=276)
            .map(|order| at(order, 2, It::Say("earlier")))
            .collect(),
        done: true,
        epoch,
    });
    let whole = chat.feed(&opening(&[2]));
    assert_eq!(took(&whole, "k277"), Some(1_000));
    let changes = feed_changes(&folded, &whole);
    assert!(changes.changed.contains(&"k277".to_owned()), "{changes:?}");
}

/// A failed sign-in fails the turn it cut short with the provider's words:
/// the turn's closing words keep them, as the chat's history, and the notice says
/// only what to do. Words no turn said stay on the notice.
#[test]
fn a_failed_sign_in_says_its_words_once() {
    let words = "Invalid API key · Please run /login";
    let mut chat = Chat::with_snapshot(wire::Snapshot {
        sign_in: Some(wire::SignIn {
            state: wire::SignInState::Failed as i32,
            account: "me@example.com".into(),
            message: words.into(),
        }),
        ..wire::Snapshot::default()
    });
    assert_eq!(app_core::sign_in(&chat.state).unwrap().message, words);
    chat.open();
    let prompt = chat.add(It::Prompt("publish"));
    chat.end(TurnOutcome::Failed, words, &[&prompt], &[], &[]);
    assert_eq!(
        closings(&chat.feed(&FoldState::default())),
        [("turn-line:1", words)]
    );
    let notice = app_core::sign_in(&chat.state).unwrap();
    assert_eq!(notice.message, "");
    assert_eq!(notice.account, "me@example.com");
}

/// When the running turn ends it folds as any turn: its prompt, its line
/// and its answer, the earlier-work row gone; one the reader opened stays
/// open.
#[test]
fn the_running_turn_ending_folds_it() {
    let mut chat = opened_mid_turn(Some(steer()));
    let end = wire::Turn {
        id: 2,
        revision: 401,
        first_order: 4,
        last_order: 300,
        started_at_ms: 4_000,
        ended_at_ms: Some(300_000),
        outcome: TurnOutcome::Completed as i32,
        opened_by: vec!["k4".into()],
        steers: vec!["k100".into()],
        answer: vec!["k300".into()],
        ..wire::Turn::default()
    };
    let shown = ["k4", "k100", "k300"]
        .iter()
        .map(|key| chat.state.transcript().get(key).unwrap().item.clone())
        .collect();
    chat.send(end, shown);
    assert_eq!(
        chat.folded(),
        [
            "k1",
            "turn-line:1",
            "k3",
            "k4",
            "k100",
            "turn-line:2",
            "k300"
        ]
    );
    let opened = chat.opened(&[2]);
    assert_eq!(opened[3..5], ["k4", "turn-line:2"]);
    assert!(line(&chat.feed(&opening(&[2])), 2).loading);
    assert_eq!(chat.state.transcript().check(), Ok(()));
}

/// The running turn ending folds it for a reader following the newest
/// row; one reading history keeps it open, so what they read stays, and
/// folds it from its line as any turn they opened.
#[test]
fn the_running_turn_ending_in_history_stays_open() {
    let mut chat = Chat::new();
    let mut fold = FoldState::default();
    for (turn, following) in [(1, true), (2, false)] {
        chat.state.update(Msg::Following(true));
        chat.open();
        let prompt = chat.add(It::Prompt("go"));
        chat.add(It::Read("a.rs"));
        let answer = chat.add(It::Say("went"));
        assert_eq!(settle_fold(&chat.state, &mut fold), Vec::<u64>::new());
        assert_eq!(fold.running, Some(turn));
        chat.state.update(Msg::Following(following));
        chat.end(TurnOutcome::Completed, "", &[&prompt], &[], &[&answer]);
        assert_eq!(
            settle_fold(&chat.state, &mut fold),
            Vec::<u64>::new(),
            "the window holds the ended turn whole"
        );
        assert_eq!(fold.running, None);
        assert_eq!(fold.turns.contains(&turn), !following, "turn {turn}");
        let feed = chat.feed(&fold);
        assert_eq!(line(&feed, turn).open, !following, "turn {turn}");
    }
    assert!(ids(&chat.feed(&fold)).contains(&"k5".to_owned()));
    assert_eq!(
        app_core::toggle_turn(&chat.state, 2, &mut fold.turns),
        app_core::TurnToggle::Closed
    );
    // Settling again does not open it a second time.
    settle_fold(&chat.state, &mut fold);
    assert!(fold.turns.is_empty());
}

/// A turn the reader opened stays open when the window trims it away, and
/// when a page brings it back without its work, settling the fold names it
/// for a read; once the work lands it draws open, and a turn whose read
/// failed is not named again.
#[test]
fn an_opened_turn_stays_open_out_of_the_window_and_is_read_when_it_returns() {
    let mut chat = Chat::new();
    let mut fold = FoldState::default();
    for _ in 0..4 {
        chat.open();
        let prompt = chat.add(It::Prompt("go"));
        chat.add(It::Read("a.rs"));
        chat.add(It::Say("looking"));
        let answer = chat.add(It::Say("went"));
        chat.end(TurnOutcome::Completed, "", &[&prompt], &[], &[&answer]);
    }
    assert_eq!(
        app_core::toggle_turn(&chat.state, 1, &mut fold.turns),
        app_core::TurnToggle::Opened
    );
    assert_eq!(settle_fold(&chat.state, &mut fold), Vec::<u64>::new());
    assert!(line(&chat.feed(&fold), 1).open);
    let transcript = chat.state.transcript();
    let record = transcript.turn(1).unwrap().record.clone();
    let work: Vec<Item> = transcript
        .iter()
        .filter(|held| held.item.turn == 1)
        .map(|held| held.item.clone())
        .collect();

    // The window narrows while the reader follows: the opened turn leaves.
    chat.state.update(Msg::Window(2));
    assert!(chat.state.transcript().turn(1).is_none());
    assert_eq!(settle_fold(&chat.state, &mut fold), Vec::<u64>::new());
    assert!(fold.turns.contains(&1), "out of the window, still open");

    // In history, a page brings it back as an outline does: its record
    // and what it draws folded.
    chat.state.update(Msg::Following(false));
    let epoch = chat.state.epoch();
    let shown = work
        .iter()
        .filter(|item| record.opened_by.contains(&item.key) || record.answer.contains(&item.key))
        .cloned()
        .collect();
    chat.state.update(Msg::Entries {
        entries: vec![wire::Entry {
            of: Some(wire::entry::Of::Turn(wire::TurnEntry {
                turn: Some(record),
                shown,
            })),
        }],
        exhausted: true,
        epoch,
    });
    assert_eq!(settle_fold(&chat.state, &mut fold), vec![1]);
    assert!(line(&chat.feed(&fold), 1).loading);

    // A read that failed waits for the reader to open the turn again.
    chat.state.update(Msg::TurnUnread {
        turn: 1,
        epoch,
        why: Unread::Failed,
    });
    assert_eq!(settle_fold(&chat.state, &mut fold), Vec::<u64>::new());
    chat.state.update(Msg::TurnClosed { turn: 1 });
    assert_eq!(settle_fold(&chat.state, &mut fold), vec![1]);

    chat.state.update(Msg::TurnItems {
        turn: 1,
        items: work,
        done: true,
        epoch,
    });
    assert_eq!(settle_fold(&chat.state, &mut fold), Vec::<u64>::new());
    let feed = chat.feed(&fold);
    assert!(line(&feed, 1).open && !line(&feed, 1).loading);
    assert_eq!(ids(&feed)[..5], ["k1", "turn-line:1", "k2", "k3", "k4"]);
}

/// Open runs and groups are held again by their newest member as the fold
/// settles, so a run that grows stays open.
#[test]
fn settling_the_fold_keeps_a_growing_run_open() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Read("b.rs"));
    let mut fold = FoldState::default();
    app_core::toggle_run(&chat.state, &"k2".to_owned(), &mut fold.runs);
    chat.add(It::Read("c.rs"));
    settle_fold(&chat.state, &mut fold);
    assert_eq!(fold.runs, ["k4".to_owned()].into());
}

#[test]
fn an_unreachable_turn_stays_folded_and_says_so() {
    let mut chat = Chat::new();
    // An outline opening: the turn's record and what it draws, no work.
    chat.state
        .update(event(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(wire::Turn {
                id: 1,
                revision: 2,
                first_order: 1,
                last_order: 5,
                started_at_ms: 1_000,
                ended_at_ms: Some(9_000),
                outcome: TurnOutcome::Completed as i32,
                opened_by: vec!["k1".into()],
                answer: vec!["k4".into()],
                ..wire::Turn::default()
            }),
            shown: vec![
                Item {
                    key: "k1".into(),
                    order: 1,
                    turn: 1,
                    ..item(1, &It::Prompt("go"))
                },
                Item {
                    key: "k4".into(),
                    order: 4,
                    turn: 1,
                    ..item(4, &It::Say("went"))
                },
            ],
        })));
    let feed = chat.feed(&opening(&[1]));
    assert_eq!(ids(&feed), ["k1", "turn-line:1", "k4"]);
    assert!(line(&feed, 1).loading, "opened, its work not held yet");
    let epoch = chat.state.epoch();
    chat.state.update(Msg::TurnUnread {
        turn: 1,
        epoch,
        why: Unread::Unreachable,
    });
    let feed = chat.feed(&opening(&[1]));
    let unreachable = line(&feed, 1);
    assert!(unreachable.unreachable && !unreachable.open && !unreachable.loading);
    assert!(!unreachable.failed);

    // Any other failure (the owner no longer keeps the turn) stops its
    // loading as well, the line saying it could not be loaded.
    chat.state.update(Msg::TurnClosed { turn: 1 });
    assert!(line(&chat.feed(&opening(&[1])), 1).loading);
    chat.state.update(Msg::TurnUnread {
        turn: 1,
        epoch,
        why: Unread::Failed,
    });
    let failed = line(&chat.feed(&opening(&[1])), 1);
    assert!(failed.failed && !failed.open && !failed.loading && !failed.unreachable);

    // Its line draws folded, so the reader's next toggle reads it again
    // rather than closing what already looks closed.
    let mut open = opening(&[1]).turns;
    assert_eq!(
        app_core::toggle_turn(&chat.state, 1, &mut open),
        app_core::TurnToggle::Retried
    );
    assert!(open.contains(&1));
    chat.state.update(Msg::TurnClosed { turn: 1 });
    assert_eq!(
        app_core::toggle_turn(&chat.state, 1, &mut open),
        app_core::TurnToggle::Closed,
        "with no failure to retry, the open turn folds"
    );
    assert_eq!(
        app_core::toggle_turn(&chat.state, 1, &mut open),
        app_core::TurnToggle::Opened
    );
}

#[test]
fn the_fleet_row_holds_the_newest_step_until_the_agent_speaks() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("start them"));
    chat.add(It::Say("Starting the jobs."));
    assert_eq!(app_core::session_line(&chat.state).step, None);
    // A finished step stays on the line while the agent thinks after it.
    chat.add(It::Run("sleep 1", 0));
    chat.add(It::Think);
    assert_eq!(
        app_core::session_line(&chat.state)
            .step
            .map(|step| (step.words, step.code)),
        Some(("sleep 1".to_owned(), true))
    );
    // Its subagents are not its steps.
    chat.add(It::Subagent("Review the store"));
    assert_eq!(
        app_core::session_line(&chat.state)
            .step
            .map(|step| step.words),
        Some("sleep 1".to_owned())
    );
    chat.add(It::Say("Both are running."));
    assert_eq!(app_core::session_line(&chat.state).step, None);
}

/// Folded turns' rows are reused from one build of the feed to the next
/// only while what they were built from holds: a turn that opens, a read of
/// its work that fails, a revision of an item it draws and a new turn each
/// read as a feed built afresh (`Chat::feed` checks every build).
#[test]
fn a_feed_reusing_folded_turns_reads_as_one_built_afresh() {
    let mut chat = Chat::new();
    chat.add(It::Started);
    for turn in 1..=3u64 {
        chat.open();
        let prompt = chat.add(It::Prompt("go"));
        chat.add(It::Read("a.rs"));
        chat.add(It::Run("cargo test", if turn == 2 { 1 } else { 0 }));
        let answer = chat.add(It::Say("done"));
        chat.end(TurnOutcome::Completed, "", &[&prompt], &[], &[&answer]);
        chat.folded();
    }
    chat.open();
    chat.add(It::Prompt("stream"));
    for _ in 0..5 {
        chat.add(It::Read("b.rs"));
        chat.folded();
        chat.opened(&[2]);
        chat.folded();
    }
    // A read of turn 2's work that failed says so on its line.
    let epoch = chat.state.epoch();
    chat.state.update(Msg::TurnUnread {
        turn: 2,
        epoch,
        why: Unread::Failed,
    });
    chat.folded();
    // An item a folded turn draws, revised.
    let mut answer = chat.state.transcript().get("k5").unwrap().item.clone();
    answer.revision = chat.rev();
    answer.text = "done, again".into();
    chat.state.update(event(session_event::Of::Item(answer)));
    assert!(chat.feed(&FoldState::default()).rows.iter().any(|row| matches!(
        &row.kind,
        RowKind::Prose { text, .. } if text.iter().any(|part| part.source() == Some("done, again"))
    )));
}

/// A client tells which rows changed by which are not the ones it has, so
/// only the row that moved is another, the running turn's steps among the
/// rest.
#[test]
fn a_reply_takes_no_row_until_it_has_words() {
    let mut chat = Chat::new();
    chat.open();
    chat.add(It::Prompt("go"));
    let mut reply = item(0, &It::Say(""));
    reply.body = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::Message(wire::Text {
            complete: false,
        })),
    }
    .encode_to_vec();
    let said = chat.put(reply);
    for (text, rows) in [("", 1), ("\n", 1), ("\nIt", 2)] {
        let mut item = chat.state.transcript().get(&said).unwrap().item.clone();
        item.revision = chat.rev();
        item.text = text.into();
        chat.state.update(event(session_event::Of::Item(item)));
        assert_eq!(chat.folded().len(), rows, "a reply reading {text:?}");
    }
}

#[test]
fn a_row_that_reads_as_it_did_is_the_same_row() {
    let mut chat = Chat::new();
    chat.open();
    let prompt = chat.add(It::Prompt("go"));
    let answer = chat.add(It::Say("done"));
    chat.end(TurnOutcome::Completed, "", &[&prompt], &[], &[&answer]);
    chat.open();
    chat.add(It::Prompt("again"));
    chat.add(It::Read("a.rs"));
    chat.add(It::Run("cargo test", 0));
    chat.add(It::Say("it passes"));
    chat.add(It::Read("b.rs"));
    let last = chat.add(It::Say("and"));

    let fold = FoldState::default();
    let mut cache = FeedCache::default();
    let was = feed_rows(&chat.state, &fold, &mut cache);
    let mut item = chat.state.transcript().get(&last).unwrap().item.clone();
    item.revision = chat.rev();
    item.text = "and more".into();
    chat.state.update(event(session_event::Of::Item(item)));
    let now = feed_rows(&chat.state, &fold, &mut cache);

    assert_eq!(was.len(), now.len());
    let others = was
        .iter()
        .zip(&now)
        .filter(|(was, now)| !Arc::ptr_eq(was, now));
    let others: Vec<&str> = others.map(|(_, now)| now.id.as_str()).collect();
    assert_eq!(others, [last.as_str()]);
}

/// What was built from the turns above a running one is good for as long as
/// that turn only works, however long the chat.
#[test]
fn a_reply_leaves_what_is_above_its_turn_where_it_was() {
    let mut chat = Chat::new();
    chat.open();
    let prompt = chat.add(It::Prompt("go"));
    let answer = chat.add(It::Say("done"));
    chat.end(TurnOutcome::Completed, "", &[&prompt], &[], &[&answer]);
    chat.open();
    let again = chat.add(It::Prompt("again"));
    let first = chat.state.settled();

    chat.add(It::Run("cargo test", 0));
    let said = chat.add(It::Say("it"));
    let mut item = chat.state.transcript().get(&said).unwrap().item.clone();
    item.revision = chat.rev();
    item.text = "it passes".into();
    chat.state.update(event(session_event::Of::Item(item)));
    assert_eq!(chat.state.settled(), first);

    chat.end(TurnOutcome::Completed, "", &[&again], &[], &[&said]);
    assert_ne!(chat.state.settled(), first);
}

/// A Reset replaces the transcript with the origin's rewritten history,
/// which may reuse a turn's id, its record's revision and its items' keys
/// and revisions for different words: the feed draws the new words.
#[test]
fn a_reset_reusing_a_turns_revisions_draws_the_new_words() {
    let mut chat = Chat::new();
    chat.open();
    let prompt = chat.add(It::Prompt("go"));
    let answer = chat.add(It::Say("the old answer"));
    chat.end(TurnOutcome::Completed, "", &[&prompt], &[], &[&answer]);
    chat.folded();
    let record = chat.state.transcript().turn(1).unwrap().record.clone();
    let shown: Vec<Item> = [&prompt, &answer]
        .into_iter()
        .map(|key| {
            let mut item = chat.state.transcript().get(key).unwrap().item.clone();
            item.text = item.text.replace("old", "new");
            item
        })
        .collect();
    chat.state
        .update(event(session_event::Of::Reset(wire::Reset {
            generation: 2,
        })));
    chat.send(record, shown);
    chat.state
        .update(event(session_event::Of::CaughtUp(wire::CaughtUp {
            revision: 0,
        })));
    let says =
        |feed: &Feed, words: &str| {
            feed.rows.iter().any(|row| matches!(
            &row.kind,
            RowKind::Prose { text, .. } if text.iter().any(|part| part.source() == Some(words))
        ))
        };
    let feed = chat.feed(&FoldState::default());
    assert!(says(&feed, "the new answer"), "{:?}", feed.rows);
    assert!(!says(&feed, "the old answer"));
}

/// A step holding a file it presented, named `name`.
fn presenting(name: &str) -> Item {
    let mut step = item(0, &It::Run("make", 0));
    step.attachments = vec![picture(name)];
    step
}

fn picture(name: &str) -> wire::Attachment {
    wire::Attachment {
        of: Some(wire::attachment::Of::Image(wire::BlobRef {
            hash: name.as_bytes().to_vec(),
            name: name.to_owned(),
            ..Default::default()
        })),
        ..Default::default()
    }
}

fn drawn_files(feed: &Feed, id: &str) -> Vec<String> {
    match &row(feed, id).kind {
        RowKind::Prose { text, .. } => text
            .iter()
            .filter_map(|part| match part {
                ProsePart::Attachment(AttachmentView::Image(file)) => Some(file.name.clone()),
                _ => None,
            })
            .collect(),
        other => panic!("not words: {other:?}"),
    }
}

#[test]
fn what_a_folded_turn_presented_stays_in_view_above_its_answer() {
    let mut chat = Chat::new();
    chat.open();
    let asked = chat.add(It::Prompt("draw it"));
    let first = chat.put(presenting("one.png"));
    let second = chat.put(presenting("two.png"));
    let answer = chat.add(It::Say("There."));
    chat.presented = vec![first.clone(), second.clone()];
    chat.end(TurnOutcome::Completed, "", &[&asked], &[], &[&answer]);

    let under = [presented_id(&first), presented_id(&second)];
    let [one, two] = under.clone();
    assert_eq!(
        chat.folded(),
        [
            asked.clone(),
            turn_line_id(1),
            one.clone(),
            two,
            answer.clone()
        ]
    );
    assert_eq!(
        drawn_files(&chat.feed(&FoldState::default()), &one),
        ["one.png"]
    );
    // Its steps draw no file of their own, so opened it stays under the line.
    let opened = chat.opened(&[1]);
    assert_eq!(
        opened[1..4],
        [turn_line_id(1), under[0].clone(), under[1].clone()]
    );
}

#[test]
fn a_presented_file_the_answer_names_draws_in_the_answer_alone() {
    let mut chat = Chat::new();
    chat.open();
    let asked = chat.add(It::Prompt("draw it"));
    let made = chat.put(presenting("one.png"));
    let mut reply = item(0, &It::Say("\u{FFFC}"));
    reply.attachments = vec![picture("one.png")];
    let answer = chat.put(reply);
    chat.presented = vec![made];
    chat.end(TurnOutcome::Completed, "", &[&asked], &[], &[&answer]);

    assert_eq!(chat.folded(), [asked, turn_line_id(1), answer]);
}
