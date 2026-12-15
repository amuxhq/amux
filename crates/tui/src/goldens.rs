//! The chat's pieces as component goldens: every row kind as the feed
//! draws it, from authored rows, and the queued prompts. Rows are drawn by
//! the same functions a chat draws them with, from values a session would
//! hand over, so one drawing of each is the whole claim; the pieces that
//! stand on the core's screens are drawn from devices in memory instead.
//!
//! The component goldens and the PNG renderer both draw this set.

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use ui_view::{
    AnswerView, AskBody, AskRow, AttachmentView, CallPhase, Decision, DecisionView, ExploreVerb,
    FileChangeView, FilePatch, FileRow, Granted, HunkStart, LineKind, Offline, OptionView,
    PatchHead, PatchHunk, PatchLine, PermissionGrant, PlanVerdict, ProsePart, QuestionView,
    QueuedRow, Refusal, Resolution, Row, RowKind, Scope, Segment, TurnEnding,
};
use wire::{BlobRef, BoundaryKind, EnvelopeKind, SendState};

use crate::chat::composer::QueueEntry;
use crate::chat::feed;
use crate::chat::rows::{RowFacts, row_lines};
use crate::theme::Theme;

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

/// Rows the home component is drawn at: tall enough for a blank line
/// between rows.
const HOME_HEIGHT: u16 = 48;

/// Home over an authored fleet: one agent in each state, with what its


/// A finished turn's line, as the feed carries it.
fn line_of(outcome: TurnEnding, duration_ms: Option<i64>) -> ui_view::TurnLine {
    ui_view::TurnLine {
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
        closing: (!closing.is_empty()).then(|| ui_view::TurnClosing {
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
            verb: ui_view::ExploreVerb::Read,
            subject,
            ..
        } => Some(ui_view::FileLink::whole(subject)),
        _ => None,
    };
    Row {
        id: "k".into(),
        order: 1,
        at_ms: written_at(),
        kind,
        run: None,
        placement: ui_view::Placement::Own,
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
fn group_of(open: bool) -> ui_view::SubagentGroup {
    ui_view::SubagentGroup {
        first: "call-1".into(),
        agents: (1..=4)
            .map(|n| wire::ByteKey(format!("sub-{n}").into_bytes()))
            .collect(),
        open,
    }
}

/// How the fleet holds authored subagent `n`: at work, waiting on you,
/// done, stopped, failed.
fn authored_agent(id: &[u8]) -> Option<ui_view::OpenedAgent> {
    let n: usize = std::str::from_utf8(id)
        .ok()?
        .strip_prefix("sub-")?
        .parse()
        .ok()?;
    let phase = match n {
        1 => ui_state::PhaseView::Working,
        2 => ui_state::PhaseView::NeedsYou,
        3 => ui_state::PhaseView::Exited {
            cause: ui_view::ExitCause::Finished,
        },
        4 => ui_state::PhaseView::Exited {
            cause: ui_view::ExitCause::Ended,
        },
        _ => ui_state::PhaseView::Exited {
            cause: ui_view::ExitCause::Failed("the provider ended it".into()),
        },
    };
    let standing = ui_view::AgentStanding::of_phase(&phase);
    Some(ui_view::OpenedAgent {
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
    ui_view::prose_parts(vec![Segment::Text(words.into())], false)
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
            .map(|group| crate::chat::rows::GroupLine {
                state: ui_view::GroupState {
                    agents: 4,
                    running: 1,
                    needs_you: 1,
                    finished: 1,
                    ended: 1,
                    ..ui_view::GroupState::default()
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
        header_runs: ui_view::inline_runs(if multi { "Logging" } else { "Rollout" }),
        question_runs: ui_view::inline_runs(if multi {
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
        picked_runs: picked.iter().map(|s| ui_view::inline_runs(s)).collect(),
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
                        text: ui_view::prose_parts(
                            vec![
                            Segment::Text("Why does the fleet flicker? See ".into()),
                            Segment::Attachment(AttachmentView::Image(image.clone())),
                            Segment::Text(" and my notes ".into()),
                            Segment::Attachment(AttachmentView::SentReview {
                                comments: 2,
                                review: ui_view::SentReviewRef {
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
                        body: ui_view::Markdown::parse("Collapse the pairing failures into one error.", false),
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
                        body: ui_view::Markdown::parse("Rename every wire code.", false),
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
                    row(RowKind::TurnLine(ui_view::TurnLine {
                        work: false,
                        ..line_of(TurnEnding::Completed, Some(4_000))
                    })),
                    CLOSED,
                ),
                (
                    Row {
                        kind: RowKind::TurnLine(ui_view::TurnLine {
                            open: true,
                            ..line_of(TurnEnding::Completed, Some(91_000))
                        }),
                        ..row(RowKind::Hidden)
                    },
                    CLOSED,
                ),
                (
                    Row {
                        kind: RowKind::TurnLine(ui_view::TurnLine {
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
                        kind: RowKind::TurnLine(ui_view::TurnLine {
                            unreachable: true,
                            ..line_of(TurnEnding::Completed, Some(91_000))
                        }),
                        ..row(RowKind::Hidden)
                    },
                    CLOSED,
                ),
                (
                    Row {
                        kind: RowKind::TurnLine(ui_view::TurnLine {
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
                    ui_view::NoticeReason::Agent,
                    ui_view::NoticeSeverity::Info,
                    "Indexed 1,204 files",
                    "",
                ),
                (
                    ui_view::NoticeReason::Agent,
                    ui_view::NoticeSeverity::Warning,
                    "Rate limited",
                    "Retrying in 20 seconds.",
                ),
                (
                    ui_view::NoticeReason::MaxTokens,
                    ui_view::NoticeSeverity::Warning,
                    "",
                    "",
                ),
                (
                    ui_view::NoticeReason::Agent,
                    ui_view::NoticeSeverity::Error,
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
                        text: ui_view::prose_parts(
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
