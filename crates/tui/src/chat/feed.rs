//! The chat's feed, one turn at a time: your message as a tinted block, the
//! agent's text in the reading ink, and each run of its tool steps folded
//! to one faint line between them, keeping in view a failure its turn left
//! unresolved. A run opens to its steps, one line each, and a step opens to
//! its detail. A run still under way shows its newest step and any still
//! running, under a line of what the rest did, so the person sees what the
//! agent is doing now, and folds once the agent speaks again. A command the
//! agent described reads as its description, the command faint under it.
//!
//! Two columns carry everything, as on home: markers and the rail that joins
//! a run's steps sit on the left edge, words on the column after it.
//! Rows that are neither text nor a step (asks, errors, boundaries) keep
//! their own drawing from [`super::rows`].

use std::collections::BTreeMap;

use app_core::{
    AnswerView, AskRow, CallPhase, ChildAction, DecisionView, ExitCause, FileChangeView, FileRow,
    GroupState, OpenedAgent, PlanVerdict, QuestionView, Resolution, Row, RowKind, Run, RunCounts,
    TurnClosing, TurnEnding, TurnLine,
};
use ratatui::layout::Size;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ui_format::{AttachmentView, FileLink, Markdown, ProsePart, Segment};
use ui_state::{AgentKey, Key, PhaseView};
use wire::BlobRef;

use super::rows::{
    self, GroupLine, RowFacts, RowShape, call_verb, chip, detail, explore_verb, markdown_linked,
    patch_gutter, patch_lines, segment_rows, state_meta,
};
use super::selection::{Join, LineText};
use crate::dotted::DOTTED;
use crate::markdown::LinkTo;
use crate::text::{self, first_line, pad_to, push, push_right};
use crate::theme::Theme;

/// The left edge: markers, and the rail joining a run's steps.
const EDGE: usize = 2;
/// Where words start.
pub(crate) const WORDS: usize = 4;
/// Where a step's detail starts, under its words.
const DETAIL: usize = 6;
/// Lines of a step's detail before it is cut with a count.
const DETAIL_LINES: usize = 12;

/// What a click on a feed line does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedHit {
    /// Fold or unfold the run this step sits in.
    Run(Key),
    /// Open or close a step's detail.
    Step(Key),
    /// Open a link in the agent's text.
    Link(String),
    /// Open a file the agent named, beside the chat.
    File(FileLink),
    /// Open an attachment in its own app.
    Attachment(BlobRef),
    /// Open the round a sent review closed; `text` is what the agent read,
    /// shown when its host no longer holds the round.
    Round {
        review: ui_format::SentReviewRef,
        text: String,
    },
    /// One line of an image's thumbnail, `row` lines below the top of the
    /// `room` it takes.
    Thumbnail { blob: BlobRef, room: Size, row: u16 },
    /// Open the chat of the agent a call started.
    Agent(AgentKey),
    /// Fold or unfold the group of subagents this call belongs to.
    Group(Key),
    /// Open or fold a finished turn, or the running turn's earlier work,
    /// by the turn's id.
    Turn(u64),
}

impl From<LinkTo> for FeedHit {
    fn from(link: LinkTo) -> FeedHit {
        match link {
            LinkTo::Url(url) => FeedHit::Link(url),
            LinkTo::File(file) => FeedHit::File(file),
        }
    }
}

/// Clickable places on one feed line: column ranges, `None` for the whole
/// line.
pub type LineHits = Vec<(Option<(usize, usize)>, FeedHit)>;

/// Where a row sits among the runs.
#[derive(Clone, Debug)]
pub enum Placement {
    /// Not in a run.
    Plain,
    /// The one line a folded run draws, on its newest step; that step
    /// follows on its own line when the run keeps it as a failure.
    Folded {
        run: Run,
        counts: RunCounts,
        kept: bool,
    },
    /// A failed step its turn left unresolved, in view in a folded or
    /// hidden run.
    Failed,
    /// A call that opens an agent: not a step, so in no run. It draws a
    /// folded group's one line when [`RowFacts::group`] says so; `joined`
    /// keeps an open group's next call right under it.
    Call { joined: bool },
    /// A step drawn on its own line.
    Step {
        /// The run's line drawn above this, its first drawn step.
        header: Option<Header>,
        /// Another step of the run follows.
        joined: bool,
        /// The step under way right now.
        current: bool,
    },
}

/// The line above an open or live run's first drawn step.
#[derive(Clone, Debug)]
pub struct Header {
    pub run: Run,
    /// Open: what all the run's steps did, and the line folds the run
    /// again. Otherwise the run is under way and these are what the steps
    /// not drawn did, and the line opens it.
    pub counts: RunCounts,
    pub open: bool,
}

/// One row's lines and, for each line, what clicking along it does.
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    pub lines: Vec<Line<'static>>,
    pub hits: Vec<LineHits>,
    /// How the lines that are more than their ink read when copied, by
    /// line; any other reads as drawn.
    copy: BTreeMap<usize, LineText>,
}

impl Drawn {
    /// How each line reads when copied.
    pub fn line_text(&self) -> Vec<LineText> {
        self.lines
            .iter()
            .enumerate()
            .map(|(at, line)| {
                self.copy
                    .get(&at)
                    .copied()
                    .unwrap_or_else(|| LineText::of(line))
            })
            .collect()
    }

    fn line(&mut self, line: Line<'static>) {
        self.lines.push(line);
        self.hits.push(Vec::new());
    }

    fn hit_line(&mut self, line: Line<'static>, hit: FeedHit) {
        self.lines.push(line);
        self.hits.push(vec![(None, hit)]);
    }

    fn blank(&mut self) {
        self.line(Line::default());
    }

    /// The lines a thumbnail is drawn over, at `column`.
    fn thumbnail(&mut self, blob: &BlobRef, room: Size, column: usize) {
        for (line, hits) in thumbnail_lines(blob, room, column) {
            self.lines.push(line);
            self.hits.push(hits);
        }
    }
}

/// The most columns and rows a picture's thumbnail takes in the feed.
pub const THUMBNAIL_MOST: Size = Size::new(40, 10);

/// The columns and rows this image's thumbnail takes, on a terminal whose
/// cells are `cell` pixels: the image's own shape, no larger than it is. The
/// room is known before the image is here, so nothing moves as it lands.
/// None without a cell size, where the terminal draws no images, and for an
/// image too big to fetch unasked or of no known size, which stay chips.
fn thumbnail_room(blob: &BlobRef, cell: Option<Size>) -> Option<Size> {
    let cell = cell?;
    if blob.size > ui_format::THUMBNAIL_SIZE_LIMIT || blob.width == 0 || blob.height == 0 {
        return None;
    }
    let (width, height) = (f64::from(blob.width), f64::from(blob.height));
    let (across, down) = (f64::from(cell.width), f64::from(cell.height));
    let most = THUMBNAIL_MOST;
    let scale = (f64::from(most.width) * across / width)
        .min(f64::from(most.height) * down / height)
        .min(1.0);
    let cells = |pixels: f64, cell: f64, most: u16| ((pixels / cell).ceil() as u16).clamp(1, most);
    Some(Size::new(
        cells(width * scale, across, most.width),
        cells(height * scale, down, most.height),
    ))
}

fn thumbnail_lines(blob: &BlobRef, room: Size, column: usize) -> Vec<(Line<'static>, LineHits)> {
    (0..room.height)
        .map(|row| {
            let span = (column, column + usize::from(room.width));
            let hit = FeedHit::Thumbnail {
                blob: blob.clone(),
                room,
                row,
            };
            (Line::default(), vec![(Some(span), hit)])
        })
        .collect()
}

/// A chip's clicks, by the columns a line's shape found.
fn chip_hits(opening: rows::OpeningChips) -> LineHits {
    opening
        .into_iter()
        .map(|(from, to, opened)| {
            let hit = match opened {
                rows::Opened::Attachment(blob) => FeedHit::Attachment(blob),
                rows::Opened::Round { review, text } => FeedHit::Round { review, text },
            };
            (Some((from, to)), hit)
        })
        .collect()
}

/// "1 line", "12 lines".
pub(crate) fn lines_words(lines: u32) -> String {
    match lines {
        1 => "1 line".to_owned(),
        n => format!("{n} lines"),
    }
}

