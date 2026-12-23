//! What each kind of row says, as it is read and as a screen reader hears it.

use app_core::{
    AgentKey, AnswerView, AskRow, CallPhase, ChildAction, Decision, DecisionView, ExploreVerb,
    FileChangeView, FileRow, NoticeReason, NoticeSeverity, PlanVerdict, QuestionView, Resolution,
    SubagentGroup, TurnClosing, TurnEnding, TurnLine,
};
use gui::turns::{App, Turns};
use gui::window::{Around, Bounce, Content, Phone, ScrollBars, Time, Window};
use ui_format::Markdown;
use wire::{ByteKey, EnvelopeKind, ReviewStatus, SendState};

use super::*;

struct Made(Shown);

impl App for Made {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, _: Do) -> Vec<()> {
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        row_of(&self.0)
    }

    fn carry_out(&mut self, _: (), _: &dyn Window) {}
}

fn shown(kind: RowKind) -> Shown {
    let agent = AgentKey {
        host: vec![1; 16],
        agent: vec![2; 16],
    };
    let chat = ChatId {
        profile: vec![3; 16],
        agent,
    };
    let row = Row {
        id: "row".to_owned(),
        order: 1,
        at_ms: 0,
        kind,
        run: None,
        placement: Placement::Own,
        decision: None,
        attention: false,
        opens: None,
        reads: None,
        group: None,
        closing: None,
    };
    Shown {
        row: Shared::new(row),
        open: false,
        live: None,
        goes_on: false,
        opened: None,
        go: Offer::Hidden,
        group: None,
        of: Of {
            chat,
            here: Default::default(),
        },
        preview: None,
        device: "Studio".to_owned(),
        lit: 0,
    }
}

fn with(kind: RowKind, change: impl FnOnce(&mut Row)) -> Shown {
    let mut shown = shown(kind);
    let mut row = Row::clone(&shown.row);
    change(&mut row);
    shown.row = Shared::new(row);
    shown
}

fn opened(kind: RowKind) -> Shown {
    Shown {
        open: true,
        ..shown(kind)
    }
}

/// Its words from the top down, with "›" after what a press opens.
fn says(shown: Shown) -> String {
    let turns = Turns::new(Made(shown), theme());
    let around = Around {
        width: 700,
        height: 800,
        scale: 1.0,
        buttons: [0.0; 2],
        dark: false,
        more_contrast: false,
        reduced_motion: false,
        scroll_bars: ScrollBars::Overlay,
        bounce: Bounce::Long,
        active: true,
        command: true,
        phone: Phone::NONE,
    };
    turns.around(around, Time::ZERO);
    let words = turns.look(|_, ui| ui.in_words());
    let said = words.lines().filter_map(|line| {
        let (role, rest) = line.trim_start().split_once(" \"")?;
        let (name, _) = rest.rsplit_once("\" [")?;
        let opens = matches!(role, "Button" | "DisclosureTriangle");
        Some(format!("{name}{}", if opens { " ›" } else { "" }))
    });
    said.collect::<Vec<_>>().join(" | ")
}

fn text(source: &str) -> ProsePart {
    ProsePart::Text(Markdown::parse(source, false))
}

fn command(state: CallPhase, description: &str, exit_code: Option<i32>) -> RowKind {
    RowKind::Command {
        command: "cargo test".to_owned(),
        description: description.to_owned(),
        state,
        exit_code,
        output_trimmed: false,
        output_tail: vec!["one".to_owned(), "two".to_owned()],
        output_lines: 1206,
        duration_ms: Some(1500),
    }
}

#[test]
fn a_command_says_what_it_was_for_how_it_ended_and_its_last_lines() {
    use CallPhase::*;
    let of = |state, exit| says(shown(command(state, "", exit)));
    assert_eq!(of(Succeeded, Some(0)), "Ran cargo test 2s ›");
    assert_eq!(of(Failed, Some(101)), "Ran cargo test exit 101 · 2s ›");
    assert_eq!(of(Failed, None), "Ran cargo test failed · 2s ›");
    let described = shown(command(Succeeded, "Run the tests", Some(0)));
    assert_eq!(says(described), "Run the tests 2s › | $ cargo test");
    let open = opened(command(Succeeded, "", Some(0)));
    let lines = "Ran cargo test 2s › | … 1,204 earlier lines | one\\ntwo";
    assert_eq!(says(open), lines);

    let live = Shown {
        live: Some(Some("12s".to_owned())),
        ..shown(command(Running, "", None))
    };
    assert_eq!(says(live), "Running cargo test 12s ›");

    let refused = with(command(Denied, "", None), |row| {
        row.decision = Some(Decision {
            outcome: DecisionView::Denied,
            granted: None,
            note: Some("Not now\nnor later".to_owned()),
        });
    });
    assert_eq!(says(refused), "Denied cargo test 2s › | “Not now”");
}

