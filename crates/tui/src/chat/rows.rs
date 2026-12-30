//! Chat rows as terminal lines. Each row is one line of glyph, verb, subject
//! and ` · ` meta; rows that open show their detail below when the reader
//! expands them. Wording lives here; the facts come from `app_core::Row`.

use app_core::{CallPhase, ExploreVerb, NoticeReason, NoticeSeverity, PatchHead, Row, RowKind};
use ratatui::layout::Size;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ui_format::{AttachmentView, LineKind, ProsePart, Segment};
use wire::{BoundaryKind, EnvelopeKind, SendState};

use super::selection::Join;
use crate::markdown::LinkTo;
use crate::text::{self, first_line, push};
use crate::theme::Theme;

/// Where body text starts.
pub(crate) const INDENT: usize = 4;
/// Lines of an opened body before it is cut with a count.
pub const OPEN_LINES: usize = 40;

/// What a row shows beyond its own view value, looked up by the layout.
#[derive(Clone, Debug)]
pub struct RowFacts {
    /// A landed file change's patch head.
    pub patch: Option<PatchHead>,
    /// The leader key, for the keys a row names.
    pub leader: char,
    /// A cell's size in pixels, on a terminal that draws images: an image
    /// leaves room for its thumbnail.
    pub thumbnails: Option<Size>,
    /// The agent the row opens, as the fleet has it: how it stands is the
    /// agent's, never the call's, since a call can return while its
    /// subagent runs on. None when the row opens nothing or the fleet does
    /// not hold the agent, and then the call's own state is drawn.
    pub opened: Option<app_core::OpenedAgent>,
    /// The folded group of subagents this row draws for, with where its
    /// agents stand; or, on an open group's first call, the line above it.
    pub group: Option<GroupLine>,
    /// The agent's device by name, for a turn's line to say which is away;
    /// None where the chat does not name it.
    pub host: Option<String>,
    /// How long the step carrying the live mark has been at work, said on
    /// its line: the chat's one live line is that step's.
    pub live_time: Option<String>,
}

/// The line a group of subagents draws at its first call.
#[derive(Clone, Debug)]
pub struct GroupLine {
    pub state: app_core::GroupState,
    pub open: bool,
}

impl Default for RowFacts {
    fn default() -> Self {
        RowFacts {
            patch: None,
            leader: 'a',
            thumbnails: None,
            opened: None,
            group: None,
            host: None,
            live_time: None,
        }
    }
}

/// The lines one row draws at `width`, its trailing blank separator
/// included; `expanded` when the reader opened it.
pub fn row_lines(row: &Row, expanded: bool, width: usize, theme: Theme) -> Vec<Line<'static>> {
    let mut lines = body(row, expanded, width, theme);
    if lines.is_empty() {
        return lines;
    }
    if row.attention {
        let bar = Span::styled("▌", theme.attention());
        // The bar takes the row's first cell, so the row keeps its width.
        for line in &mut lines {
            if let Some(first) = line.spans.first_mut() {
                let mut chars = first.content.chars();
                if matches!(chars.next(), Some(' ' | '▎' | '│')) {
                    *first = Span::styled(chars.as_str().to_owned(), first.style);
                }
            }
            line.spans.insert(0, bar.clone());
        }
    }
    lines.push(Line::default());
    lines
}

/// A call's phase as a word after it, for a row whose verb does not say
/// it. With a decision on the row, the decision says what came of asking,
/// so the phase's word for the same thing is left to it.
pub(crate) fn state_meta(phase: CallPhase, decided: bool) -> Option<&'static str> {
    match phase {
        CallPhase::Asking | CallPhase::Pending if decided => None,
        CallPhase::Asking | CallPhase::Pending => Some("waiting"),
        CallPhase::Running => Some("running"),
        CallPhase::Succeeded => None,
        CallPhase::Failed => Some("failed"),
        CallPhase::Denied | CallPhase::Cancelled if decided => None,
        CallPhase::Denied => Some("denied"),
        CallPhase::Cancelled => Some("cancelled"),
    }
}

