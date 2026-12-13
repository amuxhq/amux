//! The window that adds a machine over SSH: what it is to be called and
//! given, then each step as the daemon does it, with what ssh asks of its
//! person along the way.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::text::{Line, Span};
use ui_view::{AddEnd, AddStepState, Adding, Others};
use wire::add_over_ssh_response::News;

use crate::editor::Editor;
use crate::panel::legend;
use crate::text;
use crate::theme::Theme;

/// The columns before a field's text.
const LABEL: usize = 15;
const ROOM: usize = 60;

/// What the window asks of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum AddAct {
    /// Read which machines SSH reaches.
    Look,
    Start(Box<wire::AddMachine>),
    /// Answer what ssh asked.
    Reply(String),
    /// Stop after the step under way.
    Stop,
}

/// The machines SSH reaches and what one added from here is given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SshMachines {
    pub machines: Vec<wire::SshMachine>,
    /// The person's other devices, which it is paired with too.
    pub others: Vec<String>,
    /// The account it is signed in to; none while this profile is signed
    /// out.
    pub account: Option<String>,
}

/// What the highlight is on while the person decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Target,
    Name,
    SignIn,
    Others,
    Start,
}

#[derive(Debug)]
pub struct AddWindow {
    /// The machine from the list; none when its address is typed.
    machine: Option<wire::SshMachine>,
    target: Editor,
    name: Editor,
    sign_in: bool,
    introduce: bool,
    start: bool,
    others: Vec<String>,
    account: Option<String>,
    at: Field,
    adding: Option<Adding>,
    reply: Editor,
}

#[derive(Debug, PartialEq)]
pub enum Pressed {
    Stays(Option<AddAct>),
    Closes(Option<AddAct>),
}

impl AddWindow {
    /// Adds `machine`, or one the person names when there is none.
    pub fn new(machine: Option<wire::SshMachine>, ssh: &SshMachines) -> AddWindow {
        let mut name = Editor::default();
        if let Some(machine) = &machine {
            name.insert_str(&machine.name);
        }
        AddWindow {
            at: match machine {
                Some(_) => Field::Name,
                None => Field::Target,
            },
            machine,
            target: Editor::default(),
            name,
            sign_in: true,
            introduce: true,
            start: true,
            others: ssh.others.clone(),
            account: ssh.account.clone(),
            adding: None,
            reply: Editor::default(),
        }
    }

    pub fn title(&self) -> String {
        match &self.adding {
            Some(adding) => format!("Adding {}", adding.name),
            None => match &self.machine {
                Some(machine) => format!("Add {} over SSH", machine.name),
                None => "Add over SSH".to_owned(),
            },
        }
    }