/// "Read 3 files, edited 2 files, ran 4 commands": what a run's steps did,
/// always in this order, with "+" on each count when the run continues
/// below what the window holds, and with no numbers at all ("Read files,
/// ran commands") when the running turn's unread earlier work cuts it.
pub fn counts_words(counts: &RunCounts, run: &Run) -> String {
    let clauses = app_core::run_clauses(counts, run);
    let format_part = |count: app_core::RunCount, verb: &str, one: &str, many: &str| match count {
        app_core::RunCount::Uncounted => format!("{verb} {many}"),
        app_core::RunCount::AtLeast(n) => format!("{verb} {n}+ {many}"),
        app_core::RunCount::Exact(1) => format!("{verb} 1 {one}"),
        app_core::RunCount::Exact(n) => format!("{verb} {n} {many}"),
    };
    let parts: Vec<String> = clauses
        .into_iter()
        .map(|clause| match (clause.kind, clause.count) {
            (app_core::RunClauseKind::Reads, c) => format_part(c, "read", "file", "files"),
            (app_core::RunClauseKind::Edits, c) => format_part(c, "edited", "file", "files"),
            (app_core::RunClauseKind::Commands, c) => format_part(c, "ran", "command", "commands"),
            (app_core::RunClauseKind::Searches, app_core::RunCount::Uncounted) => {
                "searched".to_owned()
            }
            (app_core::RunClauseKind::Searches, app_core::RunCount::Exact(1)) => {
                "searched once".to_owned()
            }
            (app_core::RunClauseKind::Searches, c) => format_part(c, "searched", "time", "times"),
            (app_core::RunClauseKind::Lists, c) => format_part(c, "listed", "folder", "folders"),
            (app_core::RunClauseKind::Fetches, c) => format_part(c, "fetched", "page", "pages"),
            (app_core::RunClauseKind::OtherTools, c) => format_part(c, "used", "tool", "tools"),
            (app_core::RunClauseKind::Subagents, c) => {
                format_part(c, "started", "subagent", "subagents")
            }
            (app_core::RunClauseKind::Asked, c) => {
                let of = clause.of.as_deref().unwrap_or_default();
                match c {
                    app_core::RunCount::Uncounted | app_core::RunCount::Exact(0 | 1) => {
                        format!("asked {of}")
                    }
                    app_core::RunCount::Exact(2) => format!("asked {of} twice"),
                    c => format_part(c, &format!("asked {of}"), "time", "times"),
                }
            }
            (app_core::RunClauseKind::Denied, c) => format_part(c, "denied", "step", "steps"),
            (app_core::RunClauseKind::Steps, c) => format_part(c, "took", "step", "steps"),
        })
        .collect();
    let words = parts.join(", ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// A row's lines in the feed. `expanded` opens a step's detail.
pub fn row_lines(
    row: &Row,
    placement: &Placement,
    expanded: bool,
    facts: &RowFacts,
    width: usize,
    theme: Theme,
) -> Option<Drawn> {
    let mut drawn = Drawn::default();
    match placement {
        Placement::Folded { run, counts, kept } => {
            folded(&mut drawn, run, counts, width, theme);
            if *kept {
                failure(&mut drawn, row, width, theme);
            }
            drawn.blank();
        }
        Placement::Failed => failure(&mut drawn, row, width, theme),
        Placement::Step {
            header,
            joined,
            current,
        } => {
            if let Some(header) = header {
                header_line(&mut drawn, header, width, theme);
            }
            step(&mut drawn, row, expanded, *current, facts, width, theme)?;
            if !joined {
                drawn.blank();
            }
        }
        Placement::Call { joined } => {
            if let Some(group) = &facts.group {
                group_line(&mut drawn, row, group, width, theme);
                if !group.open {
                    drawn.blank();
                    return Some(drawn);
                }
            }
            step(&mut drawn, row, expanded, false, facts, width, theme)?;
            if !joined {
                drawn.blank();
            }
        }
        Placement::Plain => match &row.kind {
            RowKind::Prompt { text, steered } => prompt(
                &mut drawn, row, text, *steered, expanded, facts, width, theme,
            ),
            RowKind::Prose {
                text, streaming, ..
            } => prose(&mut drawn, text, *streaming, facts, width, theme),
            RowKind::Ask(AskRow::Plan {
                title,
                body,
                verdict,
                mode,
                mode_name,
                note,
                writing,
            }) => plan_lines(
                &mut drawn,
                &row.id,
                &Plan {
                    title: title.as_deref(),
                    body,
                    verdict: *verdict,
                    mode,
                    mode_name,
                    note: note.as_deref(),
                    writing: *writing,
                },
                expanded,
                width,
                theme,
            ),
            RowKind::Ask(AskRow::Questions {
                questions,
                answers,
                reply,
                resolution,
                ..
            }) => questions_step(
                &mut drawn,
                questions,
                answers,
                reply.as_deref(),
                *resolution,
                width,
                theme,
            ),
            RowKind::Ask(AskRow::Form {
                server,
                fields,
                resolution,
                ..
            }) => {
                let words = match resolution {
                    Resolution::Open => format!("{server} needs details"),
                    Resolution::Answered => format!("Sent the form to {server}"),
                    Resolution::Declined => format!("Declined {server}’s form"),
                    Resolution::Cancelled | Resolution::Dismissed | Resolution::Replied => {
                        format!("Dismissed {server}’s form")
                    }
                };
                let mut lines = vec![words];
                // The wire keeps which fields were sent, never their values.
                if *resolution == Resolution::Answered && !fields.is_empty() {
                    lines.push(fields.join(", "));
                }
                ask_step(&mut drawn, &lines, width, theme);
            }
            RowKind::Ask(AskRow::Link {
                server,
                message,
                resolution,
                ..
            }) => {
                // The provider says nothing of what a link is for, so the
                // server's own message is what tells it apart.
                let words = match resolution {
                    Resolution::Open => format!("{server} sent a link"),
                    Resolution::Answered => format!("Opened {server}’s link"),
                    Resolution::Declined => format!("Declined {server}’s link"),
                    Resolution::Cancelled | Resolution::Dismissed | Resolution::Replied => {
                        format!("Dismissed {server}’s link")
                    }
                };
                let mut lines = vec![words];
                if let Some(said) = message.lines().find(|line| !line.trim().is_empty()) {
                    lines.push(said.trim().to_owned());
                }
                ask_step(&mut drawn, &lines, width, theme);
            }
            RowKind::Ask(AskRow::Grant {
                read,
                write,
                network,
                hosts,
                granted,
                resolution,
                ..
            }) => {
                let asked = crate::words::access_words(read, write, *network, hosts);
                let words = match (resolution, granted) {
                    (Resolution::Open, _) => format!("Wants access to {asked}"),
                    (Resolution::Answered, Some(granted)) => format!(
                        "Granted {} · for this {}",
                        crate::words::access_words(
                            &granted.read,
                            &granted.write,
                            granted.network,
                            hosts
                        ),
                        if granted.for_session {
                            "session"
                        } else {
                            "turn"
                        }
                    ),
                    (Resolution::Answered, None) => format!("Granted {asked}"),
                    (Resolution::Declined, _) => format!("Refused {asked}"),
                    (Resolution::Cancelled | Resolution::Dismissed | Resolution::Replied, _) => {
                        format!("Dismissed the ask for {asked}")
                    }
                };
                ask_step(&mut drawn, &[words], width, theme);
            }
            RowKind::Thinking { .. } | RowKind::Hidden => return None,
            RowKind::TurnLine(turn) => turn_line(&mut drawn, turn, facts, width, theme),
            // The running turn's work older than what the chat holds of
            // it: opened, it is read in under this row.
            RowKind::EarlierWork {
                turn,
                open,
                loading,
                unreachable,
                failed,
            } => Disclosure {
                turn: *turn,
                open: *open,
                loading: *loading,
                unreachable: *unreachable,
                failed: *failed,
            }
            .draw(
                &mut drawn,
                "Earlier work".to_owned(),
                theme.faint(),
                facts,
                width,
                theme,
            ),
            // A step outside any run, as one whose run cannot be
            // read: drawn as a step on its own.
            _ if is_step(row) => {
                step(&mut drawn, row, expanded, false, facts, width, theme)?;
                drawn.blank();
            }
            _ => return None,
        },
    }
    Some(drawn)
}

/// A finished turn's line, one row between what opened the turn and its
/// answer: how it ended and how long it ran ("Worked for 1m 31s ›"), the
/// failure's in the failure ink. A turn with no work to open has no "›".
fn turn_line(drawn: &mut Drawn, turn: &TurnLine, facts: &RowFacts, width: usize, theme: Theme) {
    let ink = if turn.outcome == TurnEnding::Failed {
        theme.error()
    } else {
        theme.faint()
    };
    if !turn.work {
        // Nothing to open: the words alone.
        let mut line = Line::default();
        pad_to(&mut line, WORDS);
        push(&mut line, turn_words(turn), ink, width);
        drawn.copy.insert(
            drawn.lines.len(),
            LineText {
                from: WORDS,
                to: LineText::of(&line).to,
                ..LineText::default()
            },
        );
        drawn.line(line);
        drawn.blank();
        return;
    }
    Disclosure {
        turn: turn.turn,
        open: turn.open,
        loading: turn.loading,
        unreachable: turn.unreachable,
        failed: turn.failed,
    }
    .draw(drawn, turn_words(turn), ink, facts, width, theme);
}

/// A row the reader opens to read a turn's work in place, a finished
/// turn's line or the running turn's earlier work: its words, "›" folded
/// and "⌄" once opened with the work under it. Opened while the work is
/// read, it says so; the agent's device out of reach, it stays folded and
/// says that instead, and a read that failed says it couldn't load.
struct Disclosure {
    turn: u64,
    open: bool,
    loading: bool,
    unreachable: bool,
    failed: bool,
}

impl Disclosure {
    fn draw(
        &self,
        drawn: &mut Drawn,
        words: String,
        ink: Style,
        facts: &RowFacts,
        width: usize,
        theme: Theme,
    ) {
        let mut line = Line::default();
        pad_to(&mut line, WORDS);
        push(&mut line, words, ink, width);
        push(
            &mut line,
            if self.open && !self.unreachable && !self.failed {
                " ⌄"
            } else {
                " ›"
            },
            ink,
            width,
        );
        if self.unreachable {
            let away = match &facts.host {
                Some(host) => format!(" · can’t open it while {host} is out of reach"),
                None => " · can’t open it while its device is out of reach".to_owned(),
            };
            push(&mut line, away, theme.faint(), width);
        } else if self.failed {
            push(
                &mut line,
                " · couldn’t load this turn",
                theme.faint(),
                width,
            );
        } else if self.loading {
            push(&mut line, " · loading…", theme.faint(), width);
        }
        drawn.copy.insert(
            drawn.lines.len(),
            LineText {
                from: WORDS,
                to: LineText::of(&line).to,
                ..LineText::default()
            },
        );
        drawn.hit_line(line, FeedHit::Turn(self.turn));
        drawn.blank();
    }
}

/// "Worked for 1m 31s", "Stopped after 40s", "Failed after 3s", "Ended
/// after 3m": how a turn ended, and after how long when its start is known.
pub(crate) fn turn_words(turn: &TurnLine) -> String {
    let (alone, after) = match turn.outcome {
        TurnEnding::Completed => ("Worked", "Worked for"),
        TurnEnding::Stopped => ("Stopped", "Stopped after"),
        TurnEnding::Failed => ("Failed", "Failed after"),
        TurnEnding::Exited | TurnEnding::Ended => ("Ended", "Ended after"),
    };
    match turn.duration_ms {
        Some(ms) => format!("{after} {}", text::took(ms)),
        None => alone.to_owned(),
    }
}

/// The words a finished turn closes with, under the row that carries
/// them: why it failed, in the failure ink, or that its provider exited.
pub fn turn_closing(closing: &TurnClosing, width: usize, theme: Theme) -> Vec<Line<'static>> {
    let ink = if closing.failed {
        theme.error()
    } else {
        theme.muted()
    };
    detail(&closing.words, width, ink, DETAIL_LINES, theme)
}

/// Whether a row draws as a step.
pub fn is_step(row: &Row) -> bool {
    matches!(
        row.kind,
        RowKind::Explore { .. }
            | RowKind::Command { .. }
            | RowKind::ToolCall { .. }
            | RowKind::Asked { .. }
            | RowKind::Child { .. }
            | RowKind::FileChange { .. }
            | RowKind::Background { .. }
            | RowKind::Subagent { .. }
            | RowKind::Task { .. }
            | RowKind::Image { .. }
    )
}

/// Your message: a tinted block with a whole tinted line above and below
/// its words, the time at the right of its first line. The block runs from
/// the outer margin to the outer margin; its words and time sit a margin
/// inside it.
#[allow(clippy::too_many_arguments)]
fn prompt(
    drawn: &mut Drawn,
    row: &Row,
    words: &[ProsePart],
    steered: bool,
    open: bool,
    facts: &RowFacts,
    width: usize,
    theme: Theme,
) {
    let when = if steered {
        format!("steered · {}", clock(row.at_ms))
    } else {
        clock(row.at_ms)
    };
    let toggle = Some((&row.id, open));
    prompt_block(drawn, words, &when, toggle, facts.thumbnails, width, theme);
}

/// Lines of pasted text a sent message shows before cutting it.
const PASTE_LINES: usize = 8;

/// Your message's block with `when` at the right of its first line.
/// `toggle` is the row a long paste's [Show All] opens and whether it is
/// open; without one (a message still on its way) a long paste stays cut.
fn prompt_block(
    drawn: &mut Drawn,
    words: &[ProsePart],
    when: &str,
    toggle: Option<(&Key, bool)>,
    thumbnails: Option<Size>,
    width: usize,
    theme: Theme,
) {
    let surface = theme.user_surface();
    drawn.line(tinted(Line::default(), surface, width));
    let inner = width.saturating_sub(2 * EDGE);
    let inset = WORDS - EDGE;
    let room = inner.saturating_sub(2 * inset + text::str_width(when) + 2);
    for (i, (words, hits, shape)) in message_lines(words, room, toggle, thumbnails, theme)
        .into_iter()
        .enumerate()
    {
        let mut line = Line::from(Span::raw(" ".repeat(inset)));
        line.spans.extend(words.spans);
        // The time at the right is not the message's words, nor a quote's
        // rail.
        drawn.copy.insert(
            drawn.lines.len(),
            LineText {
                from: EDGE + inset + shape.from,
                to: EDGE + text::line_width(&line),
                join: shape.join,
                exact: shape.exact,
            },
        );
        // Muted rather than faint: faint falls below the readable floor on
        // the block's surface.
        if i == 0 {
            push_right(&mut line, when, theme.muted(), inner - inset);
        }
        // The message's own columns start at the block's margin and inset.
        let margin = EDGE + inset;
        let links = shape
            .links
            .into_iter()
            .map(|(from, to, link)| (Some((from, to)), FeedHit::from(link)));
        let hits = hits
            .into_iter()
            .chain(links)
            .map(|(span, hit)| (span.map(|(from, to)| (margin + from, margin + to)), hit))
            .collect();
        drawn.lines.push(tinted(line, surface, width));
        drawn.hits.push(hits);
    }
    drawn.line(tinted(Line::default(), surface, width));
    drawn.blank();
}

/// A sent message's words: text and chips as written, but pasted text as
/// the text itself, where its chip was, line for line in the message's
/// ink (it is what was pasted, so nothing is rendered). A paste longer
/// than PASTE_LINES is cut with "… N more lines [Show All]"; opened, it
/// ends with "[Show Less]".
fn message_lines(
    words: &[ProsePart],
    room: usize,
    toggle: Option<(&Key, bool)>,
    thumbnails: Option<Size>,
    theme: Theme,
) -> Vec<(Line<'static>, LineHits, RowShape)> {
    let room = room.max(1);
    let mut out: Vec<(Line<'static>, LineHits, RowShape)> = Vec::new();
    let mut run: Vec<ProsePart> = Vec::new();
    let plain = |line| (line, LineHits::new(), RowShape::default());
    let flush = |run: &mut Vec<ProsePart>, out: &mut Vec<(Line<'static>, LineHits, RowShape)>| {
        // The space a chip leaves after itself is not a line of its own.
        let blank = run
            .iter()
            .all(|part| part.source().is_some_and(|text| text.trim().is_empty()));
        if !blank {
            // Words after a paste start their own line, without the space
            // the paste's chip left after itself.
            if !out.is_empty()
                && let Some(ProsePart::Text(text)) = run.first_mut()
                && text.source.trim_start() != text.source
            {
                *text = Markdown::parse(text.source.trim_start(), false);
            }
            // Words alone read as the agent's do. Words among chips keep the
            // chips at their places in the line, which markdown cannot.
            match run.as_slice() {
                [ProsePart::Text(words)] => out.extend(
                    crate::markdown::markdown_lines(words, false, room, theme)
                        .iter()
                        .map(|line| {
                            let shape = RowShape {
                                join: line.join,
                                from: line.copy_from,
                                exact: line.exact,
                                links: line.links.clone(),
                                opening: Vec::new(),
                            };
                            (Line::from(line.spans.clone()), LineHits::new(), shape)
                        }),
                ),
                _ => out.extend(
                    segment_rows(&rows::segments_of(run), room, theme.text(), theme)
                        .into_iter()
                        .map(|(line, shape)| (line, chip_hits(shape.opening.clone()), shape)),
                ),
            }
        }
        run.clear();
    };
    let open = toggle.is_some_and(|(_, open)| open);
    let hit = || -> LineHits {
        toggle
            .map(|(key, _)| (None, FeedHit::Step(key.clone())))
            .into_iter()
            .collect()
    };
    for segment in words {
        if let ProsePart::Attachment(AttachmentView::Image(blob)) = segment
            && let Some(taken) = thumbnail_room(blob, thumbnails)
        {
            flush(&mut run, &mut out);
            let chip = rows::segments_of(std::slice::from_ref(segment));
            out.extend(
                segment_rows(&chip, room, theme.text(), theme)
                    .into_iter()
                    .map(|(line, shape)| (line, chip_hits(shape.opening.clone()), shape)),
            );
            out.extend(
                thumbnail_lines(blob, taken, 0)
                    .into_iter()
                    .map(|(line, hits)| (line, hits, RowShape::default())),
            );
            continue;
        }
        let ProsePart::Attachment(AttachmentView::Text { text: pasted, .. }) = segment else {
            run.push(segment.clone());
            continue;
        };
        flush(&mut run, &mut out);
        let mut lines: Vec<Line<'static>> = Vec::new();
        for raw in pasted.trim_end_matches('\n').split('\n') {
            if raw.trim().is_empty() {
                lines.push(Line::default());
                continue;
            }
            for piece in text::wrap(raw, room) {
                lines.push(Line::from(Span::styled(piece, theme.text())));
            }
        }
        let long = lines.len() > PASTE_LINES;
        if long && !open {
            let hidden = lines.len() - PASTE_LINES;
            lines.truncate(PASTE_LINES);
            out.extend(lines.into_iter().map(plain));
            let s = if hidden == 1 { "" } else { "s" };
            let mut more = Line::default();
            push(
                &mut more,
                format!("… {hidden} more line{s} "),
                theme.faint(),
                room,
            );
            if toggle.is_some() {
                push(&mut more, "[Show All]", theme.muted(), room);
            }
            out.push((more, hit(), RowShape::default()));
        } else {
            out.extend(lines.into_iter().map(plain));
            if long {
                let mut less = Line::default();
                push(&mut less, "[Show Less]", theme.muted(), room);
                out.push((less, hit(), RowShape::default()));
            }
        }
    }
    flush(&mut run, &mut out);
    if out.is_empty() {
        out.push(plain(Line::default()));
    }
    out
}

/// A line of the queue block, and where its controls are, by columns.
pub struct Queued {
    pub line: Line<'static>,
    /// Its controls in order ("[Send Now]" then "[Withdraw]", or
    /// "[Resend]" then "[Discard]"), in place of its state at the right.
    pub controls: Vec<(usize, usize)>,
}

/// A prompt waiting above the composer, one line like the pinned prompt:
/// faint on your message's surface, cut with "…", how it waits at the
/// right where the time would be ("queued", "queued from relay", "sending
/// into this turn", "waiting for laptop…", "may not have arrived").
/// Highlighted, or under the pointer, it reads in full ink and offers its
/// controls there.
pub fn queued_line(
    entry: &super::composer::QueueEntry,
    lit: bool,
    width: usize,
    theme: Theme,
) -> Queued {
    let surface = theme.user_surface();
    let ink = if lit { theme.text() } else { theme.faint() };
    let controls = entry.controls();
    let shows_controls = lit && !controls.is_empty();
    // How it waits stays in sight beside what can be done with it.
    let pressed = controls.join(" ");
    let right = if shows_controls {
        format!("{}  {pressed}", entry.state_words())
    } else {
        entry.state_words()
    };
    let inner = width.saturating_sub(2 * EDGE);
    let inset = WORDS - EDGE;
    let room = inner.saturating_sub(2 * inset + text::str_width(&right) + 2);
    let mut line = Line::from(Span::raw(" ".repeat(inset)));
    push(
        &mut line,
        text::ellipsize(&one_line(entry.text()), room.max(1)),
        ink,
        inset + room,
    );
    push_right(
        &mut line,
        &right,
        if shows_controls {
            theme.muted()
        } else {
            theme.faint()
        },
        inner - inset,
    );
    let mut out = Queued {
        line: tinted(line, surface, width),
        controls: Vec::new(),
    };
    if shows_controls {
        let end = EDGE + inner - inset;
        let mut col = end.saturating_sub(text::str_width(&pressed));
        for control in controls {
            let to = col + text::str_width(control);
            out.controls.push((col, to));
            col = to + 1;
        }
    }
    out
}

/// A message's words on one line, its attachments as chips.
fn one_line(words: &[Segment]) -> String {
    let source: String = words
        .iter()
        .map(|segment| match segment {
            Segment::Text(text) => text.clone(),
            Segment::Attachment(view) => chip(view),
        })
        .collect();
    source.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Your message on its way, drawn at once at the feed's end as it will
/// stand once the agent has it; `when` is the time, or what it waits for
/// while the link is down.
pub fn pending_prompt(
    words: &[ProsePart],
    when: &str,
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    let mut drawn = Drawn::default();
    prompt_block(&mut drawn, words, when, None, None, width, theme);
    drawn.lines
}

/// A turn's prompt pinned under the header while that turn owns the top of
/// the feed: one tinted line of the prompt, cut with "…" (its padding
/// lines are the in-feed block's, not the pin's).
/// Faint while the next turn's prompt is about to take the pin.
pub fn pinned_prompt(row: &Row, faint: bool, width: usize, theme: Theme) -> Vec<Line<'static>> {
    let RowKind::Prompt { text: words, .. } = &row.kind else {
        return Vec::new();
    };
    let surface = theme.user_surface();
    let ink = if faint { theme.faint() } else { theme.text() };
    let when = clock(row.at_ms);
    let inner = width.saturating_sub(2 * EDGE);
    let inset = WORDS - EDGE;
    let room = inner.saturating_sub(2 * inset + text::str_width(&when) + 2);
    let source: String = words
        .iter()
        .map(|part| match part {
            ProsePart::Text(text) => text.source.clone(),
            ProsePart::Attachment(view) => chip(view),
        })
        .collect();
    let joined = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut line = Line::from(Span::raw(" ".repeat(inset)));
    push(
        &mut line,
        text::ellipsize(&joined, room.max(1)),
        ink,
        inset + room,
    );
    push_right(&mut line, &when, theme.muted(), inner - inset);
    // One line: the in-feed prompt keeps its padding, the pin gives the
    // feed every line it can.
    vec![tinted(line, surface, width)]
}

/// One line of a tinted block: its words on the surface, which runs from
/// the outer margin to the outer margin.
fn tinted(line: Line<'static>, surface: Style, width: usize) -> Line<'static> {
    // Only the ground: each span keeps its own ink.
    let surface = Style {
        bg: surface.bg,
        ..Style::default()
    };
    let mut out = Line::from(Span::raw(" ".repeat(EDGE)));
    for span in line.spans {
        // A span with its own ground (a chip) keeps it.
        let style = if span.style.bg.is_some() {
            span.style
        } else {
            span.style.patch(surface)
        };
        out.spans.push(Span::styled(span.content, style));
    }
    text::fill(&mut out, surface, width - EDGE);
    out
}

/// The agent's text, in the reading ink.
///
/// An image or file stands on its own line, where a click can find it,
/// between the words around it.
fn prose(
    drawn: &mut Drawn,
    words: &[ProsePart],
    streaming: bool,
    facts: &RowFacts,
    width: usize,
    theme: Theme,
) {
    let before = drawn.lines.len();
    // The words since the last attachment on a line of its own: a chip
    // that is not stands among them as text, so they read as one passage.
    let mut pending: Vec<&ProsePart> = Vec::new();
    for (at, part) in words.iter().enumerate() {
        if let ProsePart::Attachment(view) = part
            && let Some(blob) = rows::opens(view)
        {
            prose_words(drawn, &std::mem::take(&mut pending), false, width, theme);
            attachment_line(drawn, view, blob, facts, width, theme);
            continue;
        }
        pending.push(part);
        if at + 1 == words.len() {
            prose_words(
                drawn,
                &std::mem::take(&mut pending),
                streaming,
                width,
                theme,
            );
        }
    }
    if drawn.lines.len() > before {
        drawn.blank();
    }
}

/// A stretch of the agent's words, as markdown. Words alone are drawn as
/// their row parsed them; words around a chip are read with the chip's
/// text among them.
fn prose_words(
    drawn: &mut Drawn,
    parts: &[&ProsePart],
    streaming: bool,
    width: usize,
    theme: Theme,
) {
    let joined;
    let words = match parts {
        [] => return,
        [ProsePart::Text(words)] => words,
        _ => {
            let source: String = parts
                .iter()
                .map(|part| match part {
                    ProsePart::Text(words) => words.source.clone(),
                    ProsePart::Attachment(view) => chip(view),
                })
                .collect();
            joined = Markdown::parse(&source, streaming);
            &joined
        }
    };
    if words.source.trim().is_empty() {
        return;
    }
    let lines = markdown_linked(words, streaming, width.saturating_sub(2), theme);
    for (line, links, (from, to, join, exact)) in lines {
        drawn.copy.insert(
            drawn.lines.len(),
            LineText {
                from,
                to,
                join,
                exact,
            },
        );
        drawn.lines.push(line);
        drawn.hits.push(
            links
                .into_iter()
                .map(|(from, to, link)| (Some((from, to)), FeedHit::from(link)))
                .collect(),
        );
    }
}

/// An attachment in the agent's words: its chip and, for an image the
/// terminal can draw, the room for its thumbnail.
fn attachment_line(
    drawn: &mut Drawn,
    view: &AttachmentView,
    blob: &BlobRef,
    facts: &RowFacts,
    width: usize,
    theme: Theme,
) {
    let shown = text::ellipsize(&chip(view), width.saturating_sub(2 + rows::INDENT).max(1));
    let to = rows::INDENT + text::str_width(&shown);
    let line = Line::from(vec![
        Span::raw(" ".repeat(rows::INDENT)),
        Span::styled(shown, rows::chip_style(view, theme)),
    ]);
    drawn.lines.push(line);
    drawn.hits.push(vec![(
        Some((rows::INDENT, to)),
        FeedHit::Attachment(blob.clone()),
    )]);
    if matches!(view, AttachmentView::Image(_))
        && let Some(room) = thumbnail_room(blob, facts.thumbnails)
    {
        drawn.thumbnail(blob, room, rows::INDENT);
    }
}

/// A plan, as the feed reads it: the title and body the view lifted.
struct Plan<'a> {
    title: Option<&'a str>,
    body: &'a Markdown,
    verdict: PlanVerdict,
    /// Approved switching: the permission switched to, and its name.
    mode: &'a str,
    mode_name: &'a str,
    note: Option<&'a str>,
    writing: bool,
}

/// A plan the agent proposed, set apart by a landmark that folds like a
/// run: the marker in the gutter, "Plan", its title, how it was decided,
/// and a hairline to the margin. Waiting on the person it is open (the
/// composer's box asks); decided it folds to that line, with what the
/// person said when they sent it back. `toggled` is the reader's click,
/// which folds an open plan or opens a folded one.
fn plan_lines(
    drawn: &mut Drawn,
    id: &Key,
    plan: &Plan<'_>,
    toggled: bool,
    width: usize,
    theme: Theme,
) {
    // Nothing to show yet: its first line is still being written.
    if plan.writing && plan.title.is_none() && plan.body.source.is_empty() {
        return;
    }
    let outcome = match plan.verdict {
        PlanVerdict::Open => None,
        PlanVerdict::ApprovedSwitching => Some(format!(
            "approved · switched to {}",
            crate::words::named(plan.mode_name, plan.mode)
        )),
        PlanVerdict::Approved => Some("approved".to_owned()),
        PlanVerdict::SentBack => Some("sent back".to_owned()),
        PlanVerdict::Dismissed => Some("dismissed".to_owned()),
    };
    let folded = outcome.is_some() != toggled;

    let end = width.saturating_sub(2);
    let mut head = Line::default();
    pad_to(&mut head, EDGE);
    push(
        &mut head,
        if folded { "▸" } else { "▾" },
        theme.faint(),
        end,
    );
    pad_to(&mut head, WORDS);
    push(&mut head, "Plan", theme.faint(), end);
    if let Some(title) = plan.title {
        push(&mut head, " · ", theme.faint(), end);
        let room = end.saturating_sub(text::line_width(&head)).saturating_sub(
            outcome
                .as_deref()
                .map_or(0, |words| text::str_width(words) + 3)
                + 4,
        );
        push(&mut head, text::ellipsize(title, room), theme.bright(), end);
    }
    if let Some(words) = outcome {
        push(&mut head, format!(" · {words}"), theme.faint(), end);
    }
    push(&mut head, " ", theme.faint(), end);
    let used = text::line_width(&head);
    if used < end {
        head.spans
            .push(Span::styled("─".repeat(end - used), theme.hairline()));
    }
    drawn.hit_line(head, FeedHit::Step(id.clone()));
    // What the person said when sending it back, under the landmark.
    if plan.verdict == PlanVerdict::SentBack
        && let Some(note) = plan.note.filter(|note| !note.trim().is_empty())
    {
        let mut said = Line::default();
        pad_to(&mut said, WORDS);
        push(
            &mut said,
            format!("\u{201c}{}\u{201d}", first_line(note)),
            theme.faint(),
            end,
        );
        drawn.hit_line(said, FeedHit::Step(id.clone()));
    }
    drawn.blank();
    if !folded {
        prose(
            drawn,
            &[ProsePart::Text(plan.body.clone())],
            plan.writing,
            &RowFacts::default(),
            width,
            theme,
        );
    }
}

/// Questions the agent asked, once the box is done with them: a step that
/// says what happened ("Answered 2 of 3 questions", "Replied instead of a
/// question") and a faint line per question with its answer, "skipped"
/// where it was left, and the person's note on it. A reply instead quotes
/// the words and lists only what was answered before them. While they are
/// open the box is the ask, and the feed draws nothing for them.
fn questions_step(
    drawn: &mut Drawn,
    questions: &[QuestionView],
    answers: &[AnswerView],
    reply: Option<&str>,
    resolution: Resolution,
    width: usize,
    theme: Theme,
) {
    let count = if questions.len() == 1 {
        "a question".to_owned()
    } else {
        format!("{} questions", questions.len())
    };
    let answered = answers.iter().filter(|answer| !answer.skipped).count();
    let words = match resolution {
        Resolution::Open => return,
        Resolution::Answered if answered == 0 => format!("Skipped {count}"),
        Resolution::Answered if answered < questions.len() => {
            format!("Answered {answered} of {} questions", questions.len())
        }
        Resolution::Answered => format!("Answered {count}"),
        Resolution::Declined => format!("Declined {count}"),
        Resolution::Replied => format!("Replied instead of {count}"),
        Resolution::Cancelled | Resolution::Dismissed => format!("Dismissed {count}"),
    };
    let railed = |words: String, style: Style| {
        let mut line = Line::default();
        pad_to(&mut line, EDGE);
        push(&mut line, "│", theme.hairline(), width);
        pad_to(&mut line, WORDS);
        push(&mut line, words, style, width.saturating_sub(2));
        line
    };
    drawn.line(railed(words, theme.muted()));
    let room = width.saturating_sub(WORDS + 2).max(1);
    let replied = matches!(resolution, Resolution::Replied);
    if let Some(reply) = reply.filter(|_| replied) {
        for part in text::wrap(&format!("\u{201c}{}\u{201d}", reply.trim()), room) {
            drawn.line(railed(part, theme.text()));
        }
    }
    if matches!(resolution, Resolution::Answered) || replied {
        // Each question as asked, faint, then "→ answer" under it and the
        // note under that. A reply lists only what was answered before it.
        for (at, question) in questions.iter().enumerate() {
            let answer = answers.get(at);
            if replied && answer.is_none_or(|answer| answer.skipped) {
                continue;
            }
            for part in text::wrap(&question.question, room) {
                drawn.line(railed(part, theme.faint()));
            }
            let words = answer.map(answer_words).unwrap_or_default();
            let (words, ink) = if words.is_empty() {
                ("skipped".to_owned(), theme.faint())
            } else {
                (words, theme.text())
            };
            let under = |drawn: &mut Drawn, words: &str, ink: Style| {
                for (i, part) in text::wrap(words, room.saturating_sub(4).max(1))
                    .into_iter()
                    .enumerate()
                {
                    let lead = if i == 0 { "  → " } else { "    " };
                    let mut line = railed(lead.to_owned(), theme.faint());
                    push(&mut line, part, ink, width.saturating_sub(2));
                    drawn.line(line);
                }
            };
            under(drawn, &words, ink);
            if let Some(note) = answer
                .and_then(|answer| answer.note.as_deref())
                .filter(|note| !note.trim().is_empty())
            {
                for part in text::wrap(
                    &format!("\u{201c}{}\u{201d}", note.trim()),
                    room.saturating_sub(4).max(1),
                ) {
                    let mut line = railed("    ".to_owned(), theme.faint());
                    push(&mut line, part, theme.muted(), width.saturating_sub(2));
                    drawn.line(line);
                }
            }
        }
    }
    drawn.blank();
}

/// A finished ask's step: its words in the step ink on the rail, then any
/// further lines faint under them.
fn ask_step(drawn: &mut Drawn, lines: &[String], width: usize, theme: Theme) {
    let room = width.saturating_sub(WORDS + 2).max(1);
    for (i, words) in lines.iter().enumerate() {
        for part in text::wrap(words, room) {
            let mut line = Line::default();
            pad_to(&mut line, EDGE);
            push(&mut line, "│", theme.hairline(), width);
            pad_to(&mut line, WORDS);
            push(
                &mut line,
                part,
                if i == 0 { theme.muted() } else { theme.faint() },
                width.saturating_sub(2),
            );
            drawn.line(line);
        }
    }
    drawn.blank();
}

/// An answer in words: the picks, a typed answer in quotes, or "answered
/// (hidden)" for a secret; empty when the question was skipped.
fn answer_words(answer: &AnswerView) -> String {
    if answer.hidden {
        return "answered (hidden)".into();
    }
    let mut picks: Vec<String> = answer
        .picked
        .iter()
        .filter(|pick| !pick.is_empty())
        .cloned()
        .collect();
    if let Some(other) = answer.other.as_ref().filter(|other| !other.is_empty()) {
        picks.push(other.clone());
    }
    picks.join(", ")
}

/// A folded run: what its steps did.
fn folded(drawn: &mut Drawn, run: &Run, counts: &RunCounts, width: usize, theme: Theme) {
    let mut line = Line::default();
    pad_to(&mut line, EDGE);
    push(&mut line, "▸", theme.faint(), width);
    pad_to(&mut line, WORDS);
    push(&mut line, counts_words(counts, run), theme.faint(), width);
    drawn.hit_line(line, FeedHit::Run(run.last.clone()));
}

/// A failed step a folded run keeps in view.
fn failure(drawn: &mut Drawn, row: &Row, width: usize, theme: Theme) {
    let mut line = Line::default();
    pad_to(&mut line, EDGE);
    push(&mut line, "✗", theme.error(), width);
    pad_to(&mut line, WORDS);
    let (verb, subject, meta) = step_words(row, None);
    push(&mut line, verb.clone(), theme.error(), width);
    if !subject.is_empty() {
        if !verb.is_empty() {
            push(&mut line, " ", theme.error(), width);
        }
        push(
            &mut line,
            subject,
            theme.error(),
            width.saturating_sub(meta.len() + 3),
        );
    }
    if !meta.is_empty() {
        push(&mut line, format!(" · {meta}"), theme.faint(), width);
    }
    drawn.hit_line(line, FeedHit::Step(row.id.clone()));
    if let Some(command) = described_command(row) {
        command_line(drawn, row, command, false, width, theme);
    }
}

/// The command under a step titled by what the agent said it is for; none
/// for a step that is not such a command.
fn described_command(row: &Row) -> Option<&str> {
    match &row.kind {
        RowKind::Command {
            command,
            description,
            ..
        }
        | RowKind::Background {
            command,
            description,
            ..
        } if !description.trim().is_empty() => Some(command),
        _ => None,
    }
}

/// "$ cargo test -p store", faint under its description, on the rail when
/// the step has one; it copies as the command alone.
fn command_line(
    drawn: &mut Drawn,
    row: &Row,
    command: &str,
    rail: bool,
    width: usize,
    theme: Theme,
) {
    let mut line = Line::default();
    pad_to(&mut line, EDGE);
    if rail {
        push(&mut line, "│", theme.hairline(), width);
    }
    pad_to(&mut line, DETAIL);
    push(
        &mut line,
        format!("$ {}", first_line(command)),
        theme.faint(),
        width.saturating_sub(2),
    );
    let to = LineText::of(&line).to;
    drawn.copy.insert(
        drawn.lines.len(),
        LineText {
            from: DETAIL + 2,
            to,
            ..LineText::default()
        },
    );
    drawn.hit_line(line, FeedHit::Step(row.id.clone()));
}

/// A described command's phase where no verb says it: what a title of the
/// agent's own words cannot.
fn described_phase(state: CallPhase) -> Option<&'static str> {
    match state {
        CallPhase::Denied => Some("denied"),
        CallPhase::Cancelled => Some("cancelled"),
        _ => None,
    }
}

/// A live run's line alone, with the blank that parts it from what
/// follows: what its steps did, where the step it would sit above is
/// drawn elsewhere.
pub(crate) fn header_only(header: &Header, width: usize, theme: Theme) -> Drawn {
    let mut drawn = Drawn::default();
    header_line(&mut drawn, header, width, theme);
    drawn.blank();
    drawn
}

/// The line above an open or live run's steps.
fn header_line(drawn: &mut Drawn, header: &Header, width: usize, theme: Theme) {
    let mut line = Line::default();
    pad_to(&mut line, EDGE);
    push(
        &mut line,
        if header.open { "▾" } else { "▸" },
        theme.faint(),
        width,
    );
    pad_to(&mut line, WORDS);
    push(
        &mut line,
        counts_words(&header.counts, &header.run),
        theme.faint(),
        width,
    );
    drawn.hit_line(line, FeedHit::Run(header.run.last.clone()));
}

/// Where an agent a call started stands, in the words its row and its
/// group's line use; None where nothing need be said (an agent amux has
/// not heard from yet is starting, which the row's verb says).
pub(crate) fn phase_word(phase: &PhaseView) -> Option<&'static str> {
    if matches!(phase, PhaseView::Starting) {
        return None;
    }
    Some(standing_word(app_core::AgentStanding::of_phase(phase)))
}

