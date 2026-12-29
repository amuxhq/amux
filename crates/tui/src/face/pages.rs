//! The pages that are not a chat or home: a new agent, and the pages the
//! leader reaches.

use app_core::new_agent::{NewAgentAct, NewAgentView, RunsIn, StartPoint, WhyNot};
use app_core::{FieldId, Page};
use app_term::{Code, Go, Key, Setting, TermIntent};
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

    /// What was laid out elsewhere, its lines put in from `first` on.
    fn spots(&mut self, first: usize, spots: super::doc::Spots) {
        let moved = spots.into_iter();
        self.spots
            .extend(moved.map(|(row, columns, click)| (first + row, columns, click)));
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
        WhyNot::OutOfReach(Some(words)) => format!("its device can’t be reached: {words}"),
        WhyNot::OutOfReach(None) => "its device can’t be reached".to_owned(),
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
    let (choices, choice_spots) = edge(&view, width, theme);
    let flyover = (face.screen.frame.flyover.as_ref())
        .map(|flyover| super::flyover::draw(face, flyover, width - 2 * MARGIN, theme));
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
        view.why
            .as_ref()
            .map(|why| format!("Could not start the agent: {}", why_not(why))),
        view.gave_way.clone(),
        view.unattached
            .as_ref()
            .map(|not| format!("{} is not attached", not.name)),
    ]
    .into_iter()
    .flatten()
    .flat_map(|words| text::wrap(&words, width - 2 * MARGIN))
    .collect();
    // What it needs gives way to a list opened over the box.
    let (needed, needed_spots, _) = match &flyover {
        Some(_) => Default::default(),
        None => super::sandboxes::needs(&face.screen.frame.needs, width, theme).into_parts(),
    };
    // As in a chat: a blank, the top line and a blank above; what went
    // wrong and what it needs, the box, a blank to let it breathe and the keys below.
    let box_height = body.len() + 2;
    let raised = flyover.as_ref().map_or(0, |drawn| drawn.lines.len());
    let over = said.len() + needed.len() + usize::from(!needed.is_empty()) + raised;
    let used = laid.lines.len() + over + box_height + 2;
    laid.lines.resize_with(
        height.saturating_sub(used) + laid.lines.len(),
        Line::default,
    );
    for words in said {
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut line, words, theme.warning(), width);
        laid.lines.push(line);
    }
    if !needed.is_empty() {
        let first = laid.lines.len();
        laid.lines.extend(needed);
        laid.lines.push(Line::default());
        laid.spots(first, needed_spots);
    }
    // The flyover rises from the box's edge, over the setting it changes.
    let mut caret = None;
    if let Some(drawn) = flyover {
        let wide = drawn.lines.iter().map(text::line_width).max().unwrap_or(0);
        let of = face.screen.frame.flyover.as_ref().map(|at| at.of);
        let under = choice_spots
            .iter()
            .find_map(|(from, _, click)| match click {
                Click::Do(TermIntent::Go(Go::Setting(setting))) if Some(*setting) == of => {
                    Some(*from)
                }
                _ => None,
            });
        let most = width.saturating_sub(MARGIN + wide);
        let left = under.map_or(most, |from| from.saturating_sub(2).min(most));
        let first = laid.lines.len();
        for (line, click) in drawn.lines.into_iter().zip(drawn.clicks) {
            let mut placed = Line::from(Span::raw(" ".repeat(left)));
            placed.spans.extend(line.spans);
            laid.lines.push(placed);
            if let Some(click) = click {
                laid.spot(left, left + wide, click);
            }
        }
        caret = drawn.caret.map(|(col, line)| (left + col, first + line));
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
            let esc = Key::plain(Code::Esc);
            let enter = Key::plain(Code::Enter);
            let needs = &face.screen.frame.needs;
            let armed = !face.screen.frame.setting_keys.is_empty();
            let flyover = face.screen.frame.flyover.as_ref();
            let starts = flyover.is_some_and(|at| at.of == Setting::StartFrom);
            let pairs = match face
                .screen
                .frame
                .flyover
                .as_ref()
                .map(|at| at.field.is_some())
            {
                None if armed => letters(&view),
                None if needs.on.is_some() => vec![
                    ("enter", "press", enter),
                    ("↑↓", "move", Key::plain(Code::Down)),
                    ("esc", "back to the message", esc),
                ],
                Some(true) if starts => vec![
                    ("enter", "pick", enter),
                    ("↑↓", "move", Key::plain(Code::Down)),
                    ("esc", "back", esc),
                ],
                Some(true) => vec![("enter", "save", enter), ("esc", "back", esc)],
                Some(false) => vec![
                    ("enter", "pick", enter),
                    ("↑↓", "move", Key::plain(Code::Down)),
                    ("esc", "back", esc),
                ],
                None => {
                    let mut pairs = vec![("ctrl+s", "settings", Key::ctrl('s'))];
                    if view.enter.ready().is_some() {
                        pairs.insert(0, ("enter", "start", enter));
                    }
                    if !needs.presses().is_empty() {
                        pairs.insert(0, ("tab", "choose", Key::plain(Code::Tab)));
                    }
                    if let Some(steps) = steps(&view) {
                        pairs.push(("shift+tab", steps, Key::plain(Code::BackTab)));
                    }
                    pairs.push(("esc", "back", esc));
                    pairs
                }
            };
            hints(&mut laid, &pairs, width, theme);
        }
    }
    let field = face.screen.frame.field.as_ref();
    let in_flyover = field.is_some()
        && field
            == face
                .screen
                .frame
                .flyover
                .as_ref()
                .and_then(|at| at.field.as_ref());
    let spots = laid.paint(paint, area);
    if field == Some(&id) {
        paint.set_cursor_position(Position::new(
            area.x + (MARGIN + 2 + col) as u16,
            area.y + (box_top + row - skip) as u16,
        ));
    } else if in_flyover && let Some((col, line)) = caret {
        paint.set_cursor_position(Position::new(area.x + col as u16, area.y + line as u16));
    }
    spots
}

