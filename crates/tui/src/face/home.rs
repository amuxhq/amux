//! Home: a top line, the list of agents, and one line of hints, drawn from
//! the core's list. Rows hold their order while agents stream, the
//! highlight stays on its agent, and the pointer over a row highlights it;
//! all of that is the core's, and this only draws it and keeps where the
//! list is scrolled.

use app_core::fleet::{AgentQuestion, AgentRow, FleetAct, SandboxGoes};
use app_core::{
    Act, AgentKey, ExitCause, FieldId, FleetRow, RowState, SecondLine, SectionKind, SettleWarning,
    stopped_words,
};
use app_term::{Answer, Code, Go, Key, Keys, TermIntent, TermScreen};
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ui_state::DeleteWarning;
use wire::{Said, Wants};

use super::field::Editor;
use super::{Click, Face, Out, Spot};
use crate::text::{self, pad_to, push};
use crate::theme::Theme;

/// Blank columns at each side of the screen.
const MARGIN: usize = 2;
/// Where section headings start, and the `›` of a highlight without a tint.
const HEAD_COL: usize = MARGIN;
/// Where a row's mark sits, and the text after it.
const MARK_COL: usize = MARGIN + 2;
const NAME_COL: usize = MARK_COL + 2;
/// From this height on, rows keep a blank line between them.
const ROOMY: u16 = 30;
/// The highlighted row's action: settle, or delete once settled. Brackets
/// mark what can be clicked.
const CLOSE: &str = "[x]";
/// The fewest columns a folder is cut to before the host gives way.
const FOLDER_LEAST: usize = 8;

/// Where the list is scrolled, which is the face's alone.
#[derive(Debug, Default)]
pub(crate) struct HomeFace {
    /// The first list line drawn.
    top: usize,
    /// The highlight as last drawn: a key that moves it scrolls the list
    /// to keep it in view, and the pointer and the wheel leave the list
    /// where it is.
    shown: Option<AgentKey>,
    /// The pointer moved the highlight last, so the list stays put.
    hovered: bool,
}

impl HomeFace {
    pub(crate) fn scroll(&mut self, delta: isize) {
        self.top = self.top.saturating_add_signed(delta);
        self.hovered = true;
    }

    /// The pointer is over an agent's row: it is the one the next key is
    /// about.
    pub(crate) fn hover(&mut self, screen: &TermScreen, agent: AgentKey) -> Vec<Out> {
        let Some(list) = &screen.pages.fleet else {
            return Vec::new();
        };
        if list.highlighted.as_ref() == Some(&agent) || screen.frame.keys != Keys::List {
            return Vec::new();
        }
        self.hovered = true;
        let act = Act::Fleet(list.profile.clone(), FleetAct::Highlight(Some(agent)));
        vec![act.into()]
    }

    /// A click on an agent's row opens it.
    pub(crate) fn open(&mut self, screen: &TermScreen, agent: AgentKey) -> Vec<Out> {
        let row = screen.agents.iter().find(|row| row.row.card.agent == agent);
        match row.and_then(|row| row.menu.open.ready().cloned()) {
            Some(act) => vec![act.into()],
            None => Vec::new(),
        }
    }
}

/// One laid-out line and what clicking along it does. A `None` range spans
/// the whole line.
#[derive(Default)]
struct Laid {
    line: Line<'static>,
    spots: Vec<(Option<(usize, usize)>, Click)>,
}

impl Laid {
    fn plain(line: Line<'static>) -> Self {
        Laid {
            line,
            spots: Vec::new(),
        }
    }
}

