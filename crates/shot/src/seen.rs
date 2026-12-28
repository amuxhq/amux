//! A person at the terminal client in memory: app-term's core attached to
//! devices that run in memory, and this crate's face drawing its screen
//! into a buffer, keys and clicks going in through the face as a terminal's
//! would. What tests and the storybook draw with; nothing here opens a
//! window or a terminal, and nothing the core asks of the platform (a
//! browser, the clipboard) is carried out: it is kept to look at.

use app_core::Act;
use app_core::fleet::FleetAct;
use app_core::kit::{ChatId, Effect, Input, Ms};
use app_term::{At, TermConfig, TermCore, TermFrame, TermIntent};
use app_test::TestApp;
use app_world::{Machine, World};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::Terminal;
use ratatui::backend::{Backend as _, TestBackend};
use ratatui::buffer::Buffer;
use ratatui::layout::Position;
use tui::face::{Face, Out};
use tui::host::{Done, Host};
use tui::theme::Theme;
use ui_state::AgentKey;

/// The build the devices in memory run, which the terminal is too.
const VERSION: &str = "0.1.0";

/// The size a terminal is unless a test says otherwise.
pub const SIZE: (u16, u16) = (100, 30);

pub struct Seen {
    pub w: World,
    /// The device the terminal runs on.
    pub here: Machine,
    pub app: TestApp<TermCore>,
    pub face: Face,
    terminal: Terminal<TestBackend>,
    /// Holds what a report freezes, and reads it back when it is sent.
    host: Host,
    _kept: tempfile::TempDir,
    /// What the core asked of the platform, but for reading files back.
    pub effects: Vec<Effect>,
    /// The device's home folder, which paths are read from.
    home: std::path::PathBuf,
}

impl Seen {
    /// amux just started on a device with no agent, dark.
    pub fn at_home() -> Self {
        let mut w = World::new(1);
        let here = w.machine("studio");
        Self::start(w, here)
    }

    /// A chat open with an idle agent.
    pub fn in_a_chat() -> (Self, AgentKey) {
        let mut seen = Self::at_home();
        let agent = seen.agent("fix-login");
        seen.open(&agent);
        (seen, agent)
    }

    pub fn start(w: World, here: Machine) -> Self {
        Self::with(w, here, TermConfig::default(), Theme::default())
    }

    pub fn with(mut w: World, here: Machine, config: TermConfig, theme: Theme) -> Self {
        let leader = config.leader;
        // Paths read from the device's home, and times in UTC, so what is
        // drawn is the same on every machine and in every time zone.
        tui::chat::feed::TIMES_IN_UTC.store(true, std::sync::atomic::Ordering::Relaxed);
        let app = w.attach_with::<TermCore>(here, config);
        let kept = tempfile::tempdir().expect("a folder to keep in");
        let mut seen = Self {
            here,
            app,
            face: Face::new(theme, leader, None),
            terminal: Terminal::new(TestBackend::new(SIZE.0, SIZE.1)).expect("a test terminal"),
            host: Host::new(kept.path().to_owned(), false),
            _kept: kept,
            effects: Vec::new(),
            home: here.home().canonicalize().unwrap_or_else(|_| here.home()),
            w,
        };
        seen.w.settle();
        seen.app
            .host(app_core::kit::HostNews::Version(VERSION.into()));
        let outs = seen.face.resize(SIZE.0, SIZE.1);
        seen.out(outs);
        seen
    }

    /// Quits amux and runs it again, in a terminal the same size.
    pub fn again(mut self) -> Self {
        let theme = self.face.theme();
        let leader = self.face.leader();
        self.app = self.w.relaunch(self.app);
        self.face = Face::new(theme, leader, None);
        self.w.settle();
        let area = self.terminal.backend().buffer().area;
        let outs = self.face.resize(area.width, area.height);
        self.out(outs);
        self
    }

    pub fn agent(&mut self, name: &str) -> AgentKey {
        let agent = self.here.agent(name);
        self.w.settle();
        agent
    }

    pub fn chat_of(&self, agent: &AgentKey) -> ChatId {
        self.here.chat(agent)
    }