/// A call's verb says what happened to it: asking the person, under way,
/// refused, cancelled or done. The meta then never repeats it.
pub(crate) fn call_verb(phase: CallPhase, [wants, doing, done]: [&'static str; 3]) -> &'static str {
    match phase {
        CallPhase::Denied => "Denied",
        CallPhase::Asking => wants,
        CallPhase::Pending | CallPhase::Running => doing,
        CallPhase::Cancelled => "Cancelled",
        CallPhase::Succeeded | CallPhase::Failed => done,
    }
}

/// "  ✔ Ran cargo test · exit 101 · 4.2s": the subject gives way first, so
/// the meta always shows.
fn head(
    glyph: (&str, Style),
    verb: &str,
    subject: &str,
    meta: &str,
    width: usize,
    theme: Theme,
) -> Line<'static> {
    let mut line = Line::from(Span::raw("  "));
    push(&mut line, glyph.0, glyph.1, width);
    push(&mut line, " ", theme.text(), width);
    let meta = if meta.is_empty() {
        String::new()
    } else if subject.is_empty() && verb.is_empty() {
        meta.to_owned()
    } else {
        format!(" · {meta}")
    };
    let room = width.saturating_sub(text::str_width(&meta));
    if !verb.is_empty() {
        push(&mut line, verb, theme.emphasis(), room);
        if !subject.is_empty() {
            push(&mut line, " ", theme.text(), room);
        }
    }
    push(&mut line, subject, theme.code(), room);
    push(&mut line, meta, theme.muted(), width);
    line
}

/// A request that took a key, opened: what was sent, then what came back.
pub(crate) fn sent_and_answered(
    sent: &str,
    answer: &str,
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    let mut lines = detail(sent, width, theme.text(), OPEN_LINES, theme);
    if !answer.is_empty() {
        lines.push(Line::default());
        lines.extend(detail(answer, width, theme.muted(), OPEN_LINES, theme));
    }
    lines
}

/// Indented body lines, cut with a count past `limit`.
pub(crate) fn detail(
    text: &str,
    width: usize,
    style: Style,
    limit: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    let wrapped = text::wrap(text, width.saturating_sub(INDENT));
    let total = wrapped.len();
    let mut lines: Vec<Line<'static>> = wrapped
        .into_iter()
        .take(limit)
        .map(|line| {
            Line::from(vec![
                Span::raw(" ".repeat(INDENT)),
                Span::styled(line, style),
            ])
        })
        .collect();
    if total > limit {
        lines.push(Line::from(vec![
            Span::raw(" ".repeat(INDENT)),
            Span::styled(format!("··· {} more lines", total - limit), theme.muted()),
        ]));
    }
    lines
}

/// A link on a drawn line: its columns and where it goes.
pub(crate) type Link = (usize, usize, LinkTo);

/// A drawn markdown line, its links, and where its copied words start,
/// A drawn line of markdown: its spans, the links on it, and where its words
/// begin and end, how it continues the line before, and whether it is a code
/// line.
pub(crate) type LinkedLine = (Line<'static>, Vec<Link>, (usize, usize, Join, bool));

/// Markdown drawn at the text's indent, each line with the links on it by
/// column, for a feed that opens them on a click, and where the line starts
/// and ends its words and how it continues the one before when copied.
/// `streaming` is for words still being written.
pub(crate) fn markdown_linked(
    markdown: &ui_format::Markdown,
    streaming: bool,
    width: usize,
    theme: Theme,
) -> Vec<LinkedLine> {
    crate::markdown::markdown_lines(
        markdown,
        streaming,
        width.saturating_sub(INDENT).max(1),
        theme,
    )
    .iter()
    .map(|line| {
        let mut spans = vec![Span::raw(" ".repeat(INDENT))];
        spans.extend(line.spans.iter().cloned());
        let links = line
            .links
            .iter()
            .map(|(from, to, url)| (INDENT + from, INDENT + to, url.clone()))
            .collect();
        let copy_to = if line.exact || line.copy_to > 0 {
            INDENT + line.copy_to
        } else {
            0
        };
        let copied = (INDENT + line.copy_from, copy_to, line.join, line.exact);
        (Line::from(spans), links, copied)
    })
    .collect()
}

/// An attachment's chip, from its reference alone.
pub fn chip(view: &AttachmentView) -> String {
    match view {
        // The name says what it is.
        AttachmentView::Image(blob) | AttachmentView::Video(blob) | AttachmentView::File(blob) => {
            format!("[{} · {}]", blob.name, text::bytes(blob.size))
        }
        AttachmentView::Text { name, lines, .. } => {
            format!("[{name} · {}]", super::feed::lines_words(*lines))
        }
        AttachmentView::SentReview { comments, .. } => match comments {
            1 => "[review · 1 comment]".into(),
            n => format!("[review · {n} comments]"),
        },
        AttachmentView::Page {
            title, comments, ..
        } => match comments {
            1 => format!("[{title} · 1 comment]"),
            n => format!("[{title} · {n} comments]"),
        },
        AttachmentView::Terminal(card) => {
            let what = if card.command.is_empty() {
                card.name.clone()
            } else {
                format!("$ {}", card.command)
            };
            match card.exit_code {
                Some(code) if code != 0 => format!("[{what} · exit {code}]"),
                _ => format!("[{what}]"),
            }
        }
        AttachmentView::Empty => "[attachment]".into(),
    }
}

/// How a sent message's drawn line reads when copied.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowShape {
    pub join: Join,
    /// The columns before its words: a quote's rail.
    pub from: usize,
    /// A code line, copied as drawn.
    pub exact: bool,
    /// The links on it by column.
    pub links: Vec<Link>,
    /// The chips on it that a click opens.
    pub opening: OpeningChips,
}

/// The chips on one line that a click opens, by their columns.
pub(crate) type OpeningChips = Vec<(usize, usize, Opened)>;

/// What opening a chip shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opened {
    /// An image or file, in the app the system picks for it.
    Attachment(wire::BlobRef),
    /// The round a sent review closed, as the agent's host holds it, or
    /// the text the agent read when the host no longer does.
    Round {
        review: ui_format::SentReviewRef,
        text: String,
    },
}