/// The box's bottom edge, in groups: its name, what runs it, where, and on
/// which device. Each part is a click that opens its flyover; without a
/// name the first part invites one, and where it runs shows only where that
/// is not the folder itself.
fn edge(
    view: &NewAgentView,
    width: usize,
    theme: Theme,
) -> (Line<'static>, Vec<(usize, usize, Click)>) {
    let setting = |of: Setting| Some(Click::Do(TermIntent::Go(Go::Setting(of))));
    let name = view.name.words.text.trim();
    let name = match name.is_empty() {
        true => "+ Name".to_owned(),
        false => name.to_owned(),
    };
    let mut runs = Vec::new();
    if let Some(agent) = view.agents.iter().find(|agent| agent.chosen) {
        let mut words = agent.name.clone();
        if agent.signed_out.is_some() {
            words.push_str(" (not signed in)");
        }
        runs.push((words, setting(Setting::Agent)));
        if let Some(settings) = agent.settings.as_deref() {
            if let Some(model) = settings.models.iter().find(|model| model.current) {
                let mut words = model.display_name.clone();
                if let Some(effort) = settings.efforts.iter().find(|effort| effort.current) {
                    words.push_str(&format!(" ({})", crate::words::effort_name(&effort.value)));
                }
                runs.push((words, setting(Setting::Model)));
            }
            // Here it is a setting to pick, so even the normal permission
            // is named; the mode only when it is not the normal one, as in
            // a chat.
            if let Some(permission) = settings.permissions.iter().find(|one| one.current) {
                let words = crate::words::permission_words(permission);
                runs.push((words, setting(Setting::Controls)));
            }
            if let Some(mode) = settings
                .modes
                .iter()
                .find(|mode| mode.current && !mode.normal)
            {
                runs.push((crate::words::mode_words(mode), setting(Setting::Controls)));
            }
        }
    }
    let mut place = vec![match (&view.sandbox, &view.folder) {
        (Some(sandbox), _) => {
            let of = sandbox.repository.clone();
            let of = of.unwrap_or_else(|| "+ Repository".to_owned());
            (of, setting(Setting::Repository))
        }
        (None, Some(folder)) => (text::tilde(&folder.path), setting(Setting::Folder)),
        (None, None) => ("+ Folder".to_owned(), setting(Setting::Folder)),
    }];
    let runs_in = match view.place {
        RunsIn::Folder => None,
        RunsIn::NewWorktree => Some("new worktree"),
        RunsIn::NewSandbox => Some("new sandbox"),
    };
    place.extend(runs_in.map(|words| (words.to_owned(), setting(Setting::Place))));
    if let Some(from) = &view.start_from {
        let mut rows = from.branches.iter();
        let usual = rows.any(|row| row.chosen && row.from == StartPoint::Usual);
        if !usual {
            place.push((format!("from {}", from.name), setting(Setting::StartFrom)));
        }
    }
    let mut groups = vec![vec![(name, setting(Setting::Name))]];
    groups.push(runs);
    groups.push(place);
    if let Some(sandbox) = &view.sandbox {
        let on = sandbox.runs_on.clone();
        let on = on.unwrap_or_else(|| "+ Runs on".to_owned());
        groups.push(vec![(on, setting(Setting::RunsOn))]);
    } else if let Some(device) = view.devices.iter().find(|device| device.chosen) {
        groups.push(vec![(device.name.clone(), setting(Setting::Device))]);
    }
    let span = width - 2 * MARGIN - 2;
    let measure = |groups: &[Vec<(String, Option<Click>)>]| {
        let parts: usize = groups.iter().map(Vec::len).sum();
        let words: usize = groups
            .iter()
            .flatten()
            .map(|(words, _)| text::str_width(words))
            .sum();
        words + 3 * parts.saturating_sub(1)
    };
    // A long folder gives way first, keeping both ends.
    let over = (measure(&groups) + 6).saturating_sub(span);
    if over > 0 {
        let folder = &mut groups[2][0].0;
        let keep = text::str_width(folder).saturating_sub(over).max(8);
        *folder = text::ellipsize_middle(folder, keep);
    }
    let label = measure(&groups);
    let edge = theme.muted();
    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
    push(&mut line, "╰", edge, width);
    let mut spots = Vec::new();
    if label + 6 > span {
        push(&mut line, "─".repeat(span), edge, width);
    } else {
        push(&mut line, "─".repeat(span - label - 3), edge, width);
        push(&mut line, " ", edge, width);
        let groups = groups.into_iter().filter(|group| !group.is_empty());
        for (g, group) in groups.enumerate() {
            if g > 0 {
                push(&mut line, " │ ", edge, width);
            }
            for (i, (words, click)) in group.into_iter().enumerate() {
                if i > 0 {
                    push(&mut line, " · ", edge, width);
                }
                let from = text::line_width(&line);
                push(&mut line, words, theme.text(), width);
                if let Some(click) = click {
                    spots.push((from, text::line_width(&line), click));
                }
            }
        }
        push(&mut line, " ─", edge, width);
    }
    pad_to(&mut line, width - MARGIN - 1);
    push(&mut line, "╯", edge, width);
    (line, spots)
}