    /// Highlights an agent and presses Enter on it, as a person on the list
    /// does.
    pub fn open(&mut self, agent: &AgentKey) {
        if self.here.row_of(agent).filing() == wire::Filing::Closed {
            self.fleet(FleetAct::Fold {
                section: app_core::SectionKind::Closed,
                folded: false,
            });
        }
        self.fleet(FleetAct::Highlight(Some(agent.clone())));
        self.code(KeyCode::Enter);
        assert!(
            matches!(self.frame().at, At::Chat(_)),
            "its chat opened:\n{}",
            self.text()
        );
    }

    pub fn fleet(&mut self, act: FleetAct) {
        let profile = self.here.profile();
        self.send(Act::Fleet(profile.into(), act));
    }

    /// The chat open, if one is.
    pub fn chat(&self) -> Option<ChatId> {
        match &self.frame().at {
            At::Chat(at) => Some(at.chat.clone()),
            _ => None,
        }
    }

    pub fn frame(&self) -> &TermFrame {
        &self.app.screen().frame
    }

    pub fn now(&self) -> Ms {
        self.app.now()
    }

    // --- what the person does ------------------------------------------------

    pub fn input(&mut self, event: Event) {
        // A terminal has drawn whatever came before the person acts.
        self.draw();
        let outs = self.face.input(event);
        self.out(outs);
        self.draw();
    }

