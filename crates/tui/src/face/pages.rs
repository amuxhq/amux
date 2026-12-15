//! The pages that are not a chat or home: a new agent, and the pages the
//! leader reaches.

use app_core::new_agent::{NewAgentView, WhyNot};
use app_core::{FieldId, Page};
use app_term::{Code, Key, TermIntent};
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use super::{Click, Face, Spot};
use crate::text::{self, pad_to, push};
use crate::theme::Theme;

const MARGIN: usize = 2;

/// Lines and what clicking along each does.
#[derive(Default)]
struct Laid {
    lines: Vec<Line<'static>>,
    spots: Vec<(usize, (usize, usize), Click)>,
}

impl Laid {
    fn spot(&mut self, from: usize, to: usize, click: Click) {
        let row = self.lines.len().saturating_sub(1);
        self.spots.push((row, (from, to), click));
    }

    fn paint(self, paint: &mut Paint<'_>, area: Rect) -> Vec<Spot> {
        let height = usize::from(area.height);
        let spots = self
            .spots
            .into_iter()
            .filter(|(row, _, _)| *row < height)
            .map(|(row, (from, to), click)| Spot {
                area: Rect::new(
                    area.x + from as u16,
                    area.y + row as u16,
                    to.saturating_sub(from) as u16,
                    1,
                ),
                click,
            })
            .collect();
        let mut lines = self.lines;
        lines.truncate(height);
        paint.render_widget(Paragraph::new(lines), area);
        spots
    }
}

fn top_line(words: &str, width: usize, theme: Theme) -> Line<'static> {
    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
    push(&mut line, "amux", theme.emphasis(), width);
    push(&mut line, format!("  {words}"), theme.muted(), width);
    line
}

/// Keys along the bottom, each a click.
fn hints(laid: &mut Laid, pairs: &[(&str, &str, Key)], width: usize, theme: Theme) {
    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
    let shown: Vec<(&str, &str)> = pairs.iter().map(|(key, word, _)| (*key, *word)).collect();
    let drawn = text::push_hints(&mut line, &shown, width.saturating_sub(MARGIN), theme);
    laid.lines.push(line);
    for (at, (from, to)) in drawn {
        laid.spot(from, to, Click::Key(pairs[at].2));
    }
}

fn why_not(why: &WhyNot) -> String {
    match why {
        WhyNot::Refused(words) => words.clone(),
        WhyNot::OutOfReach(Some(words)) => format!("its device cannot be reached: {words}"),
        WhyNot::OutOfReach(None) => "its device cannot be reached".to_owned(),
        WhyNot::Lost => "the connection broke before it started".to_owned(),
        WhyNot::NotKnown => "the connection broke, and it may have started".to_owned(),
    }
}