/// One block of the list.
enum Item<'a> {
    New,
    /// A section's heading: how many it holds, and whether it is folded.
    Heading(&'a app_core::fleet::AgentSection),
    Gap,
    Agent {
        row: &'a AgentRow,
        /// On one line, as one at work is, which is not news until it stops.
        flat: bool,
    },
    Note(&'static str),
    /// Steps of setting up that were put off.
    Finish(&'a app_core::setup::SetupFinish),
    Card(&'a app_core::setup::SetupCard),
    /// The first agent came from a paired device while amux ran.
    Started(&'a app_core::setup::SetupStarted),
    /// A device asking to pair.
    PairAsk(&'a app_core::devices::AskView),
    /// A command in a terminal that waits to be given a key.
    Typed(&'a app_core::approvals::Typed),
    /// A pairing answer that did not pair.
    PairFailed(&'a app_core::devices::AskFailed),
    /// What stopped working of the sandboxes.
    Sandboxes(&'a app_term::Needs),
}

pub(super) fn draw(
    face: &mut Face,
    paint: &mut Paint<'_>,
    area: Rect,
    footer: Option<Line<'static>>,
    now_ms: i64,
) -> Vec<Spot> {
    let theme = face.theme();
    let width = usize::from(area.width);
    let height = usize::from(area.height);
    if height < 3 || width < 2 * MARGIN + 8 {
        return Vec::new();
    }
    let screen = &face.screen;
    let keys = &screen.frame.keys;
    let list = screen.pages.fleet.as_ref();
    let here = list.map(|list| list.profile.0.clone()).unwrap_or_default();
    let renaming = match screen
        .pages
        .agents
        .as_ref()
        .and_then(|a| a.question.as_ref())
    {
        Some(AgentQuestion::Rename { card, .. }) => Some(card.agent.clone()),
        _ => None,
    };
    let name_field = renaming.as_ref().and_then(|_| {
        let id = screen.frame.field.clone()?;
        matches!(id, FieldId::AgentName(_)).then_some(id)
    });
    let name_editor = name_field.as_ref().and_then(|id| face.editor(id));
    // A blank line above the top line keeps it off the terminal's edge.
    let mut laid: Vec<Laid> = vec![Laid::default()];
    let mut cursor = None;
    let (top, at) = top_line(face, width, theme);
    laid.push(top);
    cursor = cursor.or(at.map(|col| (col, 1)));
    laid.push(Laid::default());
    let room = height.saturating_sub(5);
    let list_top = laid.len();
    let items = items(screen);
    let highlighted = list.and_then(|list| list.highlighted.clone());
    let roomy = area.height >= ROOMY;
    let mut rows: Vec<Laid> = Vec::new();
    let mut highlight = (0, 0);
    let mut rename_line = None;
    for item in &items {
        let start = rows.len();
        match item {
            Item::New => {
                let mut line = control_lead(false, theme);
                pad_to(&mut line, HEAD_COL);
                push(&mut line, "+", theme.faint(), width);
                pad_to(&mut line, MARK_COL);
                push(&mut line, "New Agent", theme.muted(), width);
                let to = text::line_width(&line);
                rows.push(Laid {
                    line,
                    spots: vec![(Some((HEAD_COL, to)), Face::go(Go::NewAgent))],
                });
            }
            Item::Heading(section) => {
                let mut line = control_lead(false, theme);
                pad_to(&mut line, HEAD_COL);
                let marker = if section.folded { "▸" } else { "▾" };
                let label = match section.kind {
                    SectionKind::NeedsYou => theme.attention().add_modifier(Modifier::BOLD),
                    _ => theme.muted().add_modifier(Modifier::BOLD),
                };
                push(&mut line, marker, theme.faint(), width);
                pad_to(&mut line, MARK_COL);
                push(&mut line, section_words(section.kind), label, width);
                let to = text::line_width(&line);
                push(
                    &mut line,
                    format!(" {} ", section.count),
                    theme.faint(),
                    width,
                );
                let end = width.saturating_sub(MARGIN);
                let rule = end.saturating_sub(text::line_width(&line));
                push(&mut line, "─".repeat(rule), theme.hairline(), width);
                let spots = match section.fold.ready() {
                    Some(act) => vec![(Some((HEAD_COL, to)), Click::Do(act.clone().into()))],
                    None => Vec::new(),
                };
                rows.push(Laid { line, spots });
            }
            Item::Finish(finish) => {
                let words = format!("Finish setting up ({})", finish.steps.len());
                rows.push(setup_line(
                    "○",
                    &words,
                    &finish.finish,
                    &finish.dismiss,
                    width,
                    theme,
                ));
            }
            Item::Card(card) => {
                let words = match &card.card {
                    app_core::HomeCard::TryFromPhone { phone } => {
                        format!("Start one from {phone}: open amux there and tap +")
                    }
                    app_core::HomeCard::Trial { days } => format!(
                        "Try Pro free for {days} days: your agents on your phone, on any network"
                    ),
                };
                let none = app_core::Offer::Hidden;
                rows.push(setup_line("◇", &words, &none, &card.dismiss, width, theme));
            }
            Item::Started(started) => {
                let mut line = Line::default();
                pad_to(&mut line, NAME_COL);
                let words = format!("Your first agent was started from {}", started.device);
                push(&mut line, words, theme.muted(), width);
                rows.push(Laid::plain(line));
            }
            // A terminal opens no secret, so all it can do is to refuse.
            Item::Typed(it) => {
                let app_core::AskBody::Key { title, .. } = &it.asks.card.body else {
                    continue;
                };
                let mut line = control_lead(false, theme);
                pad_to(&mut line, HEAD_COL);
                push(&mut line, "●", theme.attention(), width);
                pad_to(&mut line, MARK_COL);
                push(
                    &mut line,
                    format!("{title} asks for a key"),
                    theme.text(),
                    width,
                );
                let mut spots = Vec::new();
                let refuses = it.asks.refusals.first();
                if let Some(act) = refuses.and_then(|no| no.press.ready()) {
                    push(&mut line, "  ", theme.muted(), width);
                    let from = text::line_width(&line);
                    push(&mut line, "[not now]", theme.attention(), width);
                    let to = text::line_width(&line);
                    spots.push((Some((from, to)), Click::Do(act.clone().into())));
                }
                rows.push(Laid { line, spots });
                let shown = it.asks.key.iter().flat_map(|key| &key.lines).take(2);
                let shown = shown.map(|line| format!("{} {}", line.label, line.said));
                let shown = shown.map(|said| (said, theme.muted()));
                // The list opens no file of a device: the path says which to
                // read there.
                let script = it.asks.key.iter().flat_map(|key| &key.script);
                let script = script.flat_map(|script| {
                    let ink = match script.warns {
                        true => theme.warning(),
                        false => theme.muted(),
                    };
                    [
                        (script.said.clone(), ink),
                        (script.path.clone(), theme.code()),
                    ]
                });
                let elsewhere = it.elsewhere.iter().cloned();
                let elsewhere = elsewhere.map(|said| (said, theme.muted()));
                for (said, ink) in shown.chain(script).chain(elsewhere) {
                    let mut line = Line::default();
                    pad_to(&mut line, MARK_COL);
                    push(&mut line, said, ink, width);
                    rows.push(Laid::plain(line));
                }
            }
            Item::PairAsk(ask) => {
                let mut line = control_lead(false, theme);
                pad_to(&mut line, HEAD_COL);
                push(&mut line, "●", theme.attention(), width);
                pad_to(&mut line, MARK_COL);
                let to = ask
                    .other_profile
                    .as_ref()
                    .map_or_else(String::new, |profile| format!(" with {profile}"));
                let words = if ask.waiting {
                    format!("Waiting for {}…", ask.name)
                } else {
                    format!("{} asks to pair{to} ({})", ask.name, ask.number)
                };
                let text_from = text::line_width(&line);
                push(&mut line, words, theme.text(), width);
                let text_to = text::line_width(&line);
                let mut spots = vec![(Some((text_from, text_to)), Face::go(Go::Devices))];
                for (label, offer) in [
                    ("pair", &ask.yes),
                    ("not now", &ask.no),
                    ("ignore", &ask.ignore),
                ] {
                    if let Some(act) = offer.ready() {
                        push(&mut line, "  ", theme.muted(), width);
                        let from = text::line_width(&line);
                        push(&mut line, format!("[{label}]"), theme.attention(), width);
                        let to = text::line_width(&line);
                        spots.push((Some((from, to)), Click::Do(act.clone().into())));
                    }
                }
                rows.push(Laid { line, spots });
            }
            Item::PairFailed(failed) => {
                let mut line = control_lead(false, theme);
                pad_to(&mut line, HEAD_COL);
                push(&mut line, "●", theme.warning(), width);
                pad_to(&mut line, MARK_COL);
                push(
                    &mut line,
                    failed.why.words(&failed.name),
                    theme.warning(),
                    width,
                );
                let mut spots = Vec::new();
                if let Some(act) = failed.put_away.ready() {
                    push(&mut line, "  ", theme.muted(), width);
                    let from = text::line_width(&line);
                    push(&mut line, "[ok]", theme.attention(), width);
                    let to = text::line_width(&line);
                    spots.push((Some((from, to)), Click::Do(act.clone().into())));
                }
                rows.push(Laid { line, spots });
            }
            Item::Sandboxes(needs) => {
                let (lines, spots, _) = super::sandboxes::needs(needs, width, theme).into_parts();
                let first = rows.len();
                rows.extend(lines.into_iter().map(Laid::plain));
                for (row, columns, click) in spots {
                    rows[first + row].spots.push((Some(columns), click));
                }
            }
            Item::Gap => blank(&mut rows),
            Item::Note(words) => {
                let mut line = Line::default();
                pad_to(&mut line, NAME_COL);
                push(&mut line, *words, theme.muted(), width);
                rows.push(Laid::plain(line));
            }
            Item::Agent { row, flat } => {
                let agent = &row.row.card.agent;
                let chosen = highlighted.as_ref() == Some(agent);
                let editor = name_editor.filter(|_| renaming.as_ref() == Some(agent));
                if let Some(editor) = editor {
                    rename_line = Some((rows.len(), NAME_COL + editor.cursor_chars()));
                }
                let mut lines = agent_lines(row, chosen, editor, now_ms, width, theme, &here);
                if *flat {
                    lines.truncate(1);
                }
                rows.extend(lines);
                if chosen {
                    highlight = (start, rows.len());
                }
                if roomy && !flat {
                    blank(&mut rows);
                }
            }
        }
    }
    while rows
        .last()
        .is_some_and(|laid| laid.spots.is_empty() && laid.line.spans.is_empty())
    {
        rows.pop();
    }
    pad_highlight(&mut rows, highlight, width, theme);
    let home = &mut face.home;
    if highlighted != home.shown && !home.hovered && highlight.1 > highlight.0 {
        if highlight.0 < home.top {
            home.top = highlight.0;
        } else if highlight.1 > home.top + room {
            home.top = (highlight.1 - room).min(highlight.0);
        }
    }
    home.shown = highlighted.clone();
    home.hovered = false;
    home.top = home.top.min(rows.len().saturating_sub(room));
    if let Some((line, col)) = rename_line
        && (home.top..home.top + room).contains(&line)
    {
        cursor = Some((col, list_top + line - home.top));
    }
    let top_at = home.top;
    let mut shown: Vec<Laid> = rows.into_iter().skip(top_at).take(room).collect();
    if let Some(first) = shown.first_mut()
        && text::is_padding(&first.line, '▀')
    {
        *first = Laid::default();
    }
    if let Some(last) = shown.last_mut()
        && text::is_padding(&last.line, '▄')
    {
        *last = Laid::default();
    }
    if highlight.1 > highlight.0
        && highlight.0 == top_at
        && let Some(edge) = highlight_edge("▄", width, theme)
    {
        laid[list_top - 1] = Laid::plain(edge);
    }
    laid.extend(shown);
    laid.resize_with(height - 1, Laid::default);
    let (hint, at) = hint_line(face, footer, width, theme);
    if let Some(col) = at {
        cursor = Some((col, height - 1));
    }
    laid.push(hint);

    let mut spots = Vec::new();
    let mut lines = Vec::with_capacity(height);
    for (row, Laid { line, spots: on }) in laid.into_iter().enumerate() {
        let y = area.y + row as u16;
        let (whole, specific): (Vec<_>, Vec<_>) = on.into_iter().partition(|(x, _)| x.is_none());
        for (x, click) in specific.into_iter().chain(whole) {
            let (from, to) = x.unwrap_or((0, width));
            let to = to.min(width);
            spots.push(Spot {
                area: Rect::new(area.x + from as u16, y, to.saturating_sub(from) as u16, 1),
                click,
            });
        }
        lines.push(line);
    }
    // A specific place on a row is found before the row itself.
    spots.sort_by_key(|spot| matches!(spot.click, Click::Row(_)));
    paint.render_widget(Paragraph::new(lines), area);
    if let Some((x, y)) = cursor {
        paint.set_cursor_position(Position::new(
            area.x + x.min(width - 1) as u16,
            area.y + y as u16,
        ));
    }
    let mut over = question(face, paint, area);
    over.extend(spots);
    let _ = keys;
    over
}

/// A quiet line under New Agent of what setting up left: pressed by a
/// click, with a cross that puts it away.
fn setup_line(
    mark: &str,
    words: &str,
    press: &app_core::Offer,
    dismiss: &app_core::Offer,
    width: usize,
    theme: Theme,
) -> Laid {
    let mut line = control_lead(false, theme);
    pad_to(&mut line, HEAD_COL);
    push(&mut line, mark, theme.faint(), width);
    pad_to(&mut line, MARK_COL);
    push(&mut line, words, theme.muted(), width);
    let to = text::line_width(&line);
    let mut spots = Vec::new();
    if let Some(act) = press.ready() {
        spots.push((Some((HEAD_COL, to)), Click::Do(act.clone().into())));
    }
    if let Some(act) = dismiss.ready() {
        push(&mut line, "  ", theme.faint(), width);
        let from = text::line_width(&line);
        push(&mut line, "×", theme.faint(), width);
        let to = text::line_width(&line);
        spots.push((Some((from, to)), Click::Do(act.clone().into())));
    }
    Laid { line, spots }
}

/// The list's blocks: New Agent, then each section's heading and rows.
fn items(screen: &TermScreen) -> Vec<Item<'_>> {
    let mut items = vec![Item::New];
    let around = &screen.pages.devices_around;
    items.extend(around.asks.iter().map(Item::PairAsk));
    items.extend(around.failed.iter().map(Item::PairFailed));
    items.extend(screen.pages.typed.iter().map(Item::Typed));
    let needs = &screen.frame.needs;
    if !needs.is_empty() {
        items.push(Item::Gap);
        items.push(Item::Sandboxes(needs));
    }
    if let Some(setup) = &screen.pages.setup {
        let home = &setup.home;
        items.extend(home.finish.iter().map(Item::Finish));
        items.extend(home.cards.iter().map(Item::Card));
        items.extend(home.started.iter().map(Item::Started));
    }
    items.push(Item::Gap);
    let Some(list) = &screen.pages.fleet else {
        return items;
    };
    if let Some(nothing) = &list.nothing {
        items.push(Item::Note(match nothing {
            app_core::fleet::NoAgents::NoneFound => "No agent matches",
            app_core::fleet::NoAgents::Unknown => "Looking for agents…",
            app_core::fleet::NoAgents::None { .. } => "No agents yet",
        }));
        return items;
    }
    for section in &list.sections {
        items.push(Item::Heading(section));
        if !section.folded {
            for row in screen
                .agents
                .iter()
                .filter(|row| row.section == section.kind)
            {
                let flat = row.row.card.state == RowState::Working
                    && !matches!(row.row.second_line, SecondLine::Said(_));
                items.push(Item::Agent {
                    row,
                    flat: flat && section.kind == SectionKind::Working,
                });
            }
        }
        items.push(Item::Gap);
    }
    items
}

/// Where you are and what needs you; the search while one is typed or
/// kept. Returns the cursor's column while the search has the keys.
fn top_line(face: &Face, width: usize, theme: Theme) -> (Laid, Option<usize>) {
    let screen = &face.screen;
    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
    let list = screen.pages.fleet.as_ref();
    let searching = matches!(&screen.frame.keys, Keys::Field(FieldId::AgentSearch(_)));
    let search_id = list.map(|list| FieldId::AgentSearch(list.profile.clone()));
    let words = search_id
        .as_ref()
        .and_then(|id| face.editor(id))
        .filter(|editor| searching || !editor.is_empty());
    if let Some(editor) = words {
        push(&mut line, "/ ", theme.attention(), width);
        let at = text::line_width(&line);
        push(&mut line, editor.text(), theme.text(), width);
        let cursor = searching.then(|| at + editor.cursor_chars());
        let right = if editor.is_empty() {
            push(&mut line, "name, project or device", theme.muted(), width);
            String::new()
        } else {
            let shown = screen.agents.len();
            format!("{shown} match{}", if shown == 1 { "" } else { "es" })
        };
        place_right(
            &mut line,
            Line::from(Span::styled(right, theme.muted())),
            width,
        );
        return (Laid::plain(line), cursor);
    }
    push(&mut line, "amux", theme.emphasis(), width);
    let mut parts: Vec<(String, Style)> = Vec::new();
    if let Some(update) = &screen.pages.update {
        parts.push((
            format!("amux {} running · restart to update", update.version),
            theme.warning(),
        ));
    }
    if screen.pages.devices_around.new {
        parts.push(("new device".to_owned(), theme.attention()));
    }
    if let Some(list) = list {
        if list.working > 0 {
            parts.push((format!("{} working", list.working), theme.muted()));
        }
        if list.need_you > 0 {
            let s = if list.need_you == 1 { "s" } else { "" };
            parts.push((format!("{} need{s} you", list.need_you), theme.attention()));
        }
    }
    let mut right = Line::default();
    for (i, (words, style)) in parts.into_iter().enumerate() {
        if i > 0 {
            right.spans.push(Span::styled(" · ", theme.muted()));
        }
        right.spans.push(Span::styled(words, style));
    }
    place_right(&mut line, right, width);
    (Laid::plain(line), None)
}

/// The keys of where the person is on home, or what the footer says.
fn hint_line(
    face: &Face,
    footer: Option<Line<'static>>,
    width: usize,
    theme: Theme,
) -> (Laid, Option<usize>) {
    let screen = &face.screen;
    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
    let key = |code| Click::Key(Key::plain(code));
    let question = screen
        .pages
        .agents
        .as_ref()
        .and_then(|a| a.question.as_ref());
    let hints: Vec<(&str, &str, Click)> = match (question, footer) {
        (Some(AgentQuestion::Rename { name, refused, .. }), _) => {
            if let Err(problem) = wire::agent_name(&name.words.text) {
                let room = width.saturating_sub(MARGIN + text::str_width(" · esc cancel"));
                push(
                    &mut line,
                    text::ellipsize_words(&crate::words::name_problem(problem), room),
                    theme.warning(),
                    width,
                );
                push(&mut line, " · ", theme.muted(), width);
                vec![("esc", "cancel", key(Code::Esc))]
            } else {
                if let Some(refused) = refused {
                    push(
                        &mut line,
                        super::words::not_done(refused),
                        theme.warning(),
                        width,
                    );
                    push(&mut line, " · ", theme.muted(), width);
                }
                vec![
                    ("enter", "save", key(Code::Enter)),
                    ("esc", "cancel", key(Code::Esc)),
                ]
            }
        }
        // A window that asks carries its own keys.
        (Some(_), _) => return (Laid::plain(line), None),
        (None, Some(footer)) => {
            let mut spans = footer.spans.into_iter().peekable();
            while spans
                .peek()
                .is_some_and(|span| span.content.trim().is_empty())
            {
                spans.next();
            }
            line.spans.extend(spans);
            return (Laid::plain(line), None);
        }
        (None, None) if matches!(screen.frame.keys, Keys::Field(FieldId::AgentSearch(_))) => {
            vec![
                ("enter", "keep", key(Code::Enter)),
                ("esc", "clear", key(Code::Esc)),
                ("↑↓", "move", key(Code::Down)),
            ]
        }
        (None, None) if screen.frame.keys == Keys::Needs => {
            vec![
                ("enter", "press", key(Code::Enter)),
                ("←→", "move", key(Code::Right)),
                ("esc", "back to the list", key(Code::Esc)),
            ]
        }
        (None, None) => {
            let mut hints = vec![("enter", "open", key(Code::Enter))];
            if !screen.frame.needs.presses().is_empty() {
                hints.push(("tab", "choose", key(Code::Tab)));
            }
            let searched = screen
                .pages
                .fleet
                .as_ref()
                .is_some_and(|list| !list.search.words.text.is_empty());
            if searched {
                hints.push(("esc", "clear filter", key(Code::Esc)));
            } else {
                hints.push(("/", "filter", key(Code::Char('/'))));
            }
            hints.push(("n", "new", key(Code::Char('n'))));
            hints.push(("?", "keys", key(Code::Char('?'))));
            hints
        }
    };
    let pairs: Vec<(&str, &str)> = hints.iter().map(|(key, word, _)| (*key, *word)).collect();
    let room = width.saturating_sub(MARGIN + text::line_width(&line));
    let spots = text::push_hints(&mut line, &pairs, room, theme)
        .into_iter()
        .map(|(at, columns)| (Some(columns), hints[at].2.clone()))
        .collect();
    (Laid { line, spots }, None)
}

/// The window that asks before an agent is settled or deleted, centred over
/// home with its two buttons.
fn question(face: &Face, paint: &mut Paint<'_>, area: Rect) -> Vec<Spot> {
    let theme = face.theme();
    let width = usize::from(area.width);
    let screen = &face.screen;
    let Some(question) = screen
        .pages
        .agents
        .as_ref()
        .and_then(|a| a.question.as_ref())
    else {
        return Vec::new();
    };
    let (sentences, verb, yes, no) = match question {
        AgentQuestion::Settle {
            card,
            warning,
            settle,
            cancel,
        } => (
            vec![close_sentence(warning, &card.name)],
            "Settle",
            settle,
            cancel,
        ),
        AgentQuestion::Delete {
            card,
            warning,
            copies,
            sandbox,
            delete,
            cancel,
        } => (
            match sandbox {
                Some(goes) => sandbox_sentences(&card.name, goes),
                None => {
                    let goes = delete_sentences(&card.name, warning.as_ref());
                    goes.into_iter().chain(copies.clone()).collect()
                }
            },
            "Delete",
            delete,
            cancel,
        ),
        AgentQuestion::Rename { .. } => return Vec::new(),
    };
    let focus = usize::from(screen.frame.answer == Answer::No);
    let (buttons, at) = crate::panel::buttons(&[(verb, true), ("Cancel", false)], focus, theme);
    let legend = crate::panel::legend(
        &[("←→", "choose"), ("enter", "press"), ("esc", "cancel")],
        theme,
    );
    let delete = verb == "Delete";
    let widest = sentences
        .iter()
        .map(|sentence| text::str_width(sentence))
        .max();
    let inner = widest
        .unwrap_or(0)
        .max(crate::panel::content_width(std::slice::from_ref(&legend)))
        .clamp(36, if delete { 60 } else { 48 })
        .min(width.saturating_sub(8));
    let said: Vec<String> = sentences
        .iter()
        .flat_map(|sentence| text::wrap(sentence, inner))
        .collect();
    let mut rows = vec![Line::default()];
    rows.extend(
        said.iter()
            .map(|words| Line::from(Span::styled(words.clone(), theme.text()))),
    );
    rows.extend([Line::default(), buttons, legend]);
    let lines = crate::panel::bordered(verb, rows, inner, &[], None, theme);
    let rect = crate::panel::centre(paint, lines, area);
    let row = rect.y + 3 + said.len() as u16;
    at.into_iter()
        .filter_map(|(from, to, yes_button)| {
            let offer = if yes_button { yes } else { no };
            let act = offer.ready()?.clone();
            Some(Spot {
                area: Rect::new(rect.x + 2 + from as u16, row, (to - from) as u16, 1),
                click: Click::Do(TermIntent::Act(act)),
            })
        })
        .collect()
}

fn section_words(section: SectionKind) -> &'static str {
    match section {
        SectionKind::Pinned => "Pinned",
        SectionKind::NeedsYou => "Needs you",
        SectionKind::Live => "Idle",
        SectionKind::Working => "Working",
        SectionKind::Closed => "Settled",
    }
}

/// What a settle cuts short, when anything.
fn close_cuts(warning: &SettleWarning) -> Option<String> {
    let jobs = |n: u32| format!("{n} background job{}", if n == 1 { "" } else { "s" });
    let subs = |n: u32| format!("{n} subagent{}", if n == 1 { "" } else { "s" });
    Some(match warning.cuts_summary? {
        app_core::SettleCuts::Working => "is working".to_owned(),
        app_core::SettleCuts::WorkingAndJobs { jobs: j } => {
            format!("is working and has {}", jobs(j))
        }
        app_core::SettleCuts::WorkingAndSubagents { subagents: s } => {
            format!("is working and has {}", subs(s))
        }
        app_core::SettleCuts::WorkingAndBoth {
            jobs: j,
            subagents: s,
        } => format!("is working and has {} and {}", jobs(j), subs(s)),
        app_core::SettleCuts::NeedsYou => "needs you mid-turn".to_owned(),
        app_core::SettleCuts::NeedsYouAndJobs { jobs: j } => {
            format!("needs you mid-turn and has {}", jobs(j))
        }
        app_core::SettleCuts::NeedsYouAndSubagents { subagents: s } => {
            format!("needs you mid-turn and has {}", subs(s))
        }
        app_core::SettleCuts::NeedsYouAndBoth {
            jobs: j,
            subagents: s,
        } => format!("needs you mid-turn and has {} and {}", jobs(j), subs(s)),
        app_core::SettleCuts::Jobs { jobs: j } => format!("has {}", jobs(j)),
        app_core::SettleCuts::Subagents { subagents: s } => format!("has {}", subs(s)),
        app_core::SettleCuts::JobsAndSubagents {
            jobs: j,
            subagents: s,
        } => format!("has {} and {}", jobs(j), subs(s)),
    })
}

/// What the settle window asks.
fn close_sentence(warning: &SettleWarning, name: &str) -> String {
    let ends = "It can’t be resumed, so settling ends its conversation for good.";
    match (close_cuts(warning), warning.ends_for_good()) {
        (Some(cuts), false) => format!("{name} {cuts}. Settling stops it now."),
        (Some(cuts), true) => format!("{name} {cuts}. Settling stops it now. {ends}"),
        (None, true) => format!("Settle {name}? {ends}"),
        (None, false) if warning.provider_subagent => format!("Settle {name}?"),
        (None, false) => format!("Settle {name}? A message resumes it."),
    }
}

/// What goes with the last agent of a sandbox.
fn sandbox_sentences(name: &str, goes: &SandboxGoes) -> Vec<String> {
    let first = [format!("Delete {name}, its history and its sandbox?")];
    let lines = goes.unpushed.iter().map(|line| format!("  {line}"));
    let said = first.into_iter().chain([goes.words.clone()]);
    said.chain(lines).collect()
}

/// What asking before a delete says.
fn delete_sentences(name: &str, warning: Option<&DeleteWarning>) -> Vec<String> {
    let mut sentences = vec![format!("Delete {name} and its history?")];
    let goes = match warning {
        None => return sentences,
        Some(DeleteWarning::Checking) => {
            sentences.push("Checking whether its worktree is removed too\u{2026}".to_owned());
            return sentences;
        }
        Some(DeleteWarning::Unknown) => {
            sentences.push(
                "Its worktree could not be checked: if one is removed too, it stays on disk \
                 while it has uncommitted changes."
                    .to_owned(),
            );
            return sentences;
        }
        Some(DeleteWarning::Goes(goes)) => {
            sentences.push(match goes.uncommitted {
                Some(totals) => format!(
                    "Its worktree is removed too, with {} uncommitted {} (+{} \u{2212}{}).",
                    totals.files,
                    if totals.files == 1 { "file" } else { "files" },
                    totals.added,
                    totals.removed
                ),
                None => "Its worktree is removed too.".to_owned(),
            });
            goes
        }
    };
    if let Some(branch) = goes.branch.as_ref() {
        sentences.push(match goes.branch_commits {
            Some(0) => {
                format!("The branch {branch} is deleted too, since nothing was committed to it.")
            }
            Some(1) => format!("The branch {branch} keeps its 1 commit."),
            Some(commits) => format!("The branch {branch} keeps its {commits} commits."),
            None => format!("The branch {branch} stays if anything was committed to it."),
        });
    }
    sentences
}

/// Which agent it is and where it works, as faint words after its name:
/// "Claude · ~/src/amux · laptop", the host only when not this machine.
/// Short of room, the folder gives way first, cut from the left down to
/// its last name, then the host, then the agent.
fn where_it_runs(who: &str, folder: &str, elsewhere: Option<&str>, room: usize) -> String {
    const SEPARATORS: [char; 2] = ['/', '\\'];
    let folder = text::tilde(folder.trim_end_matches(SEPARATORS));
    let separators: Vec<usize> = folder.match_indices(SEPARATORS).map(|(at, _)| at).collect();
    let mut folders = vec![folder.clone()];
    for &at in separators.iter().skip(1) {
        folders.push(format!("…{}", &folder[at..]));
    }
    if let Some(last) = separators
        .last()
        .map(|&at| &folder[at + 1..])
        .filter(|last| !last.is_empty())
    {
        folders.push(last.to_owned());
    }
    let join = |parts: &[&str]| {
        parts
            .iter()
            .filter(|part| !part.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" · ")
    };
    for folder in &folders {
        let line = join(&[who, folder, elsewhere.unwrap_or("")]);
        if text::str_width(&line) <= room {
            return line;
        }
    }
    let last = folders.last().map_or("", String::as_str);
    let fixed = text::str_width(&join(&[who, "x", elsewhere.unwrap_or("")])) - 1;
    if room >= fixed + FOLDER_LEAST {
        let folder = text::ellipsize_middle(last, room - fixed);
        return join(&[who, &folder, elsewhere.unwrap_or("")]);
    }
    for parts in [[who, last], ["", last]] {
        let line = join(&parts);
        if text::str_width(&line) <= room {
            return line;
        }
    }
    text::ellipsize(last, room)
}

/// Half a line of the highlight's tint above and below it.
fn pad_highlight(laid: &mut Vec<Laid>, (start, end): (usize, usize), width: usize, theme: Theme) {
    let Some(surface) = theme.row_surface().and_then(|style| style.bg) else {
        return;
    };
    if end <= start {
        return;
    }
    let is_blank = |laid: &Laid| laid.spots.is_empty() && laid.line.spans.is_empty();
    let mut end = end;
    while end > start && laid.get(end - 1).is_some_and(is_blank) {
        end -= 1;
    }
    let edge = |glyph: &str| edge_line(glyph, surface, width);
    if let Some(above) = start.checked_sub(1).and_then(|at| laid.get_mut(at))
        && is_blank(above)
    {
        above.line = edge("▄");
    }
    match laid.get_mut(end) {
        Some(below) if is_blank(below) => below.line = edge("▀"),
        None => laid.push(Laid::plain(edge("▀"))),
        Some(_) => {}
    }
}

fn edge_line(glyph: &str, surface: Color, width: usize) -> Line<'static> {
    Line::from(vec![
        Span::raw(" ".repeat(MARGIN)),
        Span::styled(
            glyph.repeat(width.saturating_sub(2 * MARGIN)),
            Style::default().fg(surface),
        ),
    ])
}

fn highlight_edge(glyph: &str, width: usize, theme: Theme) -> Option<Line<'static>> {
    let surface = theme.row_surface().and_then(|style| style.bg)?;
    Some(edge_line(glyph, surface, width))
}

fn blank(laid: &mut Vec<Laid>) {
    let ends_blank = laid
        .last()
        .is_some_and(|last| last.spots.is_empty() && last.line.spans.is_empty());
    if !ends_blank {
        laid.push(Laid::default());
    }
}

fn place_right(line: &mut Line<'static>, right: Line<'static>, width: usize) {
    let used = text::line_width(line);
    let need = text::line_width(&right);
    if need == 0 || used + 2 + need + MARGIN > width {
        return;
    }
    pad_to(line, width - MARGIN - need);
    line.spans.extend(right.spans);
}

fn lead(chosen: bool, theme: Theme) -> Line<'static> {
    let mut line = Line::default();
    if chosen && theme.row_surface().is_none() {
        pad_to(&mut line, HEAD_COL);
        line.spans.push(Span::styled("›", theme.text()));
    }
    line
}

fn control_lead(chosen: bool, theme: Theme) -> Line<'static> {
    let mut line = Line::default();
    if chosen && theme.row_surface().is_none() {
        line.spans.push(Span::styled("›", theme.text()));
    }
    line
}

fn name_style(chosen: bool, dim: bool, theme: Theme) -> Style {
    if chosen && theme.row_surface().is_none() {
        theme.emphasis()
    } else if dim {
        theme.muted()
    } else {
        theme.bright()
    }
}

fn tint(line: Line<'static>, chosen: bool, width: usize, theme: Theme) -> Line<'static> {
    let Some(surface) = theme.row_surface().filter(|_| chosen) else {
        return line;
    };
    let mut spans = line.spans.into_iter();
    let mut out = Line::from(Span::raw(" ".repeat(MARGIN)));
    if let Some(first) = spans.next() {
        let rest: String = first.content.chars().skip(MARGIN).collect();
        out.spans
            .push(Span::styled(rest, first.style.patch(surface)));
    }
    for span in spans {
        out.spans
            .push(Span::styled(span.content, span.style.patch(surface)));
    }
    text::fill(&mut out, surface, width - MARGIN);
    out
}

/// An agent's mark, for the few states worth one.
fn mark(row: &FleetRow, theme: Theme) -> (&'static str, Style) {
    match row.card.state {
        RowState::NeedsYou => ("●", theme.attention()),
        RowState::Exited(ExitCause::Failed(_)) => ("●", theme.error()),
        RowState::Working | RowState::Starting => ("⋯", theme.muted()),
        _ if row.card.done => ("✓", theme.bright()),
        RowState::HostAway | RowState::HostOffline => ("○", theme.faint()),
        // Words wait in its message box that were never sent.
        _ if row.card.draft => ("~", theme.muted()),
        _ => (" ", theme.faint()),
    }
}

fn quiet(row: &FleetRow) -> bool {
    row.card.state != RowState::NeedsYou && !row.card.unseen
}

fn ask_words(wants: &Wants, more: u32) -> String {
    let words = match wants {
        Wants::Run { command } => format!("wants to run {}", text::first_line(command)),
        Wants::Change { files, .. } if *files > 1 => format!("wants to edit {files} files"),
        Wants::Change { path, created, .. } => {
            let verb = match created {
                Some(true) => "create",
                Some(false) => "edit",
                None => "write",
            };
            format!("wants to {verb} {path}")
        }
        Wants::Use { server, tool } => {
            let tool = [server.as_str(), tool.as_str()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            format!("wants to use {tool}")
        }
        Wants::Question { text: question } => text::first_line(question).to_owned(),
        Wants::Plan { title } => match text::first_line(title) {
            "" => "has a plan for you to decide".to_owned(),
            title => format!("has a plan for you to decide: {title}"),
        },
        Wants::Access { reason } => format!("wants access: {}", text::first_line(reason)),
        Wants::Other { server, text: said } => match server.as_str() {
            "" => text::first_line(said).to_owned(),
            server => format!("{server}: {}", text::first_line(said)),
        },
    };
    match more {
        0 => words,
        more => format!("{words} · {more} more"),
    }
}

fn said_words(said: &Said, provider: &str, now_ms: i64) -> String {
    match said {
        Said::Ask { wants, more, .. } => ask_words(wants, *more),
        Said::SignedOut => format!("signed out of {provider}"),
        Said::UsageLimit { resets_at_ms } => {
            let mut words = "usage limit reached".to_owned();
            if let Some(at) = resets_at_ms.filter(|at| *at > now_ms) {
                words.push_str(&format!(" · resets {}", crate::chat::resets(at, now_ms)));
            }
            words
        }
        Said::Failed { message } => match text::first_line(message) {
            "" => "its turn failed".to_owned(),
            message => message.to_owned(),
        },
        Said::Died { detail } => format!("exited · {}", text::first_line(detail)),
        Said::TerminalFinished {
            command, exit_code, ..
        } => match exit_code {
            Some(code) if *code != 0 => {
                format!("{} failed · exit {code}", text::first_line(command))
            }
            _ => format!("{} finished", text::first_line(command)),
        },
        Said::SetUpProposed {
            repository,
            changes: false,
        } => format!("wants to set up sandboxes for {repository}"),
        Said::SetUpProposed { changes: true, .. } => {
            "wants to change how sandboxes start".to_owned()
        }
        Said::KeyWanted { key, new: true, .. } => format!("needs {}", wire::one_key(key)),
        Said::KeyWanted {
            key,
            changes,
            command,
            ..
        } => match (&**changes, text::first_line(command)) {
            ("", "") => format!("wants to use your {key}"),
            ("", command) => format!("wants to run {command} with your {key}"),
            (site, _) => format!("wants to change something at {site}"),
        }, // Told in a notification, never on a row.
        Said::SandboxStopped { runs_on, why } => why.words(runs_on),
    }
}

fn second_words(
    line: &SecondLine,
    row: &FleetRow,
    now_ms: i64,
    theme: Theme,
) -> Option<(String, Style)> {
    if row.card.close_held {
        let host = match row.card.host.as_str() {
            "" => "its device",
            host => host,
        };
        return Some((
            format!("will settle when {host} is back · x cancels"),
            theme.warning(),
        ));
    }
    Some(match line {
        SecondLine::Said(said @ Said::Ask { .. }) => (
            said_words(said, &row.card.provider_name, now_ms),
            theme.text(),
        ),
        SecondLine::Said(said) => (
            said_words(said, &row.card.provider_name, now_ms),
            theme.warning(),
        ),
        SecondLine::Step(step) => (step.words.clone(), theme.muted()),
        SecondLine::LastSaid(said) => (said.clone(), theme.muted()),
        SecondLine::Stopped {
            words,
            starts_from_ms,
        } => {
            let words = stopped_words(words, *starts_from_ms, crate::chat::feed::clock);
            let style = match row.card.state {
                RowState::NeedsYou => theme.warning(),
                RowState::Exited(_) => theme.error(),
                _ => theme.muted(),
            };
            (words, style)
        }
        SecondLine::Exited(_) if row.card.state == RowState::Settled => return None,
        SecondLine::Exited(ExitCause::Finished) => ("finished".to_owned(), theme.faint()),
        SecondLine::Exited(ExitCause::Ended) => ("stopped".to_owned(), theme.faint()),
        SecondLine::Exited(ExitCause::Failed(cause)) => (cause.clone(), theme.error()),
        SecondLine::HostRevoked => {
            let host = match row.card.host.as_str() {
                "" => "its device",
                host => host,
            };
            (format!("{host} unpaired this device"), theme.warning())
        }
        SecondLine::Blank => return None,
    })
}

/// An agent's lines: its mark, its name and where it runs, with `[x]` on
/// the highlighted row; then what its state calls for, in its own words.
fn agent_lines(
    agent_row: &AgentRow,
    chosen: bool,
    renaming: Option<&Editor>,
    now_ms: i64,
    width: usize,
    theme: Theme,
    here: &[u8],
) -> Vec<Laid> {
    let row = &agent_row.row;
    let card = &row.card;
    let click = Click::Row(card.agent.clone());
    let end = width - 2 * MARGIN;

    let mut first = lead(chosen, theme);
    let mut spots = vec![(None, click.clone())];
    pad_to(&mut first, MARK_COL);
    let (glyph, glyph_style) = mark(row, theme);
    first.spans.push(Span::styled(glyph, glyph_style));
    pad_to(&mut first, NAME_COL);
    let menu = &agent_row.menu;
    let close = menu
        .cancel_settle
        .ready()
        .or(menu.settle.ready())
        .or(menu.delete.ready())
        .cloned();
    let right = if chosen && close.is_some() { CLOSE } else { "" };
    let right_at = end.saturating_sub(text::str_width(right));
    let host = wire::bare_device_name(&card.host);
    let elsewhere = (card.agent.host != here && !host.is_empty()).then_some(host);
    let room = right_at.saturating_sub(NAME_COL + 2);
    match renaming {
        Some(editor) => first.spans.push(Span::styled(
            text::ellipsize(editor.text(), room.max(1)),
            theme.bright().add_modifier(Modifier::UNDERLINED),
        )),
        None => {
            let name = text::ellipsize(&card.name, room.max(1));
            first
                .spans
                .push(Span::styled(name, name_style(chosen, quiet(row), theme)));
        }
    }
    let used = text::line_width(&first) + 2;
    if right_at > used + 1 {
        pad_to(&mut first, used);
        let meta = if card.native {
            let who = &card.provider_name;
            text::ellipsize(&format!("{who} subagent"), right_at - used - 1)
        } else {
            where_it_runs(
                &card.provider_name,
                &card.folder,
                elsewhere,
                right_at - used - 1,
            )
        };
        first.spans.push(Span::styled(meta, theme.faint()));
    }
    pad_to(&mut first, right_at);
    if let Some(close) = close.filter(|_| chosen) {
        first.spans.push(Span::styled(right, theme.text()));
        spots.push((Some((right_at, end)), Click::Do(close.into())));
    }

    let first = Laid {
        line: tint(first, chosen, width, theme),
        spots,
    };
    let mut second = Line::default();
    pad_to(&mut second, NAME_COL);
    let room = end.saturating_sub(NAME_COL);
    let Some((words, style)) = second_words(&row.second_line, row, now_ms, theme) else {
        return vec![first];
    };
    let words = text::first_line(&words).to_owned();
    push(&mut second, text::ellipsize(&words, room), style, end);
    vec![
        first,
        Laid {
            line: tint(second, chosen, width, theme),
            spots: vec![(None, click)],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::where_it_runs;

    /// Short of room, a folder gives way at its own separators, whichever
    /// slash it was written with.
    #[test]
    fn a_folder_gives_way_at_the_separators_it_was_written_with() {
        assert_eq!(
            where_it_runs("Claude", "C:\\Users\\me\\src\\amux", None, 21),
            "Claude · …\\src\\amux"
        );
        assert_eq!(
            where_it_runs("Claude", "/home/me/src/amux", None, 21),
            "Claude · …/src/amux"
        );
    }
}