#[test]
fn a_file_step_says_what_became_of_each_file() {
    let file = |path: &str, change, added, removed| FileRow {
        path: path.to_owned(),
        change,
        added,
        removed,
        line: None,
    };
    let moved = FileChangeView::Moved {
        to: "d.rs".to_owned(),
    };
    let files = vec![
        file("a.rs", FileChangeView::Edited, 3, 1),
        file("b.rs", FileChangeView::Created { lines: 9 }, 9, 0),
        file("c.rs", moved, 0, 0),
        file("e.rs", FileChangeView::Deleted, 0, 4),
    ];
    let change = |files, state| shown(RowKind::FileChange { files, state });
    assert_eq!(
        says(change(files, CallPhase::Succeeded)),
        "a.rs | +3 −1 | Created | b.rs | +9 | Moved to d.rs | c.rs | Deleted | e.rs"
    );
    let writing = file("f.rs", FileChangeView::Writing { lines: 2 }, 2, 0);
    let writing = change(vec![writing], CallPhase::Running);
    assert_eq!(says(writing), "Writing | f.rs | +2 | running");
    // Neither its name nor a line of it has come yet.
    let begun = file("", FileChangeView::Writing { lines: 0 }, 0, 0);
    let begun = change(vec![begun], CallPhase::Running);
    assert_eq!(says(begun), "Writing | a file | running");
}

#[test]
fn what_was_looked_at_or_called_says_so_and_opens_where_there_is_more() {
    let looked = |verb, subject: &str, result: &str| {
        says(shown(RowKind::Explore {
            verb,
            subject: subject.to_owned(),
            state: CallPhase::Succeeded,
            result: result.to_owned(),
        }))
    };
    assert_eq!(looked(ExploreVerb::Read, "a.rs", ""), "Read | a.rs");
    assert_eq!(
        looked(ExploreVerb::Search, "sleep", "x"),
        "Searched sleep ›"
    );
    let called = RowKind::ToolCall {
        server: "linear".to_owned(),
        tool: "search".to_owned(),
        fact: "tides".to_owned(),
        state: CallPhase::Succeeded,
        result: "three".to_owned(),
    };
    let line = "Used linear · search tides ›";
    assert_eq!(says(shown(called.clone())), line);
    assert_eq!(says(opened(called)), format!("{line} | three"));
    let thought = |open, text: &str| {
        says(shown(RowKind::Thinking {
            text: text.to_owned(),
            open,
            duration_ms: (!open).then_some(8000),
        }))
    };
    assert_eq!(thought(true, ""), "Thinking");
    assert_eq!(thought(false, "why"), "Thought for 8s ›");
}

#[test]
fn an_agent_it_started_reads_as_that_agent_stands() {
    let started = |action, name: &str, host: &str, state| {
        says(shown(RowKind::Child {
            action,
            name: name.to_owned(),
            host: host.to_owned(),
            kind: String::new(),
            state,
            result: String::new(),
        }))
    };
    use ChildAction::*;
    let named = started(Start, "tests", "build", CallPhase::Succeeded);
    assert_eq!(named, "Started | tests on build");
    let failed = started(Start, "", "", CallPhase::Failed);
    assert_eq!(failed, "Couldn’t start | a subagent");
    let failed = started(Stop, "tests", "", CallPhase::Failed);
    assert_eq!(failed, "Couldn’t stop | tests");
    let top = started(StartTopLevel, "", "", CallPhase::Running);
    assert_eq!(top, "Starting | an agent");

    let sub = |state, answer: &str| RowKind::Subagent {
        description: "Check the build".to_owned(),
        continued: false,
        background: false,
        state,
        answer: answer.to_owned(),
        duration_ms: None,
    };
    let running = says(shown(sub(CallPhase::Running, "early")));
    assert_eq!(running, "Subagent Check the build running ›");
    let done = says(shown(sub(CallPhase::Succeeded, "All is well.")));
    assert_eq!(done, "Subagent Check the build done › | All is well.");

    let mut state = GroupState {
        agents: 3,
        running: 2,
        needs_you: 1,
        ..GroupState::default()
    };
    state.summary = state.summarize();
    let group = with(sub(CallPhase::Running, ""), |row| {
        row.group = Some(SubagentGroup {
            first: row.id.clone(),
            agents: vec![ByteKey(vec![1]), ByteKey(vec![2]), ByteKey(vec![3])],
            open: false,
        });
    });
    let group = Shown {
        group: Some(state),
        ..group
    };
    assert_eq!(says(group), "3 subagents 2 running · 1 waiting on you ›");
}