fn standing_word(standing: app_core::AgentStanding) -> &'static str {
    match standing {
        app_core::AgentStanding::Running => "running",
        app_core::AgentStanding::NeedsYou => "waiting on you",
        app_core::AgentStanding::Idle => "idle",
        app_core::AgentStanding::Done => "done",
        app_core::AgentStanding::Stopped => "stopped",
        app_core::AgentStanding::Failed => "failed",
    }
}

/// "4 subagents · 2 running · 1 waiting on you · 1 done": a group's size,
/// then how many stand where, each part with its ink.
pub(crate) fn group_words(state: &GroupState, theme: Theme) -> Vec<(String, Style)> {
    let summary = state.summarize();
    let mut parts = vec![(
        format!(
            "{} subagent{}",
            summary.total,
            if summary.total == 1 { "" } else { "s" }
        ),
        if matches!(
            summary.standing,
            app_core::AgentStanding::Running | app_core::AgentStanding::NeedsYou
        ) {
            theme.bright()
        } else {
            theme.muted()
        },
    )];
    for part in summary.parts {
        let ink = match part.standing.tone() {
            app_core::Tone::Attention => theme.attention(),
            app_core::Tone::Error => theme.error(),
            app_core::Tone::Muted => theme.muted(),
            app_core::Tone::Quiet | app_core::Tone::Warning => theme.faint(),
        };
        parts.push((
            format!("{} {}", part.count, standing_word(part.standing)),
            ink,
        ));
    }
    parts
}

