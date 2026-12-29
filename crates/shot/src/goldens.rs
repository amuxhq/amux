//! The chat's pieces as component goldens: every row kind as the feed
//! draws it, from authored rows, and the queued prompts. Rows are drawn by
//! the same functions a chat draws them with, from values a session would
//! hand over, so one drawing of each is the whole claim; the pieces that
//! stand on the core's screens are drawn from devices in memory instead.
//!
//! The component goldens and the PNG renderer both draw this set.

use app_core::kit::Kind;
use app_core::{
    AnswerView, AskRow, CallPhase, Decision, DecisionView, ExploreVerb, FileChangeView, FileRow,
    Granted, OptionView, PatchHead, PermissionGrant, PlanVerdict, QuestionView, QueuedRow,
    Resolution, Row, RowKind, Scope, TurnEnding,
};
use crossterm::event::KeyCode;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use tui::chat::composer::QueueEntry;
use tui::chat::feed;
use tui::chat::rows::{RowFacts, row_lines};
use tui::theme::Theme;
use ui_format::{AttachmentView, HunkStart, LineKind, PatchHunk, PatchLine, ProsePart, Segment};
use wire::claude_ask::Body as Ask;
use wire::claude_tool_input::Of;
use wire::{
    BlobRef, BoundaryKind, ClaudePermissionAsk, ClaudeToolInput, EnvelopeKind, Question,
    QuestionAsk, QuestionOption, SendState, ShellInput,
};

use crate::seen::Seen;

/// Columns every component is drawn at.
pub const WIDTH: u16 = 100;

/// One named component drawn in `theme`.
pub struct Component {
    pub name: &'static str,
    /// What it shows, for the index of goldens.
    pub shows: &'static str,
    pub buffer: Buffer,
}

/// A reply in every markdown construct an agent writes, for the prose row
/// that renders them.
const EVERY_MARKDOWN: &str = r#"## What changed

The relay now **retries** after a dropped link, with *jittered* backoff, and the
retry budget lives in `RelayConfig::retries`.

1. The link notices the drop.
2. It waits, then dials again:
   - first after 200 ms,
   - then doubling up to 5 s.
3. After the budget it gives up and says so.

| Case | Before | After |
|---|---|---|
| Wi-Fi blip | dropped | resumes |
| Laptop asleep | dropped | resumes on wake |
| Relay restart | 30 s gap | under 2 s |

```rust
fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(200 << attempt.min(5))
}
```

> The phone keeps its own timer; this only changes the host's side.

---

See [the relay design](https://example.com/docs/relay) and
https://example.com/a/very/long/link/that/runs/past/the/edge/of/a/narrow/terminal/window
for the measurements."#;

/// Every component, in catalogue order.
pub fn components(theme: Theme) -> Vec<Component> {
    feed::TIMES_IN_UTC.store(true, std::sync::atomic::Ordering::Relaxed);
    let w = usize::from(WIDTH);
    let mut out = Vec::new();
    let mut add = |name, shows, lines: Vec<Line<'static>>| {
        out.push(Component {
            name,
            shows,
            buffer: paint_lines(lines),
        });
    };
    for (name, shows, rows) in row_sets() {
        let mut lines = Vec::new();
        for (row, state) in &rows {
            lines.extend(feed_lines(row, *state, w, theme));
        }
        add(name, shows, lines);
    }
    add(
        "queue",
        "Prompts waiting above the composer: one queued, one waiting for its host, one that may not have arrived, and the queued one highlighted, its controls in place of how it waits.",
        queue(w, theme),
    );
    for (name, shows, mut seen) in asks(theme).into_iter().chain(screens(theme)) {
        out.push(Component {
            name,
            shows,
            buffer: seen.draw().clone(),
        });
    }
    out
}

fn feed_lines(row: &Row, expanded: bool, width: usize, theme: Theme) -> Vec<Line<'static>> {
    let feeds = matches!(
        row.kind,
        RowKind::Prompt { .. }
            | RowKind::Prose { .. }
            | RowKind::Thinking { .. }
            | RowKind::TurnLine(_)
            | RowKind::EarlierWork { .. }
            | RowKind::Ask(_)
    ) || feed::is_step(row);
    if !feeds {
        return row_lines(row, expanded, width, theme);
    }
    // A call that started an agent draws as the layout places it: on its
    // own, or as its group; an open group's calls sit together.
    let placement = if row.opens.is_some() || row.group.is_some() {
        feed::Placement::Call {
            joined: row
                .group
                .as_ref()
                .is_some_and(|group| group.open && row.id != "call-4"),
        }
    } else {
        feed::Placement::Plain
    };
    let Some(drawn) = feed::row_lines(row, &placement, expanded, &facts(row), width, theme) else {
        return Vec::new();
    };
    let mut lines = drawn.lines;
    // A turn's closing words sit under the row that carries them; here,
    // a line of a turn that left no final message.
    if let Some(closing) = &row.closing {
        lines.pop();
        lines.extend(feed::turn_closing(closing, width, theme));
        lines.push(Line::default());
    }
    lines
}

fn queue(width: usize, theme: Theme) -> Vec<Line<'static>> {
    let entries = [
        QueueEntry::Queued(QueuedRow {
            input_id: wire::ByteKey(vec![1]),
            text: vec![Segment::Text("Then run the relay tests.".into())],
            from_agent: None,
            steered: false,
            can_withdraw: true,
            can_send_now: true,
        }),
        QueueEntry::Sending {
            input_id: vec![2],
            text: vec![Segment::Text("Check the deployment once.".into())],
            waiting: Some("laptop".into()),
        },
        QueueEntry::Unconfirmed {
            input_id: vec![3],
            text: vec![Segment::Text("Stop the server.".into())],
        },
    ];
    let mut lines: Vec<Line<'static>> = entries
        .iter()
        .map(|entry| feed::queued_line(entry, false, width, theme).line)
        .collect();
    lines.push(Line::default());
    lines.push(feed::queued_line(&entries[0], true, width, theme).line);
    lines
}

fn paint_lines(lines: Vec<Line<'static>>) -> Buffer {
    let height = u16::try_from(lines.len().max(1)).unwrap_or(u16::MAX);
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, height)).expect("test terminal");
    terminal
        .draw(|frame| frame.render_widget(Paragraph::new(lines), frame.area()))
        .expect("draw");
    terminal.backend().buffer().clone()
}

/// A finished turn's line, as the feed carries it.
fn line_of(outcome: TurnEnding, duration_ms: Option<i64>) -> app_core::TurnLine {
    app_core::TurnLine {
        turn: 1,
        duration_ms,
        outcome,
        work: true,
        open: false,
        loading: false,
        unreachable: false,
        failed: false,
    }
}

/// A finished turn's line, carrying the words the turn closed with, as
/// the feed hands it over for a turn that left no final message.
fn turn_line(outcome: TurnEnding, duration_ms: Option<i64>, closing: &str) -> Row {
    Row {
        closing: (!closing.is_empty()).then(|| app_core::TurnClosing {
            words: closing.into(),
            failed: outcome == TurnEnding::Failed,
        }),
        ..row(RowKind::TurnLine(line_of(outcome, duration_ms)))
    }
}

fn row(kind: RowKind) -> Row {
    // An authored read names the file it read, as Claude's does.
    let reads = match &kind {
        RowKind::Explore {
            verb: app_core::ExploreVerb::Read,
            subject,
            ..
        } => Some(ui_format::FileLink::whole(subject)),
        _ => None,
    };
    Row {
        id: "k".into(),
        order: 1,
        at_ms: written_at(),
        kind,
        run: None,
        placement: app_core::Placement::Own,
        decision: None,
        attention: false,
        opens: None,
        reads,
        group: None,
        closing: None,
    }
}