/// The letters that name a setting, once Ctrl+S was pressed.
fn letters(view: &NewAgentView) -> Vec<(&'static str, &'static str, Key)> {
    let sandbox = view.sandbox.is_some();
    let of = |sandboxes: &'static str, other: &'static str| match sandbox {
        true => sandboxes,
        false => other,
    };
    let mut letters = vec![
        ('a', "a", "agent"),
        ('m', "m", "model"),
        ('e', "e", "effort"),
        ('p', "p", "permission"),
        ('d', "d", of("repository", "folder")),
        ('h', "h", of("runs on", "device")),
    ];
    if !view.places.is_empty() {
        letters.push(('w', "w", "runs in"));
    }
    if view.start_from.is_some() {
        letters.push(('f', "f", "starts from"));
    }
    letters.push(('n', "n", "name"));
    let keys = letters.into_iter();
    keys.map(|(letter, key, words)| (key, words, Key::char(letter)))
        .collect()
}

/// What Shift+Tab steps, as its key names it: the mode where the agent has
/// modes and no permission to pick, otherwise the permission.
fn steps(view: &NewAgentView) -> Option<&'static str> {
    let app_core::Offer::Ready(app_core::Act::NewAgent(_, NewAgentAct::Pick { pick, .. })) =
        &view.step
    else {
        return None;
    };
    let agent = view.agents.iter().find(|agent| agent.chosen);
    let settings = agent.and_then(|agent| agent.settings.as_deref());
    let permissions = settings.is_some_and(|settings| settings.changeable.permission);
    match pick {
        app_core::NewAgentPick::Mode(_) if !permissions => Some("mode"),
        _ => Some("permission"),
    }
}

