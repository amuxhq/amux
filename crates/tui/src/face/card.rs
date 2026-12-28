//! The chat's overview beside it: where the agent works, what it runs
//! on, and what is under way, each part folded or open as the core keeps
//! it.

use std::ops::Range;

use app_core::card::{CardView, JobLine, RelatedAgent, Section, SectionLine};
use app_core::kit::ChatId;
use app_term::TermIntent;
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{Click, Face, Spot};
use crate::text::{self, push};
use crate::theme::Theme;

pub(super) fn draw(
    face: &mut Face,
    chat: &ChatId,
    paint: &mut Paint<'_>,
    area: Rect,
    now_ms: i64,
) -> Vec<Spot> {
    let theme = face.theme();
    // The words' room: the pane less the space that keeps them off its rule.
    let width = usize::from(area.width).saturating_sub(1);
    let Some(card) = face
        .screen
        .chats
        .get(chat)
        .and_then(|pane| pane.card.clone())
    else {
        return Vec::new();
    };
    let mut lines: Vec<Line<'static>> = Vec::new();
    // Each on its line, and on some columns of it where it is not the whole.
    let mut clicks: Vec<(usize, Option<Range<usize>>, Click)> = Vec::new();
    let picked = match &face.screen.frame.at {
        app_term::At::Chat(at) => at.job_picked,
        _ => None,
    };
    let mut picked_at = 0;
    // The rule beside the pane is the chat's to draw; a space keeps the
    // words off it.
    let edge = |line: Line<'static>| {
        let mut out = Line::from(" ");
        out.spans.extend(line.spans);
        out
    };
    let works = &card.works_in;
    let mut place = Line::default();
    let folder = if works.here {
        text::tilde(&works.folder)
    } else {
        works.folder.clone()
    };
    push(&mut place, folder, theme.muted(), width);
    lines.push(edge(place));
    if let Some(branch) = &works.branch {
        let mut line = Line::default();
        push(&mut line, branch, theme.faint(), width);
        lines.push(edge(line));
    }
    if let Some(parent) = &card.parent {
        let mut line = Line::default();
        push(
            &mut line,
            format!("started by {}", parent.card.name),
            theme.faint(),
            width,
        );
        lines.push(edge(line));
        if let Some(go) = parent.go.ready() {
            let go = Click::Do(TermIntent::Act(go.clone()));
            clicks.push((lines.len() - 1, None, go));
        }
    }
    for section in &card.sections {
        lines.push(edge(Line::default()));
        lines.push(edge(heading(section, theme, width)));
        if let Some(fold) = section.fold.ready() {
            let fold = Click::Do(TermIntent::Act(fold.clone()));
            clicks.push((lines.len() - 1, None, fold));
        }
        if section.folded {
            continue;
        }
        if section.section == Section::Background {
            for (at, it) in card.jobs.iter().enumerate() {
                let is_picked = picked == Some(at);
                let (line, stop) = job(it, is_picked, now_ms, width, theme);
                lines.push(edge(line));
                let row = lines.len() - 1;
                if let Some((columns, stop)) = stop {
                    // Past the space that keeps the words off the rule.
                    let columns = columns.start + 1..columns.end + 1;
                    clicks.push((row, Some(columns), stop));
                }
                if let Some(show) = it.show.ready() {
                    let show = Click::Do(TermIntent::Act(show.clone()));
                    clicks.push((row, None, show));
                }
                for part in it.refused.iter().flat_map(|why| refusal(why, width)) {
                    lines.push(edge(Line::from(Span::styled(part, theme.error()))));
                }
                if is_picked {
                    picked_at = lines.len();
                }
            }
            continue;
        }
        for (line, click) in section_lines(&card, section.section, width, theme) {
            lines.push(edge(line));
            if let Some(click) = click {
                clicks.push((lines.len() - 1, None, click));
            }
        }
    }
    // What the keys are on stays in sight.
    let height = usize::from(area.height);
    let above = picked_at.saturating_sub(height);
    let shown: Vec<_> = lines.into_iter().skip(above).take(height).collect();
    paint.render_widget(Paragraph::new(shown), area);
    let clicks = clicks.into_iter().filter_map(|(row, columns, click)| {
        let row = row.checked_sub(above).filter(|row| *row < height)?;
        let columns = columns.unwrap_or(0..usize::from(area.width));
        let (x, wide) = (columns.start as u16, columns.len() as u16);
        let area = Rect::new(area.x + x, area.y + row as u16, wide, 1);
        Some(Spot { area, click })
    });
    clicks.collect()
}