/// The descriptions of the authored group's four calls.
const GROUP_TASKS: [&str; 4] = [
    "Survey the redraw paths",
    "Check the journal's retention",
    "Read the store's migrations",
    "Look for stale fixtures",
];

/// An Agent call starting authored subagent `n`, which the fleet holds as
/// [`authored_agent`] says; its answer once it returned one.
fn subagent_call(n: usize, description: &str, answer: Option<&str>) -> Row {
    let mut call = row(RowKind::Subagent {
        description: description.into(),
        continued: false,
        background: false,
        state: if answer.is_some() {
            CallPhase::Succeeded
        } else {
            CallPhase::Running
        },
        answer: answer.unwrap_or_default().into(),
        duration_ms: answer.map(|_| 95_000),
    });
    call.opens = Some(wire::ByteKey(format!("sub-{n}").into_bytes()));
    call
}

/// The authored group: its first call, its four agents, and whether the
/// reader opened it.
fn group_of(open: bool) -> app_core::SubagentGroup {
    app_core::SubagentGroup {
        first: "call-1".into(),
        agents: (1..=4)
            .map(|n| wire::ByteKey(format!("sub-{n}").into_bytes()))
            .collect(),
        open,
    }
}

/// How the fleet holds authored subagent `n`: at work, waiting on you,
/// done, stopped, failed.
fn authored_agent(id: &[u8]) -> Option<app_core::OpenedAgent> {
    let n: usize = std::str::from_utf8(id)
        .ok()?
        .strip_prefix("sub-")?
        .parse()
        .ok()?;
    let phase = match n {
        1 => ui_state::PhaseView::Working,
        2 => ui_state::PhaseView::NeedsYou,
        3 => ui_state::PhaseView::Exited {
            cause: app_core::ExitCause::Finished,
        },
        4 => ui_state::PhaseView::Exited {
            cause: app_core::ExitCause::Ended,
        },
        _ => ui_state::PhaseView::Exited {
            cause: app_core::ExitCause::Failed("the provider ended it".into()),
        },
    };
    let standing = app_core::AgentStanding::of_phase(&phase);
    Some(app_core::OpenedAgent {
        agent: ui_state::AgentKey {
            host: b"host".to_vec(),
            agent: id.to_vec(),
        },
        name: format!("sub-{n:08}"),
        kind: wire::Kind::Claude,
        phase,
        standing,
    })
}