    fn fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::Name];
        if self.machine.is_none() {
            fields.insert(0, Field::Target);
        }
        if self.account.is_some() {
            fields.push(Field::SignIn);
        }
        if !self.others.is_empty() {
            fields.push(Field::Others);
        }
        fields.push(Field::Start);
        fields
    }

    fn step(&mut self, by: isize) {
        let fields = self.fields();
        let at = fields.iter().position(|field| *field == self.at);
        let to = at.unwrap_or(0).saturating_add_signed(by);
        self.at = fields[to.min(fields.len() - 1)];
    }

    pub fn paste(&mut self, words: &str) {
        match (&self.adding, self.at) {
            (Some(adding), _) if adding.question.is_some() => self.reply.insert_str(words),
            (None, Field::Target) => self.target.insert_str(words),
            (None, Field::Name) => self.name.insert_str(words),
            _ => {}
        }
    }

    /// What ssh is given, and who it signs in as where that is known.
    fn destination(&self) -> (String, String) {
        match &self.machine {
            Some(machine) => (machine.target.clone(), machine.user.clone()),
            None => {
                let typed = self.target.text().trim();
                let user = typed.rsplit_once('@').map_or("", |(user, _)| user);
                (typed.to_owned(), user.to_owned())
            }
        }
    }

    fn start(&mut self) -> Option<AddAct> {
        let (target, user) = self.destination();
        if target.is_empty() {
            return None;
        }
        let name = self.name.text().trim().to_owned();
        let shown = if name.is_empty() { &target } else { &name };
        let account = self.account.clone().filter(|_| self.sign_in);
        self.adding = Some(Adding::new(shown.clone(), user, account.clone()));
        Some(AddAct::Start(Box::new(wire::AddMachine {
            target,
            name,
            introduce: self.introduce,
            sign_in: account.is_some(),
            start_at_boot: self.start,
            agent_socket: std::env::var("SSH_AUTH_SOCK").ok(),
        })))
    }

    pub fn news(&mut self, news: News) {
        if let Some(adding) = &mut self.adding {
            if let News::Question(question) = &news {
                self.reply = Editor::default();
                self.reply.secret = question.secret;
            }
            adding.hear(news);
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Pressed {
        if let Some(adding) = &mut self.adding {
            return match (&adding.end, &adding.question, key.code) {
                (Some(AddEnd::Failed(_)), _, KeyCode::Enter) => Pressed::Stays(self.start()),
                (Some(_), _, KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q')) => {
                    Pressed::Closes(Some(AddAct::Look))
                }
                (None, _, KeyCode::Esc) => Pressed::Closes(Some(AddAct::Stop)),
                (None, Some(_), KeyCode::Enter) => {
                    adding.question = None;
                    let (reply, _) = self.reply.take();
                    Pressed::Stays(Some(AddAct::Reply(reply)))
                }
                (None, Some(_), _) => {
                    self.reply.key(key);
                    Pressed::Stays(None)
                }
                _ => Pressed::Stays(None),
            };
        }
        match (self.at, key.code) {
            (_, KeyCode::Esc) => return Pressed::Closes(None),
            (_, KeyCode::Enter) => return Pressed::Stays(self.start()),
            (_, KeyCode::Up | KeyCode::BackTab) => self.step(-1),
            (_, KeyCode::Down | KeyCode::Tab) => self.step(1),
            (Field::Target, _) => _ = self.target.key(key),
            (Field::Name, _) => _ = self.name.key(key),
            (Field::SignIn, KeyCode::Char(' ')) => self.sign_in = !self.sign_in,
            (Field::Others, KeyCode::Char(' ')) => self.introduce = !self.introduce,
            (Field::Start, KeyCode::Char(' ')) => self.start = !self.start,
            _ => {}
        }
        Pressed::Stays(None)
    }

    pub fn draw(&self, width: u16, theme: Theme) -> Vec<Line<'static>> {
        let room = usize::from(width).saturating_sub(10).min(ROOM);
        let mut rows = vec![Line::default()];
        match &self.adding {
            Some(adding) => self.draw_steps(adding, room, theme, &mut rows),
            None => self.draw_fields(room, theme, &mut rows),
        }
        rows
    }

    fn draw_fields(&self, room: usize, theme: Theme, rows: &mut Vec<Line<'static>>) {
        let mark = |field: Field| {
            let here = if self.at == field { "› " } else { "  " };
            Span::styled(here, theme.attention())
        };
        let labelled = |field: Field, label: &str, editor: &Editor| {
            let mut line = Line::from(vec![
                mark(field),
                Span::styled(format!("{label:LABEL$}"), theme.muted()),
            ]);
            line.spans.extend(typed(editor, self.at == field, theme));
            line
        };
        match &self.machine {
            Some(machine) => rows.push(Line::from(vec![
                Span::styled(format!("  {:LABEL$}", "Connects as"), theme.muted()),
                Span::styled(format!("{}@{}", machine.user, machine.target), theme.text()),
            ])),
            None => rows.push(labelled(Field::Target, "user@host", &self.target)),
        }
        rows.push(labelled(Field::Name, "Name", &self.name));
        rows.push(Line::default());
        let mut tick = |field: Field, on: bool, words: String| {
            let ink = if on { theme.text() } else { theme.muted() };
            let mut box_ = if on { "[x] " } else { "[ ] " };
            let mut here = mark(field);
            for words in text::wrap(&words, room.saturating_sub(6)) {
                rows.push(Line::from(vec![
                    std::mem::replace(&mut here, Span::raw("  ")),
                    Span::styled(box_, ink),
                    Span::styled(words, ink),
                ]));
                box_ = "    ";
            }
        };
        if let Some(account) = &self.account {
            let words = format!("Sign it in to your account, {account}");
            tick(Field::SignIn, self.sign_in, words);
        }
        if !self.others.is_empty() {
            let words = Others::Pair.offer(&self.others);
            tick(Field::Others, self.introduce, words);
        }
        let words = "Start amux when it restarts".to_owned();
        tick(Field::Start, self.start, words);
        rows.push(Line::default());
        rows.extend(said(
            "Installs amux if it isn’t there. One that has amux keeps its name and settings.",
            room,
            theme.muted(),
        ));
        rows.push(Line::default());
        let mut keys = vec![("enter", "add"), ("↑↓", "move")];
        if !matches!(self.at, Field::Target | Field::Name) {
            keys.push(("space", "toggle"));
        }
        keys.push(("esc", "cancel"));
        rows.push(legend(&keys, theme));
    }

    fn draw_steps(
        &self,
        adding: &Adding,
        room: usize,
        theme: Theme,
        rows: &mut Vec<Line<'static>>,
    ) {
        for (state, words) in adding.steps() {
            let (mark, mark_ink, ink) = match state {
                AddStepState::Done => ("✓ ", theme.ok(), theme.text()),
                AddStepState::Now => ("● ", theme.attention(), theme.text()),
                AddStepState::Next => ("○ ", theme.faint(), theme.faint()),
                AddStepState::Failed => ("✗ ", theme.warning(), theme.text()),
            };
            rows.push(Line::from(vec![
                Span::styled(mark, mark_ink),
                Span::styled(words, ink),
            ]));
        }
        rows.push(Line::default());
        if let Some(question) = &adding.question {
            rows.extend(said(&question.text, room, theme.text()));
            let mut line = Line::from(Span::styled("› ", theme.attention()));
            line.spans.extend(typed(&self.reply, true, theme));
            rows.push(line);
            rows.push(Line::default());
            rows.push(legend(&[("enter", "answer"), ("esc", "stop")], theme));
            return;
        }
        match &adding.end {
            None => rows.push(legend(&[("esc", "stop")], theme)),
            Some(AddEnd::Failed(why)) => {
                rows.extend(said(why, room, theme.warning()));
                rows.push(Line::default());
                rows.push(legend(&[("enter", "try again"), ("esc", "close")], theme));
            }
            Some(AddEnd::Added(added)) => {
                let mut notes = Vec::new();
                if let Some(account) = adding.own_account() {
                    notes.push(format!("It stays signed in as {account}."));
                }
                if !added.others.is_empty() {
                    notes.push(Others::Pair.will(&added.others));
                }
                if !added.run_there.is_empty() {
                    notes.push(format!(
                        "To have amux start when {} does, run this there:\n{}",
                        adding.name, added.run_there
                    ));
                }
                for note in &notes {
                    rows.extend(said(note, room, theme.muted()));
                }
                if !notes.is_empty() {
                    rows.push(Line::default());
                }
                rows.push(legend(&[("enter", "done")], theme));
            }
        }
    }
}

/// What a field holds, with the cursor where it is when it is being typed
/// in.
fn typed(editor: &Editor, focused: bool, theme: Theme) -> Vec<Span<'static>> {
    let shown: String = if editor.secret {
        "•".repeat(editor.text().chars().count())
    } else {
        editor.text().to_owned()
    };
    if !focused {
        return vec![Span::styled(shown, theme.text())];
    }
    let at = editor.cursor_chars();
    let before: String = shown.chars().take(at).collect();
    let after: String = shown.chars().skip(at).collect();
    vec![
        Span::styled(before, theme.text()),
        Span::styled("▏", theme.attention()),
        Span::styled(after, theme.text()),
    ]
}

fn said(words: &str, room: usize, ink: ratatui::style::Style) -> Vec<Line<'static>> {
    words
        .lines()
        .flat_map(|line| text::wrap(line, room))
        .map(|words| Line::from(Span::styled(words, ink)))
        .collect()
}