/// A group's line at its first call: folded, all the group shows; open,
/// it heads the calls listed under it and folds them again.
fn group_line(drawn: &mut Drawn, row: &Row, group: &GroupLine, width: usize, theme: Theme) {
    let mut line = Line::default();
    pad_to(&mut line, EDGE);
    // The fold's mark, in the attention ink while one of them waits on you.
    let ink = if group.state.needs_you > 0 {
        theme.attention()
    } else {
        theme.faint()
    };
    push(&mut line, if group.open { "▾" } else { "▸" }, ink, width);
    pad_to(&mut line, WORDS);
    let width = width.saturating_sub(2);
    for (at, (words, ink)) in group_words(&group.state, theme).into_iter().enumerate() {
        if at > 0 {
            push(&mut line, " · ", theme.faint(), width);
        }
        push(&mut line, words, ink, width);
    }
    drawn.copy.insert(
        drawn.lines.len(),
        LineText {
            from: WORDS,
            to: LineText::of(&line).to,
            ..LineText::default()
        },
    );
    drawn.hit_line(line, FeedHit::Group(row.id.clone()));
}

/// A step's verb, subject and meta, in words.
fn step_words(row: &Row, opened: Option<&OpenedAgent>) -> (String, String, String) {
    match &row.kind {
        RowKind::Command {
            command,
            description,
            state,
            exit_code,
            duration_ms,
            ..
        } => {
            let mut meta = Vec::new();
            match (exit_code, state) {
                (Some(code), _) if *code != 0 => meta.push(format!("exit {code}")),
                (None, CallPhase::Failed) => meta.push("failed".into()),
                _ => {}
            }
            // A denied call never ran, so it took no time.
            if let Some(ms) = duration_ms.filter(|_| *state != CallPhase::Denied) {
                meta.push(text::duration(ms));
            }
            if described_command(row).is_some() {
                // The agent's words title it, the command under them; the
                // marker and the time say where it stands.
                meta.extend(described_phase(*state).map(str::to_owned));
                let meta = decided(meta, row, true);
                return (String::new(), first_line(description).to_owned(), meta);
            }
            let verb = call_verb(*state, ["Wants to run", "Running", "Ran"]);
            let meta = decided(meta, row, *state == CallPhase::Denied);
            (verb.to_owned(), first_line(command).to_owned(), meta)
        }
        RowKind::Explore {
            verb,
            subject,
            state,
            ..
        } => {
            let said = state_meta(*state, row.decision.is_some());
            let meta = decided(said.map(str::to_owned).into_iter().collect(), row, false);
            (explore_verb(*verb).to_owned(), subject.clone(), meta)
        }
        RowKind::ToolCall {
            server,
            tool,
            fact,
            state,
            ..
        } => {
            let verb = call_verb(*state, ["Wants to use", "Using", "Used"]);
            // "Used tracker sign_in": the server, then the tool, which
            // `step` draws in the reading ink.
            let subject = if server.is_empty() {
                tool.clone()
            } else {
                format!("{server} {tool}")
            };
            let mut meta = vec![fact.clone()];
            if *state == CallPhase::Failed {
                meta.push("failed".into());
            }
            let meta = decided(meta, row, *state == CallPhase::Denied);
            (verb.to_owned(), subject, meta)
        }
        RowKind::Asked {
            runs,
            keys,
            request,
            state,
            ..
        } => {
            let verb = call_verb(
                *state,
                match runs {
                    true => ["Wants to use", "Asking to use", "Asked to use"],
                    false => ["Wants to ask", "Asking", "Asked"],
                },
            );
            let failed = (*state == CallPhase::Failed).then(|| "failed".to_owned());
            let meta = decided(
                failed.into_iter().collect(),
                row,
                *state == CallPhase::Denied,
            );
            (format!("{verb} {keys}"), request.clone(), meta)
        }
        RowKind::Child {
            action,
            name,
            host,
            kind,
            state,
            ..
        } => {
            let verb = match (action, state) {
                (ChildAction::Start | ChildAction::StartTopLevel, CallPhase::Failed) => {
                    "Could not start"
                }
                (ChildAction::Stop, CallPhase::Failed) => "Could not stop",
                (ChildAction::Start | ChildAction::StartTopLevel, _) => {
                    call_verb(*state, ["Wants to start", "Starting", "Started"])
                }
                (ChildAction::Stop, _) => {
                    call_verb(*state, ["Wants to stop", "Stopping", "Stopped"])
                }
            };
            // "Started payment-tests on build · Codex": the machine only
            // when it is another one.
            let mut subject = match (name.as_str(), action) {
                ("", ChildAction::StartTopLevel) => "an agent".to_owned(),
                ("", _) => "a subagent".to_owned(),
                (name, _) => name.to_owned(),
            };
            if !host.is_empty() {
                subject.push_str(&format!(" on {host}"));
            }
            let mut meta: Vec<String> = (!kind.is_empty())
                .then(|| kind.clone())
                .into_iter()
                .collect();
            // The agent it started stands as its fleet row says.
            meta.extend(
                opened
                    .and_then(|opened| phase_word(&opened.phase))
                    .map(str::to_owned),
            );
            let meta = decided(meta, row, *state == CallPhase::Denied);
            (verb.to_owned(), subject, meta)
        }
        RowKind::FileChange { files, state } => {
            let file = files.first();
            let verb = match (state, file.map(|f| &f.change)) {
                (CallPhase::Denied, _) => "Denied",
                (CallPhase::Cancelled, _) => "Cancelled",
                (CallPhase::Asking, Some(FileChangeView::Created { .. })) => "Wants to create",
                (CallPhase::Asking, Some(FileChangeView::Writing { .. })) => "Wants to write",
                (CallPhase::Asking, Some(FileChangeView::Deleted)) => "Wants to delete",
                (CallPhase::Asking, Some(FileChangeView::Moved { .. })) => "Wants to move",
                (CallPhase::Asking, _) => "Wants to edit",
                (CallPhase::Pending | CallPhase::Running, Some(FileChangeView::Writing { .. })) => {
                    "Writing"
                }
                (CallPhase::Pending | CallPhase::Running, _) => "Editing",
                (_, Some(FileChangeView::Writing { .. })) => "Write",
                (_, Some(FileChangeView::Created { .. })) => "Created",
                (_, Some(FileChangeView::Deleted)) => "Deleted",
                (_, Some(FileChangeView::Moved { .. })) => "Moved",
                _ => "Edited",
            };
            let subject = file.map(|f| f.path.clone()).unwrap_or_default();
            let meta = file
                .map(|f| match &f.change {
                    FileChangeView::Edited => format!("+{} −{}", f.added, f.removed),
                    FileChangeView::Created { lines } | FileChangeView::Writing { lines } => {
                        lines_words(*lines)
                    }
                    FileChangeView::Moved { to } => format!("→ {to}"),
                    FileChangeView::Deleted => String::new(),
                })
                .unwrap_or_default();
            let meta = decided(vec![meta], row, *state == CallPhase::Denied);
            (verb.to_owned(), subject, meta)
        }
        // How the subagent stands is its fleet row's: the call can return
        // while it runs on, and only the fleet knows of an ask it waits
        // on. A call the fleet holds no agent for says its own state.
        RowKind::Subagent {
            description,
            continued,
            background,
            state,
            duration_ms,
            ..
        } => {
            let subject = if !description.trim().is_empty() {
                first_line(description).to_owned()
            } else if let Some(opened) = opened {
                opened.name.clone()
            } else {
                "a subagent".to_owned()
            };
            let fleet_word = opened
                .and_then(|opened| phase_word(&opened.phase))
                .filter(|word| *word != "running" && *word != "done")
                .map(str::to_owned);
            // Started in the background, the call is over once the subagent
            // is under way, and says so; its notification says how the
            // subagent's work ended. Only an ask it waits on is added, which
            // the call itself knows nothing of.
            if *background && !state.in_flight() {
                let meta = fleet_word.unwrap_or_default();
                return ("Started in background".to_owned(), subject, meta);
            }
            let running = match opened {
                Some(opened) => !matches!(opened.phase, PhaseView::Exited { .. } | PhaseView::Idle),
                None => state.in_flight(),
            };
            let verb = match (running, continued) {
                (true, false) => "Running subagent",
                (true, true) => "Continuing subagent",
                (false, false) => "Ran subagent",
                (false, true) => "Continued subagent",
            };
            let mut meta: Vec<String> = fleet_word.into_iter().collect();
            if !running && let Some(ms) = duration_ms {
                meta.push(text::duration(*ms));
            }
            (verb.to_owned(), subject, meta.join(" · "))
        }
        // A command like any other, where it runs said after it.
        // Once the starting call is over the command is under way, never
        // finished: how it ends is its task row's to say, and while it runs
        // the agent's activity counts it.
        RowKind::Background {
            command,
            description,
            running,
            ..
        } => {
            let (verb, meta) = if *running {
                ("Running", "in background")
            } else {
                ("Started in background", "")
            };
            if described_command(row).is_some() {
                let meta = if *running {
                    meta
                } else {
                    "started in background"
                };
                return (
                    String::new(),
                    first_line(description).to_owned(),
                    meta.to_owned(),
                );
            }
            (
                verb.to_owned(),
                first_line(command).to_owned(),
                meta.to_owned(),
            )
        }
        RowKind::Task {
            description,
            state,
            exit_code,
            ..
        } => {
            let verb = match state {
                CallPhase::Failed => "Background task failed",
                CallPhase::Cancelled | CallPhase::Denied => "Background task stopped",
                CallPhase::Asking | CallPhase::Pending | CallPhase::Running => {
                    "Background task running"
                }
                CallPhase::Succeeded => "Background task finished",
            };
            let meta = match exit_code {
                Some(code) if *state == CallPhase::Failed => format!("exit {code}"),
                _ => String::new(),
            };
            // "Background task finished: Run the nightly build".
            let subject = first_line(description).to_owned();
            let verb = if subject.is_empty() {
                verb.to_owned()
            } else {
                format!("{verb}:")
            };
            (verb, subject, meta)
        }
        RowKind::Image {
            image,
            path,
            generated,
        } => {
            let subject = if path.is_empty() {
                image.as_ref().map(|b| b.name.clone()).unwrap_or_default()
            } else {
                path.clone()
            };
            let verb = if *generated {
                "Generated image"
            } else {
                "Viewed image"
            };
            (verb.to_owned(), subject, String::new())
        }
        _ => (String::new(), String::new(), String::new()),
    }
}