/// When every row was written: 14:07, which the crate's tests read in UTC.
fn written_at() -> i64 {
    jiff::civil::date(2026, 1, 15)
        .at(14, 7, 0, 0)
        .to_zoned(jiff::tz::TimeZone::UTC)
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn text(words: &str) -> Vec<ProsePart> {
    ui_format::prose_parts(vec![Segment::Text(words.into())], false)
}

const CLOSED: bool = false;
const OPEN: bool = true;

/// What the layout would look up for an authored row: the first edit's
/// landed patch.
fn facts(row: &Row) -> RowFacts {
    let mut facts = RowFacts {
        opened: row.opens.as_deref().and_then(authored_agent),
        group: row
            .group
            .as_ref()
            .filter(|group| group.first == row.id)
            .map(|group| tui::chat::rows::GroupLine {
                state: app_core::GroupState {
                    agents: 4,
                    running: 1,
                    needs_you: 1,
                    finished: 1,
                    ended: 1,
                    ..app_core::GroupState::default()
                },
                open: group.open,
            }),
        ..RowFacts::default()
    };
    if let RowKind::FileChange { files, state } = &row.kind
        && *state == CallPhase::Succeeded
        && files
            .first()
            .is_some_and(|file| file.path == "crates/tui/src/fleet.rs")
    {
        let line = |number, kind, text: &str| PatchLine {
            number: Some(number),
            kind,
            text: text.into(),
        };
        facts.patch = Some(PatchHead {
            hunks: vec![PatchHunk {
                start: Some(HunkStart { old: 41, new: 41 }),
                lines: vec![
                    line(
                        41,
                        LineKind::Context,
                        "    fn redraw(&mut self, frame: &mut Frame) {",
                    ),
                    line(42, LineKind::Removed, "        self.paint_all(frame);"),
                    line(42, LineKind::Added, "        if self.dirty {"),
                    line(43, LineKind::Added, "            self.paint_all(frame);"),
                    line(44, LineKind::Added, "        }"),
                ],
            }],
            more: 10,
            cut: false,
        });
    }
    facts
}

fn decided(
    mut row: Row,
    outcome: DecisionView,
    granted: Option<PermissionGrant>,
    note: Option<&str>,
) -> Row {
    row.decision = Some(Decision {
        outcome,
        granted,
        note: note.map(Into::into),
    });
    row
}

type RowSet = (&'static str, &'static str, Vec<(Row, bool)>);

#[allow(clippy::too_many_lines)]
fn row_sets() -> Vec<RowSet> {
    let image = BlobRef {
        hash: vec![1; 32],
        name: "screen.png".into(),
        mime: "image/png".into(),
        size: 48_213,
        ..Default::default()
    };
    let command = |state, exit_code, output: &[&str], more| {
        row(RowKind::Command {
            command: "cargo test -p store".into(),
            description: String::new(),
            state,
            exit_code,
            output_trimmed: false,
            output_tail: output.iter().map(|s| (*s).into()).collect(),
            output_lines: (output.len() + more) as u32,
            duration_ms: Some(12_400),
        })
    };
    let question = |multi: bool| QuestionView {
        header: if multi { "Logging" } else { "Rollout" }.into(),
        question: if multi {
            "What should be logged?"
        } else {
            "How should the migration roll out?"
        }
        .into(),
        header_runs: ui_format::inline_runs(if multi { "Logging" } else { "Rollout" }),
        question_runs: ui_format::inline_runs(if multi {
            "What should be logged?"
        } else {
            "How should the migration roll out?"
        }),
        multi_select: multi,
        options: vec![
            OptionView::new("Behind a flag", "Off by default for one release", "", true),
            OptionView::new("All at once", "", "", false),
        ],
        allow_other: true,
        secret: false,
    };
    let answer = |picked: &[&str], other: Option<&str>| AnswerView {
        picked: picked.iter().map(|s| (*s).into()).collect(),
        picked_runs: picked.iter().map(|s| ui_format::inline_runs(s)).collect(),
        other: other.map(Into::into),
        hidden: false,
        note: None,
        skipped: picked.is_empty() && other.is_none(),
    };
    let mut attention = row(RowKind::Prose {
        text: text("Waiting on you above."),
        streaming: false,
        working_note: false,
    });
    attention.attention = true;
    vec![
        (
            "row_prompt",
            "A prompt with an image chip and a review chip at their places, and a steered prompt.",
            vec![
                (
                    row(RowKind::Prompt {
                        text: ui_format::prose_parts(
                            vec![
                            Segment::Text("Why does the fleet flicker? See ".into()),
                            Segment::Attachment(AttachmentView::Image(image.clone())),
                            Segment::Text(" and my notes ".into()),
                            Segment::Attachment(AttachmentView::SentReview {
                                comments: 2,
                                review: ui_format::SentReviewRef {
                                    review_id: wire::ByteKey(vec![1; 16]),
                                    round: 1,
                                    input_id: wire::ByteKey(vec![7; 16]),
                                },
                                text: "Two comments on src/sum.rs.".into(),
                            }),
                        ], false),
                        steered: false,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Prompt {
                        text: text("Also check the relay path."),
                        steered: true,
                    }),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_prose",
            "A finished reply with markdown, a reply still streaming, a working note set apart from the answer and a row flagged for attention.",
            vec![
                (
                    row(RowKind::Prose {
                        text: text(
                            "The flicker comes from **two redraws** per tick:\n\n- the fleet repaints on every inventory event\n- the header repaints on the clock\n\nRun `just test-tui` after the fix.",
                        ),
                        streaming: false,
                        working_note: false,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Prose {
                        text: text("Checking the redraw path now"),
                        streaming: true,
                        working_note: false,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Prose {
                        text: text("I'll read the fleet module first."),
                        streaming: false,
                        working_note: true,
                    }),
                    CLOSED,
                ),
                (attention, CLOSED),
            ],
        ),
        (
            "row_prose_markdown",
            "A reply in every markdown construct an agent writes: headings, nested and numbered lists, a table, fenced code, a quote, links, a rule and emphasis.",
            vec![(
                row(RowKind::Prose {
                    text: text(EVERY_MARKDOWN),
                    streaming: false,
                    working_note: false,
                }),
                CLOSED,
            )],
        ),
        (
            "row_thinking",
            "Thinking is never drawn, closed or opened, with its duration or without.",
            vec![
                (
                    row(RowKind::Thinking {
                        text: "The redraw happens twice because the tick and the event both mark the screen dirty.".into(),
                        open: false,
                        duration_ms: Some(4_200),
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Thinking {
                        text: "The redraw happens twice because the tick and the event both mark the screen dirty.".into(),
                        open: false,
                        duration_ms: Some(4_200),
                    }),
                    OPEN,
                ),
            ],
        ),
        (
            "row_tool_call",
            "A tool-server call running, one allowed for the session with its decision on the row, one denied with a note, and one failed, opened to its result.",
            vec![
                (
                    row(RowKind::ToolCall {
                        server: "github".into(),
                        tool: "create_issue".into(),
                        fact: "ada/amux".into(),
                        state: CallPhase::Running,
                        result: String::new(),
                    }),
                    CLOSED,
                ),
                (
                    decided(
                        row(RowKind::ToolCall {
                            server: String::new(),
                            tool: "WebFetch".into(),
                            fact: "docs.rs/ratatui".into(),
                            state: CallPhase::Succeeded,
                            result: String::new(),
                        }),
                        DecisionView::Allowed,
                        Some(PermissionGrant::Session),
                        None,
                    ),
                    CLOSED,
                ),
                (
                    decided(
                        row(RowKind::ToolCall {
                            server: "linear".into(),
                            tool: "delete_issue".into(),
                            fact: "FOX-12".into(),
                            state: CallPhase::Denied,
                            result: String::new(),
                        }),
                        DecisionView::Denied,
                        None,
                        Some("never delete issues"),
                    ),
                    CLOSED,
                ),
                (
                    row(RowKind::ToolCall {
                        server: "github".into(),
                        tool: "get_pr".into(),
                        fact: "#412".into(),
                        state: CallPhase::Failed,
                        result: "404 Not Found".into(),
                    }),
                    OPEN,
                ),
            ],
        ),
        (
            "row_file_change",
            "An edit across two files with counts, a created file auto-approved, and a deletion with a move waiting for permission.",
            vec![
                (
                    row(RowKind::FileChange {
                        files: vec![
                            FileRow {
                                path: "crates/tui/src/fleet.rs".into(),
                                change: FileChangeView::Edited,
                                added: 12,
                                removed: 3,
                                line: None,
                            },
                            FileRow {
                                path: "crates/tui/src/app.rs".into(),
                                change: FileChangeView::Edited,
                                added: 1,
                                removed: 1,
                                line: None,
                            },
                        ],
                        state: CallPhase::Succeeded,
                    }),
                    CLOSED,
                ),
                (
                    decided(
                        row(RowKind::FileChange {
                            files: vec![FileRow {
                                path: "NOTES.md".into(),
                                change: FileChangeView::Created { lines: 14 },
                                added: 14,
                                removed: 0,
                                line: None,
                            }],
                            state: CallPhase::Succeeded,
                        }),
                        DecisionView::AutoApproved,
                        None,
                        None,
                    ),
                    CLOSED,
                ),
                (
                    row(RowKind::FileChange {
                        files: vec![
                            FileRow {
                                path: "old.txt".into(),
                                change: FileChangeView::Deleted,
                                added: 0,
                                removed: 9,
                                line: None,
                            },
                            FileRow {
                                path: "a.rs".into(),
                                change: FileChangeView::Moved { to: "b.rs".into() },
                                added: 0,
                                removed: 0,
                                line: None,
                            },
                        ],
                        state: CallPhase::Asking,
                    }),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_command",
            "A command waiting for the person's permission, one running, one denied with a note, one succeeded with its output head, three allowed with what each allowance granted from then on (Claude's rule saved in the project, Codex's command prefix and its network hosts), one failed with its exit code, opened.",
            vec![
                (
                    Row {
                        attention: true,
                        ..command(CallPhase::Asking, None, &[], 0)
                    },
                    CLOSED,
                ),
                (command(CallPhase::Running, None, &[], 0), CLOSED),
                (
                    decided(
                        command(CallPhase::Denied, None, &[], 0),
                        DecisionView::Denied,
                        None,
                        Some("Use cargo clean instead"),
                    ),
                    CLOSED,
                ),
                (
                    command(
                        CallPhase::Succeeded,
                        Some(0),
                        &["running 42 tests", "test result: ok. 42 passed"],
                        0,
                    ),
                    CLOSED,
                ),
                (
                    decided(
                        command(CallPhase::Succeeded, Some(0), &[], 0),
                        DecisionView::Allowed,
                        Some(PermissionGrant::Claude {
                            subjects: vec!["cargo test".into()],
                            directories: vec![],
                            mode: String::new(),
                            mode_name: String::new(),
                            destination: Scope::Project,
                        }),
                        None,
                    ),
                    CLOSED,
                ),
                (
                    decided(
                        command(CallPhase::Succeeded, Some(0), &[], 0),
                        DecisionView::Allowed,
                        Some(PermissionGrant::CommandPrefix {
                            words: vec!["cargo".into(), "test".into()],
                        }),
                        None,
                    ),
                    CLOSED,
                ),
                (
                    decided(
                        command(CallPhase::Succeeded, Some(0), &[], 0),
                        DecisionView::Allowed,
                        Some(PermissionGrant::NetworkHosts {
                            hosts: vec!["crates.io".into()],
                        }),
                        None,
                    ),
                    CLOSED,
                ),
                (
                    command(
                        CallPhase::Failed,
                        Some(101),
                        &[
                            "running 42 tests",
                            "test reopen ... FAILED",
                            "failures: reopen",
                        ],
                        12,
                    ),
                    OPEN,
                ),
            ],
        ),
        (
            "row_explore",
            "Exploration steps: a read, a search, a listing, a fetch and a web search.",
            vec![
                (
                    row(RowKind::Explore {
                        verb: ExploreVerb::Read,
                        subject: "crates/tui/src/fleet.rs".into(),
                        state: CallPhase::Succeeded,
                        result: String::new(),
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Explore {
                        verb: ExploreVerb::Search,
                        subject: "redraw".into(),
                        state: CallPhase::Running,
                        result: String::new(),
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Explore {
                        verb: ExploreVerb::List,
                        subject: "crates/".into(),
                        state: CallPhase::Succeeded,
                        result: String::new(),
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Explore {
                        verb: ExploreVerb::Fetch,
                        subject: "https://docs.rs/ratatui".into(),
                        state: CallPhase::Succeeded,
                        result: String::new(),
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Explore {
                        verb: ExploreVerb::WebSearch,
                        subject: "ratatui flicker".into(),
                        state: CallPhase::Succeeded,
                        result: String::new(),
                    }),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_subagent",
            "Calls that started subagents, each as its subagent stands in the fleet: one at work, one waiting on you for an ask in its own chat, one done with its answer opened, one stopped, one that failed; then a call from before subagents had chats of their own, reading its own state.",
            vec![
                (subagent_call(1, "Survey the redraw paths", None), CLOSED),
                (subagent_call(2, "Check the journal's retention", None), CLOSED),
                (
                    subagent_call(
                        3,
                        "Read the store's migrations",
                        Some("Two paths redraw: the tick and inventory events."),
                    ),
                    OPEN,
                ),
                (subagent_call(4, "Look for stale fixtures", None), CLOSED),
                (subagent_call(5, "Profile the first frame", None), CLOSED),
                (
                    row(RowKind::Subagent {
                        description: "Survey the redraw paths".into(),
                        continued: false,
                        background: false,
                        state: CallPhase::Succeeded,
                        answer: String::new(),
                        duration_ms: Some(95_000),
                    }),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_subagent_group",
            "Four subagents started in one turn, folded into one row with where they stand, one waiting on you; then the same group opened, each call on its own line under the row that folds it again.",
            {
                let mut folded = subagent_call(1, "Survey the redraw paths", None);
                folded.id = "call-1".into();
                folded.group = Some(group_of(false));
                let mut open: Vec<(Row, bool)> = (1..=4)
                    .map(|n| {
                        let mut call = subagent_call(n, GROUP_TASKS[n - 1], None);
                        call.id = format!("call-{n}");
                        call.group = Some(group_of(true));
                        (call, CLOSED)
                    })
                    .collect();
                open.insert(0, (folded, CLOSED));
                open
            },
        ),
        (
            "row_background",
            "A background command still running and one that ended.",
            vec![
                (
                    row(RowKind::Background {
                        command: "npm run dev".into(),
                        description: String::new(),
                        running: true,
                        duration_ms: None,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Background {
                        command: "cargo watch".into(),
                        description: String::new(),
                        running: false,
                        duration_ms: Some(240_000),
                    }),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_image",
            "An image the agent read and one it generated.",
            vec![
                (
                    row(RowKind::Image {
                        image: Some(image.clone()),
                        path: "docs/screen.png".into(),
                        generated: false,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Image {
                        image: None,
                        path: "out/logo.png".into(),
                        generated: true,
                    }),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_slash_output",
            "A slash command's output, the same closed or opened.",
            vec![
                (
                    row(RowKind::SlashOutput {
                        command: "/cost".into(),
                        args: String::new(),
                        output: "Total cost: $0.42\nTotal duration: 3m 12s".into(),
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::SlashOutput {
                        command: "/cost".into(),
                        args: String::new(),
                        output: "Total cost: $0.42\nTotal duration: 3m 12s".into(),
                    }),
                    OPEN,
                ),
            ],
        ),
        (
            "row_ask",
            "Asks that became rows: a question answered with a note, several questions answered, one of two skipped with a note on it, a reply instead quoting the person's words with the answer given before it, a plan approved and one sent back with its note, a form sent with the fields it carried, a link declined, access granted for the turn, an open question, and two dismissed.",
            vec![
                (
                    row(RowKind::Ask(AskRow::Questions {
                        questions: vec![question(false)],
                        answers: vec![AnswerView {
                            picked_runs: Vec::new(),
                            note: Some("flip it on for the desk first".into()),
                            ..answer(&["Behind a flag"], None)
                        }],
                        skipped: 0,
                        reply: None,
                        resolution: Resolution::Answered,
                    })),
                    CLOSED,
                ),
                (
                    row(RowKind::Ask(AskRow::Questions {
                        questions: vec![question(false), question(true)],
                        answers: vec![
                            answer(&["All at once"], None),
                            AnswerView {
                                picked_runs: Vec::new(),
                                note: Some("keep the old strings for one release".into()),
                                ..answer(&[], Some("Only failures, with the host id"))
                            },
                        ],
                        skipped: 0,
                        reply: None,
                        resolution: Resolution::Answered,
                    })),
                    CLOSED,
                ),
                (
                    row(RowKind::Ask(AskRow::Questions {
                        questions: vec![question(false), question(true)],
                        answers: vec![
                            answer(&["Behind a flag"], None),
                            AnswerView {
                                picked_runs: Vec::new(),
                                note: Some("ask me again once the flag ships".into()),
                                ..answer(&[], None)
                            },
                        ],
                        skipped: 1,
                        reply: None,
                        resolution: Resolution::Answered,
                    })),
                    CLOSED,
                ),
                (
                    row(RowKind::Ask(AskRow::Questions {
                        questions: vec![question(false), question(true)],
                        answers: vec![answer(&["All at once"], None), answer(&[], None)],
                        skipped: 1,
                        reply: Some("Neither yet: show me what the flag would cost first.".into()),
                        resolution: Resolution::Replied,
                    })),
                    CLOSED,
                ),
                (
                    row(RowKind::Ask(AskRow::Plan {
                        title: None,
                        body: ui_format::Markdown::parse("Collapse the pairing failures into one error.", false),
                        verdict: PlanVerdict::ApprovedSwitching,
                        mode: "auto".into(),
                        mode_name: "Auto".into(),
                        writing: false,
                        note: None,
                    })),
                    CLOSED,
                ),
                (
                    row(RowKind::Ask(AskRow::Plan {
                        title: None,
                        body: ui_format::Markdown::parse("Rename every wire code.", false),
                        verdict: PlanVerdict::SentBack,
                        mode: String::new(),
                        mode_name: String::new(),
                        writing: false,
                        note: Some("Don't touch the wire codes yet".into()),
                    })),
                    CLOSED,
                ),
                (
                    row(RowKind::Ask(AskRow::Form {
                        server: "github".into(),
                        message: "Create the issue in which repository?".into(),
                        fields: vec!["repository".into(), "labels".into(), "assign".into()],
                        resolution: Resolution::Answered,
                    })),
                    CLOSED,
                ),
                (
                    row(RowKind::Ask(AskRow::Link {
                        server: "linear".into(),
                        message: "Sign in to Linear".into(),
                        url: "https://linear.app/oauth".into(),
                        resolution: Resolution::Declined,
                    })),
                    CLOSED,
                ),
                (
                    row(RowKind::Ask(AskRow::Grant {
                        reason: "Write the build output".into(),
                        read: vec![],
                        write: vec!["~/src/amux/target".into()],
                        network: false,
                        hosts: vec![],
                        granted: Some(Granted {
                            read: vec![],
                            write: vec!["~/src/amux/target".into()],
                            network: false,
                            for_session: false,
                        }),
                        resolution: Resolution::Answered,
                    })),
                    CLOSED,
                ),
                (
                    row(RowKind::Ask(AskRow::Questions {
                        questions: vec![question(false)],
                        answers: vec![],
                        skipped: 0,
                        reply: None,
                        resolution: Resolution::Open,
                    })),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_turn_line",
            "A finished turn's line, each way a turn ends: worked, stopped, failed with its words, ended under the provider's exit, ended by the store; opened, being read, its device away, and its read failed.",
            vec![
                (turn_line(TurnEnding::Completed, Some(91_000), ""), CLOSED),
                (turn_line(TurnEnding::Stopped, Some(40_000), ""), CLOSED),
                (
                    turn_line(
                        TurnEnding::Failed,
                        Some(3_000),
                        "Invalid API key · Please run /login",
                    ),
                    CLOSED,
                ),
                (
                    turn_line(
                        TurnEnding::Exited,
                        Some(180_000),
                        "Claude exited: exit code 1",
                    ),
                    CLOSED,
                ),
                (turn_line(TurnEnding::Ended, None, ""), CLOSED),
                (
                    row(RowKind::TurnLine(app_core::TurnLine {
                        work: false,
                        ..line_of(TurnEnding::Completed, Some(4_000))
                    })),
                    CLOSED,
                ),
                (
                    Row {
                        kind: RowKind::TurnLine(app_core::TurnLine {
                            open: true,
                            ..line_of(TurnEnding::Completed, Some(91_000))
                        }),
                        ..row(RowKind::Hidden)
                    },
                    CLOSED,
                ),
                (
                    Row {
                        kind: RowKind::TurnLine(app_core::TurnLine {
                            open: true,
                            loading: true,
                            ..line_of(TurnEnding::Completed, Some(91_000))
                        }),
                        ..row(RowKind::Hidden)
                    },
                    CLOSED,
                ),
                (
                    Row {
                        kind: RowKind::TurnLine(app_core::TurnLine {
                            unreachable: true,
                            ..line_of(TurnEnding::Completed, Some(91_000))
                        }),
                        ..row(RowKind::Hidden)
                    },
                    CLOSED,
                ),
                (
                    Row {
                        kind: RowKind::TurnLine(app_core::TurnLine {
                            failed: true,
                            ..line_of(TurnEnding::Completed, Some(91_000))
                        }),
                        ..row(RowKind::Hidden)
                    },
                    CLOSED,
                ),
            ],
        ),
        (
            "row_earlier_work",
            "The running turn's earlier work, in a chat opened mid-turn: folded, opened, being read, its device away, and its read failed.",
            [
                (false, false, false, false),
                (true, false, false, false),
                (true, true, false, false),
                (false, false, true, false),
                (false, false, false, true),
            ]
            .into_iter()
            .map(|(open, loading, unreachable, failed)| {
                (
                    row(RowKind::EarlierWork {
                        turn: 2,
                        open,
                        loading,
                        unreachable,
                        failed,
                    }),
                    CLOSED,
                )
            })
            .collect(),
        ),
        (
            "row_compaction",
            "Compaction with its counts, an automatic one without, and one amux ran while the agent sat idle.",
            vec![
                (
                    row(RowKind::Compaction {
                        tokens_before: Some(148_000),
                        tokens_after: Some(22_000),
                        automatic: false,
                        idle: false,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Compaction {
                        tokens_before: None,
                        tokens_after: None,
                        automatic: true,
                        idle: false,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Compaction {
                        tokens_before: Some(248_000),
                        tokens_after: Some(31_000),
                        automatic: false,
                        idle: true,
                    }),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_error",
            "An error retried and given up on, and one still being retried.",
            vec![
                (
                    row(RowKind::Error {
                        error_kind: "overloaded".into(),
                        message: "The API is overloaded; try again shortly.".into(),
                        attempts: 10,
                        gave_up: true,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::Error {
                        error_kind: "rate_limit".into(),
                        message: "Rate limited.".into(),
                        attempts: 2,
                        gave_up: false,
                    }),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_model_switch",
            "A model reroute with its reason.",
            vec![(
                row(RowKind::ModelSwitch {
                    to: "gpt-5-mini".into(),
                    reason: "usage limit".into(),
                }),
                CLOSED,
            )],
        ),
        (
            "row_boundary",
            "Session boundaries: cleared and the daemon lost.",
            [(BoundaryKind::Cleared, ""), (BoundaryKind::DaemonLost, "")]
            .into_iter()
            .map(|(kind, cause)| {
                (
                    row(RowKind::Boundary {
                        kind,
                        cause: cause.into(),
                    }),
                    CLOSED,
                )
            })
            .collect(),
        ),
        (
            "row_notice",
            "What an ACP agent says about its own session: a note, a warning, the turn ending at its token limit, and an error it reports.",
            [
                (
                    app_core::NoticeReason::Agent,
                    app_core::NoticeSeverity::Info,
                    "Indexed 1,204 files",
                    "",
                ),
                (
                    app_core::NoticeReason::Agent,
                    app_core::NoticeSeverity::Warning,
                    "Rate limited",
                    "Retrying in 20 seconds.",
                ),
                (
                    app_core::NoticeReason::MaxTokens,
                    app_core::NoticeSeverity::Warning,
                    "",
                    "",
                ),
                (
                    app_core::NoticeReason::Agent,
                    app_core::NoticeSeverity::Error,
                    "",
                    "The model provider refused the request.\nCheck the API key in settings.",
                ),
            ]
            .into_iter()
            .map(|(reason, severity, title, text)| {
                (
                    row(RowKind::Notice {
                        reason,
                        severity,
                        title: title.into(),
                        text: text.into(),
                    }),
                    CLOSED,
                )
            })
            .collect(),
        ),
        (
            "row_agent_message",
            "Messages between agents: one received with a file attached, a child's finished report, one sent and delivered, and one the recipient refused.",
            vec![
                (
                    row(RowKind::AgentMessage {
                        from: "planner".into(),
                        kind: EnvelopeKind::Message,
                        text: ui_format::prose_parts(
                            vec![
                            Segment::Text("Take the relay half. ".into()),
                            Segment::Attachment(AttachmentView::File(wire::BlobRef {
                                name: "relay-notes.md".into(),
                                mime: "text/markdown".into(),
                                size: 2_048,
                                ..Default::default()
                            })),
                        ], false),
                        to: String::new(),
                        sent: SendState::Unspecified,
                        rejection: String::new(),
                        cannot_answer: false,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::AgentMessage {
                        from: "worker-2".into(),
                        kind: EnvelopeKind::Finished,
                        text: text("3 specs updated"),
                        to: String::new(),
                        sent: SendState::Unspecified,
                        rejection: String::new(),
                        cannot_answer: false,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::AgentMessage {
                        from: String::new(),
                        kind: EnvelopeKind::Message,
                        text: text("Start on the store."),
                        to: "worker-1".into(),
                        sent: SendState::Sent,
                        rejection: String::new(),
                        cannot_answer: false,
                    }),
                    CLOSED,
                ),
                (
                    row(RowKind::AgentMessage {
                        from: String::new(),
                        kind: EnvelopeKind::Message,
                        text: text("Stop now."),
                        to: "worker-3".into(),
                        sent: SendState::Rejected,
                        rejection: "exited".into(),
                        cannot_answer: false,
                    }),
                    CLOSED,
                ),
            ],
        ),
        (
            "row_auto_review",
            "An automatic reviewer's verdict with its risk, opened to its rationale.",
            vec![(
                row(RowKind::AutoReview {
                    status: wire::ReviewStatus::Approved,
                    status_word: "approved".into(),
                    risk: "low".into(),
                    rationale: "Reads only; no writes outside the workspace.".into(),
                    subject: "k2".into(),
                }),
                OPEN,
            )],
        ),
        (
            "row_unrecognized",
            "A record the interpreter kept without understanding it.",
            vec![(
                row(RowKind::Unrecognized {
                    what: "system/hook_progress".into(),
                    summary: "a hook reported progress".into(),
                }),
                CLOSED,
            )],
        ),
    ]
}

// --- on the core's screens ---------------------------------------------------

/// The size a whole screen is drawn at.
const SCREEN: (u16, u16) = (100, 30);

/// A chat in `theme` whose agent, at work, is asking: long enough ago that
/// the ask has the keys.
fn asking(theme: Theme, asks: &[wire::claude_ask::Body]) -> Box<Seen> {
    let mut w = app_world::World::new(1);
    let here = w.machine("studio");
    // A world is large: on the heap, so a thread's stack holds many.
    let mut seen = Box::new(Seen::with(w, here, app_term::TermConfig::default(), theme));
    seen.resize(SCREEN.0, SCREEN.1);
    let agent = seen.agent("fix-login");
    seen.open(&agent);
    seen.here
        .say(&agent, "Make the relay retry after a dropped link.");
    seen.w.settle();
    for (n, ask) in asks.iter().enumerate() {
        seen.here
            .agent_asks(&agent, &format!("ask-{n}"), ask.clone());
    }
    seen.w.advance(600);
    seen
}

fn to_run(command: &str, why: &str) -> ClaudePermissionAsk {
    ClaudePermissionAsk {
        tool_name: "Bash".to_owned(),
        input: Some(ClaudeToolInput {
            subject: command.to_owned(),
            of: Some(Of::Shell(ShellInput {
                description: why.to_owned(),
            })),
        }),
        ..Default::default()
    }
}

fn option(label: &str, description: &str) -> QuestionOption {
    QuestionOption {
        label: label.to_owned(),
        description: description.to_owned(),
        ..Default::default()
    }
}

fn question(header: &str, words: &str, options: Vec<QuestionOption>) -> Question {
    Question {
        header: header.to_owned(),
        question: words.to_owned(),
        options,
        allow_other: true,
        ..Default::default()
    }
}

fn questions(each: Vec<Question>) -> Ask {
    Ask::Question(QuestionAsk { questions: each })
}

fn which_store() -> Question {
    let mut sqlite = option("SQLite", "One file beside the daemon; what the tests use.");
    sqlite.recommended = true;
    question(
        "Store",
        "Where should the relay keep its retry budget?",
        vec![
            sqlite,
            option("Postgres", "The shared database the cloud runs."),
        ],
    )
}

const SCHEMA: &str = r#"{"type":"object","required":["name"],"properties":{
    "name":{"type":"string","minLength":3,"title":"Printer name"},
    "copies":{"type":"integer","default":2,"maximum":5},
    "loud":{"type":"boolean","default":true},
    "size":{"enum":["small","large"]}}}"#;

/// Every ask, each in the box that takes the composer's place, on a whole
/// chat screen.
fn asks(theme: Theme) -> Vec<(&'static str, &'static str, Box<Seen>)> {
    let mut out = Vec::new();
    let mut command = to_run(
        "cargo test -p relay -- --retries 3",
        "Runs the relay's tests",
    );
    command.reason = "The retry path changed.".to_owned();
    command.scopes = vec![wire::ClaudeGrant {
        rules: vec!["Bash(cargo test:*)".to_owned()],
        destination: wire::ScopeDestination::LocalSettings as i32,
        ..Default::default()
    }];
    out.push((
        "ask_command",
        "A command permission in the composer's box: the command and why, the scope it offers stated as what happens, and the refusals; one of three waiting.",
        asking(
            theme,
            &[
                Ask::Permission(command),
                Ask::Permission(to_run("git status", "")),
                Ask::Permission(to_run("ls", "")),
            ],
        ),
    ));
    let edit = ClaudePermissionAsk {
        tool_name: "Edit".to_owned(),
        input: Some(ClaudeToolInput {
            subject: "crates/relay/src/link.rs".to_owned(),
            of: Some(Of::Edit(wire::EditInput {
                replacements: vec![wire::Replacement {
                    old: "        self.dial()?;\n".to_owned(),
                    new: "        for attempt in 0..self.retries {\n            if self.dial().is_ok() {\n                return Ok(());\n            }\n            sleep(backoff(attempt));\n        }\n".to_owned(),
                }],
                ..Default::default()
            })),
        }),
        ..Default::default()
    };
    out.push((
        "ask_edit",
        "A file edit permission with its counts and diff.",
        asking(theme, &[Ask::Permission(edit)]),
    ));
    let tool = ClaudePermissionAsk {
        tool_name: "mcp__github__create_issue".to_owned(),
        server: "github".to_owned(),
        input: Some(ClaudeToolInput {
            subject: String::new(),
            of: Some(Of::Other(wire::OtherToolInput {
                json: br#"{"title":"Relay drops links","labels":["bug"]}"#.to_vec(),
            })),
        }),
        ..Default::default()
    };
    out.push((
        "ask_tool",
        "A tool-server permission with its arguments.",
        asking(theme, &[Ask::Permission(tool)]),
    ));
    out.push((
        "ask_question_single",
        "One pick-one question with the recommended option named and Something else.",
        asking(theme, &[questions(vec![which_store()])]),
    ));
    let mut many = question(
        "Checks",
        "Which checks should run before it lands?",
        vec![
            option("Unit tests", ""),
            option("Clippy", ""),
            option("The link journeys", "Slow: a real relay on this machine."),
        ],
    );
    many.multi_select = true;
    out.push((
        "ask_question_multi",
        "One multi-select question: square boxes before any pick.",
        asking(theme, &[questions(vec![many.clone()])]),
    ));
    let when = question(
        "When",
        "When should it give up?",
        vec![option("After 5 s", ""), option("Never", "")],
    );
    out.push((
        "ask_questions_steps",
        "Several questions: the header chips are the steps, the first open.",
        asking(theme, &[questions(vec![which_store(), many, when.clone()])]),
    ));
    let mut previews = which_store();
    previews.options[0].preview =
        "[relay]\nstore = \"sqlite\"\npath = \"~/.amux/relay.db\"".to_owned();
    previews.options[1].preview =
        "[relay]\nstore = \"postgres\"\nurl = \"postgres://cloud/relay\"".to_owned();
    out.push((
        "ask_question_previews",
        "A question with previews: the highlighted option's preview beside the options.",
        asking(theme, &[questions(vec![previews])]),
    ));
    let mut secret = question("Token", "The staging relay's token?", Vec::new());
    secret.secret = true;
    let mut seen = asking(theme, &[questions(vec![secret])]);
    seen.typed("hunter2");
    out.push((
        "ask_question_secret",
        "A question whose answer is secret: typed characters show as bullets.",
        seen,
    ));
    let plan = Ask::Plan(wire::PlanAsk {
        choices: vec![
            wire::PlanChoice::Start as i32,
            wire::PlanChoice::StartSwitching as i32,
            wire::PlanChoice::KeepPlanning as i32,
        ],
        switch_permission: "acceptEdits".to_owned(),
    });
    out.push((
        "ask_plan",
        "A plan to approve, approve switching to the permission the agent offers, or send back with a note.",
        asking(theme, &[plan]),
    ));
    let mut seen = asking(theme, &[questions(vec![which_store()])]);
    seen.click_on("o add a note");
    seen.typed("Keep it beside the journal");
    out.push((
        "ask_question_note",
        "A question's note being typed under its options; Skip and Reply instead below.",
        seen,
    ));
    let mut seen = asking(theme, &[questions(vec![which_store()])]);
    seen.code(KeyCode::Down);
    seen.code(KeyCode::Down);
    seen.code(KeyCode::Down);
    out.push((
        "ask_question_skip",
        "Skip walked to: Enter leaves the question unanswered.",
        seen,
    ));
    let mut seen = asking(theme, &[questions(vec![which_store()])]);
    seen.click_on("w reply instead");
    seen.typed("Neither: keep it in memory for now.");
    out.push((
        "ask_question_reply",
        "Reply instead open and typed in: Enter sends the words in place of answers.",
        seen,
    ));
    let mut seen = asking(theme, &[questions(vec![which_store(), when])]);
    seen.press('1');
    seen.click_on("o add a note");
    seen.typed("Ask me again tomorrow");
    seen.click_on("s skip");
    out.push((
        "ask_questions_review_skipped",
        "The review after answering one question and skipping the next with a note on it: the skip reads skipped, and the answers go.",
        seen,
    ));
    let form = Ask::Form(wire::FormAsk {
        server: "printer".to_owned(),
        message: "How should it print the report?".to_owned(),
        schema_json: SCHEMA.as_bytes().to_vec(),
    });
    out.push((
        "ask_form",
        "A form from a tool server, a field at a time in the server's order, to submit or decline.",
        asking(theme, &[form]),
    ));
    let link = |url: &str| {
        Ask::Link(wire::LinkAsk {
            server: "github".to_owned(),
            message: "Sign in to GitHub to let the agent open issues.".to_owned(),
            url: url.to_owned(),
        })
    };
    out.push((
        "ask_link",
        "A tool server asking to open a link.",
        asking(
            theme,
            &[link(
                "https://github.com/login/oauth/authorize?client_id=amux",
            )],
        ),
    ));
    out.push((
        "ask_link_local",
        "A tool server's link to a page on the agent's own device.",
        asking(theme, &[link("http://localhost:8765/callback")]),
    ));
    let mut seen = asking(theme, &[]);
    let agent = seen.here.agents()[0].clone();
    seen.here.agent_asks_the_unknown(&agent, "unknown");
    seen.w.advance(600);
    out.push((
        "ask_unknown",
        "The escape from an ask this build cannot read: ctrl+x interrupts the turn.",
        seen,
    ));
    let mut seen = asking(
        theme,
        &[Ask::Permission(to_run("rm -r build", "Clears the build"))],
    );
    let agent = seen.here.agents()[0].clone();
    let held = seen.w.hold_request(&seen.app, Kind::SendInput, &agent);
    seen.press('1');
    seen.w.until_held(&held);
    out.push((
        "ask_sending",
        "An answer on its way: the box says so and takes no second answer.",
        seen,
    ));
    let mut seen = asking(
        theme,
        &[Ask::Permission(to_run("rm -r build", "Clears the build"))],
    );
    let held = seen.w.hold_request(&seen.app, Kind::SendInput, &agent);
    seen.press('1');
    seen.w.until_held(&held);
    seen.w.lose(held);
    seen.w.settle();
    out.push((
        "ask_not_confirmed",
        "An answer that was sent but never confirmed, with r to resend and d to discard.",
        seen,
    ));
    out.push((
        "ask_rejected",
        "An answer refused because the agent's device is away, with why.",
        rejected(theme),
    ));
    out
}

/// An answer to an agent on another device, given while that device is
/// out of reach.
fn rejected(theme: Theme) -> Box<Seen> {
    let mut w = app_world::World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    let mut seen = Box::new(Seen::with(
        w,
        laptop,
        app_term::TermConfig::default(),
        theme,
    ));
    seen.resize(SCREEN.0, SCREEN.1);
    let agent = studio.agent_in("fix-login", "/");
    seen.w.settle();
    seen.open(&agent);
    studio.say(&agent, "Make the relay retry after a dropped link.");
    studio.agent_asks(
        &agent,
        "one",
        Ask::Permission(to_run("rm -r build", "Clears the build")),
    );
    seen.w.advance(600);
    seen.w.cut(studio, laptop);
    seen.w.advance(60_000);
    seen.press('1');
    seen
}

/// A terminal in `theme`, the size of [`SCREEN`], on a device of its own.
fn screen(theme: Theme) -> Box<Seen> {
    let mut w = app_world::World::new(1);
    let here = w.machine("studio");
    let mut seen = Box::new(Seen::with(w, here, app_term::TermConfig::default(), theme));
    seen.resize(SCREEN.0, SCREEN.1);
    seen
}

/// A terminal on a laptop, opening an agent that runs on a paired studio.
fn far(theme: Theme) -> (Box<Seen>, app_world::Machine, ui_state::AgentKey) {
    let mut w = app_world::World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    let mut seen = Box::new(Seen::with(
        w,
        laptop,
        app_term::TermConfig::default(),
        theme,
    ));
    seen.resize(SCREEN.0, SCREEN.1);
    // Another device's folder is drawn as that device names it: one that
    // is the same wherever the test runs.
    let agent = studio.agent_in("fix-login", "/");
    seen.w.settle();
    studio.say(&agent, "Make the relay retry after a dropped link.");
    studio.agent_says(
        &agent,
        "The relay retries now, backing off up to five seconds.",
    );
    seen.w.settle();
    seen.open(&agent);
    (seen, studio, agent)
}

/// A chat whose agent said its piece, the agent set up as `stands` says.
fn standing(theme: Theme, provider: &str, stands: &wire::Snapshot) -> Box<Seen> {
    let mut seen = screen(theme);
    let agent = seen.here.agent_of(provider, "fix-login", "~");
    seen.here
        .say(&agent, "Make the relay retry after a dropped link.");
    seen.here.agent_says(
        &agent,
        "The relay retries now, backing off up to five seconds.",
    );
    seen.here.agent_stands(&agent, stands);
    seen.w.settle();
    seen.open(&agent);
    seen
}

fn runs_on(model: &str, effort: &str, permission: &str) -> wire::Snapshot {
    let mut stands = wire::Snapshot::default();
    stands.status_mut().settings = Some(wire::AgentSettings {
        model: Some(model.to_owned()),
        effort: Some(effort.to_owned()),
        permission: Some(permission.to_owned()),
        mode: None,
    });
    stands
}

/// A repository with work in it, and an agent working there.
fn repository(theme: Theme) -> (Box<Seen>, ui_state::AgentKey) {
    let mut seen = screen(theme);
    let lines: Vec<String> = (1..=40).map(|n| format!("    step({n});")).collect();
    let body = format!("fn dial() {{\n{}\n}}\n", lines.join("\n"));
    seen.here.write("relay/src/link.rs", &body);
    seen.here
        .write("relay/README.md", "# relay\n\nKeeps links up.\n");
    seen.here.repo("relay");
    let agent = seen.here.agent_in("fix-login", "~/relay");
    seen.here
        .say(&agent, "Make the relay retry after a dropped link.");
    seen.here.agent_says(
        &agent,
        "The relay retries now, backing off up to five seconds.",
    );
    seen.w.settle();
    seen.open(&agent);
    (seen, agent)
}

/// What stands on the core's screens besides the asks: home, the composer
/// in each state that changes it, the chat's controls, Files and Review.
fn screens(theme: Theme) -> Vec<(&'static str, &'static str, Box<Seen>)> {
    let mut out = Vec::new();
    out.push(("home_rows", "Home with a row in each state the devices in memory reach: a question under Needs you, an agent at work, one idle with what it last said, one whose program exited, one on a device that is away, and settled agents unfolded.", home_rows(theme)));
    let (mut seen, studio, _) = far(theme);
    seen.typed("Then run the link journeys");
    let laptop = seen.here;
    seen.w.cut(studio, laptop);
    seen.w.advance(60_000);
    out.push(("composer_detached", "A chat whose device is away: the rows stay, and so does the draft, which waits until the device is back.", seen));
    let (mut seen, studio, _) = far(theme);
    seen.typed("Then run the link journeys");
    studio.unpair(seen.here);
    seen.w.settle();
    out.push(("composer_detached_revoked", "A chat whose device was unpaired: the rows and the draft stay, and it says why nothing can be sent.", seen));
    let mut seen = screen(theme);
    let agent = seen.agent("fix-login");
    seen.here
        .say(&agent, "Make the relay retry after a dropped link.");
    seen.here
        .agent_does(&agent, &[app_world::Step::Exit { code: 0 }]);
    seen.w.advance(5_000);
    seen.open(&agent);
    let mut empty = screen(theme);
    let gone = empty.agent("fix-login");
    empty
        .here
        .say(&gone, "Make the relay retry after a dropped link.");
    empty
        .here
        .agent_does(&gone, &[app_world::Step::Exit { code: 0 }]);
    empty.w.advance(5_000);
    empty.open(&gone);
    seen.typed("Pick up where you left off");
    out.push((
        "composer_exited",
        "An agent whose program exited, with a draft: Enter resumes it with the draft.",
        seen,
    ));
    out.push((
        "composer_exited_empty",
        "An agent whose program exited, nothing typed: Enter resumes it.",
        empty,
    ));
    let signed_out = wire::Snapshot {
        sign_in: Some(wire::SignIn {
            state: wire::SignInState::Failed as i32,
            message: "unexpected status 401 Unauthorized: Missing bearer or basic authentication in header".to_owned(),
            ..Default::default()
        }),
        ..Default::default()
    };
    out.push(("composer_signed_out_codex", "Codex refused its sign-in: above a composer that still sends, a notice says so, with the provider's words why and how to sign in on the agent's device.", standing(theme, "codex", &signed_out)));
    out.push((
        "chat_controls_claude",
        "A Claude agent's chat: its model, effort and permission on the composer's edge.",
        standing(
            theme,
            "claude",
            &runs_on("claude-sonnet-5", "high", "default"),
        ),
    ));
    out.push((
        "chat_controls_codex",
        "A Codex agent's chat: its model, effort and permission on the composer's edge.",
        standing(theme, "codex", &runs_on("gpt-5.5", "medium", "auto")),
    ));
    let (mut seen, _) = repository(theme);
    seen.chord('f');
    out.push((
        "files_tree",
        "Files open beside a chat: the agent's folder as a tree.",
        seen,
    ));
    let (mut seen, _) = repository(theme);
    seen.chord('f');
    seen.press('f');
    out.push(("files_full", "Files with the window to itself.", seen));
    let (mut seen, _) = repository(theme);
    seen.chord('f');
    seen.click_on("src");
    seen.click_on("link.rs");
    out.push((
        "files_file",
        "A file open from Files, its lines numbered and coloured.",
        seen,
    ));
    let (mut seen, studio, _) = far(theme);
    let laptop = seen.here;
    seen.w.cut(studio, laptop);
    seen.w.advance(60_000);
    seen.chord('f');
    out.push((
        "files_offline",
        "Files for an agent whose device cannot be reached.",
        seen,
    ));
    let (mut seen, _) = repository(theme);
    seen.chord('r');
    out.push((
        "review_empty",
        "Review with nothing changed since the base.",
        seen,
    ));
    let (mut seen, agent) = repository(theme);
    let mut lines: Vec<String> = (1..=40).map(|n| format!("    step({n});")).collect();
    lines[2] = "    retry(step(3));".to_owned();
    lines[36] = "    retry(step(37));".to_owned();
    seen.here.write(
        "relay/src/link.rs",
        &format!("fn dial() {{\n{}\n}}\n", lines.join("\n")),
    );
    seen.here.write(
        "relay/src/backoff.rs",
        "pub fn backoff(attempt: u32) -> u64 {\n    200 << attempt.min(5)\n}\n",
    );
    seen.here.agent_says(&agent, "Two retries and a backoff.");
    seen.w.settle();
    seen.chord('r');
    out.push(("review_first_look", "Review over a diff of two files: a new one, and one changed in two places with the lines between them hidden.", seen));
    type Story = fn(Theme) -> crate::stories::Shown;
    use crate::stories::chats;
    let stories: [(&'static str, &'static str, Story); 7] = [
        (
            "review_beside",
            "Review beside the chat, holding the keys: the rule beside it brightened, its size and close keys on the title, and the keys for the line the cursor is on below.",
            chats::review_beside,
        ),
        (
            "review_page",
            "Review at full size with a draft comment: the title counts the draft, and the keys row offers sending it.",
            chats::review_page,
        ),
        (
            "review_since_last",
            "Review on Since your last review: the two views to switch between, earlier comments sent, outdated and folded, and a draft on a new line.",
            chats::review_since_last,
        ),
        (
            "review_drafts_stale",
            "The code changed under a draft: the review says so with r refresh, and the composer's chip says the comments were written on older code.",
            chats::review_drafts_stale,
        ),
        (
            "review_round",
            "After a review is sent: the chat with the agent's answer to it.",
            chats::review_round,
        ),
        (
            "review_offer",
            "The lines hidden between two changes: the ones above folded to a count, twenty more below.",
            chats::review_offer,
        ),
        (
            "files_refused",
            "Files in a home folder, where some folders say why they have nothing to show and others are empty or still being read.",
            chats::files_refused,
        ),
    ];
    for (name, shows, story) in stories {
        let mut seen = story(theme).seen;
        seen.resize(SCREEN.0, 34);
        out.push((name, shows, seen));
    }
    // Wide enough for the column beside the diff.
    let wide: [(&'static str, &'static str, Story); 2] = [
        (
            "review_full",
            "The review with the window to itself: the change's files beside the diff, each with the functions and types changed in it, the one being read marked.",
            chats::review_full,
        ),
        (
            "review_search",
            "A search of the change from /: the files, functions and types, and changed lines found, beside the diff.",
            chats::review_search,
        ),
    ];
    for (name, shows, story) in wide {
        let mut seen = story(theme).seen;
        seen.resize(130, 34);
        out.push((name, shows, seen));
    }
    out
}

/// Home with a row in each state the devices in memory reach.
fn home_rows(theme: Theme) -> Box<Seen> {
    let mut w = app_world::World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    let mut seen = Box::new(Seen::with(
        w,
        studio,
        app_term::TermConfig::default(),
        theme,
    ));
    seen.resize(SCREEN.0, 40);
    let asking = seen.agent("fix-login");
    seen.here.say(&asking, "Make the relay retry.");
    seen.here.agent_asks(
        &asking,
        "one",
        Ask::Permission(to_run("cargo test -p relay", "")),
    );
    let working = seen.agent("tidy-docs");
    seen.here.say(&working, "Tidy the docs.");
    seen.here.agent_does(
        &working,
        &[app_world::Step::Text {
            chunks: vec!["Reading the guide…".to_owned()],
        }],
    );
    let idle = seen.agent("plan-sync");
    seen.here.say(&idle, "Plan the sync.");
    seen.here.agent_says(&idle, "The plan is in notes/sync.md.");
    let exited = seen.agent("bench-it");
    seen.here.say(&exited, "Bench the relay.");
    seen.here
        .agent_does(&exited, &[app_world::Step::Exit { code: 1 }]);
    let away = laptop.agent_in("on-laptop", "/");
    seen.w.settle();
    seen.w.cut(studio, laptop);
    seen.w.advance(60_000);
    let done = seen.agent("old-work");
    seen.here.agent_says(&done, "Done.");
    seen.w.settle();
    seen.open(&done);
    seen.chord('x');
    seen.w.settle();
    seen.code(KeyCode::Esc);
    seen.fleet(app_core::fleet::FleetAct::Fold {
        section: app_core::SectionKind::Closed,
        folded: false,
    });
    let _ = away;
    seen
}