/// A new agent: what it is to work on, in a box like a chat's, with what
/// it will be on the box's bottom edge, each part a click to change.
pub(super) fn new_agent(
    face: &mut Face,
    paint: &mut Paint<'_>,
    area: Rect,
    footer: Option<Line<'static>>,
) -> Vec<Spot> {
    let theme = face.theme();
    let width = usize::from(area.width);
    let height = usize::from(area.height);
    let Some(view) = face.screen.pages.new_agent.clone() else {
        return Vec::new();
    };
    if width < 2 * MARGIN + 12 || height < 6 {
        return Vec::new();
    }
    let mut laid = Laid::default();
    laid.lines.push(Line::default());
    laid.lines.push(top_line("new agent", width, theme));
    let (choices, choice_spots) = choices(&view, width, theme);
    let id = FieldId::NewAgent(view.profile.clone());
    let empty = super::field::Editor::default();
    let editor = face.editor(&id).unwrap_or(&empty);
    let inner = width - 2 * MARGIN - 4;
    let (mut body, (row, col)) = super::compose::editor_lines(
        editor,
        &view.chips,
        "What should the new agent work on?",
        inner,
        theme,
    );
    for (i, line) in body.iter_mut().enumerate() {
        if let Some(first) = line.spans.first_mut() {
            *first = Span::styled(if i == 0 { "› " } else { "  " }, theme.muted());
        }
    }
    let most = (height / 3).saturating_sub(2).max(1);
    let skip = body.len().saturating_sub(most).min(row);
    let body: Vec<Line<'static>> = body.into_iter().skip(skip).take(most).collect();
    let said: Vec<String> = [
        view.why.as_ref().map(|why| format!("Could not start the agent: {}", why_not(why))),
        view.gave_way.clone(),
        view.unattached
            .as_ref()
            .map(|not| format!("{} is not attached", not.name)),
    ]
    .into_iter()
    .flatten()
    .flat_map(|words| text::wrap(&words, width - 2 * MARGIN))
    .collect();
    // As in a chat: a blank, the top line and a blank above; what went
    // wrong, the box, a blank to let it breathe and the keys below.
    let box_height = body.len() + 2;
    let used = laid.lines.len() + said.len() + box_height + 2;
    laid.lines
        .resize_with(height.saturating_sub(used) + laid.lines.len(), Line::default);
    for words in said {
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut line, words, theme.warning(), width);
        laid.lines.push(line);
    }
    let edge = theme.muted();
    let mut top = Line::from(Span::raw(" ".repeat(MARGIN)));
    push(&mut top, "╭", edge, width);
    push(&mut top, "─".repeat(width - 2 * MARGIN - 2), edge, width);
    push(&mut top, "╮", edge, width);
    laid.lines.push(top);
    let box_top = laid.lines.len();
    for line in body {
        let mut boxed = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut boxed, "│ ", edge, width);
        boxed.spans.extend(line.spans);
        pad_to(&mut boxed, width - MARGIN - 1);
        push(&mut boxed, "│", edge, width);
        laid.lines.push(boxed);
    }
    laid.lines.push(choices);
    for (from, to, click) in choice_spots {
        laid.spot(from, to, click);
    }
    laid.lines.push(Line::default());
    match footer {
        Some(footer) => laid.lines.push(footer),
        None => {
            let mut pairs = vec![("esc", "home", Key::plain(Code::Esc))];
            if view.enter.ready().is_some() {
                pairs.insert(0, ("enter", "start", Key::plain(Code::Enter)));
            }
            hints(&mut laid, &pairs, width, theme);
        }
    }
    let cursor = face.screen.frame.field.as_ref() == Some(&id);
    let spots = laid.paint(paint, area);
    if cursor {
        paint.set_cursor_position(Position::new(
            area.x + (MARGIN + 2 + col) as u16,
            area.y + (box_top + row - skip) as u16,
        ));
    }
    if let Some(folders) = &view.folders {
        let _ = folders;
    }
    spots
}

/// The box's bottom edge: the agent that runs it, the folder it works
/// in and the device, each a click that picks the next one offered.
fn choices(
    view: &NewAgentView,
    width: usize,
    theme: Theme,
) -> (Line<'static>, Vec<(usize, usize, Click)>) {
    let edge = theme.muted();
    let mut items: Vec<(String, Option<Click>)> = Vec::new();
    let next = |choices: Vec<(bool, Option<app_core::Act>)>| {
        let at = choices.iter().position(|(chosen, _)| *chosen)?;
        let (_, act) = choices.get((at + 1) % choices.len())?;
        act.clone().map(|act| Click::Do(TermIntent::Act(act)))
    };
    if let Some(agent) = view.agents.iter().find(|agent| agent.chosen) {
        let picks = view
            .agents
            .iter()
            .map(|agent| (agent.chosen, agent.pick.ready().cloned()))
            .collect();
        items.push((agent.name.clone(), next(picks)));
    }
    if let Some(folder) = &view.folder {
        let pick = view
            .choose_folder
            .ready()
            .map(|act| Click::Do(TermIntent::Act(act.clone())));
        items.push((text::tilde(&folder.path), pick));
    }
    if let Some(device) = view.devices.iter().find(|device| device.chosen) {
        let picks = view
            .devices
            .iter()
            .map(|device| (device.chosen, device.pick.ready().cloned()))
            .collect();
        items.push((device.name.clone(), next(picks)));
    }
    let span = width - 2 * MARGIN - 2;
    let label: usize = items
        .iter()
        .map(|(words, _)| text::str_width(words))
        .sum::<usize>()
        + 3 * items.len().saturating_sub(1);
    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
    push(&mut line, "╰", edge, width);
    let mut spots = Vec::new();
    if label + 6 > span {
        push(&mut line, "─".repeat(span), edge, width);
    } else {
        push(&mut line, "─".repeat(span - label - 3), edge, width);
        push(&mut line, " ", edge, width);
        for (i, (words, click)) in items.into_iter().enumerate() {
            if i > 0 {
                push(&mut line, " · ", edge, width);
            }
            let from = text::line_width(&line);
            push(&mut line, words, theme.text(), width);
            if let Some(click) = click {
                spots.push((from, text::line_width(&line), click));
            }
        }
        push(&mut line, " ─", edge, width);
    }
    pad_to(&mut line, width - MARGIN - 1);
    push(&mut line, "╯", edge, width);
    (line, spots)
}