/// An attachment that can be opened in its own app: an image, a video or
/// another file.
pub(crate) fn opens(view: &AttachmentView) -> Option<&wire::BlobRef> {
    match view {
        AttachmentView::Image(blob) | AttachmentView::Video(blob) | AttachmentView::File(blob) => {
            Some(blob)
        }
        AttachmentView::Terminal(card) => card.file.as_ref(),
        _ => None,
    }
}

/// What a click on the attachment's chip opens: an image or a file, or a
/// sent review's round.
pub(crate) fn opened(view: &AttachmentView) -> Option<Opened> {
    match view {
        AttachmentView::SentReview { review, text, .. } => Some(Opened::Round {
            review: review.clone(),
            text: text.clone(),
        }),
        _ => opens(view).cloned().map(Opened::Attachment),
    }
}

/// A chip's look: underlined like a link when a click opens it.
pub(crate) fn chip_style(view: &AttachmentView, theme: Theme) -> Style {
    match opened(view) {
        Some(_) => theme.chip_raised().add_modifier(Modifier::UNDERLINED),
        None => theme.chip_raised(),
    }
}

/// Text with chips at their places, wrapped at `width` in `style`.
pub fn segment_lines(
    segments: &[Segment],
    width: usize,
    style: Style,
    theme: Theme,
) -> Vec<Line<'static>> {
    segment_rows(segments, width, style, theme)
        .into_iter()
        .map(|(line, _)| line)
        .collect()
}

/// [`segment_lines`], each with how it reads when copied. A line starting
/// `>` is a quote: on a rail in the quieter ink, as the composer shows it.
/// A row's words and attachments as the segments they were parsed from.
pub(crate) fn segments_of(parts: &[ProsePart]) -> Vec<Segment> {
    parts
        .iter()
        .map(|part| match part {
            ProsePart::Text(text) => Segment::Text(text.source.clone()),
            ProsePart::Attachment(view) => Segment::Attachment(view.clone()),
        })
        .collect()
}