/// The columns of a step's subject kept before its meta is cut.
const SUBJECT_LEAST: usize = 24;
/// A step's meta cut shorter than this is left out.
const META_LEAST: usize = 8;

/// The step's facts with how the person answered its ask after them:
/// "allowed", "always allowed" when the answer made a rule, "denied"
/// unless the verb already says so. A refusal's note goes on its own line,
/// not here.
fn decided(mut parts: Vec<String>, row: &Row, verb_says_denied: bool) -> String {
    parts.retain(|part| !part.is_empty());
    if let Some(decision) = &row.decision {
        match decision.outcome {
            DecisionView::Allowed => parts.push(match &decision.granted {
                Some(granted) => crate::words::grant_words(granted),
                None => "allowed".into(),
            }),
            DecisionView::AutoApproved => parts.push("auto-approved".into()),
            DecisionView::Denied if verb_says_denied => {}
            DecisionView::Denied => parts.push("denied".into()),
            DecisionView::Dismissed => parts.push("dismissed".into()),
        }
    }
    parts.join(" · ")
}

/// One step: a line of verb, subject and meta on the rail, then its detail
/// when opened.
#[allow(clippy::too_many_arguments)]
fn step(
    drawn: &mut Drawn,
    row: &Row,
    expanded: bool,
    current: bool,
    facts: &RowFacts,
    width: usize,
    theme: Theme,
) -> Option<()> {
    let opened = facts.opened.as_ref();
    let (verb, subject, meta) = step_words(row, opened);
    let meta = match (&facts.live_time, meta.is_empty()) {
        (Some(time), true) => time.clone(),
        (Some(time), false) => format!("{meta} · {time}"),
        (None, _) => meta,
    };
    if verb.is_empty() && subject.is_empty() {
        return None;
    }
    let heading_from = drawn.lines.len();
    // An open ask points at this step: it waits on the person, so it reads
    // as the step under way, marked in the attention ink, and nothing it has not
    // done yet is said about it. A call that started an agent is marked
    // as that agent stands instead: waiting on you, at work, or failed.
    let (asking, failed, current) = match opened {
        Some(opened) => (
            false,
            matches!(
                opened.phase,
                PhaseView::Exited {
                    cause: ExitCause::Failed(_)
                }
            ),
            current || matches!(opened.phase, PhaseView::Starting | PhaseView::Working),
        ),
        None => (
            row.call_phase() == Some(CallPhase::Asking),
            row.call_phase() == Some(CallPhase::Failed),
            current,
        ),
    };
    let waits = asking || opened.is_some_and(|opened| opened.phase == PhaseView::NeedsYou);
    let meta = if asking { String::new() } else { meta };
    let current = current || waits;
    let (words, subject_style) = if failed {
        (theme.error(), theme.error())
    } else if current {
        (theme.bright(), theme.bright())
    } else {
        (theme.muted(), theme.muted())
    };
    let mut line = Line::default();
    pad_to(&mut line, EDGE);
    if failed {
        push(&mut line, "✗", theme.error(), width);
    } else if waits {
        push(&mut line, "●", theme.attention(), width);
    } else if current {
        push(&mut line, "●", theme.text(), width);
    } else {
        push(&mut line, "│", theme.hairline(), width);
    }
    pad_to(&mut line, WORDS);
    // The diff has one place, the header's [Diff]; a step opens to its
    // own patch.
    // Two blank columns at the right, as at the left.
    let width = width.saturating_sub(2);
    // The verb and some of the subject keep their place; a long meta
    // ("always allowed … in this project") gives way to them, cut, or goes.
    let least = text::str_width(&verb)
        + if subject.is_empty() {
            0
        } else {
            1 + text::str_width(&subject).min(SUBJECT_LEAST)
        };
    let spare = width.saturating_sub(WORDS + least);
    let meta = if meta.is_empty() || spare < META_LEAST + 3 {
        String::new()
    } else {
        text::ellipsize_words(&meta, spare - 3)
    };
    let tail_width = if meta.is_empty() {
        0
    } else {
        text::str_width(&meta) + 3
    };
    let room = width.saturating_sub(tail_width);
    // The file the step names opens from its name, once there is one: an
    // edit not yet allowed may be of a file that does not exist.
    let file = match &row.kind {
        RowKind::FileChange { files, state } if *state == CallPhase::Succeeded => {
            files.first().and_then(FileRow::link)
        }
        _ => row.reads.clone(),
    };
    let mut named = None;
    push(&mut line, verb.clone(), words, room);
    if !subject.is_empty() {
        if !verb.is_empty() {
            push(&mut line, " ", words, room);
        }
        let left = room.saturating_sub(text::line_width(&line));
        // A path or command keeps its end; the agent's own words, cut
        // from their end as words are, by the push.
        let shown = if text::str_width(&subject) > left && left > 8 && !verb.is_empty() {
            text::tail(&subject, left)
        } else {
            subject
        };
        // A tool-server call names its tool in the reading ink after the
        // server, unless the line has its own ink.
        match &row.kind {
            RowKind::ToolCall { tool, .. }
                if !failed && !current && shown.ends_with(tool.as_str()) && !tool.is_empty() =>
            {
                let (server, tool) = shown.split_at(shown.len() - tool.len());
                push(&mut line, server, subject_style, room);
                push(&mut line, tool, theme.text(), room);
            }
            _ => {
                let ink = match &file {
                    Some(_) => subject_style.add_modifier(DOTTED),
                    None => subject_style,
                };
                let from = text::line_width(&line);
                push(&mut line, shown, ink, room);
                named = Some((from, text::line_width(&line)));
            }
        }
    }
    if !meta.is_empty() {
        // An agent waiting on you says so in the attention ink.
        let ink = if waits && opened.is_some() {
            theme.attention()
        } else {
            theme.faint()
        };
        push(&mut line, format!(" · {meta}"), ink, width);
    }
    let image = match &row.kind {
        RowKind::Image { image, .. } => image.as_ref(),
        _ => None,
    };
    // An image's line opens the image; it has no detail of its own to show.
    // A call that started an agent opens that agent's chat, as a tap does
    // on the phone; its detail opens from the leader's open.
    let hits = match (image, opened) {
        (Some(blob), _) => vec![(None, FeedHit::Attachment(blob.clone()))],
        (None, Some(opened)) => vec![(None, FeedHit::Agent(opened.agent.clone()))],
        (None, None) => vec![(None, FeedHit::Step(row.id.clone()))],
    };
    let named = named
        .zip(file)
        .map(|(at, file)| (Some(at), FeedHit::File(file)));
    let hits = named.into_iter().chain(hits).collect();
    drawn.lines.push(line);
    drawn.hits.push(hits);
    let command_at = described_command(row).map(|command| {
        let at = drawn.lines.len();
        command_line(drawn, row, command, true, width, theme);
        (at, drawn.copy.remove(&at))
    });
    if let Some(blob) = image
        && let Some(room) = thumbnail_room(blob, facts.thumbnails)
    {
        drawn.thumbnail(blob, room, DETAIL);
    }
    // A refusal's note, what the person told the agent instead, under it.
    if let Some(note) = row
        .decision
        .as_ref()
        .filter(|decision| decision.outcome == DecisionView::Denied)
        .and_then(|decision| decision.note.as_ref())
    {
        let mut said = Line::default();
        pad_to(&mut said, EDGE);
        push(&mut said, "│", theme.hairline(), width);
        pad_to(&mut said, WORDS);
        push(
            &mut said,
            format!("\u{201c}{}\u{201d}", first_line(note)),
            theme.faint(),
            width,
        );
        drawn.hit_line(said, FeedHit::Step(row.id.clone()));
    }
    // A multi-file change names each further file on its own line.
    if let RowKind::FileChange { files, state } = &row.kind {
        for file in files.iter().skip(1) {
            let mut more = Line::default();
            pad_to(&mut more, EDGE);
            push(&mut more, "│", theme.hairline(), width);
            pad_to(&mut more, WORDS);
            push(&mut more, "and ", theme.muted(), width);
            let link = file.link().filter(|_| *state == CallPhase::Succeeded);
            let ink = match &link {
                Some(_) => theme.muted().add_modifier(DOTTED),
                None => theme.muted(),
            };
            let from = text::line_width(&more);
            push(&mut more, file.path.clone(), ink, width);
            let named =
                link.map(|link| (Some((from, text::line_width(&more))), FeedHit::File(link)));
            let detail = match &file.change {
                FileChangeView::Edited => format!(" · +{} −{}", file.added, file.removed),
                FileChangeView::Created { lines } => {
                    format!(" · created · {}", lines_words(*lines))
                }
                FileChangeView::Writing { lines } => format!(" · {}", lines_words(*lines)),
                FileChangeView::Moved { to } => format!(" → {to}"),
                FileChangeView::Deleted => " · deleted".to_owned(),
            };
            push(&mut more, detail, theme.faint(), width);
            let step = (None, FeedHit::Step(row.id.clone()));
            drawn.lines.push(more);
            drawn.hits.push(named.into_iter().chain([step]).collect());
        }
    }
    // The rail and the mark beside the words are the drawing's.
    for at in heading_from..drawn.lines.len() {
        let to = LineText::of(&drawn.lines[at]).to;
        drawn.copy.insert(
            at,
            LineText {
                from: WORDS,
                to,
                ..LineText::default()
            },
        );
    }
    // The command under a description copies as the command alone.
    if let Some((at, Some(copied))) = command_at {
        drawn.copy.insert(at, copied);
    }
    if expanded {
        let patch = facts
            .patch
            .as_ref()
            .filter(|_| matches!(row.kind, RowKind::FileChange { .. }));
        for (at, line) in step_detail(row, facts, width, theme)
            .into_iter()
            .enumerate()
        {
            let code_from = patch
                .filter(|patch| at < patch.lines().count())
                .map(patch_gutter);
            let mut railed = Line::default();
            pad_to(&mut railed, EDGE);
            push(&mut railed, "│", theme.hairline(), width);
            pad_to(&mut railed, DETAIL);
            // The detail's own indent gives way to the rail and the column.
            railed.spans.extend(line.spans.into_iter().skip(1));
            let copied = match code_from {
                Some(gutter) => LineText {
                    from: DETAIL + gutter,
                    to: text::line_width(&railed),
                    join: Join::New,
                    exact: true,
                },
                None => LineText {
                    from: DETAIL,
                    to: LineText::of(&railed).to,
                    ..LineText::default()
                },
            };
            drawn.copy.insert(drawn.lines.len(), copied);
            drawn.hit_line(railed, FeedHit::Step(row.id.clone()));
        }
    }
    Some(())
}