    pub fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.input(Event::Key(KeyEvent::new(code, modifiers)));
    }

    pub fn code(&mut self, code: KeyCode) {
        self.key(code, KeyModifiers::NONE);
    }

    pub fn press(&mut self, c: char) {
        self.code(KeyCode::Char(c));
    }

    pub fn ctrl(&mut self, c: char) {
        self.key(KeyCode::Char(c), KeyModifiers::CONTROL);
    }

    /// The leader, then a key.
    pub fn chord(&mut self, c: char) {
        let leader = self.face.leader();
        self.ctrl(leader);
        self.press(c);
    }

    /// Typed a key at a time.
    pub fn typed(&mut self, words: &str) {
        for c in words.chars() {
            match c {
                '\n' => self.key(KeyCode::Enter, KeyModifiers::SHIFT),
                c => self.press(c),
            }
        }
    }

    pub fn paste(&mut self, words: &str) {
        self.input(Event::Paste(words.to_owned()));
    }

    /// Pressed and let go at a cell.
    pub fn click(&mut self, x: u16, y: u16) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        self.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    }

    /// Clicks the first cell of the first place these words are drawn.
    pub fn click_on(&mut self, words: &str) {
        let (x, y) = self
            .find(words)
            .unwrap_or_else(|| panic!("{words:?} is not on screen:\n{}", self.text()));
        self.click(x, y);
    }

    pub fn mouse(&mut self, kind: MouseEventKind, x: u16, y: u16) {
        self.input(Event::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.terminal.backend_mut().resize(width, height);
        let outs = self.face.resize(width, height);
        self.out(outs);
        self.draw();
    }

    /// Hands the core something directly, past the face.
    pub fn send(&mut self, intent: impl Into<TermIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
        self.answer_reads();
    }

    // --- what the person sees -------------------------------------------------

    /// Draws the screen as it stands now, and does what drawing said.
    pub fn draw(&mut self) -> &Buffer {
        // Drawing can say what it found (a size, a field walked to), which
        // can change the screen: a terminal draws again after each.
        tui::set_home(&self.home);
        for _ in 0..4 {
            self.level();
            let now = self.app.now();
            let app = &self.app;
            let face = &mut self.face;
            let mut said = Vec::new();
            self.terminal
                .draw(|frame| {
                    face.hold_files(|key| app.beside(|core| core.file(key)));
                    said = face.draw(frame, now);
                })
                .expect("drawing into memory");
            // What a terminal makes off its thread is made here at once.
            let app = &self.app;
            let (jobs, _) = self.face.jobs(|hash| app.beside(|core| core.blob(hash)));
            if said.is_empty() && jobs.is_empty() {
                break;
            }
            for job in jobs {
                self.face.made(job.run());
            }
            self.out(said);
        }
        self.terminal.backend().buffer()
    }

    /// The cell the terminal's own caret is on, where one shows.
    pub fn caret(&mut self) -> Option<(u16, u16)> {
        // A caret that is hidden stays where it was, so it is first put where
        // nothing is typed.
        let nowhere = Position::ORIGIN;
        let backend = self.terminal.backend_mut();
        backend.set_cursor_position(nowhere).expect("in memory");
        self.draw();
        let backend = self.terminal.backend_mut();
        let at = backend.get_cursor_position().expect("in memory");
        (at != nowhere).then_some((at.x, at.y))
    }

    /// The screen's text, a line a row with the ends trimmed.
    pub fn text(&mut self) -> String {
        text(self.draw())
    }

    pub fn shows(&mut self, words: &str) -> bool {
        self.text().contains(words)
    }

    /// Where the words are first drawn.
    pub fn find(&mut self, words: &str) -> Option<(u16, u16)> {
        let buffer = self.draw().clone();
        let area = buffer.area;
        for y in 0..area.height {
            let mut line = String::new();
            let mut starts = Vec::new();
            for x in 0..area.width {
                let symbol = buffer[(x, y)].symbol();
                starts.push((line.len(), x));
                line.push_str(symbol);
            }
            if let Some(at) = line.find(words) {
                let x = starts
                    .iter()
                    .rev()
                    .find(|(byte, _)| *byte <= at)
                    .map_or(0, |(_, x)| *x);
                return Some((x, y));
            }
        }
        None
    }

    /// The screen's text, then a map of what each cell is drawn as (see
    /// [`Theme::classify`]), for a golden.
    pub fn capture(&mut self) -> String {
        let theme = self.face.theme();
        capture(self.draw(), theme)
    }

    // --- in between --------------------------------------------------------------

    fn level(&mut self) {
        self.face.show(self.app.screen().clone());
    }

    fn out(&mut self, outs: Vec<Out>) {
        for out in outs {
            match out {
                Out::Do(intent) => {
                    self.app.press_stale(intent);
                }
                Out::Typed { id, edit } => {
                    let holds = self.face.written(&id).expect("the field is on screen");
                    self.app.edited(&id, edit, holds);
                }
                Out::Host(news) => {
                    self.app.host(news);
                }
                // The clipboard is the person's own: a test pastes instead.
                Out::Clipboard(_) => {}
                Out::Freeze(frame) => {
                    let begin = self.host.freeze(frame, self.face.theme(), VERSION);
                    self.app.press_stale(TermIntent::Act(begin));
                }
            }
            self.w.settle();
            self.answer_reads();
        }
        self.level();
    }

    /// Reads back what a report holds, as the terminal does; anything else
    /// asked of the platform is kept.
    fn answer_reads(&mut self) {
        loop {
            let effects = self.app.effects();
            if effects.is_empty() {
                return;
            }
            for effect in effects {
                match effect {
                    Effect::ReadPicture { .. } | Effect::ReadFile { .. } => {
                        if let Done::Read(source, read) = self.host.effect(effect) {
                            let read = read();
                            self.app.step(Input::FileRead { source, read });
                            self.w.settle();
                        }
                    }
                    effect => self.effects.push(effect),
                }
            }
        }
    }
}

/// A buffer's text, a line a row with the ends trimmed.
pub fn text(buffer: &Buffer) -> String {
    let area = buffer.area;
    let mut out = String::new();
    for y in 0..area.height {
        let mut line = String::new();
        for x in 0..area.width {
            line.push_str(buffer[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// The buffer's text, then its style classes, one character per cell.
pub fn capture(buffer: &Buffer, theme: Theme) -> String {
    let area = buffer.area;
    let mut styles = String::new();
    for y in 0..area.height {
        for x in 0..area.width {
            styles.push(theme.classify(buffer[(x, y)].style()));
        }
        styles.push('\n');
    }
    format!("{}--- styles\n{styles}", text(buffer))
}