#[test]
fn what_agents_say_to_each_other_names_the_other_and_how_it_went() {
    let message = |to: &str, kind, sent, rejection: &str, words: &str| RowKind::AgentMessage {
        from: "tests".to_owned(),
        kind,
        text: vec![text(words)],
        to: to.to_owned(),
        sent,
        rejection: rejection.to_owned(),
    };
    let none = SendState::Unspecified;
    let came = message("", EnvelopeKind::Finished, none, "", "Done.\n\nAll of it.");
    assert_eq!(
        says(shown(came.clone())),
        "From tests finished › | Done.",
        "one line, however long"
    );
    assert_eq!(
        says(opened(came)),
        "From tests finished › | Done.\\n\\nAll of it."
    );
    let kind = EnvelopeKind::Message;
    let sent = message("docs", kind, SendState::Rejected, "it ended", "Hi");
    assert_eq!(says(shown(sent)), "To docs not delivered · it ended › | Hi");
}

#[test]
fn work_in_the_background_reads_as_started_and_then_as_it_ended() {
    let task = |state, exit_code, result: &str| {
        says(shown(RowKind::Task {
            description: "nightly build".to_owned(),
            state,
            result: result.to_owned(),
            exit_code,
        }))
    };
    let ended = task(CallPhase::Succeeded, None, "");
    assert_eq!(ended, "Background task finished: nightly build");
    let failed = task(CallPhase::Failed, Some(2), "log");
    assert_eq!(failed, "Background task failed: nightly build exit 2 ›");
    let begun = |description: &str| {
        says(shown(RowKind::Background {
            command: "just build".to_owned(),
            description: description.to_owned(),
            running: false,
            duration_ms: None,
        }))
    };
    assert_eq!(begun(""), "In background | just build | started");
}

#[test]
fn troubles_and_notices_say_what_happened() {
    let error = RowKind::Error {
        error_kind: "overloaded".to_owned(),
        message: "Try later".to_owned(),
        attempts: 3,
        gave_up: true,
    };
    assert_eq!(
        says(shown(error)),
        "overloaded gave up after 3 tries › | Try later"
    );
    let switch = RowKind::ModelSwitch {
        to: "opus".to_owned(),
        reason: "Asked for".to_owned(),
    };
    assert_eq!(says(shown(switch)), "Switched to | opus | Asked for");
    let review = RowKind::AutoReview {
        status: ReviewStatus::Denied,
        status_word: String::new(),
        risk: "high".to_owned(),
        rationale: "It deletes".to_owned(),
        subject: String::new(),
    };
    assert_eq!(says(shown(review)), "Auto-denied high risk ›");
    let notice = RowKind::Notice {
        reason: NoticeReason::Agent,
        severity: NoticeSeverity::Warning,
        title: "Nearly full".to_owned(),
        text: String::new(),
    };
    assert_eq!(says(shown(notice)), "Nearly full");
    let unknown = RowKind::Unrecognized {
        what: "a hologram".to_owned(),
        summary: "one\ntwo".to_owned(),
    };
    assert_eq!(says(shown(unknown)), "Can’t show | a hologram | one");
    let command = RowKind::SlashOutput {
        command: "/cost".to_owned(),
        args: "all".to_owned(),
        output: "Nothing".to_owned(),
    };
    assert_eq!(says(shown(command)), "/cost all › | Nothing");
}

