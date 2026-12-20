//! The chat's overview beside it: where the agent works, what it runs
//! on, and what is under way, each part folded or open as the core keeps
//! it.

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
    let mut clicks: Vec<(usize, Click)> = Vec::new();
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
            clicks.push((lines.len() - 1, Click::Do(TermIntent::Act(go.clone()))));
        }
    }
    for section in &card.sections {
        lines.push(edge(Line::default()));
        lines.push(edge(heading(section, theme, width)));
        if let Some(fold) = section.fold.ready() {
            clicks.push((lines.len() - 1, Click::Do(TermIntent::Act(fold.clone()))));
        }
        if section.folded {
            continue;
        }
        for (line, click) in section_lines(&card, section.section, now_ms, width, theme) {
            lines.push(edge(line));
            if let Some(click) = click {
                clicks.push((lines.len() - 1, click));
            }
        }
    }
    lines.truncate(usize::from(area.height));
    paint.render_widget(Paragraph::new(lines), area);
    clicks
        .into_iter()
        .filter(|(row, _)| *row < usize::from(area.height))
        .map(|(row, click)| Spot {
            area: Rect::new(area.x, area.y + row as u16, area.width, 1),
            click,
        })
        .collect()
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
    now_ms: i64,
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
        Section::Background => card
            .jobs
            .iter()
            .map(|job: &JobLine| {
                let ran = text::ran_for(now_ms - job.started_at_ms);
                let click = job
                    .show
                    .ready()
                    .map(|act| Click::Do(TermIntent::Act(act.clone())));
                (line(format!("{} · {ran}", job.words), theme.text()), click)
            })
            .collect(),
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