/// A page the core has nothing to show on yet.
pub(super) fn placeholder(doc: &mut super::doc::Doc, page: Page) {
    let theme = doc.theme;
    let words = match page {
        Page::Settings => "Settings",
        Page::Usage => "Usage",
        Page::Sandboxes => "Sandboxes",
        Page::Secrets => "Secrets",
        Page::Devices | Page::DevicesPeek => "Devices",
        Page::Setup => "Setting up",
        Page::Accounts => "Accounts",
        Page::Pro => "Pro",
        Page::Fleet | Page::NewAgent => "",
    };
    doc.blank().line().put(words, theme.emphasis());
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
    ]);
    if face.screen.frame.sandboxes {
        keys.push((app_term::SANDBOXES_KEY.to_string(), "sandboxes"));
    }
    if face.screen.pages.secrets_offered {
        keys.push((app_term::SECRETS_KEY.to_string(), "secrets"));
    }
    keys.extend([
        (app_term::REPORT_KEY.to_string(), "report a problem"),
        ("?".to_owned(), "keys"),
        ("d".to_owned(), "leave amux"),
    ]);
    // Beside them, every key of where the person is: the footer says the
    // few for the row under the cursor, this says the rest.
    let (title, here) = surface_keys(face);
    let left_width = here
        .iter()
        .map(|(key, words)| text::str_width(key).max(5) + 2 + text::str_width(words))
        .max()
        .map_or(0, |wide| wide.max(text::str_width(title)) + 4);
    let rows_count = keys.len().max(here.len() + usize::from(!here.is_empty()));
    let mut rows: Vec<Line<'static>> = Vec::with_capacity(rows_count + 1);
    for at in 0..rows_count + 1 {
        let mut line = Line::default();
        if !here.is_empty() {
            match at {
                0 => push(
                    &mut line,
                    title,
                    theme
                        .attention()
                        .add_modifier(ratatui::style::Modifier::BOLD),
                    80,
                ),
                _ => {
                    if let Some((key, words)) = here.get(at - 1) {
                        push(&mut line, format!("{key:>5}  "), theme.emphasis(), 80);
                        push(&mut line, *words, theme.text(), 80);
                    }
                }
            }
            text::pad_to(&mut line, left_width);
        }
        match at {
            0 => push(
                &mut line,
                format!("ctrl+{}, then", face.leader()),
                theme
                    .attention()
                    .add_modifier(ratatui::style::Modifier::BOLD),
                120,
            ),
            _ => {
                if let Some((key, words)) = keys.get(at - 1) {
                    push(&mut line, format!("{key:>3}  "), theme.emphasis(), 120);
                    push(&mut line, *words, theme.text(), 120);
                }
            }
        }
        rows.push(line);
    }
    let inner = crate::panel::content_width(&rows);
    let lines = crate::panel::bordered("Keys", rows, inner, &[], None, theme);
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

/// Every key of the surface that has the keys, and its name.
fn surface_keys(face: &Face) -> (&'static str, Vec<(&'static str, &'static str)>) {
    use app_core::Tool;
    use app_term::At;
    // The leader holds the keys while its panel shows, so the surface is
    // where the person is.
    let tool = match &face.screen.frame.at {
        At::Chat(at) => Some(at.tool.as_ref().map(|tool| tool.tool.clone())),
        At::Home => None,
        _ => return ("", Vec::new()),
    };
    match tool {
        Some(Some(Tool::Review)) => (
            "In the review",
            vec![
                ("enter", "comment, open or fold"),
                ("j/k", "move"),
                ("J/K", "next / previous change"),
                ("]/[", "next / previous file"),
                ("/", "find in the change"),
                ("v", "select lines"),
                ("c", "comment on the lines"),
                ("e/d", "edit / delete a draft"),
                ("x", "mark the file read"),
                ("s", "since last review / all"),
                ("w", "send the drafts"),
                ("r", "refresh"),
                ("S", "start over"),
                ("D", "discard the drafts"),
                ("f", "full size / beside"),
                ("tab", "the message"),
                ("esc", "close"),
            ],
        ),
        Some(Some(Tool::File(_))) => (
            "In the file",
            vec![
                ("j/k", "scroll"),
                ("/", "find"),
                ("a", "add to message"),
                ("d", "its change"),
                ("c", "copy"),
                ("e", "edit"),
                ("o", "reveal"),
                ("m", "page / source"),
                ("f", "full size / beside"),
                ("tab", "the message"),
                ("esc", "close"),
            ],
        ),
        Some(Some(Tool::Files | Tool::Folder(_))) => (
            "In the files",
            vec![
                ("enter", "open"),
                ("j/k", "move"),
                ("/", "find"),
                ("r", "refresh"),
                ("f", "full size / beside"),
                ("tab", "the message"),
                ("esc", "close"),
            ],
        ),
        Some(_) => (
            "In the chat",
            vec![
                ("enter", "send, or queue"),
                ("ctrl+j", "new line"),
                ("↑", "the last prompt"),
                ("shift+tab", "permission"),
                ("ctrl+x", "interrupt"),
                ("ctrl+c", "clear the draft"),
                ("pgup/dn", "scroll"),
                ("tab", "the tool beside"),
            ],
        ),
        None => (
            "Home",
            vec![
                ("enter", "open"),
                ("j/k", "move"),
                ("/", "filter"),
                ("n", "new agent"),
                ("r", "rename"),
                ("x", "settle / delete"),
                ("p", "pin"),
                ("h", "devices"),
            ],
        ),
    }
}
