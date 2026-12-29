//! The terminal client's face: it draws the screen the core built and
//! hands back what the person did.
//!
//! What it keeps is only what the core leaves to the platform: the words
//! being typed into each field and their caret, where each list is
//! scrolled, what the mouse is over and where it was pressed, and the
//! places on the last frame a click can land on. Who has the keys, what a
//! key means and where the person goes are the core's
//! ([`app_term`]); a key the face does not consume is handed over as a
//! [`Key`].

mod accounts;
mod asks;
mod card;
mod chat;
mod compose;
mod devices;
mod doc;
pub(crate) mod field;
mod files;
mod flyover;
mod help;
mod home;
pub(crate) mod layout;
mod pages;
mod personal;
mod report;
mod review;
mod sandboxes;
mod secrets;
mod select;
mod settings;
mod setup;
mod thumbs;
mod tools;
mod usage;
mod words;

use std::collections::BTreeMap;

use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::files::FileContent;
use app_core::kit::{ChatId, Edit, Given, HostNews, Shared, Words};
use app_core::secrets::{SecretLine, SheetLine};
use app_core::{Act, FieldId, Offer, Why};
use app_term::{Code, Go, Key, Keys, Leader, TermFrame, TermIntent, TermScreen};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

pub use self::chat::ChatFace;
use self::field::Editor;
use crate::text::push;
use crate::theme::Theme;

/// What the face asks of the core, or tells it of the terminal.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Do(TermIntent),
    /// The person edited a field.
    Typed {
        id: FieldId,
        edit: Edit,
    },
    Host(HostNews),
    /// Ctrl+V in this field: what the clipboard holds goes into it, a
    /// picture or a copied file as an attachment.
    Clipboard(FieldId),
    /// The screen as drawn when a problem was to be reported, for the
    /// report to carry.
    Freeze(ratatui::buffer::Buffer),
}

impl From<TermIntent> for Out {
    fn from(intent: TermIntent) -> Self {
        Out::Do(intent)
    }
}

impl From<Act> for Out {
    fn from(act: Act) -> Self {
        Out::Do(TermIntent::Act(act))
    }
}

/// What a click lands on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Click {
    /// Hand this over, on the release.
    Do(TermIntent),
    /// A key, as a hint names it.
    Key(Key),
    /// An agent's row: the pointer over it highlights it, and a click opens
    /// it.
    Row(app_core::AgentKey),
    /// A field on a page: a click puts the caret in it.
    Field(FieldId),
    /// What an agent asks to run or change, shown whole or cut again.
    Whole(ChatId),
    /// A drawn line of the message being written: a click puts the caret
    /// where it lands. Its words start at column `left`, wrapped at `width`.
    Caret {
        chat: ChatId,
        row: usize,
        left: u16,
        width: usize,
    },
    /// A message waiting under the feed, by its place among them: the
    /// pointer over it shows its buttons.
    Waiting(ChatId, usize),
    /// The review chip's ✕: the review opens, asking to discard its drafts.
    Discard(ChatId),
}

/// A place on the last frame a click lands on.
#[derive(Clone, Debug)]
pub(crate) struct Spot {
    pub(crate) area: Rect,
    pub(crate) click: Click,
}

/// One text field's words as they are being typed.
#[derive(Debug)]
struct Held {
    editor: Editor,
    /// What the core last gave it, with what it told the core since.
    given: Given,
    /// The person went somewhere in it, or wrote: until then the line its
    /// caret stands on shows nothing that is hidden.
    looks: bool,
}

impl Held {
    fn new(given: Given) -> Self {
        let mut editor = Editor::default();
        editor.give(&given.words);
        Self {
            editor,
            given,
            looks: false,
        }
    }

    /// Tells the core of what the editor has just changed.
    fn typed(&mut self, id: &FieldId) -> Out {
        let now = self.editor.words();
        let edit = self.given.edit(&now);
        self.given.words = Shared::new(now);
        Out::Typed {
            id: id.clone(),
            edit,
        }
    }
}

pub struct Face {
    /// The core's screen, as it last built one.
    pub screen: TermScreen,
    theme: Theme,
    leader: char,
    /// Pictures in the feed, on a terminal that draws them.
    pub(crate) thumbs: thumbs::Thumbs,
    fields: BTreeMap<FieldId, Held>,
    pub(crate) chats: BTreeMap<ChatId, ChatFace>,
    pub(crate) home: home::HomeFace,
    help_scroll: usize,
    size: (u16, u16),
    spots: Vec<Spot>,
    /// Where the button went down, to act on its release.
    press: Option<(u16, u16)>,
    /// What this machine has to say, such as a copy cut short, until the
    /// next key.
    said: Option<String>,
    /// The page on screen, the things on it the arrows reach, the one
    /// they are on, and where it is scrolled to.
    page: Option<PageAt>,
    /// The page something is asked over, to go back to where it was.
    under: Option<PageAt>,
    /// Where the person was on each page they left, to go back there.
    left: Vec<(PageOf, doc::Stop)>,
    pub(crate) files: files::FilesFace,
    /// Where the tool beside the chat was drawn, and which it is: the wheel
    /// over it, and paging while it has the keys, scroll it.
    pub(crate) tool_at: Option<(Rect, ChatId, app_core::Tool)>,
    /// What that tool last drew, cell by cell, for a drag over it: a
    /// press, drag and release can arrive together before the next frame.
    tool_cells: Option<crate::chat::selection::ScreenCells>,
    /// The columns of each of the tool's rows that are not words, such as
    /// a diff's numbers and signs, as the tool last drew them.
    pub(crate) tool_gutters: Vec<u16>,
    /// Words dragged over in a chat, lit until a key or a press lets them
    /// go.
    selection: Option<select::Selection>,
    report: report::ReportFace,
    /// The last time the screen was frozen for a report, as the frame
    /// counts it.
    frozen_at: u64,
}

/// Where the keyboard is on a page that is a list of things to press.
#[derive(Debug)]
struct PageAt {
    of: PageOf,
    stops: Vec<doc::Stop>,
    walks: doc::Walks,
    walk: Option<usize>,
    /// The person walked, so nothing but them moves it: what is asked over a
    /// page may be drawn before what it is for is known.
    walked: bool,
    /// Where they were when they last left it, until it is there to go to.
    back_to: Option<doc::Stop>,
    top: usize,
    part: Part,
    /// What a letter or digit presses there.
    keys: Vec<(char, TermIntent)>,
}

/// What is shown of an ask that is taller than its room.
#[derive(Clone, Copy, Debug, Default)]
struct Part {
    /// How many rows of it are; none where all of it is.
    rows: usize,
    /// It is read from where it stands, and doesn't yet follow what is walked
    /// to.
    reads: bool,
    /// What is walked to is further down.
    unread: bool,
}

/// Which page: another one starts at its top with nothing walked to.
#[derive(Clone, Debug, PartialEq)]
enum PageOf {
    Page(app_core::Page),
    /// A page opened from the one about sandboxes, by its title.
    OfSandboxes(String),
    Devices,
    /// What a chat's agent asks, by the ask's key.
    Ask(ChatId, String),
    /// Something asked about sandboxes, by its title.
    Sheet(String),
    /// Something asked about secrets, by its title.
    Secret(String),
    /// Setting up, over home, by its step: each starts with nothing
    /// walked to but its first field.
    Setup(Option<app_core::SetupStep>),
}

/// The fields a page draws, with the one walked to.
pub(crate) struct Fields<'a> {
    held: &'a BTreeMap<FieldId, Held>,
    walked: Option<FieldId>,
    /// What is typed goes to none of them.
    idle: bool,
}

impl Fields<'_> {
    pub(crate) fn put(
        &self,
        doc: &mut doc::Doc,
        id: FieldId,
        placeholder: &str,
        enter: Option<TermIntent>,
    ) {
        self.draw(doc, id, placeholder, enter, false);
    }

    pub(crate) fn secret(
        &self,
        doc: &mut doc::Doc,
        id: FieldId,
        placeholder: &str,
        enter: Option<TermIntent>,
    ) {
        self.draw(doc, id, placeholder, enter, true);
    }

    /// A text of many lines; with `hides_keys`, its keys are dots but on the
    /// line the person is on.
    fn text(&self, doc: &mut doc::Doc, id: FieldId, hides_keys: bool) {
        let Some(held) = self.held.get(&id) else {
            return;
        };
        let focused = !self.idle && self.walked.as_ref() == Some(&id);
        let hidden = match hides_keys {
            true => app_core::sandboxes::keys(held.editor.text()),
            false => Vec::new(),
        };
        let shows = (focused && held.looks).then(|| held.editor.line());
        let hidden = hidden.into_iter();
        let hidden = hidden.filter(|key| {
            let on_line =
                |line: &std::ops::Range<usize>| key.start < line.end && line.start < key.end;
            !shows.as_ref().is_some_and(on_line)
        });
        doc.text(id, &held.editor, focused, &hidden.collect::<Vec<_>>());
    }

    fn draw(
        &self,
        doc: &mut doc::Doc,
        id: FieldId,
        placeholder: &str,
        enter: Option<TermIntent>,
        secret: bool,
    ) {
        let editor = self.held.get(&id).map(|held| &held.editor);
        let focused = self.walked.as_ref() == Some(&id);
        let typing = match self.idle {
            true => doc::Typing::Elsewhere,
            false => focused.into(),
        };
        doc.field(id, editor, placeholder, enter, typing, secret);
    }
}