pub(crate) fn segment_rows(
    segments: &[Segment],
    width: usize,
    style: Style,
    theme: Theme,
) -> Vec<(Line<'static>, RowShape)> {
    let mut lines: Vec<Line<'static>> = vec![Line::default()];
    let mut shapes = vec![RowShape::default()];
    let width = width.max(1);
    for segment in segments {
        match segment {
            Segment::Text(text) => {
                for (i, part) in text.split('\n').enumerate() {
                    if i > 0 {
                        lines.push(Line::default());
                        shapes.push(RowShape::default());
                    }
                    let used = lines.last().map_or(0, text::line_width);
                    if used == 0 && part.starts_with('>') {
                        let body = &part[1..];
                        let body = body.strip_prefix(' ').unwrap_or(body);
                        let room = width.saturating_sub(2).max(1);
                        let wrapped = text::wrap_after_joined(body, room, room);
                        for (j, (piece, join)) in wrapped.into_iter().enumerate() {
                            if j > 0 {
                                lines.push(Line::default());
                                shapes.push(RowShape {
                                    join,
                                    ..RowShape::default()
                                });
                            }
                            if let (Some(last), Some(shape)) = (lines.last_mut(), shapes.last_mut())
                            {
                                shape.from = 2;
                                last.spans.push(Span::styled("│ ", theme.faint()));
                                last.spans.push(Span::styled(piece, theme.muted()));
                            }
                        }
                        continue;
                    }
                    // Words after a chip fill what is left of its line, then
                    // wrap at the message's whole width.
                    let wrapped = text::wrap_after_joined(part, width.saturating_sub(used), width);
                    for (j, (piece, join)) in wrapped.into_iter().enumerate() {
                        if j > 0 {
                            lines.push(Line::default());
                            shapes.push(RowShape {
                                join,
                                ..RowShape::default()
                            });
                        }
                        if let Some(last) = lines.last_mut() {
                            last.spans.push(Span::styled(piece, style));
                        }
                    }
                }
            }
            Segment::Attachment(view) => {
                let chip = chip(view);
                let used = lines.last().map_or(0, text::line_width);
                if used > 0 && used + text::str_width(&chip) + 1 > width {
                    lines.push(Line::default());
                    shapes.push(RowShape::default());
                } else if used > 0
                    && let Some(last) = lines.last_mut()
                {
                    last.spans.push(Span::styled(" ", style));
                }
                if let (Some(last), Some(shape)) = (lines.last_mut(), shapes.last_mut()) {
                    let from = text::line_width(last);
                    let shown = text::ellipsize(&chip, width);
                    let to = from + text::str_width(&shown);
                    last.spans
                        .push(Span::styled(shown, chip_style(view, theme)));
                    if let Some(opened) = opened(view) {
                        shape.opening.push((from, to, opened));
                    }
                }
            }
        }
    }
    lines.into_iter().zip(shapes).collect()
}

/// The columns of a [`patch_lines`] row before its code: the line number,
/// its rule and the sign.
pub(crate) fn patch_gutter(patch: &app_core::PatchHead) -> usize {
    let digits = patch
        .lines()
        .filter_map(|line| line.number)
        .max()
        .map_or(0, |n| n.to_string().len());
    if digits > 0 { digits + 3 + 1 } else { 1 }
}

pub(crate) fn explore_verb(verb: ExploreVerb) -> &'static str {
    match verb {
        ExploreVerb::Read => "Read",
        ExploreVerb::Search => "Searched",
        ExploreVerb::List => "Listed",
        ExploreVerb::Fetch => "Fetched",
        ExploreVerb::WebSearch => "Searched the web",
    }
}