/// A step's detail: a command's output, an edit's patch, a call's result,
/// a subagent's answer. Each line starts with the indent `detail` and
/// `patch_lines` give as its own first span, which the rail replaces.
fn step_detail(row: &Row, facts: &RowFacts, width: usize, theme: Theme) -> Vec<Line<'static>> {
    // Their text starts four in; ours starts at the detail column.
    let width = width.saturating_sub(DETAIL - 4);
    match &row.kind {
        RowKind::Command {
            output_trimmed,
            output_tail,
            output_lines,
            state,
            ..
        } => {
            // How it ended: the output's last lines, the rest counted above
            // them. Long output is not for reading here.
            let style = if *state == CallPhase::Failed {
                theme.error()
            } else {
                theme.muted()
            };
            let earlier = (*output_lines as usize).saturating_sub(output_tail.len());
            let mut lines = Vec::new();
            if *output_trimmed {
                lines.push(Line::from(vec![
                    Span::raw("    "),
                    Span::styled("… earlier output trimmed", theme.faint()),
                ]));
            }
            if earlier > 0 {
                let s = if earlier == 1 { "" } else { "s" };
                lines.push(Line::from(vec![
                    Span::raw("    "),
                    Span::styled(
                        format!("… {} earlier line{s}", text::thousands(earlier)),
                        theme.faint(),
                    ),
                ]));
            }
            lines.extend(detail(
                &output_tail.join("\n"),
                width,
                style,
                usize::MAX,
                theme,
            ));
            lines
        }
        RowKind::FileChange { files, .. } => facts
            .patch
            .as_ref()
            .map(|patch| {
                // The patch is the first file's.
                let path = files.first().map_or("", |file| file.path.as_str());
                patch_lines(patch, path, true, facts.leader, width, theme)
            })
            .unwrap_or_default(),
        RowKind::ToolCall { result, .. } if !result.is_empty() => {
            detail(result, width, theme.muted(), DETAIL_LINES, theme)
        }
        RowKind::Asked { sent, result, .. } => rows::sent_and_answered(sent, result, width, theme),
        RowKind::Child { result, .. } if !result.is_empty() => {
            detail(result, width, theme.error(), DETAIL_LINES, theme)
        }
        // Why a read or search failed, or what it found.
        RowKind::Explore { result, state, .. } if !result.is_empty() => {
            let style = if *state == CallPhase::Failed {
                theme.error()
            } else {
                theme.muted()
            };
            detail(result, width, style, DETAIL_LINES, theme)
        }
        RowKind::Subagent { answer, .. } if !answer.is_empty() => {
            detail(answer, width, theme.muted(), DETAIL_LINES, theme)
        }
        RowKind::Task { result, .. } if !result.is_empty() => {
            detail(result, width, theme.muted(), DETAIL_LINES, theme)
        }
        _ => Vec::new(),
    }
}