#[test]
fn what_was_asked_keeps_its_answer() {
    let question = |header: &str| QuestionView {
        header: header.to_owned(),
        question: "Which?".to_owned(),
        header_runs: Vec::new(),
        question_runs: Vec::new(),
        multi_select: false,
        options: Vec::new(),
        allow_other: true,
        secret: false,
    };
    let answer = |picked: &[&str], other: Option<&str>, skipped| AnswerView {
        picked: picked.iter().map(|it| (*it).to_owned()).collect(),
        picked_runs: Vec::new(),
        other: other.map(str::to_owned),
        hidden: false,
        note: None,
        skipped,
    };
    let asked = RowKind::Ask(AskRow::Questions {
        questions: vec![question("Harbour"), question("")],
        answers: vec![
            answer(&["Whitby"], Some("or near it"), false),
            answer(&[], None, true),
        ],
        skipped: 1,
        reply: Some("Ask me later".to_owned()),
        resolution: Resolution::Answered,
    });
    assert_eq!(
        says(shown(asked)),
        "Harbour | Which? | Whitby, “or near it” | Asked | Which? | Skipped | You replied | Ask me later"
    );
    let form = RowKind::Ask(AskRow::Form {
        server: "github".to_owned(),
        message: "New issue".to_owned(),
        fields: vec!["title".to_owned(), "body".to_owned()],
        resolution: Resolution::Answered,
    });
    assert_eq!(says(shown(form)), "github | New issue | Sent 2 fields");
    let plan = RowKind::Ask(AskRow::Plan {
        title: Some("Move it".to_owned()),
        body: Markdown::parse("First this.", false),
        verdict: PlanVerdict::SentBack,
        mode: String::new(),
        mode_name: String::new(),
        note: Some("Smaller".to_owned()),
        writing: false,
    });
    assert_eq!(
        says(shown(plan)),
        "Plan sent back | Move it | Smaller | First this."
    );
}

#[test]
fn a_turns_line_says_how_it_ended_and_opens_only_where_there_was_work() {
    let line = |outcome, work, failed| TurnLine {
        turn: 1,
        duration_ms: Some(90_400),
        outcome,
        work,
        open: false,
        loading: false,
        unreachable: false,
        failed,
    };
    let of = |outcome, work, failed| says(shown(RowKind::TurnLine(line(outcome, work, failed))));
    assert_eq!(of(TurnEnding::Completed, false, false), "Worked for 1m 31s");
    assert_eq!(
        of(TurnEnding::Stopped, true, false),
        "Stopped after 1m 31s ›"
    );
    let unread = of(TurnEnding::Completed, true, true);
    assert_eq!(unread, "Worked for 1m 31s Couldn’t load this turn ›");
    let failed = with(
        RowKind::TurnLine(line(TurnEnding::Failed, false, false)),
        |row| {
            row.closing = Some(TurnClosing {
                words: "Claude exited: exit code 1".to_owned(),
                failed: true,
            });
        },
    );
    assert_eq!(
        says(failed),
        "Failed after 1m 31s | Claude exited: exit code 1"
    );
    let earlier = RowKind::EarlierWork {
        turn: 1,
        open: false,
        loading: false,
        unreachable: true,
        failed: false,
    };
    assert_eq!(says(shown(earlier)), "Earlier work Can’t reach Studio ›");
    let compaction = RowKind::Compaction {
        tokens_before: Some(148_200),
        tokens_after: Some(22_000),
        automatic: true,
        idle: false,
    };
    assert_eq!(
        says(shown(compaction)),
        "Compacted · 148k → 22k · automatic"
    );
    let ended = RowKind::Boundary {
        kind: wire::BoundaryKind::Exited,
        cause: "exit code 1".to_owned(),
    };
    assert_eq!(says(shown(ended)), "Ended · exit code 1");
}

#[test]
fn files_stand_among_the_words_they_came_with() {
    let file = |name: &str, side| BlobRef {
        name: name.to_owned(),
        size: 2048,
        width: side,
        height: side,
        hash: vec![side as u8],
        ..BlobRef::default()
    };
    let parts = || {
        vec![
            text("Here is "),
            ProsePart::Attachment(AttachmentView::File(file("log.txt", 0))),
            text("and "),
            ProsePart::Attachment(AttachmentView::Image(file("shot.png", 90))),
        ]
    };
    let answer = RowKind::Prose {
        text: parts(),
        streaming: false,
        working_note: false,
    };
    assert_eq!(
        says(shown(answer)),
        "Here is | log.txt · 2 KB › | and | shot.png ›"
    );
    let steered = RowKind::Prompt {
        text: vec![text("Go on")],
        steered: true,
    };
    assert_eq!(says(shown(steered)), "Go on | steered");
}

#[test]
fn what_was_done_before_an_ask_is_said_over_it() {
    let step = with(command(CallPhase::Pending, "", None), |row| {
        row.placement = Placement::Under {
            counts: Default::default(),
            clauses: Vec::new(),
            open: false,
        };
    });
    let there = |asked| {
        let row = &step.row;
        let all = entries(row, asked);
        let kinds = all.map(|item| matches!(item, Item::Run(_)));
        kinds.collect::<Vec<_>>()
    };
    assert_eq!(there(None), [true, false]);
    assert_eq!(there(Some(&"row".to_owned())), [true]);
}