/// A background job, with how long it has run and what asks to stop it, which
/// is a click away on the columns it takes.
fn job(
    it: &JobLine,
    picked: bool,
    now_ms: i64,
    width: usize,
    theme: Theme,
) -> (Line<'static>, Option<(Range<usize>, Click)>) {
    const STOP: &str = "[Stop]";
    let (mark, ink) = match picked {
        true => ("› ", theme.emphasis()),
        false => ("  ", theme.text()),
    };
    let stands = match it.stopping {
        true => " · Stopping…".to_owned(),
        false => format!(" · {}", text::ran_for(now_ms - it.started_at_ms)),
    };
    let stop = it.stop.ready();
    let after = stop.map_or(0, |_| STOP.len() + 2);
    let room = width.saturating_sub(4 + stands.chars().count() + after);
    let mut line = Line::from(Span::styled(mark, theme.attention()));
    push(&mut line, text::ellipsize(&it.words, room), ink, width);
    push(&mut line, stands, theme.muted(), width);
    let stop = stop.map(|act| {
        push(&mut line, "  ", theme.muted(), width);
        let from = text::line_width(&line);
        let ink = if picked {
            theme.attention()
        } else {
            theme.muted()
        };
        push(&mut line, STOP, ink, width);
        let click = Click::Do(TermIntent::Act(act.clone()));
        (from..text::line_width(&line), click)
    });
    (line, stop)
}

/// Why its provider did not stop it, under the job.
fn refusal(why: &str, width: usize) -> Vec<String> {
    let parts = text::wrap(why, width.saturating_sub(6).max(12)).into_iter();
    parts.take(2).map(|part| format!("    {part}")).collect()
}

fn heading(section: &SectionLine, theme: Theme, width: usize) -> Line<'static> {
    let mut line = Line::default();
    let marker = if section.folded { "▸ " } else { "▾ " };
    push(&mut line, marker, theme.faint(), width);
    let name = match section.section {
        Section::Tasks => "Tasks",
        Section::Background => "Background",
        Section::Subagents => "Subagents",
    };
    push(&mut line, name, theme.muted(), width);
    if section.count > 0 {
        push(
            &mut line,
            format!(" {}", section.count),
            theme.faint(),
            width,
        );
    }
    line
}

fn section_lines(
    card: &CardView,
    section: Section,
    width: usize,
    theme: Theme,
) -> Vec<(Line<'static>, Option<Click>)> {
    let room = width.saturating_sub(4);
    let line = |words: String, style| {
        let mut line = Line::from(Span::raw("  "));
        push(&mut line, text::ellipsize(&words, room), style, width);
        line
    };
    match section {
        Section::Tasks => card
            .tasks
            .iter()
            .flat_map(|tasks| tasks.entries.iter())
            .map(|task| (line(task.subject.clone(), theme.text()), None))
            .collect(),
        // Each of its lines has more than one place to click.
        Section::Background => Vec::new(),
        Section::Subagents => card
            .subagents
            .iter()
            .chain(card.over.iter())
            .map(|agent: &RelatedAgent| {
                let click = agent
                    .go
                    .ready()
                    .map(|act| Click::Do(TermIntent::Act(act.clone())));
                (line(agent.card.name.clone(), theme.text()), click)
            })
            .collect(),
    }
}