/// "14:07": the local time a row was written.
pub fn clock(at_ms: i64) -> String {
    local_time(at_ms)
        .map(|at| at.strftime("%H:%M").to_string())
        .unwrap_or_default()
}

/// A moment as the person reads it: on this machine's clock. The crate's
/// own tests, and the component vocabulary once it has drawn, read UTC
/// instead, so a golden drawn from real timestamps reads the same in every
/// time zone.
pub(crate) fn local_time(at_ms: i64) -> Option<jiff::Zoned> {
    let at = jiff::Timestamp::from_millisecond(at_ms).ok()?;
    let zone = if cfg!(test) || times_in_utc() {
        jiff::tz::TimeZone::UTC
    } else {
        jiff::tz::TimeZone::system()
    };
    Some(at.to_zoned(zone))
}

/// Times are drawn in UTC rather than the machine's zone, so a drawing
/// made for a golden reads the same wherever it is made.
pub static TIMES_IN_UTC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn times_in_utc() -> bool {
    TIMES_IN_UTC.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(width: u32, height: u32) -> Option<Size> {
        let blob = BlobRef {
            width,
            height,
            ..Default::default()
        };
        thumbnail_room(&blob, Some(Size::new(10, 20)))
    }

    #[test]
    fn a_thumbnail_takes_its_pictures_own_shape_within_the_most_it_may() {
        assert_eq!(room(4000, 500), Some(Size::new(40, 3)), "wide");
        assert_eq!(room(500, 4000), Some(Size::new(3, 10)), "tall");
        assert_eq!(room(95, 41), Some(Size::new(10, 3)), "smaller than that");
        assert_eq!(room(60_000, 1), Some(Size::new(40, 1)), "a sliver");
        assert_eq!(room(0, 0), None, "of no known size");
    }
}