fn body(row: &Row, expanded: bool, width: usize, theme: Theme) -> Vec<Line<'static>> {
    let open = expanded;
    match &row.kind {
        // The feed draws the person's and the agent's words, the steps,
        // the asks and the turns' ends.
        RowKind::Prompt { .. }
        | RowKind::Prose { .. }
        | RowKind::Thinking { .. }
        | RowKind::ToolCall { .. }
        | RowKind::Asked { .. }
        | RowKind::Child { .. }
        | RowKind::FileChange { .. }
        | RowKind::Command { .. }
        | RowKind::Explore { .. }
        | RowKind::Subagent { .. }
        | RowKind::Background { .. }
        | RowKind::Task { .. }
        | RowKind::Image { .. }
        | RowKind::Ask(_)
        | RowKind::TurnLine(_)
        | RowKind::EarlierWork { .. } => Vec::new(),
        RowKind::SlashOutput {
            command,
            args,
            output,
        } => {
            let subject = if args.is_empty() {
                command.clone()
            } else {
                format!("{command} {args}")
            };
            let mut lines = vec![head(("/", theme.muted()), "", &subject, "", width, theme)];
            let limit = if open { OPEN_LINES } else { 6 };
            lines.extend(detail(output, width, theme.muted(), limit, theme));
            lines
        }
        RowKind::Compaction {
            tokens_before,
            tokens_after,
            automatic,
            idle,
        } => {
            let mut words = String::from(if *idle {
                "Compacted while idle"
            } else {
                "Compacted"
            });
            if let (Some(before), Some(after)) = (tokens_before, tokens_after) {
                words.push_str(&format!(
                    " · {} → {}",
                    text::tokens(*before),
                    text::tokens(*after)
                ));
            }
            if *automatic && !*idle {
                words.push_str(" · automatic");
            }
            vec![rule(&words, width, theme)]
        }
        RowKind::Error {
            error_kind,
            message,
            attempts,
            gave_up,
        } => {
            let meta = match (*gave_up, *attempts > 1) {
                (true, true) => format!("gave up after {attempts} tries"),
                (false, true) => format!("{attempts} tries"),
                (_, false) => String::new(),
            };
            let subject = if error_kind.is_empty() {
                first_line(message).to_owned()
            } else {
                error_kind.clone()
            };
            let mut lines = vec![head(
                ("✗", theme.error()),
                "",
                &subject,
                &meta,
                width,
                theme,
            )];
            if !error_kind.is_empty() && !message.is_empty() {
                lines.extend(detail(
                    message,
                    width,
                    theme.muted(),
                    if open { OPEN_LINES } else { 3 },
                    theme,
                ));
            }
            lines
        }
        RowKind::Notice {
            reason,
            severity,
            title,
            text,
        } => {
            let glyph = match severity {
                NoticeSeverity::Error => ("✗", theme.error()),
                NoticeSeverity::Warning => ("!", theme.warning()),
                NoticeSeverity::Info => ("·", theme.muted()),
            };
            // The agent's title, else its words' first line, else what cut
            // the turn short; what is left of its words follows.
            let said = match reason {
                NoticeReason::Agent => "",
                NoticeReason::Refusal => "The model refused to continue",
                NoticeReason::MaxTokens => "The turn reached the model’s token limit",
                NoticeReason::MaxTurnRequests => "The turn reached its limit on model requests",
            };
            let (subject, rest) = if !title.is_empty() {
                (title.clone(), text.as_str())
            } else if text.trim().is_empty() {
                (said.to_owned(), "")
            } else {
                let first = first_line(text).to_owned();
                let rest = text.split_once('\n').map_or("", |(_, rest)| rest);
                (first, rest)
            };
            // The agent's own words, in plain ink: a notice names no
            // command or path for the code ink a step's subject takes.
            let mut first = Line::from(Span::raw("  "));
            push(&mut first, glyph.0, glyph.1, width);
            push(&mut first, " ", theme.text(), width);
            push(&mut first, subject, theme.text(), width);
            let mut lines = vec![first];
            if !rest.trim().is_empty() {
                lines.extend(detail(
                    rest.trim(),
                    width,
                    theme.muted(),
                    if open { OPEN_LINES } else { 3 },
                    theme,
                ));
            }
            lines
        }
        RowKind::ModelSwitch { to, reason } => {
            vec![head(
                ("⇄", theme.muted()),
                "Switched to",
                to,
                reason,
                width,
                theme,
            )]
        }
        RowKind::Boundary { kind, cause } => {
            let word = match kind {
                BoundaryKind::Started => "started",
                BoundaryKind::Cleared => "cleared",
                BoundaryKind::Compacted => "compacted",
                BoundaryKind::Resumed => "resumed",
                BoundaryKind::Forked => "forked",
                BoundaryKind::Restarted => "restarted",
                BoundaryKind::Exited => "exited",
                BoundaryKind::DaemonLost => "amux stopped",
                BoundaryKind::Unspecified => "session",
            };
            let words = if cause.is_empty() {
                word.to_owned()
            } else {
                format!("{word} · {cause}")
            };
            vec![rule(&words, width, theme)]
        }
        RowKind::AgentMessage {
            from,
            kind,
            text: body,
            to,
            sent,
            rejection,
            cannot_answer,
        } => {
            let (verb, who) = if to.is_empty() {
                ("From", from.as_str())
            } else {
                ("To", to.as_str())
            };
            let meta = match (kind, sent) {
                (EnvelopeKind::Finished, _) => "finished".to_owned(),
                (EnvelopeKind::Failed, _) => "failed".to_owned(),
                (EnvelopeKind::Stopped, _) => "stopped".to_owned(),
                (EnvelopeKind::Waits, _) => "waiting for you".to_owned(),
                (_, SendState::Sending) => "sending".to_owned(),
                (_, SendState::Rejected) => format!("not delivered · {rejection}"),
                _ if *cannot_answer => app_core::CANNOT_ANSWER.to_owned(),
                _ => String::new(),
            };
            let mut lines = vec![head(("✉", theme.muted()), verb, who, &meta, width, theme)];
            let limit = if open { OPEN_LINES } else { 1 };
            // Its attachments as chips where they stand, as in a prompt.
            let body: String = body
                .iter()
                .map(|part| match part {
                    ProsePart::Text(text) => text.source.clone(),
                    ProsePart::Attachment(view) => chip(view),
                })
                .collect();
            lines.extend(detail(body.trim(), width, theme.text(), limit, theme));
            lines
        }
        RowKind::AutoReview {
            status,
            status_word,
            risk,
            rationale,
            ..
        } => {
            let meta = if risk.is_empty() {
                String::new()
            } else {
                format!("{risk} risk")
            };
            // Codex's own word for a status this build does not know.
            let (verb, word) = match status {
                wire::ReviewStatus::Approved => ("Auto-approved", ""),
                wire::ReviewStatus::Denied => ("Auto-denied", ""),
                wire::ReviewStatus::InProgress => ("Auto-reviewing", ""),
                wire::ReviewStatus::Timeout => ("Auto-review timed out", ""),
                wire::ReviewStatus::Abort => ("Auto-review stopped", ""),
                wire::ReviewStatus::Unspecified => ("Auto-reviewed", status_word.as_str()),
            };
            let mut lines = vec![head(("⚖", theme.muted()), verb, word, &meta, width, theme)];
            if open {
                lines.extend(detail(rationale, width, theme.muted(), OPEN_LINES, theme));
            }
            lines
        }
        RowKind::KeyAnswer {
            answered,
            said,
            request,
            sent,
            answer,
            ..
        } => {
            use app_core::KeyAnswered::{CutOff, Refused, Stopped};
            let glyph = match answered {
                Refused | Stopped => ("⊘", theme.muted()),
                CutOff => ("!", theme.error()),
                _ => ("✓", theme.muted()),
            };
            let mut lines = vec![head(glyph, said, request, "", width, theme)];
            if open {
                lines.extend(sent_and_answered(sent, answer, width, theme));
            }
            lines
        }
        RowKind::KeyLocked { said } => {
            vec![head(("·", theme.muted()), said, "", "", width, theme)]
        }
        RowKind::SetUpReady { repository } => {
            let said = format!("New sandboxes for {repository} start ready");
            vec![head(("✓", theme.muted()), &said, "", "", width, theme)]
        }
        RowKind::Unrecognized { what, summary } => {
            vec![head(
                ("?", theme.muted()),
                "Unreadable",
                what,
                first_line(summary),
                width,
                theme,
            )]
        }
        RowKind::Hidden => Vec::new(),
    }
}