/// A page the leader reaches.
pub(super) fn page(
    face: &mut Face,
    page: Page,
    paint: &mut Paint<'_>,
    area: Rect,
    footer: Option<Line<'static>>,
) -> Vec<Spot> {
    let theme = face.theme();
    let width = usize::from(area.width);
    let words = match page {
        Page::Settings => "settings",
        Page::Usage => "usage",
        Page::Devices => "devices",
        Page::Setup => "setup",
        Page::Accounts => "accounts",
        Page::Fleet | Page::NewAgent => "",
    };
    let mut laid = Laid::default();
    laid.lines.push(Line::default());
    laid.lines.push(top_line(words, width, theme));
    laid.lines.push(Line::default());
    let height = usize::from(area.height);
    laid.lines.resize_with(height.saturating_sub(1), Line::default);
    match footer {
        Some(footer) => laid.lines.push(footer),
        None => hints(&mut laid, &[("esc", "back", Key::plain(Code::Esc))], width, theme),
    }
    laid.paint(paint, area)
}

/// What the leader does next, over whatever is on screen.
pub(super) fn leader_panel(face: &Face, paint: &mut Paint<'_>, area: Rect) {
    let theme = face.theme();
    let in_chat = matches!(face.screen.frame.at, app_term::At::Chat(_));
    let mut keys: Vec<(String, &str)> = Vec::new();
    if in_chat {
        keys.extend([
            ("s".to_owned(), "home"),
            ("n".to_owned(), "new agent like this one"),
            ("o".to_owned(), "overview"),
            ("r".to_owned(), "review"),
            ("x".to_owned(), "settle"),
        ]);
    }
    keys.extend([
        (app_term::SETTINGS_KEY.to_string(), "settings"),
        (app_term::USAGE_KEY.to_string(), "usage"),
        (app_term::REPORT_KEY.to_string(), "report a problem"),
        ("?".to_owned(), "keys"),
        ("d".to_owned(), "leave amux"),
    ]);
    let rows: Vec<Line<'static>> = keys
        .into_iter()
        .map(|(key, words)| {
            let mut line = Line::default();
            push(&mut line, format!("{key:>3}  "), theme.emphasis(), 40);
            push(&mut line, words, theme.text(), 40);
            line
        })
        .collect();
    let inner = crate::panel::content_width(&rows);
    let lines = crate::panel::bordered("Leader", rows, inner, &[], None, theme);
    let height = lines.len() as u16;
    let width = lines.iter().map(text::line_width).max().unwrap_or(0) as u16;
    let rect = Rect::new(
        area.x + area.width.saturating_sub(width + 2),
        area.y + area.height.saturating_sub(height + 1),
        width.min(area.width),
        height.min(area.height),
    );
    paint.render_widget(Clear, rect);
    paint.render_widget(Paragraph::new(lines), rect);
}