/// Something slow to make before it can be drawn, made away from the thread
/// the person waits for.
pub enum Job {
    Picture(thumbs::Picture),
    /// A file's lines, coloured.
    Code(wire::ByteKey, std::sync::Arc<FileContent>, Theme),
}

/// What a job made.
pub enum Made {
    Picture(Vec<u8>, thumbs::Thumb),
    Code(wire::ByteKey, Vec<crate::code::Runs>),
}

impl Job {
    pub fn run(self) -> Made {
        match self {
            Job::Picture(picture) => picture.make(),
            Job::Code(key, content, theme) => Made::Code(key, crate::code::file(&content, theme)),
        }
    }
}

/// Pictures whose bytes are not here, each by its hash with the chat whose
/// feed fetches it.
pub type Missing = Vec<(ChatId, Vec<u8>)>;

impl Face {
    /// A face for a terminal drawing in `theme`, whose leader is Ctrl and
    /// `leader`, drawing pictures with `pictures` where it can.
    pub fn new(
        theme: Theme,
        leader: char,
        pictures: Option<ratatui_image::picker::Picker>,
    ) -> Self {
        Self {
            screen: TermScreen::default(),
            theme,
            leader,
            thumbs: thumbs::Thumbs::new(pictures),
            fields: BTreeMap::new(),
            chats: BTreeMap::new(),
            home: home::HomeFace::default(),
            help_scroll: 0,
            size: (0, 0),
            spots: Vec::new(),
            press: None,
            said: None,
            page: None,
            under: None,
            left: Vec::new(),
            files: files::FilesFace::default(),
            tool_at: None,
            tool_cells: None,
            tool_gutters: Vec::new(),
            selection: None,
            report: report::ReportFace::default(),
            frozen_at: 0,
        }
    }

    /// What the last frame drawn wants made, out of the bytes `read` has:
    /// each picture once, and one file at a time.
    pub fn jobs(
        &mut self,
        read: impl Fn(&[u8]) -> Option<std::sync::Arc<[u8]>>,
    ) -> (Vec<Job>, Missing) {
        let mut jobs = Vec::from_iter(self.files.job(self.theme));
        let missing = self.thumbs.jobs(read, &mut jobs);
        (jobs, missing)
    }

    /// A job was done.
    pub fn made(&mut self, made: Made) {
        match made {
            Made::Picture(hash, thumb) => self.thumbs.made(hash, thumb),
            Made::Code(key, runs) => self.files.made(&key, runs),
        }
    }

    /// Something this machine has to say, in the footer until the next key.
    pub fn notice(&mut self, words: String) {
        self.said = Some(words);
    }

    /// Files from the clipboard, into the field they were pasted in.
    pub fn attach(&self, id: &FieldId, picked: app_core::message::Picked) -> Option<Act> {
        use app_core::message::MessageAct;
        use app_core::new_agent::NewAgentAct;
        let at = self.fields.get(id).map(|held| held.editor.caret());
        let write = MessageAct::Attach {
            files: vec![picked],
            at,
            over: 0,
        };
        match id {
            FieldId::Message(chat) => Some(Act::Composer(chat.clone(), ComposerAct::Write(write))),
            FieldId::NewAgent(profile) => {
                Some(Act::NewAgent(profile.clone(), NewAgentAct::Write(write)))
            }
            _ => None,
        }
    }

    /// Keeps the contents of the files on screen, read from the core.
    pub fn hold_files(
        &mut self,
        read: impl Fn(&app_core::ByteKey) -> Option<std::sync::Arc<app_core::files::FileContent>>,
    ) {
        self.files.hold(&self.screen.files, read);
    }

    /// Something on screen moves with the clock: an agent at work, or a
    /// notice waiting to go.
    pub fn moving(&self) -> bool {
        let working = self
            .screen
            .pages
            .fleet
            .as_ref()
            .is_some_and(|list| list.working > 0);
        let chat = chat::open(&self.screen)
            .and_then(|chat| self.screen.chats.get(&chat))
            .is_some_and(|pane| pane.feed.activity.is_some() || pane.sandbox_wait.is_some());
        working || chat || self.screen.frame.notice.is_some() || self.screen.frame.quitting
    }

    /// A drag held past the feed's edge, which scrolls it while held.
    pub fn edging(&self) -> bool {
        self.selection
            .as_ref()
            .is_some_and(|selection| selection.edge.is_some())
    }

    pub fn theme(&self) -> Theme {
        self.theme
    }

    pub fn frame(&self) -> &TermFrame {
        &self.screen.frame
    }

    /// The person left amux.
    pub fn ended(&self) -> bool {
        self.screen.frame.ended
    }

    /// Takes the core's screen in place of the last, and brings each field
    /// level with the words the core gave it. False when it is the same as
    /// the last.
    pub fn show(&mut self, screen: TermScreen) -> bool {
        if self.screen == screen {
            return false;
        }
        self.screen = screen;
        let given = self.screen.fields();
        self.fields
            .retain(|id, _| given.iter().any(|(shown, _)| shown == id));
        for (id, given) in given {
            match self.fields.get_mut(&id) {
                Some(held) if held.given.rev == given.rev => {}
                Some(held) => {
                    held.editor.give(&given.words);
                    held.given = given;
                    held.looks = false;
                }
                None => {
                    self.fields.insert(id, Held::new(given));
                }
            }
        }
        self.report.level(self.screen.pages.report.as_ref());
        self.chats
            .retain(|chat, _| self.screen.chats.contains_key(chat));
        for chat in self.screen.chats.keys() {
            self.chats.entry(chat.clone()).or_default();
        }
        true
    }

    /// What a field on screen holds.
    pub fn written(&self, id: &FieldId) -> Option<Words> {
        self.editor(id).map(Editor::words)
    }

    /// The field's editor, where it is on screen.
    pub(crate) fn editor(&self, id: &FieldId) -> Option<&Editor> {
        self.fields.get(id).map(|held| &held.editor)
    }

    // --- what the person did -------------------------------------------------

    pub fn input(&mut self, event: Event) -> Vec<Out> {
        let mut out = self.take(event);
        out.extend(self.carets());
        out
    }

    /// Tells the core of each message whose caret is not where it knows it
    /// to be.
    fn carets(&self) -> Vec<Out> {
        let chats = self.screen.chats.iter();
        let moved = chats.filter_map(|(chat, pane)| {
            let away = !self.editor(&FieldId::Message(chat.clone()))?.at_end();
            let act = Act::Composer(chat.clone(), ComposerAct::CaretAway(away));
            (away != pane.composer.caret_away).then(|| TermIntent::Act(act).into())
        });
        moved.collect()
    }