/// A landed edit's patch under its row: numbered lines in the diff
/// colours, their code coloured as the file at `path` is, then how much
/// more there is and the key that opens it.
pub(crate) fn patch_lines(
    patch: &PatchHead,
    path: &str,
    open: bool,
    leader: char,
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    let digits = patch
        .lines()
        .filter_map(|line| line.number)
        .max()
        .map_or(0, |n| n.to_string().len());
    let code = crate::code::patch(path, &patch.hunks);
    let mut lines = Vec::new();
    for (line, runs) in patch.lines().zip(code) {
        let (sign, style) = match line.kind {
            LineKind::Added => ("+", theme.diff_added()),
            LineKind::Removed => ("-", theme.diff_removed()),
            LineKind::Context => (" ", theme.diff_context()),
        };
        let number = line
            .number
            .map(|n| format!("{n:>digits$}"))
            .unwrap_or_else(|| " ".repeat(digits));
        let mut out = Line::from(Span::raw(" ".repeat(INDENT)));
        if digits > 0 {
            push(&mut out, format!("{number} │ "), theme.muted(), width);
        }
        push(&mut out, sign, style, width);
        text::push_runs(
            &mut out,
            &crate::code::diff_runs(&runs, style, theme),
            width,
        );
        lines.push(out);
    }
    if patch.more > 0 {
        let mut out = Line::from(Span::raw(" ".repeat(INDENT)));
        let words = if open {
            format!("··· {} more lines", patch.more)
        } else {
            format!("··· {} more lines · C-{leader} o open", patch.more)
        };
        push(&mut out, words, theme.muted(), width);
        lines.push(out);
    } else if patch.cut {
        let mut out = Line::from(Span::raw(" ".repeat(INDENT)));
        push(&mut out, "… change cut short", theme.faint(), width);
        lines.push(out);
    }
    lines
}