    fn take(&mut self, event: Event) -> Vec<Out> {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key),
            Event::Key(_) => Vec::new(),
            Event::Paste(text) => self.paste(text),
            Event::Mouse(mouse) => self.mouse(mouse),
            Event::Resize(cols, rows) => self.resize(cols, rows),
            Event::FocusGained => vec![Out::Host(HostNews::Active(true))],
            Event::FocusLost => vec![Out::Host(HostNews::Active(false))],
        }
    }

    /// The terminal's size, as it starts and as it changes.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Vec<Out> {
        if self.size == (cols, rows) {
            return Vec::new();
        }
        self.size = (cols, rows);
        vec![TermIntent::Size { cols, rows }.into()]
    }

    fn key(&mut self, event: KeyEvent) -> Vec<Out> {
        let Some(key) = key_of(event) else {
            return Vec::new();
        };
        self.said = None;
        if self.selection.is_some() {
            match self.selected_key(key) {
                Ok(out) => out,
                Err(mut out) => {
                    out.extend(self.unselected_key(event, key));
                    out
                }
            }
        } else {
            self.unselected_key(event, key)
        }
    }

    fn unselected_key(&mut self, event: KeyEvent, key: Key) -> Vec<Out> {
        let frame = self.screen.frame.clone();
        let leads = key.ctrl && key.code == Code::Char(self.leader);
        if frame.leader == Leader::Off && !leads && self.asks_to_stop() {
            return vec![TermIntent::Key(key).into()];
        }
        if key == Key::ctrl('v')
            && frame.leader == Leader::Off
            && let Keys::Field(id @ (FieldId::Message(_) | FieldId::NewAgent(_))) = &frame.keys
        {
            return vec![Out::Clipboard(id.clone())];
        }
        // Ctrl+C clears the field the keys would type into, and only when
        // there is nothing to clear does the core hear it.
        if key == Key::ctrl('c')
            && let Some(id) = &frame.field
            && let Some(held) = self.fields.get_mut(id)
            && held.editor.kill_all()
        {
            return vec![held.typed(id)];
        }
        if frame.leader != Leader::Off || leads {
            return vec![TermIntent::Key(key).into()];
        }
        // A waiting message picked: typing goes back to the message, and
        // every other key is for the one picked.
        if let Keys::Waiting(chat) = &frame.keys {
            let typed = matches!(key.code, Code::Char(_)) && !key.ctrl && !key.alt;
            let id = FieldId::Message(chat.clone());
            if typed && let Some(out) = self.edit(&id, event, key) {
                return out;
            }
            return vec![TermIntent::Key(key).into()];
        }
        // After Ctrl+S, the letter of a setting and Esc are the core's; any
        // other key does its own job.
        let setting = match key.code {
            Code::Char(c) => !key.ctrl && !key.alt && frame.setting_keys.contains(&c),
            Code::Esc => !frame.setting_keys.is_empty(),
            _ => false,
        };
        if setting || frame.keys == Keys::Flyover {
            return vec![TermIntent::Key(key).into()];
        }
        match &frame.keys {
            Keys::Field(id) => {
                if let Some(out) = self.edit(id, event, key) {
                    return out;
                }
                if !key.ctrl && !key.alt {
                    match id {
                        FieldId::FindFiles(of, finder) => {
                            let tool = match finder {
                                app_core::files::Finder::In(app_core::files::Listing::Folder(
                                    path,
                                )) => app_core::Tool::Folder(path.clone()),
                                _ => app_core::Tool::Files,
                            };
                            match key.code {
                                Code::Down => {
                                    self.files.walk(of, &tool, true);
                                    return Vec::new();
                                }
                                Code::Up => {
                                    self.files.walk(of, &tool, false);
                                    return Vec::new();
                                }
                                Code::Enter => {
                                    if let Some(intent) = self.files.activate(of, &tool, true) {
                                        return vec![intent.into()];
                                    }
                                }
                                _ => {}
                            }
                        }
                        FieldId::FileSearch(of, file_id) if key.code == Code::Enter => {
                            self.files.next_file_match(of, *file_id);
                            return Vec::new();
                        }
                        _ => {}
                    }
                }
            }
            Keys::Tool(chat, tool) if !key.ctrl && !key.alt => {
                let of = app_core::files::FilesOf::Agent(chat.clone());
                match tool {
                    app_core::Tool::Files | app_core::Tool::Folder(_) => match key.code {
                        Code::Down | Code::Char('j') => {
                            self.files.walk(&of, tool, true);
                            return Vec::new();
                        }
                        Code::Up | Code::Char('k') => {
                            self.files.walk(&of, tool, false);
                            return Vec::new();
                        }
                        Code::Enter => {
                            if let Some(intent) = self.files.activate(&of, tool, false) {
                                return vec![intent.into()];
                            }
                        }
                        _ => {}
                    },
                    app_core::Tool::File(_) => match key.code {
                        Code::Down | Code::Char('j') => {
                            self.files.scroll(&of, tool, 1);
                            return Vec::new();
                        }
                        Code::Up | Code::Char('k') => {
                            self.files.scroll(&of, tool, -1);
                            return Vec::new();
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            Keys::Page(_) | Keys::Devices | Keys::Setup | Keys::Sheet => {
                if let Some(out) = self.page_key(event, key) {
                    return out;
                }
            }
            Keys::Report => return self.report_key(event, key),
            Keys::Ask(chat) => {
                if let Some(out) = self.ask_key(chat, event, key) {
                    self.pressed(chat, &out);
                    return out;
                }
            }
            Keys::Help => match key.code {
                Code::Up | Code::Char('k') if !key.ctrl => {
                    self.help_scroll = self.help_scroll.saturating_sub(1);
                    return Vec::new();
                }
                Code::Down | Code::Char('j') if !key.ctrl => {
                    self.help_scroll += 1;
                    return Vec::new();
                }
                Code::PageUp => {
                    self.help_scroll = self.help_scroll.saturating_sub(10);
                    return Vec::new();
                }
                Code::PageDown => {
                    self.help_scroll += 10;
                    return Vec::new();
                }
                _ => self.help_scroll = 0,
            },
            _ => {}
        }
        if let Some(out) = self.scroll_key(key) {
            return out;
        }
        vec![TermIntent::Key(key).into()]
    }

    /// Whether the chat's keys answer whether to stop something, which stands
    /// where its message or what its agent asks would be.
    fn asks_to_stop(&self) -> bool {
        let chat = match &self.screen.frame.keys {
            Keys::Field(FieldId::Message(chat))
            | Keys::Ask(chat)
            | Keys::Chat(chat)
            | Keys::Overview(chat)
            | Keys::Waiting(chat) => chat,
            _ => return false,
        };
        let card = self.screen.chats.get(chat).and_then(|at| at.card.as_ref());
        card.is_some_and(|card| card.stopping.is_some())
    }

    /// A key the field with the keys takes: what edits its words, and what
    /// moves its caret while there is somewhere in it to move. Enter, Esc,
    /// Tab and an arrow off its first or last line are the core's.
    fn edit(&mut self, id: &FieldId, event: KeyEvent, key: Key) -> Option<Vec<Out>> {
        if let FieldId::Message(chat) = id
            && key == Key::plain(Code::Backspace)
            && let Some(out) = self.backspace_quote(chat, id)
        {
            return Some(out);
        }
        let commands = match id {
            FieldId::Message(chat) => self
                .screen
                .chats
                .get(chat)
                .is_some_and(|pane| !pane.composer.commands.is_empty()),
            _ => false,
        };
        let held = self.fields.get_mut(id)?;
        let editor = &mut held.editor;
        let takes = match key.code {
            Code::Enter => event.modifiers.contains(KeyModifiers::SHIFT),
            Code::Esc | Code::Tab | Code::BackTab | Code::PageUp | Code::PageDown => false,
            Code::Up => !commands && !editor.on_first_line(),
            Code::Down => !commands && !editor.on_last_line(),
            Code::Char(c) if key.ctrl => "jbfpnewukdy".contains(c),
            Code::Char(_) => !key.alt,
            // Ctrl+Home and Ctrl+End move the chat, not the caret.
            Code::Home | Code::End => !key.ctrl,
            Code::Backspace | Code::Delete | Code::Left | Code::Right => true,
        };
        if !takes {
            return None;
        }
        let changed = editor.key(event);
        Some(match changed {
            true => vec![held.typed(id)],
            false => Vec::new(),
        })
    }

    /// The stop the arrows are on, on the page on screen.
    fn walked(&self) -> Option<doc::Stop> {
        let page = self.page.as_ref()?;
        page.stops.get(page.walk?).cloned()
    }

    fn walked_field(&self) -> Option<FieldId> {
        match self.walked()? {
            doc::Stop::Field(id, _) => Some(id),
            doc::Stop::Press(_) | doc::Stop::Row(_) => None,
        }
    }

    /// A key on a page of things to press: the arrows walk them, Enter
    /// presses the one walked to, and a field walked to takes the rest.
    /// Esc and what the page does not take are the core's.
    fn page_key(&mut self, event: KeyEvent, key: Key) -> Option<Vec<Out>> {
        let walked = self.walked();
        if let Some(doc::Stop::Field(id @ FieldId::SandboxText(_), _)) = &walked {
            // Return is a line of its own there, and the arrows go through it
            // before they leave it.
            let held = self.fields.get_mut(id)?;
            let editor = &mut held.editor;
            let within = match key.code {
                Code::Enter => !key.ctrl && !key.alt,
                Code::Up => !editor.on_first_line(),
                Code::Down => !editor.on_last_line(),
                _ => false,
            };
            held.looks = true;
            if within {
                let changed = match key.code {
                    Code::Enter => {
                        editor.insert_str("\n");
                        true
                    }
                    _ => editor.key(event),
                };
                return Some(match changed {
                    true => vec![held.typed(id)],
                    false => Vec::new(),
                });
            }
        }
        if let Some(doc::Stop::Field(id, enter)) = &walked {
            match key.code {
                Code::Enter if !key.ctrl && !key.alt => {
                    return Some(enter.iter().cloned().map(Out::from).collect());
                }
                // Setting up starts in a field, where Esc still goes on
                // or puts the step off, as does something asked.
                Code::Esc
                    if self.page.as_ref().is_some_and(|page| {
                        matches!(page.of, PageOf::Setup(_) | PageOf::Sheet(_))
                    }) =>
                {
                    return None;
                }
                Code::Esc => {
                    if let Some(page) = &mut self.page {
                        page.walk = None;
                    }
                    return Some(Vec::new());
                }
                Code::Up
                | Code::Down
                | Code::Tab
                | Code::BackTab
                | Code::PageUp
                | Code::PageDown => {}
                Code::Char('c') if key.ctrl => {
                    let held = self.fields.get_mut(id)?;
                    if held.editor.kill_all() {
                        return Some(vec![held.typed(id)]);
                    }
                    return None;
                }
                _ => {
                    let held = self.fields.get_mut(id)?;
                    if key.alt || !held.editor.key(event) {
                        return Some(Vec::new());
                    }
                    return Some(vec![held.typed(id)]);
                }
            }
        }
        let rows = usize::from(self.size.1 / 2).max(1);
        let page = self.page.as_mut()?;
        let way = match key.code {
            Code::Down | Code::Tab => Some(doc::Way::Down),
            Code::Up | Code::BackTab => Some(doc::Way::Up),
            // From nothing walked to they are the core's.
            Code::Left if page.walk.is_some() => Some(doc::Way::Left),
            Code::Right if page.walk.is_some() => Some(doc::Way::Right),
            _ => None,
        };
        if let Some(way) = way {
            page.walk = page.walk.map(|at| page.walks.go(at, way)).or(Some(0));
            page.walk = page.walk.filter(|_| !page.stops.is_empty());
            page.walked = true;
            page.back_to = None;
            return Some(Vec::new());
        }
        match key.code {
            Code::PageUp => page.top = page.top.saturating_sub(rows),
            Code::PageDown => page.top += rows,
            Code::Enter if !key.ctrl && !key.alt => {
                return match walked {
                    Some(doc::Stop::Press(intent)) => Some(vec![intent.into()]),
                    Some(doc::Stop::Row(actions)) => actions
                        .iter()
                        .find(|action| !action.careful)
                        .map(|action| vec![action.intent.clone().into()]),
                    _ => None,
                };
            }
            // A letter the row walked to says in the footer does its action.
            Code::Char(c) if !key.ctrl && !key.alt => {
                if let Some(doc::Stop::Row(actions)) = &walked {
                    let keys = doc::row_keys(actions);
                    if let Some((_, _, intent)) =
                        keys.into_iter().find(|(key, ..)| *key == c.to_string())
                    {
                        return Some(vec![intent.into()]);
                    }
                }
                return None;
            }
            _ => return None,
        }
        Some(Vec::new())
    }

    /// What a request for a key lacks before it can be allowed.
    fn key_missing(&self, chat: &ChatId) -> Option<String> {
        let asks = self.screen.chats.get(chat)?.asks.as_ref()?;
        let mut lines = asks.key.as_ref()?.slots.iter().flat_map(|slot| &slot.lines);
        let words = match asks.main.as_ref()?.press {
            Offer::Disabled(Why::NoKeyChosen) => "Choose which key first.",
            Offer::Disabled(Why::NotFilledIn) => {
                let needed = |line: &&SheetLine| line.line != SecretLine::Description;
                let empty = lines.find(|line| needed(line) && line.given.words.is_blank());
                match empty.map(|line| line.line) {
                    Some(SecretLine::Key) => "Paste the key first.",
                    Some(_) => "Give it a name first.",
                    None => "Give it another name first.",
                }
            }
            _ => return None,
        };
        Some(words.to_owned())
    }

    /// A key on what an agent asks, once it takes keys: the arrows walk its
    /// answers and fields, Enter presses the one walked to, a digit or
    /// letter presses what it names, and a field walked to takes what is
    /// typed. Enter with nothing walked to, Esc and Ctrl keys are the
    /// core's.
    fn ask_key(&mut self, chat: &ChatId, event: KeyEvent, key: Key) -> Option<Vec<Out>> {
        let walked = self.walked();
        let page = self.page.as_ref()?;
        if !matches!(&page.of, PageOf::Ask(at, _) if at == chat) {
            return None;
        }
        if key.code == Code::Esc || (key.ctrl && key.code != Code::Char('c')) {
            return None;
        }
        let types = matches!(walked, Some(doc::Stop::Field(..)))
            && matches!(key.code, Code::Char(_) | Code::Backspace);
        let page = self.page.as_mut()?;
        let up = matches!(
            key.code,
            Code::Up | Code::BackTab | Code::PageUp | Code::Char('k')
        );
        let first = page.walk.is_none_or(|at| at == 0);
        if types {
            page.part.reads = false;
        } else if page.part.unread || up && first && page.part.rows > 0 && page.top > 0 {
            // No answer is given before it is in sight. A line of what was
            // shown stays.
            let by = page.part.rows.saturating_sub(1).max(1);
            page.part.reads = true;
            page.top = match up {
                true => page.top.saturating_sub(by),
                false => page.top + by,
            };
            return Some(Vec::new());
        }
        if let Some(doc::Stop::Field(id, enter)) = &walked {
            match key.code {
                Code::Enter if !event.modifiers.contains(KeyModifiers::SHIFT) => {
                    let sends = enter.clone().map(|intent| vec![intent.into()]);
                    if sends.is_none() {
                        self.said = self.key_missing(chat);
                    }
                    return sends;
                }
                Code::Up | Code::Down | Code::Tab | Code::BackTab => {}
                Code::PageUp | Code::PageDown => return None,
                Code::Char('c') if key.ctrl => {
                    let held = self.fields.get_mut(id)?;
                    if held.editor.kill_all() {
                        return Some(vec![held.typed(id)]);
                    }
                    return None;
                }
                _ => {
                    let held = self.fields.get_mut(id)?;
                    if key.alt || !held.editor.key(event) {
                        return Some(Vec::new());
                    }
                    return Some(vec![held.typed(id)]);
                }
            }
        }
        if key.ctrl {
            return None;
        }
        let page = self.page.as_mut()?;
        let last = page.stops.len().checked_sub(1);
        match key.code {
            Code::Down
            | Code::Tab
            | Code::Char('j')
            | Code::Up
            | Code::BackTab
            | Code::Char('k') => {
                page.walk = match key.code {
                    Code::Down | Code::Tab | Code::Char('j') => {
                        last.map(|last| page.walk.map_or(0, |at| (at + 1).min(last)))
                    }
                    _ => last.map(|_| page.walk.map_or(0, |at| at.saturating_sub(1))),
                };
                // An option walked onto shows its preview.
                let onto = page.walk.and_then(|at| page.stops.get(at));
                let looks = self.chats.get(chat).map(|face| &face.ask.looks);
                let look = onto.zip(looks).and_then(|(stop, looks)| {
                    let doc::Stop::Press(intent) = stop else {
                        return None;
                    };
                    looks
                        .iter()
                        .find(|(pick, _)| pick == intent)
                        .map(|(_, look)| look.clone())
                });
                return Some(look.into_iter().map(Out::from).collect());
            }
            Code::Enter => {
                return match walked {
                    Some(doc::Stop::Press(intent)) => Some(vec![intent.into()]),
                    _ => None,
                };
            }
            Code::Char('f') => {
                let face = self.chats.entry(chat.clone()).or_default();
                face.ask.whole = !face.ask.whole;
                face.ask.patch_top = 0;
            }
            Code::PageUp | Code::PageDown => {
                let face = self.chats.get_mut(chat)?;
                if !face.ask.whole {
                    return None;
                }
                let rows = usize::from(self.size.1 / 2).max(1);
                face.ask.patch_top = match key.code {
                    Code::PageUp => face.ask.patch_top.saturating_sub(rows),
                    _ => face.ask.patch_top + rows,
                };
            }
            Code::Char(c) => {
                let pressed = page.keys.iter().find(|(held, _)| *held == c);
                return Some(
                    pressed
                        .map(|(_, intent)| vec![intent.clone().into()])
                        .unwrap_or_default(),
                );
            }
            _ => {}
        }
        Some(Vec::new())
    }

    /// A key on a report being written: its note takes what is typed, and
    /// Enter sends it. While a mark's note is written, Enter and Esc are
    /// done with it. Esc is otherwise the core's.
    fn report_key(&mut self, event: KeyEvent, key: Key) -> Vec<Out> {
        use app_core::reports::ReportView;
        match &self.screen.pages.report {
            Some(ReportView::Offered { take, no }) => {
                if key == Key::ctrl('c') {
                    return vec![TermIntent::Key(key).into()];
                }
                if key.ctrl || key.alt {
                    return Vec::new();
                }
                let offer = match key.code {
                    Code::Enter | Code::Char('y') | Code::Char('Y') => Some(take),
                    Code::Esc | Code::Char('n') | Code::Char('N') => Some(no),
                    _ => None,
                };
                return offer
                    .and_then(|offer| offer.ready().cloned())
                    .into_iter()
                    .map(Out::from)
                    .collect();
            }
            Some(ReportView::Open(open)) if open.question.is_some() => {
                if key == Key::ctrl('c') {
                    return vec![TermIntent::Key(key).into()];
                }
                if key.ctrl || key.alt {
                    return Vec::new();
                }
                let Some(question) = &open.question else {
                    return Vec::new();
                };
                let offer = match key.code {
                    Code::Enter | Code::Char('y') | Code::Char('Y') => Some(&question.yes),
                    Code::Esc | Code::Char('n') | Code::Char('N') => Some(&question.no),
                    _ => None,
                };
                return offer
                    .and_then(|offer| offer.ready().cloned())
                    .into_iter()
                    .map(Out::from)
                    .collect();
            }
            _ => {}
        }
        if key == Key::ctrl('c') {
            let id = self.report.field();
            if let Some(held) = self.fields.get_mut(&id)
                && held.editor.kill_all()
            {
                return vec![held.typed(&id)];
            }
            return vec![TermIntent::Key(key).into()];
        }
        let marking = self.report.marking.is_some();
        match key.code {
            Code::Esc if marking => {
                self.report.marking = None;
                Vec::new()
            }
            Code::Enter if !event.modifiers.contains(KeyModifiers::SHIFT) => {
                if marking {
                    self.report.marking = None;
                    return Vec::new();
                }
                let open = match &self.screen.pages.report {
                    Some(ReportView::Open(open)) => Some(open),
                    _ => None,
                };
                match open.and_then(|open| open.send.ready()) {
                    Some(act) => vec![act.clone().into()],
                    None => Vec::new(),
                }
            }
            Code::Esc => vec![TermIntent::Key(key).into()],
            _ => {
                let id = self.report.field();
                let Some(held) = self.fields.get_mut(&id) else {
                    return Vec::new();
                };
                let changed = !key.alt && held.editor.key(event);
                match changed {
                    true => vec![held.typed(&id)],
                    false => Vec::new(),
                }
            }
        }
    }

    /// Notes which answer was pressed, for the line shown while it goes.
    fn pressed(&mut self, chat: &ChatId, out: &[Out]) {
        let Some(face) = self.chats.get_mut(chat) else {
            return;
        };
        for out in out {
            if let Out::Do(TermIntent::Act(act)) = out {
                face.ask.pressed(act);
                if let Act::Feed(_, FeedAct::Turn(turn)) = act {
                    face.turn_clicked(*turn);
                }
            }
        }
    }

    /// Paging a chat's rows is the face's: where a list is scrolled is not
    /// the core's to keep.
    fn scroll_key(&mut self, key: Key) -> Option<Vec<Out>> {
        let chat = chat::open(&self.screen)?;
        let lines = isize::try_from(self.size.1 / 2).unwrap_or(1).max(1);
        if let Keys::Tool(..) = self.screen.frame.keys
            && matches!(key.code, Code::PageUp | Code::PageDown)
        {
            let delta = if key.code == Code::PageUp {
                -lines
            } else {
                lines
            };
            self.scroll_tool(delta);
            return Some(Vec::new());
        }
        let delta = match key.code {
            Code::PageUp if !key.ctrl => -lines,
            Code::PageDown if !key.ctrl => lines,
            Code::End if key.ctrl => {
                let pane = self.screen.chats.get(&chat)?;
                let face = self.chats.get_mut(&chat)?;
                return Some(face.follow_newest(&chat, pane));
            }
            Code::Home if key.ctrl => {
                self.chats.get_mut(&chat)?.back_to_oldest();
                return Some(Vec::new());
            }
            _ => return None,
        };
        let face = self.chats.get_mut(&chat)?;
        Some(face.scroll(&chat, delta))
    }

    /// Whether an ask with a field stands in the place of the message, which
    /// has the keys for a moment yet and shows no caret. A key meant for the
    /// ask would be read by the agent from there.
    fn pastes_unseen(&self, chat: &ChatId) -> bool {
        let Some(page) = &self.page else {
            return false;
        };
        let is_field = |stop: &doc::Stop| matches!(stop, doc::Stop::Field(..));
        let pane = self.screen.chats.get(chat);
        matches!(&page.of, PageOf::Ask(at, _) if at == chat)
            && page.stops.iter().any(is_field)
            && !pane.is_some_and(|pane| pane.composer.has_message())
    }

    fn paste(&mut self, text: String) -> Vec<Out> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let frame = &self.screen.frame;
        let field = match &frame.keys {
            Keys::Field(id) if frame.leader == Leader::Off => Some(id.clone()),
            Keys::Page(_) | Keys::Devices | Keys::Setup | Keys::Sheet | Keys::Ask(_) => {
                self.walked_field()
            }
            Keys::Report
                if matches!(
                    &self.screen.pages.report,
                    Some(app_core::reports::ReportView::Open(open)) if open.question.is_none()
                ) =>
            {
                Some(self.report.field())
            }
            _ => None,
        };
        if let Some(FieldId::Message(chat)) = &field
            && self.pastes_unseen(chat)
        {
            let words = "Not pasted, because this only just came up. Paste it again.";
            self.said = Some(words.to_owned());
            return vec![TermIntent::Paste(text).into()];
        }
        let Some(id) = field else {
            return vec![TermIntent::Paste(text).into()];
        };
        let Some(held) = self.fields.get_mut(&id) else {
            return Vec::new();
        };
        if ui_format::pastes_as_attachment(&text)
            && let Some(act) = attach_text(&id, text.clone(), held.editor.caret())
        {
            return vec![act.into()];
        }
        held.editor.paste(&text);
        let typed = held.typed(&id);
        if let Some(page) = self.page.as_mut() {
            page.part.reads = false;
        }
        vec![typed]
    }

    fn mouse(&mut self, mouse: MouseEvent) -> Vec<Out> {
        let at = (mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let down = matches!(mouse.kind, MouseEventKind::ScrollDown);
                self.wheel(at, down)
            }
            MouseEventKind::Down(MouseButton::Left)
                if self.screen.frame.keys == Keys::Report && self.spot(at).is_none() =>
            {
                self.report.press(Position::new(at.0, at.1));
                Vec::new()
            }
            MouseEventKind::Drag(MouseButton::Left) if self.report.drag.is_some() => {
                self.report.drag(Position::new(at.0, at.1));
                Vec::new()
            }
            MouseEventKind::Up(MouseButton::Left) if self.report.drag.is_some() => self
                .report
                .let_go(Position::new(at.0, at.1))
                .into_iter()
                .map(Out::from)
                .collect(),
            MouseEventKind::Down(MouseButton::Left) => {
                self.press = Some(at);
                self.let_go_of_selection()
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                self.drag(at);
                Vec::new()
            }
            MouseEventKind::Up(MouseButton::Left)
                if self
                    .selection
                    .as_ref()
                    .is_some_and(|selection| !selection.let_go) =>
            {
                self.press = None;
                self.release()
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let pressed = self.press.take();
                let Some(click) = self.spot(at).cloned() else {
                    return Vec::new();
                };
                if pressed.is_some_and(|from| self.spot(from) != Some(&click)) {
                    return Vec::new();
                }
                if let Click::Caret {
                    chat,
                    row,
                    left,
                    width,
                } = click
                {
                    return self.caret(&chat, row, at.0.saturating_sub(left), width);
                }
                self.click(click)
            }
            MouseEventKind::Moved => {
                let waiting = match self.spot(at) {
                    Some(Click::Waiting(chat, at)) => Some((chat.clone(), *at)),
                    _ => None,
                };
                for (chat, face) in &mut self.chats {
                    face.waiting_hover = waiting
                        .as_ref()
                        .filter(|(on, _)| on == chat)
                        .map(|(_, at)| *at);
                }
                match self.spot(at) {
                    Some(Click::Row(agent)) => {
                        let agent = agent.clone();
                        self.home.hover(&self.screen, agent)
                    }
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }

    /// A drag from where the button went down: in the feed or the tool
    /// beside it, it selects what it passes over.
    fn drag(&mut self, at: (u16, u16)) {
        if self.selection.is_none() {
            let Some(from) = self.press else {
                return;
            };
            self.selection = self.select_from(from);
        }
        let Some(selection) = &mut self.selection else {
            return;
        };
        match &mut selection.on {
            select::On::Tool(on, _) => on.drag_to(at.0, at.1),
            select::On::Feed(chat, on) => {
                let Some(face) = self.chats.get(chat) else {
                    return;
                };
                let rect = face.drawn.rect;
                let edge = match at.1 {
                    y if y < rect.y => Some(-1),
                    y if y >= rect.bottom() => Some(1),
                    _ => None,
                };
                selection.edge = match (edge, selection.edge) {
                    (Some(way), Some((was, since))) if way == was => Some((was, since)),
                    (Some(way), _) => Some((way, i64::MIN)),
                    (None, _) => None,
                };
                if let Some(point) = face.drawn.point(at) {
                    on.head = point;
                }
            }
        }
    }

    fn select_from(&mut self, from: (u16, u16)) -> Option<select::Selection> {
        let inside = |rect: Rect| rect.contains(Position::new(from.0, from.1));
        if let Some((rect, ..)) = &self.tool_at
            && inside(*rect)
            && let Some(cells) = &self.tool_cells
        {
            let on = crate::chat::selection::ScreenSelection::new(cells.rect, from);
            return Some(select::Selection::new(select::On::Tool(on, cells.clone())));
        }
        let chat = chat::open(&self.screen)?;
        let face = self.chats.get_mut(&chat)?;
        if !inside(face.drawn.rect) {
            return None;
        }
        let anchor = face.drawn.point(from)?;
        // The feed holds still under the drag: a reader following the
        // newest row stops following while words are picked.
        face.hold();
        let on = crate::chat::selection::FeedSelection {
            anchor,
            head: anchor,
        };
        Some(select::Selection::new(select::On::Feed(chat, on)))
    }

    /// The button is up over a selection: words in the tool are read from
    /// its cells at once, the feed's at its next layout.
    fn release(&mut self) -> Vec<Out> {
        let Some(selection) = &mut self.selection else {
            return Vec::new();
        };
        selection.let_go = true;
        selection.edge = None;
        match &selection.on {
            select::On::Tool(on, cells) => {
                vec![TermIntent::Selected(Some(on.text(cells))).into()]
            }
            select::On::Feed(..) => {
                selection.unread = true;
                Vec::new()
            }
        }
    }

    /// A selection lasts while what it is on is on screen, and once let go,
    /// while the core holds its words.
    fn keep_selection(&mut self) -> Vec<Out> {
        let Some(selection) = &mut self.selection else {
            return Vec::new();
        };
        let shown = match &selection.on {
            select::On::Feed(chat, _) => chat::open(&self.screen).as_ref() == Some(chat),
            select::On::Tool(_, cells) => self
                .tool_at
                .as_ref()
                .is_some_and(|(rect, ..)| *rect == cells.rect),
        };
        if !shown {
            return self.let_go_of_selection();
        }
        if selection.let_go && !selection.unread {
            match self.screen.frame.selected.is_some() {
                true => selection.held = true,
                false if selection.held => self.selection = None,
                false => {}
            }
        }
        Vec::new()
    }

    /// The screen lets go of its selection, and the core with it.
    fn let_go_of_selection(&mut self) -> Vec<Out> {
        match self.selection.take() {
            Some(selection) if selection.let_go => vec![TermIntent::Selected(None).into()],
            _ => Vec::new(),
        }
    }

    /// A key with words selected: `r` and `c` do what the core offers for
    /// them and Esc only lets the words go, all three done with the key;
    /// any other key lets them go, then does its job.
    fn selected_key(&mut self, key: Key) -> Result<Vec<Out>, Vec<Out>> {
        let offers = self.screen.frame.selected.clone();
        let mut out = self.let_go_of_selection();
        let bare = !key.ctrl && !key.alt;
        let offer = match (key.code, &offers) {
            (Code::Esc, _) if bare => return Ok(out),
            (Code::Char('r'), Some(offers)) if bare => offers.quote.ready(),
            (Code::Char('c'), Some(offers)) if bare => offers.copy.ready(),
            _ => None,
        };
        match offer {
            Some(intent) => {
                out.insert(0, intent.clone().into());
                Ok(out)
            }
            None => Err(out),
        }
    }

    /// Backspace under a folded quote takes the whole quote.
    fn backspace_quote(&mut self, chat: &ChatId, id: &FieldId) -> Option<Vec<Out>> {
        let chips = &self.screen.chats.get(chat)?.composer.chips;
        let width = self.chats.get(chat)?.message_width;
        let held = self.fields.get_mut(id)?;
        let (from, to) = compose::folded_quote_above(&held.editor, chips, width)?;
        held.editor.remove_chars(from, to);
        Some(vec![held.typed(id)])
    }

    /// The caret to where a click landed in the message, which then has
    /// the keys.
    fn caret(&mut self, chat: &ChatId, row: usize, col: u16, width: usize) -> Vec<Out> {
        let id = FieldId::Message(chat.clone());
        let chips = self
            .screen
            .chats
            .get(chat)
            .map(|pane| pane.composer.chips.clone())
            .unwrap_or_default();
        if let Some(held) = self.fields.get_mut(&id) {
            let at = compose::cursor_at(&held.editor, &chips, width, row, usize::from(col));
            held.editor.set_cursor_chars(at);
        }
        match self.screen.frame.field.as_ref() == Some(&id) {
            true => Vec::new(),
            false => vec![TermIntent::Go(Go::Composer).into()],
        }
    }

    fn spot(&self, (x, y): (u16, u16)) -> Option<&Click> {
        let inside = |area: &Rect| {
            x >= area.x && x < area.x + area.width && y >= area.y && y < area.y + area.height
        };
        let spot = self.spots.iter().find(|spot| inside(&spot.area));
        spot.map(|spot| &spot.click)
    }

    fn click(&mut self, click: Click) -> Vec<Out> {
        match click {
            Click::Do(intent) => {
                let out = vec![intent.into()];
                if let Some(chat) = chat::open(&self.screen) {
                    self.pressed(&chat, &out);
                }
                out
            }
            // Where it lands is the caret's: taken on the release. A
            // waiting message shows its buttons under the pointer; only
            // they are pressed.
            Click::Caret { .. } | Click::Waiting(..) => Vec::new(),
            Click::Whole(chat) => {
                let face = self.chats.entry(chat).or_default();
                face.ask.whole = !face.ask.whole;
                face.ask.patch_top = 0;
                Vec::new()
            }
            Click::Discard(chat) => {
                let ask = Act::Review(chat, app_core::review::ReviewAct::AskDiscard);
                vec![
                    TermIntent::Go(Go::Tool(app_core::Tool::Review)).into(),
                    TermIntent::Act(ask).into(),
                ]
            }
            Click::Key(key) => vec![TermIntent::Key(key).into()],
            Click::Row(agent) => self.home.open(&self.screen, agent),
            Click::Field(id) => {
                if let Some(page) = &mut self.page {
                    let at = page.stops.iter().position(
                        |stop| matches!(stop, doc::Stop::Field(field, _) if *field == id),
                    );
                    page.walk = at.or(page.walk);
                    page.walked = true;
                }
                Vec::new()
            }
        }
    }

    fn wheel(&mut self, (x, y): (u16, u16), down: bool) -> Vec<Out> {
        let lines = crate::wheel::lines(match down {
            true => crate::wheel::Direction::Down,
            false => crate::wheel::Direction::Up,
        }) as isize;
        let delta = if down { lines } else { -lines };
        if let Some((area, ..)) = &self.tool_at
            && x >= area.x
            && x < area.x + area.width
            && y >= area.y
            && y < area.y + area.height
        {
            self.scroll_tool(delta);
            return Vec::new();
        }
        if let Some(chat) = chat::open(&self.screen)
            && let Some(face) = self.chats.get_mut(&chat)
        {
            return face.scroll(&chat, delta);
        }
        if let Some(page) = &mut self.page {
            page.top = page.top.saturating_add_signed(delta);
            return Vec::new();
        }
        if matches!(self.screen.frame.at, app_term::At::Home) {
            self.home.scroll(delta);
        }
        Vec::new()
    }

    fn scroll_tool(&mut self, delta: isize) {
        let Some((_, chat, tool)) = self.tool_at.clone() else {
            return;
        };
        match tool {
            app_core::Tool::Review => {
                if let Some(face) = self.chats.get_mut(&chat) {
                    face.review.scroll(delta);
                }
            }
            tool => {
                let of = app_core::files::FilesOf::Agent(chat);
                self.files.scroll(&of, &tool, delta);
            }
        }
    }

    // --- drawing --------------------------------------------------------------

    /// Draws the screen, and says what drawing found the core must hear:
    /// where the reader of a chat is, and that they came near its oldest
    /// row.
    pub fn draw(&mut self, paint: &mut Paint<'_>, now_ms: i64) -> Vec<Out> {
        let area = paint.area();
        let mut out = Vec::new();
        if (area.width, area.height) != self.size {
            out.extend(self.resize(area.width, area.height));
        }
        self.spots.clear();
        self.tool_at = None;
        let theme = self.theme;
        let footer = self.footer(usize::from(area.width));
        if self.screen.frame.help.is_some() {
            self.draw_help(paint, area);
            return out;
        }
        if let Some(view) = &self.screen.pages.report
            && (self.report.frozen.is_some() || self.screen.frame.freeze == self.frozen_at)
        {
            let walked = match view {
                app_core::reports::ReportView::Open(open) if open.question.is_none() => {
                    Some(self.report.field())
                }
                _ => None,
            };
            let fields = Fields {
                held: &self.fields,
                walked,
                idle: false,
            };
            let drawn = report::draw(&self.report, view, &fields, paint, area, theme);
            self.spots.extend(drawn);
            return out;
        }
        let setting_up = self.screen.frame.keys == Keys::Setup;
        let asked = self.screen.pages.sandboxes_around.sheet.as_ref();
        let secret = self.screen.pages.secrets.as_ref();
        let secret = secret.and_then(|page| page.sheet.as_ref());
        let page = match &self.screen.frame.at {
            _ if !setting_up && let Some(sheet) = secret => {
                Some(PageOf::Secret(sheet.title.clone()))
            }
            _ if !setting_up && let Some(sheet) = asked => Some(PageOf::Sheet(sheet.title.clone())),
            app_term::At::Home if setting_up => {
                let step = self
                    .screen
                    .pages
                    .setup
                    .as_ref()
                    .and_then(|setup| setup.step.as_ref());
                Some(PageOf::Setup(step.map(|step| step.step)))
            }
            app_term::At::Page(page) => {
                let sandboxes = self.screen.pages.sandboxes.as_ref();
                let inside = sandboxes.filter(|_| *page == app_core::Page::Sandboxes);
                let inside = inside.and_then(|page| {
                    let repository = page.repository_page.as_ref().map(|at| &at.name);
                    repository.or(page.personal_page.as_ref().map(|at| &at.title))
                });
                Some(match inside {
                    Some(title) => PageOf::OfSandboxes(title.clone()),
                    None => PageOf::Page(*page),
                })
            }
            app_term::At::Home if self.screen.pages.devices.is_some() => Some(PageOf::Devices),
            _ => None,
        };
        if let Some(of) = page {
            let drawn = self.draw_page(of, paint, area, footer, now_ms);
            self.spots.extend(drawn);
            return out;
        }
        if !matches!(self.screen.frame.at, app_term::At::Chat(_)) {
            self.leave_page();
        }
        match self.screen.frame.at.clone() {
            app_term::At::Home | app_term::At::Page(_) => {
                let drawn = home::draw(self, paint, area, footer, now_ms);
                self.spots.extend(drawn);
            }
            app_term::At::NewAgent => {
                let drawn = pages::new_agent(self, paint, area, footer);
                self.spots.extend(drawn);
            }
            app_term::At::Chat(at) => {
                let (spots, said) = chat::draw(self, &at, paint, area, footer, now_ms);
                self.spots.extend(spots);
                out.extend(said);
            }
        }
        if self.screen.frame.leader == Leader::Panel {
            pages::leader_panel(self, paint, area);
        }
        out.extend(self.keep_selection());
        if self.screen.frame.freeze != self.frozen_at {
            self.frozen_at = self.screen.frame.freeze;
            let frozen = paint.buffer_mut().clone();
            self.report.frozen = Some(frozen.clone());
            self.report.beginning = true;
            out.push(Out::Freeze(frozen));
        }
        out
    }

    /// Notes where the person was on the page they leave, if it is one they
    /// go back to.
    fn leave_page(&mut self) -> Option<PageAt> {
        let page = self.page.take()?;
        if matches!(
            page.of,
            PageOf::Page(_) | PageOf::OfSandboxes(_) | PageOf::Devices
        ) {
            self.left.retain(|(of, _)| *of != page.of);
            let was = page.walk.and_then(|at| page.stops.get(at)).cloned();
            let was = was.or(page.back_to.clone());
            self.left.extend(was.map(|was| (page.of.clone(), was)));
        }
        Some(page)
    }

    /// A page that is a list of things to read and press, scrolled to keep
    /// the one walked to in sight, with its keys along the bottom.
    fn draw_page(
        &mut self,
        of: PageOf,
        paint: &mut Paint<'_>,
        area: Rect,
        footer: Option<Line<'static>>,
        now_ms: i64,
    ) -> Vec<Spot> {
        let theme = self.theme;
        let width = usize::from(area.width);
        let fresh = self.page.as_ref().map(|page| &page.of) != Some(&of);
        if fresh {
            let left = self.leave_page();
            if !matches!(of, PageOf::Sheet(_)) {
                self.page = self.under.take().filter(|under| under.of == of);
            } else if !left
                .as_ref()
                .is_some_and(|left| matches!(left.of, PageOf::Sheet(_)))
            {
                self.under = left;
            }
            let left = self.left.iter().find(|(left, _)| *left == of);
            let back_to = left.map(|(_, stop)| stop.clone());
            self.page.get_or_insert_with(|| PageAt {
                of: of.clone(),
                back_to,
                stops: Vec::new(),
                walks: doc::Walks::default(),
                walk: None,
                walked: false,
                top: 0,
                part: Part::default(),
                keys: Vec::new(),
            });
        }
        let typed = self.walked_field();
        let fields = Fields {
            held: &self.fields,
            walked: typed.clone(),
            idle: false,
        };
        let mut doc = doc::Doc::new(width, theme);
        let pages = &self.screen.pages;
        let mut setup_ask = false;
        match &of {
            PageOf::Devices => {
                if let Some(view) = &pages.devices {
                    devices::draw(&mut doc, view, &pages.devices_around, &fields, now_ms);
                }
            }
            PageOf::Page(app_core::Page::Settings) => {
                if let Some(page) = &pages.settings {
                    let copy = self.screen.frame.copy_on_select;
                    let sandboxes = self.screen.frame.sandboxes;
                    let account = pages.account.as_ref();
                    let secrets = pages.secrets_offered;
                    settings::draw(&mut doc, page, account, &fields, copy, [sandboxes, secrets]);
                }
            }
            PageOf::Page(app_core::Page::Usage) => {
                if let Some(page) = &pages.usage {
                    usage::draw(&mut doc, page, now_ms);
                }
            }
            PageOf::Page(app_core::Page::Accounts) => {
                if let Some(view) = &pages.accounts {
                    accounts::draw(&mut doc, view, &fields);
                }
            }
            PageOf::Page(app_core::Page::Sandboxes) | PageOf::OfSandboxes(_) => {
                if let Some(page) = &pages.sandboxes {
                    sandboxes::page(&mut doc, page);
                }
            }
            PageOf::Page(app_core::Page::Secrets) => {
                if let Some(page) = &pages.secrets {
                    secrets::page(&mut doc, page);
                }
            }
            PageOf::Page(page) => pages::placeholder(&mut doc, *page),
            PageOf::Secret(_) => {
                if let Some(page) = &pages.secrets
                    && let Some(sheet) = &page.sheet
                {
                    secrets::sheet(&mut doc, page, sheet, &fields);
                }
            }
            PageOf::Sheet(_) => {
                let profile = pages.agents.as_ref().map(|agents| &agents.profile);
                if let Some((profile, sheet)) = profile.zip(pages.sandboxes_around.sheet.as_ref()) {
                    sandboxes::sheet(&mut doc, profile, sheet, &fields);
                }
            }
            PageOf::Setup(_) => {
                let setup = pages.setup.as_ref();
                if let Some((setup, step)) =
                    setup.and_then(|setup| Some((setup, setup.step.as_ref()?)))
                {
                    setup_ask = setup::asking(step);
                    // The rows the page has, under nothing but the keys.
                    let rows = usize::from(area.height).saturating_sub(2);
                    setup::draw(
                        &mut doc,
                        &setup.profile,
                        step,
                        pages.account.as_ref(),
                        &fields,
                        rows,
                    );
                }
            }
            PageOf::Ask(..) => {}
        }
        let sheet = pages.sandboxes_around.sheet.as_ref();
        let secret = pages.secrets.as_ref().and_then(|page| page.sheet.as_ref());
        let asked_for = (secret.map(|sheet| &sheet.does))
            .or_else(|| sheet.and_then(|sheet| sheet.buttons.first()));
        let asked_for = match sheet.is_some_and(|sheet| sheet.adds.is_some()) {
            true => "add".to_owned(),
            false => asked_for.map(|one| one.label.clone()).unwrap_or_default(),
        };
        let page = self.page.as_mut().expect("made above");
        let stops = doc.stops();
        let was = page.walk.and_then(|at| page.stops.get(at));
        // What was walked to stays walked to when something comes in
        // above it, as an ask to pair does.
        if let Some(was) = was {
            page.walk = stops.iter().position(|stop| stop.is(was));
        }
        if page.walk.is_none()
            && let Some(back_to) = &page.back_to
        {
            page.walk = stops.iter().position(|stop| stop.is(back_to));
            page.back_to.take_if(|_| page.walk.is_some());
        }
        let setup = matches!(of, PageOf::Setup(_));
        let asked_over = matches!(of, PageOf::Sheet(_) | PageOf::Secret(_));
        if setup && fresh {
            // Setting up starts in its first field, the device's name, as
            // a form does, or on an ask already waiting for an answer.
            if matches!(stops.first(), Some(doc::Stop::Field(..))) || setup_ask {
                page.walk = (!stops.is_empty()).then_some(0);
            }
        } else if setup && setup_ask && page.walk.is_none() {
            // A step that grows an ask to answer (pairing, sign-in offer,
            // or a problem) is walked to it, so Enter answers it rather than
            // going on. Lists that fill in asynchronously (such as
            // repositories and recent chats) stay unwalked so Enter still
            // continues.
            page.walk = stops.iter().position(|stop| !page.stops.contains(stop));
        } else if page.walk.is_none() || asked_over && !page.walked {
            page.walk = doc.asking;
        }
        page.stops = stops;
        page.walks = doc.walks();
        page.walk = page
            .walk
            .filter(|_| !page.stops.is_empty())
            .map(|at| at.min(page.stops.len() - 1));
        // A field just walked to is drawn again, with its caret.
        let field = self.walked_field();
        if field.is_some() && field != typed {
            return self.draw_page(of, paint, area, footer, now_ms);
        }
        let page = self.page.as_mut().expect("made above");
        doc.mark(page.walk);
        let height = usize::from(area.height).saturating_sub(1);
        let furthest = doc.lines.len().saturating_sub(height);
        if let Some(line) = page.walk.and_then(|at| doc.stop_line(at)) {
            page.top = page.top.min(line).max((line + 2).saturating_sub(height));
        }
        page.top = page.top.min(furthest);
        let body = Rect::new(area.x, area.y, area.width, height as u16);
        let mut spots = doc.paint(paint, body, page.top);
        let mut keys = doc::Doc::new(width, theme);
        match footer {
            Some(footer) => keys.lines.push(footer),
            None => {
                let setup = matches!(page.of, PageOf::Setup(_));
                let walked = page.walk.and_then(|at| page.stops.get(at));
                // A row walked to says what can be done with it, Enter first.
                let row: Vec<(String, String, Key)> = match walked {
                    Some(doc::Stop::Row(actions)) => doc::row_keys(actions)
                        .into_iter()
                        .map(|(key, words, _)| {
                            let press = match key.as_str() {
                                "enter" => Key::plain(Code::Enter),
                                letter => Key::char(letter.chars().next().unwrap_or(' ')),
                            };
                            (key, words, press)
                        })
                        .collect(),
                    // Asked for one thing, Enter in its field does what is
                    // drawn first.
                    Some(doc::Stop::Field(_, Some(_))) if matches!(page.of, PageOf::Sheet(_)) => {
                        vec![(
                            "enter".to_owned(),
                            asked_for.clone(),
                            Key::plain(Code::Enter),
                        )]
                    }
                    Some(doc::Stop::Field(..)) => Vec::new(),
                    Some(_) => vec![(
                        "enter".to_owned(),
                        "press".to_owned(),
                        Key::plain(Code::Enter),
                    )],
                    None if setup => vec![(
                        "enter".to_owned(),
                        "continue".to_owned(),
                        Key::plain(Code::Enter),
                    )],
                    None => Vec::new(),
                };
                let mut pairs: Vec<(&str, &str, Key)> = row
                    .iter()
                    .map(|(key, words, press)| (key.as_str(), words.as_str(), *press))
                    .collect();
                pairs.push(("↑↓", "move", Key::plain(Code::Down)));
                let esc = match &page.of {
                    PageOf::Setup(_) => "later",
                    PageOf::Sheet(_) => "close",
                    _ => "back",
                };
                pairs.push(("esc", esc, Key::plain(Code::Esc)));
                keys.line();
                let shown: Vec<(&str, &str)> =
                    pairs.iter().map(|(key, word, _)| (*key, *word)).collect();
                let line = keys.lines.last_mut().expect("a line was just made");
                let drawn = crate::text::push_hints(line, &shown, width.saturating_sub(4), theme);
                // Walking is the face's own, so it is no click; the rest are.
                for (at, (from, to)) in drawn {
                    if pairs[at].0 != "↑↓" {
                        keys.spot(from, to, Click::Key(pairs[at].2));
                    }
                }
            }
        }
        let bottom = Rect::new(area.x, area.y + height as u16, area.width, 1);
        spots.extend(keys.paint(paint, bottom, 0));
        spots
    }

    /// The footer's words, where something has to be said over the keys.
    fn footer(&self, width: usize) -> Option<Line<'static>> {
        let theme = self.theme;
        let frame = &self.screen.frame;
        let mut line = Line::from(Span::raw("  "));
        if frame.quitting {
            push(
                &mut line,
                "press ctrl+c again to quit",
                theme.warning(),
                width,
            );
            return Some(line);
        }
        if let Some(said) = &self.said {
            push(&mut line, said, theme.warning(), width);
            return Some(line);
        }
        if frame.leader != Leader::Off && !matches!(frame.at, app_term::At::Chat(_)) {
            push(&mut line, "leader: nothing here", theme.muted(), width);
            return Some(line);
        }
        let (words, style) = match frame.notice.as_ref()? {
            app_term::Notice::AlreadySettled => ("Already settled".to_owned(), theme.muted()),
            app_term::Notice::Done(words) => (words.clone(), theme.muted()),
            app_term::Notice::Gone { why, name, device } => {
                let why = match why {
                    app_core::Gone::Deleted => format!("{name} was deleted"),
                    app_core::Gone::Unlinked => {
                        let device = if device.is_empty() {
                            "its device"
                        } else {
                            device
                        };
                        format!("{device} is no longer linked to this device")
                    }
                };
                (format!("the chat closed: {why}"), theme.warning())
            }
            app_term::Notice::ReviewedFromParent => (
                "A subagent’s changes are reviewed from the agent that started it".to_owned(),
                theme.muted(),
            ),
        };
        push(&mut line, words, style, width);
        Some(line)
    }

    fn draw_help(&mut self, paint: &mut Paint<'_>, area: Rect) {
        let secrets = self.screen.pages.secrets_offered;
        let pages = [self.screen.frame.sandboxes, secrets];
        let lines = help::lines(self.leader, pages, usize::from(area.width), self.theme);
        self.help_scroll = self
            .help_scroll
            .min(lines.len().saturating_sub(usize::from(area.height)));
        let shown: Vec<Line<'static>> = lines.into_iter().skip(self.help_scroll).collect();
        paint.render_widget(Paragraph::new(shown), area);
    }

    pub fn leader(&self) -> char {
        self.leader
    }

    /// Something to say to the core on its own, as a click on what offers
    /// it does.
    pub(crate) fn go(go: Go) -> Click {
        Click::Do(TermIntent::Go(go))
    }
}

/// The key the core is told of, from the terminal's.
pub(crate) fn key_of(event: KeyEvent) -> Option<Key> {
    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let alt = event.modifiers.contains(KeyModifiers::ALT);
    let code = match event.code {
        KeyCode::Char(c) => Code::Char(c),
        KeyCode::Enter => Code::Enter,
        KeyCode::Esc => Code::Esc,
        KeyCode::Tab => Code::Tab,
        KeyCode::BackTab => Code::BackTab,
        KeyCode::Backspace => Code::Backspace,
        KeyCode::Delete => Code::Delete,
        KeyCode::Up => Code::Up,
        KeyCode::Down => Code::Down,
        KeyCode::Left => Code::Left,
        KeyCode::Right => Code::Right,
        KeyCode::Home => Code::Home,
        KeyCode::End => Code::End,
        KeyCode::PageUp => Code::PageUp,
        KeyCode::PageDown => Code::PageDown,
        _ => return None,
    };
    Some(Key { code, ctrl, alt })
}

/// A paste too long to be words goes into a message as a file of its own.
fn attach_text(id: &FieldId, text: String, at: u32) -> Option<Act> {
    use app_core::message::MessageAct;
    use app_core::new_agent::NewAgentAct;
    let write = MessageAct::AttachText {
        text,
        at: Some(at),
        over: 0,
    };
    match id {
        FieldId::Message(chat) => Some(Act::Composer(chat.clone(), ComposerAct::Write(write))),
        FieldId::NewAgent(profile) => {
            Some(Act::NewAgent(profile.clone(), NewAgentAct::Write(write)))
        }
        _ => None,
    }
}