/// A session boundary, drawn like home's section headings: the words in
/// the faint ink, then a hairline to the right margin.
pub(crate) fn rule(words: &str, width: usize, theme: Theme) -> Line<'static> {
    let mut line = Line::from(Span::raw("  "));
    push(&mut line, format!("{words} "), theme.faint(), width);
    let end = width.saturating_sub(2);
    let used = text::line_width(&line);
    if used < end {
        line.spans
            .push(Span::styled("─".repeat(end - used), theme.hairline()));
    }
    line
}

/// Why something came to its end, in full: over as many lines as it takes,
/// the last of which goes on as [`rule`] does.
pub(crate) fn ended(words: &str, width: usize, theme: Theme) -> Vec<Line<'static>> {
    let mut lines = text::wrap(words, width.saturating_sub(4));
    let last = lines.pop().unwrap_or_default();
    let over = lines.into_iter().map(|line| {
        let words = Span::styled(line, theme.faint());
        Line::from(vec![Span::raw("  "), words])
    });
    over.chain([rule(&last, width, theme)]).collect()
}

#[cfg(test)]
mod tests {
    use app_core::PatchHead;
    use ui_format::{LineKind, PatchHunk, PatchLine};

    use super::*;

    fn words(lines: &[Line<'static>]) -> Vec<String> {
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn why_it_ended_is_read_whole_and_a_line_of_its_own_stays_one() {
        let said = "could not start: There is no branch sale in shop.\nfatal: no ref";
        let lines = words(&ended(said, 34, Theme::default()));
        assert_eq!(
            lines[..2],
            ["  could not start: There is no", "  branch sale in shop."]
        );
        assert!(lines[2].starts_with("  fatal: no ref ──"), "{lines:?}");
        assert_eq!(lines.len(), 3);
        assert_eq!(ended("finished", 34, Theme::default()).len(), 1);
    }

    /// A change amux cut because it was too long to send whole says so
    /// under its last line, as a command's trimmed output does above its
    /// first; an uncut one says nothing more.
    #[test]
    fn a_cut_change_says_it_was_cut_short() {
        let patch = |cut| PatchHead {
            hunks: vec![PatchHunk {
                start: None,
                lines: vec![PatchLine {
                    number: None,
                    kind: LineKind::Added,
                    text: "kept".into(),
                }],
            }],
            more: 0,
            cut,
        };
        let drawn = |cut| {
            words(&patch_lines(
                &patch(cut),
                "notes.txt",
                true,
                'a',
                80,
                Theme::default(),
            ))
        };
        let cut = drawn(true);
        assert_eq!(cut.len(), 2, "{cut:?}");
        assert_eq!(cut[1].trim(), "… change cut short");
        assert_eq!(drawn(false).len(), 1);
    }
}
