//! Home: a top line, the list of agents, and one line of hints. No frame
//! and no composer; a new agent starts as an empty chat whose composer
//! names what it will be.
//!
//! The list is the shared fleet view's sections: the families that need
//! you, those live, and those exited, each placed by its loudest member
//! and ordered by when it last changed state. Order moves only when an
//! agent's state changes — a send, a turn starting or ending, an ask — never
//! while it streams, so nothing moves under the cursor or the mouse. Hover and
//! selection are one highlight: moving the mouse over a row selects it,
//! and keys take over until the mouse moves again.

use std::collections::{HashMap, HashSet};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use sha2::{Digest, Sha256};
pub use ui_runtime::HeldFile;
use ui_state::{AgentKey, Connection, DeleteWarning, FleetState};
use ui_view::{
    ExitCause, FleetRow, FleetSection, FleetView, Offline, Reach, RowState, SecondLine,
    SectionKind, SessionLine,
};
use wire::{Attachment, Said, Wants, attachment};

use crate::add_machine::{AddAct, AddWindow, SshMachines};
use crate::chat::composer::editor_lines;
use crate::clipboard::{Clip, ClipboardContent};
use crate::devices::{Devices, DevicesAct};
use crate::editor::Editor;
use crate::pair::{PairAct, PairNews, PairWindow, Pressed};
use crate::setup::{FolderPick, FolderPicker, Item as Setting, Pick, Picker, Setup};
use crate::text::{self, pad_to, push};
use crate::theme::Theme;
use crate::usage_screen::{self, USAGE_KEY};

/// What a fleet key asks the event loop to do.
#[derive(Clone, Debug, PartialEq)]
pub enum FleetEffect {
    Open(AgentKey),
    /// Create an agent with its first prompt, and open its chat or stay.
    Start {
        setup: Box<Setup>,
        text: String,
        attachments: Vec<Attachment>,
        /// The files among `attachments`, to store once the agent exists.
        files: Vec<HeldFile>,
        open: bool,
    },
    /// Ctrl+V in the new agent's draft: read the clipboard into it.
    PasteClipboard,
    Rename {
        agent: AgentKey,
        name: String,
    },
    /// Files it as done with, stopping it when live.
    Close(AgentKey),
    /// Takes back a close held while the agent's host was out of reach.
    CancelClose(AgentKey),
    /// Keeps it at the top of home.
    Pin(AgentKey),
    /// Takes its pin away.
    Unpin(AgentKey),
    /// Deletes it; `true` when the person confirmed losing the uncommitted
    /// changes of the workspace that goes with it.
    Delete(AgentKey, bool),
    /// Asks the agent's host what deleting it takes with it, for a
    /// delete's confirmation ([`Home::delete_previewed`]).
    PreviewDelete(AgentKey),
    /// Takes a folder off the recent ones a host offers, or out of its
    /// repositories where it is `pinned` there.
    RemoveFolder {
        host: Vec<u8>,
        folder: String,
        pinned: bool,
    },
    /// Keeps a device out of what the list offers, or offers it again.
    Ignore {
        host: Vec<u8>,
        ignored: bool,
    },
    /// Unpair the device, and have the others do it too when they are named
    /// in `will`.
    Unpair {
        host: Vec<u8>,
        will: Option<String>,
    },
    Pair(PairAct),
    AddOverSsh(AddAct),
    /// The person looked at the device list.
    DevicesSeen,
    /// Leave amux.
    Quit,
    /// Show the key help.
    Help,
    /// Freeze the screen and report a problem with it.
    Report,
    /// The settings screen.
    Settings,
    /// The Usage screen.
    Usage,
    /// Back into onboarding, at the steps still to finish.
    FinishSetup,
    /// No more "Finish setting up": the person dismissed it.
    DismissSetup,
    /// A home card dismissed, for good.
    DismissCard(ui_view::HomeCard),
    /// The trial card's own action: the account's offer page.
    OpenTrial,
}

/// Blank columns at each side of the screen.
const MARGIN: usize = 2;
/// The key that opens the settings screen: bare on home, after the leader
/// in a chat. A comma, as a desktop app's settings sit on its command key
/// and a comma; the letters that name settings are taken.
pub const SETTINGS_KEY: char = ',';
/// Where section headings start, and the `›` of a highlight without a tint.
const HEAD_COL: usize = MARGIN;
/// Where a row's mark sits, and the text after it.
const MARK_COL: usize = MARGIN + 2;
const NAME_COL: usize = MARK_COL + 2;
/// From this height on, rows keep a blank line between them.
const ROOMY: u16 = 30;
/// The composer takes at most this share of the draft screen's height.
const COMPOSER_SHARE: usize = 2;
/// The highlighted row's action: settle, or delete once settled. Brackets
/// mark what can be clicked.
const CLOSE: &str = "[x]";
/// The fewest columns a folder is cut to before the host gives way.
const FOLDER_LEAST: usize = 8;

/// Something the list can highlight.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    /// A device asking to pair, by its ask's token.
    Ask(Vec<u8>),
    New,
    /// "Finish setting up": back into onboarding.
    Finish,
    /// One of home's cards, by its place among them.
    Card(usize),
    Agent(AgentKey),
    /// A section's heading, which folds and unfolds it.
    Section(SectionKind),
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

/// What a click at a place does.
#[derive(Clone, Debug)]
enum Hit {
    /// A whole row: hovering highlights it, clicking also opens it.
    Row(Target),
    /// The highlighted row's `×`: stop, or delete once exited.
    Close(AgentKey),
    /// A hint: the key it names.
    Key(KeyEvent),
    /// One of the draft's settings on the composer's edge.
    Setting(Setting),
}

/// A clickable span of one screen row.
#[derive(Clone, Debug)]
struct Spot {
    y: u16,
    x: (u16, u16),
    hit: Hit,
}

/// One laid-out line and what clicking along it does. `spots` hold
/// column ranges; a `None` range spans the whole line.
#[derive(Default)]
struct Laid {
    line: Line<'static>,
    spots: Vec<(Option<(usize, usize)>, Hit)>,
}

impl Laid {
    fn plain(line: Line<'static>) -> Self {
        Laid {
            line,
            spots: Vec::new(),
        }
    }

    fn row(line: Line<'static>, target: Target) -> Self {
        Laid {
            line,
            spots: vec![(None, Hit::Row(target))],
        }
    }
}

/// A new agent before it exists: the first prompt and what will run it.
#[derive(Debug, Default)]
pub struct Draft {
    pub editor: Editor,
    /// The files attached to the draft, as bytes until the agent exists.
    files: Vec<HeldFile>,
    /// What will run it and where; filled from the defaults when it first
    /// shows.
    pub setup: Option<Setup>,
    /// A setting being chosen, in a flyover over its place on the edge.
    picker: Option<Picker>,
    /// The folder being chosen, in a panel over its place.
    folder: Option<FolderPicker>,
    /// The flyover as last drawn, for clicks.
    flyover: crate::setup::Flyover,
    /// Ctrl+S was pressed: the next letter names a setting.
    prefix: bool,
    /// The edge item under the pointer.
    hover: Option<Setting>,
    /// On screen. Leaving keeps the text for the next time.
    open: bool,
    /// The create call is in flight.
    starting: bool,
    /// Why the last start failed, shown above the composer until the next
    /// start.
    error: Option<String>,
}

impl Draft {
    /// The keys of the panel open over the composer.
    fn flyover_hints(&self) -> Option<Vec<(&'static str, &'static str)>> {
        match &self.folder {
            Some(folder) => Some(folder.hints()),
            None => self.picker.as_ref().map(Picker::hints),
        }
    }
}

#[derive(Debug)]
enum Overlay {
    Devices(Devices),
    Pair {
        window: PairWindow,
        /// The devices window this opened from, and goes back to.
        devices: Option<Devices>,
    },
    AddMachine {
        window: Box<AddWindow>,
        devices: Option<Devices>,
    },
    Rename {
        agent: AgentKey,
        editor: Editor,
    },
    Confirm {
        agent: AgentKey,
        name: String,
        delete: bool,
        /// What a delete says of the workspace that goes with the agent:
        /// checking as the confirmation opens, then the host's answer, none
        /// when the workspace stays. The fleet changing meanwhile changes
        /// nothing.
        warning: Option<DeleteWarning>,
        /// The warning as last drawn: what confirming agrees to, even when
        /// an answer landed after the last frame.
        shown: Option<DeleteWarning>,
        /// The button Enter presses; the arrows and Tab move it.
        focus: Confirmed,
    },
}

/// What home remembers between frames. Nothing here outlives the process.
#[derive(Debug, Default)]
pub struct Home {
    pub place: Place,
    selected: Option<Target>,
    /// Where the highlight last stood in the list, so a row that leaves
    /// hands it to the row that takes its place, or the new last row.
    selected_at: Option<usize>,
    /// Sections the person folded or unfolded against their default.
    toggled: HashSet<SectionKind>,
    /// The filter's text while one is typed or kept.
    filter: Option<Editor>,
    /// The top line has the keys.
    filtering: bool,
    overlay: Option<Overlay>,
    pub draft: Draft,
    /// How many onboarding steps are left to finish; none hides "Finish
    /// setting up".
    pub finish: u32,
    /// What is left of the provider accounts, read for each frame.
    pub usage: ui_view::UsageView,
    /// The cards home shows under "+ New Agent": trying it from the phone,
    /// the trial.
    pub cards: Vec<ui_view::HomeCard>,
    /// The machines SSH reaches, as last looked.
    pub ssh: SshMachines,
    /// The devices asking to pair, shown above everything else.
    asks: Vec<wire::WaitingAsk>,
    /// The first list line drawn.
    top: usize,
    /// A key moved the highlight, so the list scrolls to keep it in view.
    /// Hover and the wheel leave the list where it is.
    reveal: bool,
    /// Clickable places on the last frame, the most specific first.
    spots: Vec<Spot>,
    /// A modal's buttons on the last frame: (row, columns, what it does).
    overlay_spots: Vec<(u16, (u16, u16), Confirmed)>,
    /// Renaming: the name field's cursor as (column, list line) on the last
    /// frame, when its row is in view.
    rename_at: Option<(usize, usize)>,
}

/// A modal's two answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Confirmed {
    Yes,
    No,
}

/// One block of the list.
enum Item {
    /// A device asking to pair.
    Ask(wire::WaitingAsk),
    New,
    /// "Finish setting up (n)".
    Finish(u32),
    /// One of home's cards, by its place among them.
    Card(usize),
    /// A section's heading: its families, and whether it is folded.
    Heading(SectionKind, usize, bool),
    /// A blank line, unless the list already ends in one.
    Gap,
    /// A blank line, always.
    Space,
    /// An agent's row; `flat` on one line, as one at work is, which is not
    /// news until it stops.
    Agent {
        row: Box<FleetRow>,
        flat: bool,
    },
    Note(&'static str),
}

/// Which agent it is and where it works, as faint words after its name:
/// "Claude · ~/src/amux · laptop", the host only when not this machine.
/// Short of room, the folder gives way first, cut from the left down to
/// its last name, then the host, then the agent; the name beside them
/// always stays.
fn where_it_runs(who: &str, folder: &str, elsewhere: Option<&str>, room: usize) -> String {
    // Either slash separates: the folder may be on a host of the other
    // kind, and it is cut at the separators it was written with.
    const SEPARATORS: [char; 2] = ['/', '\\'];
    let folder = text::tilde(folder.trim_end_matches(SEPARATORS));
    let folder = if folder.is_empty() {
        folder.to_owned()
    } else {
        folder
    };
    // The folder from whole to its last name: "~/a/b/c", "…/b/c", "…/c", "c".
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
    // A last name too long to fit (a folder with no separators) is cut in
    // the middle before the host or the agent gives way to it.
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

fn plain_key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

impl Home {
    pub fn select(&mut self, agent: AgentKey) {
        self.selected = Some(Target::Agent(agent));
        self.reveal = true;
    }

    /// The create call came back: the draft is spent.
    pub fn started(&mut self) {
        // The next agent keeps these settings but not this one's name.
        let mut setup = self.draft.setup.take();
        if let Some(setup) = &mut setup {
            setup.name = None;
        }
        self.draft = Draft {
            setup,
            ..Draft::default()
        };
    }

    /// Opens the new agent's screen with `setup`: a chat's own settings,
    /// copied to start a sibling.
    pub fn new_agent(&mut self, setup: Setup) {
        self.draft.setup = Some(setup);
        self.draft.picker = None;
        self.draft.folder = None;
        self.draft.prefix = false;
        self.open_draft();
    }

    /// Onto the new agent's screen, with no error from an earlier visit.
    fn open_draft(&mut self) {
        self.draft.open = true;
        self.draft.error = None;
    }

    /// Back home from the new agent's screen. Words typed stay for the next
    /// visit with their settings; a draft left empty is abandoned, so the
    /// next new agent opens with the defaults again.
    fn leave_draft(&mut self) {
        self.draft.open = false;
        self.draft.picker = None;
        self.draft.folder = None;
        if self.draft.editor.is_empty() {
            self.draft.setup = None;
        }
    }

    pub fn new(place: Place) -> Home {
        Home {
            place,
            ..Home::default()
        }
    }

    /// The new agent's setup while its screen is open, made from the
    /// defaults when it first shows.
    pub fn open_setup(&mut self) -> Option<&mut Setup> {
        if !self.draft.open {
            return None;
        }
        let place = &self.place;
        Some(self.draft.setup.get_or_insert_with(|| place.setup()))
    }

    /// The folders `host` offers, for the new agent being set up there.
    pub fn take_folders(&mut self, host: &[u8], folders: &[crate::setup::OfferedFolder]) {
        if !self.draft.open {
            return;
        }
        let Some(setup) = self.draft.setup.as_mut() else {
            return;
        };
        setup.take_folders(host, folders);
    }

    /// The devices window, from home's `h` or a chat's `<leader> h`.
    pub fn open_devices(&mut self) -> Vec<FleetEffect> {
        self.draft.open = false;
        self.overlay = Some(Overlay::Devices(Devices::default()));
        vec![FleetEffect::AddOverSsh(AddAct::Look)]
    }

    /// The machine being added over SSH moved on.
    pub fn add_news(&mut self, news: wire::add_over_ssh_response::News) {
        if let Some(Overlay::AddMachine { window, .. }) = &mut self.overlay {
            window.news(news);
        }
    }

    /// The machine SSH reaches that is called `name`.
    fn ssh_machine(&self, name: &str) -> Option<wire::SshMachine> {
        let mut machines = self.ssh.machines.iter();
        machines
            .find(|machine| machine.name.eq_ignore_ascii_case(name))
            .cloned()
    }

    /// The asks to pair changed. A new one is brought into sight.
    pub fn asks_changed(&mut self, asks: Vec<wire::WaitingAsk>) {
        if let Some(Overlay::Pair { window, .. }) = &mut self.overlay
            && window.asks_changed(&asks)
        {
            self.close_pair();
        }
        if asks.len() > self.asks.len() {
            self.top = 0;
        }
        self.asks = asks;
    }

    /// The pairing this client holds open moved on.
    pub fn pair_news(&mut self, news: PairNews) {
        let paired = matches!(news, PairNews::Paired(_));
        if let Some(Overlay::Pair { window, .. }) = &mut self.overlay {
            window.news(news);
            if paired {
                self.close_pair();
            }
        }
    }

    /// How a yes said in the pairing window ended.
    pub fn pair_answered(&mut self, token: &[u8], ended: Option<&ui_view::PairEnd>) {
        if let Some(Overlay::Pair { window, .. }) = &mut self.overlay
            && window.answered(token, ended)
        {
            self.close_pair();
        }
    }

    /// Back to the devices window the pairing window opened from, or home.
    fn close_pair(&mut self) {
        if let Some(Overlay::Pair { devices, .. }) = self.overlay.take() {
            self.overlay = devices.map(Overlay::Devices);
        }
    }

    /// The create call failed: the draft takes the person's settings back
    /// and says why, with `later`, what was written in the agent's chat
    /// meanwhile, after its own words, and `files`, what was attached there.
    /// False when the draft was left meanwhile, so the error has nowhere to
    /// show; the words wait in it.
    pub fn start_failed(
        &mut self,
        error: String,
        later: impl IntoIterator<Item = wire::Draft>,
        files: Vec<HeldFile>,
    ) -> bool {
        self.draft.starting = false;
        self.draft.files.extend(files);
        for draft in later {
            if !draft.text.is_empty() || !draft.attachments.is_empty() {
                self.draft.editor.restore(&draft.text, draft.attachments);
            }
        }
        self.draft.error = self.draft.open.then_some(error);
        self.draft.open
    }

    /// Whether a text field has the keys and holds something, for Ctrl+C.
    pub fn field_text(&self) -> bool {
        if self.draft.open {
            return !self.draft.editor.is_empty();
        }
        match (&self.overlay, &self.filter) {
            (Some(Overlay::Rename { editor, .. }), _) => !editor.is_empty(),
            (None, Some(filter)) if self.filtering => !filter.is_empty(),
            _ => false,
        }
    }

    pub fn kill_field(&mut self) -> bool {
        if self.draft.open {
            return self.draft.editor.kill_all();
        }
        match (&mut self.overlay, &mut self.filter) {
            (Some(Overlay::Rename { editor, .. }), _) => editor.kill_all(),
            (None, Some(filter)) if self.filtering => filter.kill_all(),
            _ => false,
        }
    }

    /// What Ctrl+V found in the new agent's draft: text follows the paste
    /// rules, an image or a file waits with the draft.
    pub fn paste_clipboard(&mut self, content: ClipboardContent) -> Result<(), String> {
        if !self.draft.open || self.draft.starting {
            return Ok(());
        }
        match crate::clipboard::clip(content)? {
            Clip::Text(text) => self.draft.editor.paste(&text),
            Clip::File { name, mime, bytes } => {
                let blob = wire::BlobRef {
                    hash: Sha256::digest(&bytes).to_vec(),
                    size: bytes.len() as u64,
                    name,
                    mime,
                };
                self.draft
                    .editor
                    .attach(crate::clipboard::blob_attachment(blob.clone()));
                self.draft.files.push(HeldFile { blob, bytes });
            }
            Clip::Nothing => {}
        }
        Ok(())
    }

    /// The held files the draft still has; one whose chip was deleted is
    /// not stored.
    fn files_in_draft(&self) -> Vec<HeldFile> {
        let attached: Vec<&wire::BlobRef> = self
            .draft
            .editor
            .attachments()
            .iter()
            .filter_map(|attachment| match &attachment.of {
                Some(attachment::Of::Image(blob) | attachment::Of::File(blob)) => Some(blob),
                _ => None,
            })
            .collect();
        let mut files: Vec<HeldFile> = Vec::new();
        for file in &self.draft.files {
            if attached.iter().any(|blob| blob.hash == file.blob.hash)
                && !files.iter().any(|kept| kept.blob.hash == file.blob.hash)
            {
                files.push(file.clone());
            }
        }
        files
    }

    /// A bracketed paste types into whichever field has the keys. A name
    /// and a filter are one line.
    pub fn paste(&mut self, pasted: &str) {
        if self.draft.open && !self.draft.starting {
            match &mut self.draft.folder {
                Some(folder) => folder.paste(pasted),
                None => self.draft.editor.paste(pasted),
            }
            return;
        }
        let one_line = pasted
            .split(['\r', '\n'])
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        match (&mut self.overlay, &mut self.filter) {
            (Some(Overlay::Rename { editor, .. }), _) => editor.insert_str(&one_line),
            (Some(Overlay::AddMachine { window, .. }), _) => window.paste(&one_line),
            (None, Some(filter)) if self.filtering => filter.insert_str(&one_line),
            _ => {}
        }
    }

    fn needle(&self) -> Option<String> {
        self.filter
            .as_ref()
            .map(|filter| filter.text().trim().to_lowercase())
            .filter(|needle| !needle.is_empty())
    }

    /// Home's sections from the shared fleet view, filtered by the needle.
    /// `lines` says what each agent's session knows for its second line.
    fn view(
        &self,
        fleet: &FleetState,
        local_host: &[u8],
        lines: &HashMap<AgentKey, SessionLine>,
    ) -> FleetView {
        let needle = self.needle();
        ui_view::fleet_view(fleet, local_host, lines, &|agent| {
            needle
                .as_ref()
                .is_none_or(|needle| ui_view::matches(fleet, agent, needle))
        })
    }

    fn items(&self, fleet: &FleetState, view: FleetView) -> Vec<Item> {
        let mut items: Vec<Item> = self.asks.iter().cloned().map(Item::Ask).collect();
        items.push(Item::New);
        if self.finish > 0 && self.needle().is_none() {
            items.push(Item::Finish(self.finish));
        }
        if self.needle().is_none() {
            items.extend((0..self.cards.len()).map(Item::Card));
        }
        if view.sections.is_empty() {
            items.push(Item::Gap);
            items.push(Item::Note(match (self.needle(), fleet.caught_up()) {
                (Some(_), _) => "nothing matches",
                (None, true) => "no agents yet",
                (None, false) => "loading…",
            }));
            return items;
        }
        // A filter shows what it found in full, whatever each is doing.
        let flat = self.needle().is_none();
        for section in view.sections {
            // Two blank lines between sections, one under a heading.
            items.push(Item::Gap);
            items.push(Item::Space);
            let folded = self.folded(&section);
            items.push(Item::Heading(
                section.kind,
                section.families as usize,
                folded,
            ));
            if folded {
                continue;
            }
            items.push(Item::Gap);
            items.extend(section.rows.into_iter().map(|row| Item::Agent {
                row: Box::new(row),
                flat: flat && section.kind == SectionKind::Working,
            }));
        }
        items
    }

    /// The list's targets, which no second line changes, nor which host
    /// is this machine's.
    fn targets_of(&self, fleet: &FleetState) -> Vec<Target> {
        Self::targets(&self.items(fleet, self.view(fleet, &[], &HashMap::new())))
    }

    /// Whether a section's agents are hidden. A filter looks through every
    /// section, folded or not.
    fn folded(&self, section: &FleetSection) -> bool {
        self.needle().is_none() && section.folded_by_default != self.toggled.contains(&section.kind)
    }

    fn toggle_section(&mut self, section: SectionKind) {
        if !self.toggled.remove(&section) {
            self.toggled.insert(section);
        }
        self.reveal = true;
    }

    fn targets(items: &[Item]) -> Vec<Target> {
        items
            .iter()
            .filter_map(|item| match item {
                Item::Ask(ask) => Some(Target::Ask(ask.token.clone())),
                Item::New => Some(Target::New),
                Item::Finish(_) => Some(Target::Finish),
                Item::Card(at) => Some(Target::Card(*at)),
                Item::Agent { row, .. } => Some(Target::Agent(row.card.agent.clone())),
                Item::Heading(section, ..) => Some(Target::Section(*section)),
                _ => None,
            })
            .collect()
    }

    /// The highlight, kept on something still listed: when its row left,
    /// the row now in its place (the new last row when it was last),
    /// brought into sight; with nothing highlighted yet, the first agent,
    /// else "+ New Agent".
    fn settle(&mut self, targets: &[Target]) -> Target {
        if let Some(at) = self
            .selected
            .as_ref()
            .and_then(|selected| targets.iter().position(|t| t == selected))
        {
            self.selected_at = Some(at);
            return targets[at].clone();
        }
        let in_place = self
            .selected
            .as_ref()
            .and(self.selected_at)
            .and_then(|at| targets.get(at.min(targets.len().saturating_sub(1))));
        if in_place.is_some() {
            self.reveal = true;
        }
        let fallback = in_place
            .or_else(|| {
                targets
                    .iter()
                    .find(|target| matches!(target, Target::Agent(_)))
            })
            .or(targets.first())
            .cloned()
            .unwrap_or(Target::New);
        self.selected_at = targets.iter().position(|t| *t == fallback);
        self.selected = Some(fallback.clone());
        fallback
    }

    fn step(&mut self, targets: &[Target], by: isize) {
        let current = self.settle(targets);
        let at = targets.iter().position(|t| *t == current).unwrap_or(0);
        let next = at
            .saturating_add_signed(by)
            .min(targets.len().saturating_sub(1));
        self.selected = targets.get(next).cloned();
        self.reveal = true;
    }

    fn activate(&mut self, target: Target) -> Vec<FleetEffect> {
        match target {
            Target::Ask(token) => {
                if let Some(ask) = self.asks.iter().find(|ask| ask.token == token) {
                    self.overlay = Some(Overlay::Pair {
                        window: PairWindow::answering(ask.clone()),
                        devices: None,
                    });
                }
            }
            Target::New => self.open_draft(),
            Target::Finish => return vec![FleetEffect::FinishSetup],
            Target::Card(at) => {
                if matches!(self.cards.get(at), Some(ui_view::HomeCard::Trial { .. })) {
                    return vec![FleetEffect::OpenTrial];
                }
            }
            Target::Agent(agent) => return vec![FleetEffect::Open(agent)],
            Target::Section(section) => self.toggle_section(section),
        }
        vec![]
    }

    /// Settles an agent, asking first only when that cuts work short or
    /// ends a conversation nothing can resume, or asks before deleting a
    /// settled one: an agent not settled is never
    /// offered deletion.
    fn close(&mut self, fleet: &FleetState, agent: AgentKey) -> Vec<FleetEffect> {
        let Some(entry) = fleet.agent(&agent) else {
            return vec![];
        };
        let delete = entry.filing() == wire::Filing::Closed;
        // A provider subagent goes with its parent: it is settled, never
        // deleted on its own.
        if delete && entry.native.is_some() {
            return vec![];
        }
        if !delete && !ui_view::settle_warning(fleet, &agent).is_some_and(|w| w.asks()) {
            return vec![FleetEffect::Close(agent)];
        }
        // Only the agent's host knows whether its workspace goes with it
        // and what that holds now, so every delete asks it first.
        self.overlay = Some(Overlay::Confirm {
            name: entry.name.clone(),
            delete,
            warning: delete.then_some(DeleteWarning::Checking),
            shown: None,
            agent: agent.clone(),
            focus: Confirmed::Yes,
        });
        if delete {
            vec![FleetEffect::PreviewDelete(agent)]
        } else {
            vec![]
        }
    }

    /// The agent's host answered what deleting it takes with it, or could
    /// not be asked: the delete's confirmation, if still checking, says so
    /// from the next frame.
    pub fn delete_previewed(
        &mut self,
        of: &AgentKey,
        preview: Result<Option<&wire::experimental::WorkspacesPreviewDeleteResponse>, &String>,
    ) {
        if let Some(Overlay::Confirm { agent, warning, .. }) = &mut self.overlay
            && agent == of
            && *warning == Some(DeleteWarning::Checking)
        {
            *warning = DeleteWarning::previewed(preview);
        }
    }

    /// `<leader> x` in a chat: settles its agent as `x` does here, asking
    /// first when that cuts work short. The highlight goes to the top of
    /// the list, not to where the agent's row was: the person was in the
    /// chat, so that place means nothing to them, and the top is what
    /// needs them next.
    pub fn settle_from_chat(&mut self, fleet: &FleetState, agent: AgentKey) -> Vec<FleetEffect> {
        // The agent and its subagents leave the list together.
        let leaving = |key: &AgentKey| {
            let mut at = Some(key.clone());
            while let Some(key) = at {
                if key == agent {
                    return true;
                }
                at = fleet.parent(&key).map(ui_state::agent_key);
            }
            false
        };
        let top = self
            .targets_of(fleet)
            .into_iter()
            .find(|target| matches!(target, Target::Agent(key) if !leaving(key)))
            .unwrap_or(Target::New);
        self.selected = Some(top);
        self.selected_at = None;
        self.reveal = true;
        self.close(fleet, agent)
    }

    /// Pins a top-level agent, or takes its pin away.
    fn pin(fleet: &FleetState, agent: AgentKey) -> Vec<FleetEffect> {
        match fleet.agent(&agent) {
            Some(entry) if entry.parent.is_none() => {
                if entry.filing() == wire::Filing::Pinned {
                    vec![FleetEffect::Unpin(agent)]
                } else {
                    vec![FleetEffect::Pin(agent)]
                }
            }
            _ => vec![],
        }
    }

    pub fn key(&mut self, fleet: &FleetState, key: KeyEvent) -> Vec<FleetEffect> {
        // The new agent's setup names a provider its host offers before a
        // key acts on it and as soon as a key opens it, so what the host
        // offers next is taken for that provider.
        if let Some(setup) = self.open_setup() {
            setup.settle(fleet);
        }
        let effects = self.handle_key(fleet, key);
        if let Some(setup) = self.open_setup() {
            setup.settle(fleet);
        }
        effects
    }

    fn handle_key(&mut self, fleet: &FleetState, key: KeyEvent) -> Vec<FleetEffect> {
        if self.draft.open {
            return self.draft_key(fleet, key);
        }
        if let Some(overlay) = self.overlay.take() {
            return self.overlay_key(fleet, overlay, key);
        }
        let targets = self.targets_of(fleet);
        if self.filtering {
            self.filter_key(fleet, &targets, key);
            return vec![];
        }
        let current = self.settle(&targets);
        let agent = match &current {
            Target::Agent(agent) => Some(agent.clone()),
            _ => None,
        };
        match key.code {
            // Quit to the shell; the agents keep running.
            KeyCode::Char('q') => return vec![FleetEffect::Quit],
            KeyCode::Char('?') => return vec![FleetEffect::Help],
            KeyCode::Char('b') => return vec![FleetEffect::Report],
            KeyCode::Up | KeyCode::Char('k') => self.step(&targets, -1),
            KeyCode::Down | KeyCode::Char('j') => self.step(&targets, 1),
            KeyCode::Home | KeyCode::Char('g') => self.step(&targets, isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.step(&targets, isize::MAX),
            KeyCode::Enter => return self.activate(current),
            KeyCode::Char('/') => {
                self.filtering = true;
                self.filter.get_or_insert_with(Editor::default);
            }
            KeyCode::Esc => self.filter = None,
            KeyCode::Char('n') => self.open_draft(),
            KeyCode::Char('h') => return self.open_devices(),
            KeyCode::Char(SETTINGS_KEY) => return vec![FleetEffect::Settings],
            KeyCode::Char(USAGE_KEY) => return vec![FleetEffect::Usage],
            KeyCode::Char('r') => {
                if let Some(agent) = agent
                    && let Some(entry) = fleet.agent(&agent)
                {
                    let mut editor = Editor::default();
                    editor.set(&entry.name, vec![]);
                    self.overlay = Some(Overlay::Rename { agent, editor });
                }
            }
            KeyCode::Char('x') if current == Target::Finish => {
                return vec![FleetEffect::DismissSetup];
            }
            KeyCode::Char('x') if matches!(current, Target::Card(_)) => {
                if let Target::Card(at) = current
                    && at < self.cards.len()
                {
                    let card = self.cards.remove(at);
                    return vec![FleetEffect::DismissCard(card)];
                }
            }
            KeyCode::Char('x') => {
                if let Some(agent) = agent {
                    if fleet.close_held(&agent) {
                        return vec![FleetEffect::CancelClose(agent)];
                    }
                    return self.close(fleet, agent);
                }
            }
            KeyCode::Char('p') => {
                if let Some(agent) = agent {
                    return Self::pin(fleet, agent);
                }
            }
            _ => {}
        }
        vec![]
    }

    fn filter_key(&mut self, fleet: &FleetState, targets: &[Target], key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.filter = None;
                self.filtering = false;
            }
            KeyCode::Enter => {
                self.filtering = false;
                if self.needle().is_none() {
                    self.filter = None;
                }
            }
            KeyCode::Up => self.step(targets, -1),
            KeyCode::Down => self.step(targets, 1),
            _ => {
                if let Some(filter) = &mut self.filter {
                    filter.key(key);
                }
                self.top = 0;
                // The highlight goes to the first agent the filter finds, so
                // Enter opens what was searched for.
                if let Some(found) = self
                    .targets_of(fleet)
                    .into_iter()
                    .find(|target| matches!(target, Target::Agent(_)))
                {
                    self.selected = Some(found);
                    self.reveal = true;
                }
            }
        }
    }

    fn overlay_key(
        &mut self,
        fleet: &FleetState,
        overlay: Overlay,
        key: KeyEvent,
    ) -> Vec<FleetEffect> {
        match overlay {
            Overlay::Devices(mut devices) => {
                let act = devices.key(fleet, &self.place.local_host, &self.ssh, key);
                let effect = match act {
                    // Looked at once the window closes: what is new stays
                    // marked while it is open.
                    Some(DevicesAct::Close) => return vec![FleetEffect::DevicesSeen],
                    Some(DevicesAct::Ignore { host, ignored }) => {
                        Some(FleetEffect::Ignore { host, ignored })
                    }
                    Some(DevicesAct::Unpair { host, will }) => {
                        Some(FleetEffect::Unpair { host, will })
                    }
                    Some(DevicesAct::Pair { host, name }) => {
                        let (window, act) = PairWindow::with(&host, &name, &self.asks);
                        self.overlay = Some(Overlay::Pair {
                            window,
                            devices: Some(devices),
                        });
                        return act.map(FleetEffect::Pair).into_iter().collect();
                    }
                    Some(DevicesAct::AddOverSsh(machine)) => {
                        self.overlay = Some(Overlay::AddMachine {
                            window: Box::new(AddWindow::new(Some(machine), &self.ssh)),
                            devices: Some(devices),
                        });
                        return vec![];
                    }
                    Some(DevicesAct::AddAnother) => {
                        let (window, act) = PairWindow::code();
                        self.overlay = Some(Overlay::Pair {
                            window,
                            devices: Some(devices),
                        });
                        return vec![FleetEffect::Pair(act)];
                    }
                    None => None,
                };
                self.overlay = Some(Overlay::Devices(devices));
                effect.into_iter().collect()
            }
            Overlay::Pair {
                mut window,
                devices,
            } => {
                let machine = window.unanswered().and_then(|name| self.ssh_machine(name));
                let act = match window.key(key, machine.is_some()) {
                    Pressed::Stays(act) => {
                        self.overlay = Some(Overlay::Pair { window, devices });
                        act
                    }
                    Pressed::OverSsh(named) => {
                        self.overlay = Some(Overlay::AddMachine {
                            window: Box::new(AddWindow::new(
                                machine.filter(|_| named.is_some()),
                                &self.ssh,
                            )),
                            devices,
                        });
                        Some(PairAct::Stop)
                    }
                    Pressed::Closes(act) => {
                        self.overlay = devices.map(Overlay::Devices);
                        act
                    }
                };
                act.map(FleetEffect::Pair).into_iter().collect()
            }
            Overlay::AddMachine {
                mut window,
                devices,
            } => {
                let act = match window.key(key) {
                    crate::add_machine::Pressed::Stays(act) => {
                        self.overlay = Some(Overlay::AddMachine { window, devices });
                        act
                    }
                    crate::add_machine::Pressed::Closes(act) => {
                        self.overlay = devices.map(Overlay::Devices);
                        act
                    }
                };
                act.map(FleetEffect::AddOverSsh).into_iter().collect()
            }
            Overlay::Rename { agent, mut editor } => match key.code {
                KeyCode::Esc => vec![],
                KeyCode::Enter => {
                    let name = editor.text().trim().to_owned();
                    if wire::agent_name_problem(&name).is_some() {
                        self.overlay = Some(Overlay::Rename { agent, editor });
                        return vec![];
                    }
                    vec![FleetEffect::Rename { agent, name }]
                }
                _ => {
                    editor.key(key);
                    self.overlay = Some(Overlay::Rename { agent, editor });
                    vec![]
                }
            },
            // Enter presses the focused button, never a letter: words
            // typed into a chat that closed under the person must not
            // answer it.
            Overlay::Confirm {
                agent,
                name,
                delete,
                warning,
                shown,
                focus,
            } => match key.code {
                KeyCode::Enter if focus == Confirmed::Yes && delete => {
                    vec![FleetEffect::Delete(agent, discards(shown.as_ref()))]
                }
                KeyCode::Enter if focus == Confirmed::Yes => vec![FleetEffect::Close(agent)],
                KeyCode::Enter | KeyCode::Esc => vec![],
                code => {
                    let focus = match code {
                        KeyCode::Left => Confirmed::Yes,
                        KeyCode::Right => Confirmed::No,
                        KeyCode::Tab | KeyCode::BackTab if focus == Confirmed::Yes => Confirmed::No,
                        KeyCode::Tab | KeyCode::BackTab => Confirmed::Yes,
                        _ => focus,
                    };
                    self.overlay = Some(Overlay::Confirm {
                        agent,
                        name,
                        delete,
                        warning,
                        shown,
                        focus,
                    });
                    vec![]
                }
            },
        }
    }

    fn draft_key(&mut self, fleet: &FleetState, key: KeyEvent) -> Vec<FleetEffect> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.draft.starting {
            if key.code == KeyCode::Esc {
                self.draft.open = false;
            }
            return vec![];
        }
        if let Some(picker) = &mut self.draft.folder {
            let pick = picker.key(key);
            return self.folder_pick(pick);
        }
        if let Some(picker) = &mut self.draft.picker {
            match picker.key(key) {
                Pick::None => {}
                Pick::Close => self.draft.picker = None,
                Pick::Value(value) => {
                    let item = picker.picked_item();
                    if let Some(setup) = &mut self.draft.setup {
                        setup.pick(item, &value);
                        setup.fill_folder();
                    }
                    self.draft.picker = None;
                    self.draft.folder = None;
                }
            }
            return vec![];
        }
        // Ctrl+S, then a letter: the setting it names.
        if std::mem::take(&mut self.draft.prefix) {
            let item = match key.code {
                KeyCode::Char('n') => Some(Setting::Name),
                KeyCode::Char('m') => Some(Setting::Model),
                KeyCode::Char('e') => Some(Setting::Effort),
                KeyCode::Char('p') => Some(Setting::Permission),
                KeyCode::Char('d') => Some(Setting::Folder),
                KeyCode::Char('h') => Some(Setting::Host),
                KeyCode::Char('w') => Some(Setting::Worktree),
                KeyCode::Char('a') => Some(Setting::Kind),
                _ => None,
            };
            if let Some(item) = item {
                self.open_setting(fleet, item);
            }
            return vec![];
        }
        match key.code {
            KeyCode::Esc => self.leave_draft(),
            KeyCode::Char('v') if ctrl => return vec![FleetEffect::PasteClipboard],
            KeyCode::Char('s') if ctrl => self.draft.prefix = true,
            KeyCode::BackTab => {
                if let Some(setup) = &mut self.draft.setup {
                    setup.next_control();
                }
            }
            KeyCode::Enter if !key.modifiers.contains(KeyModifiers::SHIFT) => {
                if self.draft.editor.text().trim().is_empty() {
                    return vec![];
                }
                let Some(setup) = self.draft.setup.clone() else {
                    return vec![];
                };
                // A host with no folder known yet: one must be chosen.
                if setup.folder.is_empty() {
                    self.open_setting(fleet, Setting::Folder);
                    return vec![];
                }
                // An attachment the picked agent does not take is said
                // before anything is created or stored, whichever agent
                // was picked after the paste.
                if let Some(why) = setup.untaken(fleet, self.draft.editor.attachments()) {
                    self.draft.error = Some(why);
                    return vec![];
                }
                self.draft.starting = true;
                self.draft.error = None;
                return vec![FleetEffect::Start {
                    setup: setup.started(fleet),
                    text: self.draft.editor.text().trim_end().to_owned(),
                    attachments: self.draft.editor.attachments().to_vec(),
                    files: self.files_in_draft(),
                    open: !ctrl,
                }];
            }
            _ => {
                self.draft.editor.key(key);
            }
        }
        vec![]
    }

    /// What was done in the folder panel. Taking one off the list leaves it
    /// open: the host's entry, once it says the change, takes it out.
    fn folder_pick(&mut self, pick: FolderPick) -> Vec<FleetEffect> {
        match pick {
            FolderPick::None => {}
            FolderPick::Close => self.draft.folder = None,
            FolderPick::Take(folder) => {
                if let Some(setup) = &mut self.draft.setup {
                    setup.take_folder(folder);
                }
                self.draft.folder = None;
            }
            FolderPick::Remove { folder, pinned } => {
                if let Some(setup) = &self.draft.setup {
                    return vec![FleetEffect::RemoveFolder {
                        host: setup.host.clone(),
                        folder,
                        pinned,
                    }];
                }
            }
        }
        vec![]
    }

    /// What the folder panel's folders are asked for by, while it is open:
    /// the device, the words typed and the folder walked to.
    pub fn choosing_folder(&self) -> Option<(&[u8], &str, Option<&str>)> {
        let picker = self.draft.folder.as_ref().filter(|_| self.draft.open)?;
        let (words, inside) = picker.asks();
        Some((&self.draft.setup.as_ref()?.host, words, inside))
    }

    /// The folders found for the panel.
    pub fn take_choices(&mut self, choices: ui_view::FolderChoices) {
        if let Some(picker) = &mut self.draft.folder {
            picker.take(choices);
        }
    }

    /// A setting from the edge or Ctrl+S: its picker, or for the worktree,
    /// on or off at once.
    fn open_setting(&mut self, fleet: &FleetState, item: Setting) {
        let Some(setup) = &mut self.draft.setup else {
            return;
        };
        if !setup.offers(item) {
            return;
        }
        // The permission and the mode share one picker, a section each.
        if matches!(item, Setting::Permission | Setting::Mode) {
            self.draft.picker = setup.controls_picker();
            return;
        }
        if item == Setting::Worktree {
            setup.pick(Setting::Worktree, "");
            return;
        }
        if item == Setting::Name {
            let name = setup.name.clone().unwrap_or_default();
            self.draft.picker = Some(Picker::text(Setting::Name, "Name", &name));
            return;
        }
        if item == Setting::Folder {
            let device = crate::setup::host_name(fleet, &setup.host);
            self.draft.folder = Some(FolderPicker::new(device));
            return;
        }
        let title = match item {
            Setting::Name => "Name",
            Setting::Kind => "Agent",
            Setting::Model => "Model",
            Setting::Effort => "Effort",
            Setting::Permission => "Permission",
            Setting::Mode => "Mode",
            Setting::Folder => "Folder",
            Setting::Host => "Device",
            Setting::Worktree => "Workspace",
        };
        let choices = setup.choices(item, fleet);
        let typed = setup.takes_typed(item);
        self.draft.picker = Some(Picker::new(item, title, choices, typed));
    }

    pub fn mouse(&mut self, fleet: &FleetState, event: MouseEvent) -> Vec<FleetEffect> {
        let (x, y) = (event.column, event.row);
        let hit = |rows_only: bool| {
            self.spots
                .iter()
                .find(|spot| {
                    spot.y == y
                        && (spot.x.0..spot.x.1).contains(&x)
                        && (!rows_only || matches!(spot.hit, Hit::Row(_)))
                })
                .map(|spot| spot.hit.clone())
        };
        let listing = self.overlay.is_none() && !self.draft.open;
        // A modal asking before a settle or delete: its buttons act; the rest
        // of home under it does nothing.
        if let Some(Overlay::Confirm {
            agent,
            delete,
            shown,
            ..
        }) = &self.overlay
        {
            let answer = match event.kind {
                MouseEventKind::Down(MouseButton::Left) => self
                    .overlay_spots
                    .iter()
                    .find(|(row, (from, to), _)| *row == y && (*from..*to).contains(&x))
                    .map(|(_, _, answer)| *answer),
                _ => None,
            };
            let effect = match answer {
                Some(Confirmed::Yes) if *delete => {
                    vec![FleetEffect::Delete(agent.clone(), discards(shown.as_ref()))]
                }
                Some(Confirmed::Yes) => vec![FleetEffect::Close(agent.clone())],
                _ => vec![],
            };
            if answer.is_some() {
                self.overlay = None;
            }
            return effect;
        }
        if matches!(
            self.overlay,
            Some(Overlay::Devices(_) | Overlay::Pair { .. } | Overlay::AddMachine { .. })
        ) {
            return vec![];
        }
        // A flyover is open: a click on a choice picks it, anywhere else
        // closes it.
        if self.draft.open
            && let Some(picker) = &mut self.draft.folder
            && let MouseEventKind::Down(MouseButton::Left) = event.kind
        {
            let pick = match self.draft.flyover.choice_at(x, y) {
                Some(at) => picker.click(at),
                None if self.draft.flyover.covers(x, y) => FolderPick::None,
                None => FolderPick::Close,
            };
            return self.folder_pick(pick);
        }
        if self.draft.open
            && self.draft.picker.is_some()
            && let MouseEventKind::Down(MouseButton::Left) = event.kind
        {
            let pick = match self.draft.flyover.choice_at(x, y) {
                Some(at) => self.draft.picker.as_mut().map(|picker| picker.click(at)),
                None if self.draft.flyover.covers(x, y) => None,
                None => Some(Pick::Close),
            };
            match pick {
                Some(Pick::Value(value)) => {
                    let item = self.draft.picker.as_ref().map(Picker::picked_item);
                    if let (Some(setup), Some(item)) = (&mut self.draft.setup, item) {
                        setup.pick(item, &value);
                        setup.fill_folder();
                    }
                    self.draft.picker = None;
                    self.draft.folder = None;
                }
                Some(Pick::Close) => self.draft.picker = None,
                _ => {}
            }
            return vec![];
        }
        match event.kind {
            MouseEventKind::Moved if self.draft.open => {
                self.draft.hover = match hit(false) {
                    Some(Hit::Setting(item)) => Some(item),
                    _ => None,
                };
                vec![]
            }
            MouseEventKind::Moved => {
                if listing && let Some(Hit::Row(target)) = hit(true) {
                    self.selected = Some(target);
                    self.reveal = false;
                }
                vec![]
            }
            MouseEventKind::ScrollUp if listing => {
                self.top = self
                    .top
                    .saturating_sub(crate::wheel::lines(crate::wheel::Direction::Up));
                self.reveal = false;
                vec![]
            }
            MouseEventKind::ScrollDown if listing => {
                self.top += crate::wheel::lines(crate::wheel::Direction::Down);
                self.reveal = false;
                vec![]
            }
            MouseEventKind::Down(MouseButton::Left) => match hit(false) {
                Some(Hit::Key(key)) => self.key(fleet, key),
                Some(Hit::Setting(item)) if !self.draft.starting => {
                    self.draft.prefix = false;
                    self.open_setting(fleet, item);
                    vec![]
                }
                Some(Hit::Close(agent)) if listing && fleet.close_held(&agent) => {
                    vec![FleetEffect::CancelClose(agent)]
                }
                Some(Hit::Close(agent)) if listing => self.close(fleet, agent),
                Some(Hit::Row(target)) if listing => {
                    self.selected = Some(target.clone());
                    self.activate(target)
                }
                _ => vec![],
            },
            _ => vec![],
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        paint: &mut Paint<'_>,
        area: Rect,
        fleet: &FleetState,
        lines: &HashMap<AgentKey, SessionLine>,
        footer: Option<Line<'static>>,
        now_ms: i64,
        theme: Theme,
    ) {
        let width = usize::from(area.width);
        let height = usize::from(area.height);
        if height < 3 || width < 2 * MARGIN + 8 {
            return;
        }
        // A blank line above the top line keeps it off the terminal's edge.
        let mut laid: Vec<Laid> = vec![Laid::default()];
        let mut cursor;
        let mut section_folded = false;
        // Where the new agent's composer box starts, for its flyover.
        let mut box_top = None;
        if let Some(setup) = self.open_setup() {
            setup.settle(fleet);
        }
        if let (Some(picker), Some(setup)) = (self.draft.picker.as_mut(), &self.draft.setup)
            && self.draft.open
        {
            picker.refresh(setup.choices(picker.item, fleet));
        }
        if self.draft.open {
            laid.push(Laid::plain(self.draft_top(width, theme)));
            let (composer, at) = self.composer(fleet, width, height, theme);
            // As in a chat: a blank, the top line and a blank above; the
            // box, a blank to let it breathe and the keys below.
            let body = height.saturating_sub(4 + composer.len());
            laid.resize_with(2 + body, Laid::default);
            // A failed start says why just above the box, a blank between.
            if let Some(error) = &self.draft.error {
                let words = format!("Could not start the agent: {error}");
                let wrapped = text::wrap(&words, width - 2 * MARGIN);
                let from = laid.len().saturating_sub(wrapped.len() + 1).max(2);
                for (at, words) in (from..laid.len()).zip(wrapped) {
                    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
                    push(&mut line, words, theme.warning(), width);
                    laid[at] = Laid::plain(line);
                }
            }
            box_top = Some(laid.len());
            cursor = at
                .filter(|_| self.draft.picker.is_none() && self.draft.folder.is_none())
                .map(|(col, row)| (col, laid.len() + row));
            laid.extend(composer);
        } else {
            let view = self.view(fleet, &self.place.local_host, lines);
            let (top, at) = self.top_line(fleet, &view, width, theme);
            laid.push(top);
            cursor = at.map(|col| (col, 1));
            laid.push(Laid::default());
            // A blank, the top line and a blank above the list; a blank and
            // the hints below it.
            let room = height.saturating_sub(5);
            let list_top = laid.len();
            let items = self.items(fleet, view);
            section_folded = items.iter().any(|item| {
                matches!(item, Item::Heading(section, _, true)
                    if self.selected == Some(Target::Section(*section)))
            });
            let (rows, edge_above) = self.list(&items, now_ms, width, room, area.height, theme);
            // The blank under the top line is the list's own line above when
            // its first shown row is the highlighted one.
            if let Some(edge) = edge_above {
                laid[list_top - 1] = Laid::plain(edge);
            }
            laid.extend(rows);
            // Renaming: the name is a field on its own row.
            if let Some((col, row)) = self.rename_at {
                cursor = Some((col, list_top + row));
            }
        }
        laid.resize_with(height - 1, Laid::default);
        let (hint, at) = self.hint_line(footer, width, theme, section_folded);
        if let Some(col) = at {
            cursor = Some((col, height - 1));
        }
        laid.push(hint);

        self.spots.clear();
        let mut lines = Vec::with_capacity(height);
        for (row, Laid { line, spots }) in laid.into_iter().enumerate() {
            let y = area.y + row as u16;
            // Specific places first, so a click finds them before the row.
            let (whole, specific): (Vec<_>, Vec<_>) =
                spots.into_iter().partition(|(x, _)| x.is_none());
            for (x, hit) in specific.into_iter().chain(whole) {
                let (from, to) = x.unwrap_or((0, width));
                self.spots.push(Spot {
                    y,
                    x: (area.x + from as u16, area.x + to.min(width) as u16),
                    hit,
                });
            }
            lines.push(line);
        }
        self.spots
            .sort_by_key(|spot| matches!(spot.hit, Hit::Row(_)));
        paint.render_widget(Paragraph::new(lines), area);
        if let Some((x, y)) = cursor {
            paint.set_cursor_position(Position::new(
                area.x + x.min(width - 1) as u16,
                area.y + y as u16,
            ));
        }
        // A setting being chosen: its flyover rises from the setting's place
        // on the edge, over the box. Effort lives in the model's words.
        let choosing = match (&self.draft.folder, &self.draft.picker) {
            (Some(_), _) => Some(Setting::Folder),
            (None, Some(picker)) if picker.item == Setting::Effort => Some(Setting::Model),
            (None, picker) => picker.as_ref().map(|picker| picker.item),
        };
        if let (Some(item), Some(top)) = (choosing, box_top) {
            let anchor = self
                .spots
                .iter()
                .find(|spot| matches!(&spot.hit, Hit::Setting(at) if *at == item))
                .map_or(area.x + MARGIN as u16, |spot| spot.x.0);
            let above = area.y + top as u16;
            self.draft.flyover = match (&self.draft.folder, &self.draft.picker) {
                (Some(folder), _) => folder.draw(paint, anchor, above, area, theme),
                (None, Some(picker)) => {
                    crate::setup::draw_flyover(paint, picker, anchor, above, area, theme)
                }
                (None, None) => crate::setup::Flyover::default(),
            };
            if let Some(at) = self.draft.flyover.cursor {
                paint.set_cursor_position(at);
            }
        }
        // Devices, and asking before a stop or delete: modals over home.
        self.overlay_spots.clear();
        match &mut self.overlay {
            Some(Overlay::Devices(devices)) => {
                let rows = devices.draw(fleet, &self.place.local_host, &self.ssh, theme);
                let inner = crate::panel::content_width(&rows)
                    .max(40)
                    .min(width.saturating_sub(8));
                let lines = crate::panel::bordered("Devices", rows, inner, &[], None, theme);
                crate::panel::centre(paint, lines, area);
            }
            Some(Overlay::Pair { window, .. }) => {
                let ssh = window.unanswered().is_some_and(|name| {
                    let mut machines = self.ssh.machines.iter();
                    machines.any(|machine| machine.name.eq_ignore_ascii_case(name))
                });
                let rows = window.draw(area, ssh, theme);
                let inner = crate::panel::content_width(&rows)
                    .max(40)
                    .min(width.saturating_sub(4));
                let lines = crate::panel::bordered(&window.title(), rows, inner, &[], None, theme);
                crate::panel::centre(paint, lines, area);
            }
            Some(Overlay::AddMachine { window, .. }) => {
                let rows = window.draw(area.width, theme);
                let inner = crate::panel::content_width(&rows)
                    .max(48)
                    .min(width.saturating_sub(4));
                let lines = crate::panel::bordered(&window.title(), rows, inner, &[], None, theme);
                crate::panel::centre(paint, lines, area);
            }
            Some(Overlay::Confirm {
                agent,
                name,
                delete,
                warning,
                shown,
                focus,
            }) => {
                // What this frame says is what confirming agrees to.
                shown.clone_from(warning);
                let (sentences, verb) = if *delete {
                    (delete_sentences(name, warning.as_ref()), "Delete")
                } else {
                    (vec![close_sentence(fleet, agent, name)], "Settle")
                };
                let (buttons, spots) = crate::panel::buttons(
                    &[(verb, Confirmed::Yes), ("Cancel", Confirmed::No)],
                    usize::from(*focus == Confirmed::No),
                    theme,
                );
                let legend = crate::panel::legend(
                    &[("←→", "choose"), ("enter", "press"), ("esc", "cancel")],
                    theme,
                );
                // The sentence wraps rather than widen the window past the
                // screen.
                let widest = sentences
                    .iter()
                    .map(|sentence| text::str_width(sentence))
                    .max();
                let inner = widest
                    .unwrap_or(0)
                    .max(crate::panel::content_width(std::slice::from_ref(&legend)))
                    // Wide enough for a delete's warning to read one
                    // sentence a line.
                    .clamp(36, if *delete { 60 } else { 48 })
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
                let title = if *delete { "Delete" } else { "Settle" };
                let lines = crate::panel::bordered(title, rows, inner, &[], None, theme);
                let rect = crate::panel::centre(paint, lines, area);
                // The buttons' row: the border, a blank, the sentence's
                // lines, a blank, then the buttons; two columns of border
                // and padding.
                let row = rect.y + 3 + said.len() as u16;
                self.overlay_spots = spots
                    .into_iter()
                    .map(|(from, to, hit)| {
                        (row, (rect.x + 2 + from as u16, rect.x + 2 + to as u16), hit)
                    })
                    .collect();
            }
            _ => {}
        }
    }

    /// Where you are and what needs you; the filter while one is typed or
    /// kept. Returns the cursor's column while the filter has the keys.
    fn top_line(
        &self,
        fleet: &FleetState,
        view: &FleetView,
        width: usize,
        theme: Theme,
    ) -> (Laid, Option<usize>) {
        let place = &self.place;
        let local_host = &place.local_host[..];
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        if let Some(filter) = self
            .filter
            .as_ref()
            .filter(|_| self.filtering || self.needle().is_some())
        {
            push(&mut line, "/ ", theme.attention(), width);
            let at = text::line_width(&line);
            push(&mut line, filter.text(), theme.text(), width);
            let cursor = self.filtering.then(|| at + filter.cursor_chars());
            let right = match self.needle() {
                Some(needle) => {
                    let shown = fleet
                        .agents()
                        .filter(|agent| ui_view::matches(fleet, agent, &needle))
                        .count();
                    format!("{shown} match{}", if shown == 1 { "" } else { "es" })
                }
                None => {
                    push(&mut line, "name, project or device", theme.muted(), width);
                    String::new()
                }
            };
            place_right(
                &mut line,
                Line::from(Span::styled(right, theme.muted())),
                width,
            );
            return (Laid::plain(line), cursor);
        }
        // Home is the whole fleet, across hosts and directories, so the top
        // line names no directory: where a new agent starts belongs to
        // starting one.
        push(&mut line, "amux", theme.emphasis(), width);
        let (need, working) = (view.need_you, view.working);
        // Every trusted host this machine does not reach now, whatever the
        // reason.
        let reaches: Vec<(&str, Reach)> = fleet
            .hosts()
            .filter(|host| host.trusted().is_some() && host.host_id() != local_host)
            .map(|host| {
                (
                    host.name(),
                    ui_view::reach(fleet, local_host, host.host_id()),
                )
            })
            .filter(|(_, reach)| !reach.online())
            .collect();
        // A host that no longer trusts this machine is not merely away:
        // only pairing again brings it back.
        let (revoked, away): (Vec<_>, Vec<_>) = reaches
            .iter()
            .partition(|(_, reach)| *reach == Reach::Offline(Offline::Revoked));
        let away: Vec<&str> = away.iter().map(|(name, _)| *name).collect();
        let mut parts: Vec<(String, Style)> = Vec::new();
        // A daemon that restarted into a newer build keeps serving this
        // older client; only the person can restart it.
        if let Some(running) = fleet
            .host(local_host)
            .and_then(wire::HostEntry::version)
            .filter(|running| !place.version.is_empty() && *running != place.version)
        {
            parts.push((
                format!("amux {running} running · restart to update"),
                theme.warning(),
            ));
        }
        // Signed out, hosts out of reach can only be reached again by
        // signing in.
        if reaches
            .iter()
            .any(|(_, reach)| *reach == Reach::Offline(Offline::SignedOut))
        {
            parts.push(("signed out · amux login".into(), theme.warning()));
        }
        match revoked.as_slice() {
            [] => {}
            [(one, _)] => parts.push((format!("{one} unpaired this device · h"), theme.warning())),
            many => parts.push((
                format!("{} devices unpaired this one", many.len()),
                theme.warning(),
            )),
        }
        match fleet.connection() {
            Connection::Live => {}
            Connection::Connecting => parts.push(("connecting".into(), theme.muted())),
            Connection::Reconnecting => {
                parts.push(("reconnecting to amux".into(), theme.warning()));
            }
        }
        match away.as_slice() {
            [] => {}
            [one] => parts.push((format!("{one} away"), theme.muted())),
            many => parts.push((format!("{} devices away", many.len()), theme.muted())),
        }
        match crate::devices::fresh(fleet) {
            0 => {}
            1 => parts.push(("• new device · h".into(), theme.attention())),
            many => parts.push((format!("• {many} new devices · h"), theme.attention())),
        }
        if working > 0 {
            parts.push((format!("{working} working"), theme.muted()));
        }
        if need > 0 {
            parts.push((
                format!("{need} need{} you", if need == 1 { "s" } else { "" }),
                theme.attention(),
            ));
        }
        let usage = usage_screen::status(&self.usage, theme);
        let usage_width = usage
            .as_ref()
            .map_or(0, |(words, _)| text::str_width(words));
        let joined = |parts: Vec<(String, Style)>| {
            let mut right = Line::default();
            for (i, (words, style)) in parts.into_iter().enumerate() {
                if i > 0 {
                    right.spans.push(Span::styled(" · ", theme.muted()));
                }
                right.spans.push(Span::styled(words, style));
            }
            right
        };
        // Usage goes first in the row and is the first to give way.
        let with_usage = joined(usage.into_iter().chain(parts.iter().cloned()).collect());
        let used = text::line_width(&line) + text::line_width(&with_usage) + 2 + MARGIN;
        let mut spots = Vec::new();
        if usage_width > 0 && used <= width {
            let from = width - MARGIN - text::line_width(&with_usage);
            let key = Hit::Key(plain_key(KeyCode::Char(USAGE_KEY)));
            spots.push((Some((from, from + usage_width)), key));
            place_right(&mut line, with_usage, width);
        } else {
            place_right(&mut line, joined(parts), width);
        }
        (Laid { line, spots }, None)
    }

    fn draft_top(&self, width: usize, theme: Theme) -> Line<'static> {
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut line, "amux", theme.emphasis(), width);
        push(&mut line, "  new agent", theme.muted(), width);
        line
    }

    /// The list's lines for `room` rows, scrolled to keep the highlight in
    /// view after a key moved it.
    #[allow(clippy::too_many_arguments)]
    fn list(
        &mut self,
        items: &[Item],
        now_ms: i64,
        width: usize,
        room: usize,
        height: u16,
        theme: Theme,
    ) -> (Vec<Laid>, Option<Line<'static>>) {
        let targets = Self::targets(items);
        let selected = self.settle(&targets);
        let roomy = height >= ROOMY;
        let mut laid: Vec<Laid> = Vec::new();
        // The lines the highlight covers, and the lines scrolling keeps in
        // view with it: a highlighted heading brings its section along, so
        // opening one shows what it holds.
        let mut highlight = (0, 0);
        let mut in_view = (0, 0);
        let mut section_open = false;
        let mut rename_line = None;
        for item in items {
            let start = laid.len();
            match item {
                Item::Ask(ask) => {
                    let target = Target::Ask(ask.token.clone());
                    let chosen = selected == target;
                    let name = crate::pair::peer_name(ask);
                    let mut line = control_lead(chosen, theme);
                    pad_to(&mut line, HEAD_COL);
                    push(&mut line, "●", theme.attention(), width);
                    pad_to(&mut line, MARK_COL);
                    let words = if ask.answered {
                        format!("Waiting for {name}")
                    } else {
                        format!("{name} wants to pair")
                    };
                    let ink = theme.attention().add_modifier(Modifier::BOLD);
                    push(&mut line, words, ink, width);
                    let digits = format!(" · {}", ui_view::pairing_digits(ask.number));
                    push(&mut line, digits, theme.muted(), width);
                    let to = text::line_width(&line);
                    laid.push(Laid {
                        line: tint(line, chosen, width, theme),
                        spots: vec![(Some((HEAD_COL, to)), Hit::Row(target))],
                    });
                }
                Item::New => {
                    // A control, not a card: highlighted, its words brighten
                    // rather than the row filling in, and only the words
                    // answer the mouse.
                    let chosen = selected == Target::New;
                    let (mark, words) = if chosen {
                        (theme.emphasis(), theme.emphasis())
                    } else {
                        (theme.faint(), theme.muted())
                    };
                    // Laid out like a heading: the `+` on the screen's left
                    // edge with the top line and the headings' arrows, the
                    // words on the column the headings' labels use.
                    let mut line = control_lead(chosen, theme);
                    pad_to(&mut line, HEAD_COL);
                    push(&mut line, "+", mark, width);
                    pad_to(&mut line, MARK_COL);
                    push(&mut line, "New Agent", words, width);
                    let to = text::line_width(&line);
                    laid.push(Laid {
                        line: tint(line, chosen, width, theme),
                        spots: vec![(Some((HEAD_COL, to)), Hit::Row(Target::New))],
                    });
                }
                Item::Heading(section, count, folded) => {
                    // A fold marker, the label, its count, and a faint rule
                    // to the right edge, so a section's end is visible at a
                    // glance. The label lines up with the rows' marks.
                    // Like "+ New Agent", a control: highlighted, the marker
                    // and label brighten, and only they answer the mouse.
                    let target = Target::Section(*section);
                    let chosen = selected == target;
                    let mut line = control_lead(chosen, theme);
                    pad_to(&mut line, HEAD_COL);
                    let marker = if *folded { "▸" } else { "▾" };
                    let (marker_style, label) = match (chosen, section) {
                        (true, _) => (theme.emphasis(), theme.emphasis()),
                        (false, SectionKind::NeedsYou) => (
                            theme.faint(),
                            theme.attention().add_modifier(Modifier::BOLD),
                        ),
                        (false, _) => (theme.faint(), theme.muted().add_modifier(Modifier::BOLD)),
                    };
                    push(&mut line, marker, marker_style, width);
                    pad_to(&mut line, MARK_COL);
                    push(&mut line, section_words(*section), label, width);
                    let to = text::line_width(&line);
                    push(&mut line, format!(" {count} "), theme.faint(), width);
                    let end = width.saturating_sub(MARGIN);
                    let rule = end.saturating_sub(text::line_width(&line));
                    push(&mut line, "─".repeat(rule), theme.hairline(), width);
                    laid.push(Laid {
                        line: tint(line, chosen, width, theme),
                        spots: vec![(Some((HEAD_COL, to)), Hit::Row(target))],
                    });
                }
                Item::Finish(left) => {
                    // Quiet, as a control under "+ New Agent": faint until
                    // highlighted.
                    let chosen = selected == Target::Finish;
                    let (mark, words) = if chosen {
                        (theme.emphasis(), theme.emphasis())
                    } else {
                        (theme.faint(), theme.faint())
                    };
                    let mut line = control_lead(chosen, theme);
                    pad_to(&mut line, HEAD_COL);
                    push(&mut line, "○", mark, width);
                    pad_to(&mut line, MARK_COL);
                    push(
                        &mut line,
                        format!("Finish setting up ({left})"),
                        words,
                        width,
                    );
                    let to = text::line_width(&line);
                    laid.push(Laid {
                        line: tint(line, chosen, width, theme),
                        spots: vec![(Some((HEAD_COL, to)), Hit::Row(Target::Finish))],
                    });
                }
                Item::Card(at) => {
                    let chosen = selected == Target::Card(*at);
                    let (mark, words) = if chosen {
                        (theme.emphasis(), theme.emphasis())
                    } else {
                        (theme.faint(), theme.muted())
                    };
                    let said = match self.cards.get(*at) {
                        Some(ui_view::HomeCard::TryFromPhone { phone }) => {
                            format!("Start one from {phone}: open amux there and tap +")
                        }
                        Some(ui_view::HomeCard::Trial { days }) => {
                            format!(
                                "Try Pro free for {days} days: your agents on your phone, on any network"
                            )
                        }
                        None => String::new(),
                    };
                    let mut line = control_lead(chosen, theme);
                    pad_to(&mut line, HEAD_COL);
                    push(&mut line, "◇", mark, width);
                    pad_to(&mut line, MARK_COL);
                    push(&mut line, said, words, width);
                    let to = text::line_width(&line);
                    laid.push(Laid {
                        line: tint(line, chosen, width, theme),
                        spots: vec![(Some((HEAD_COL, to)), Hit::Row(Target::Card(*at)))],
                    });
                }
                Item::Gap => blank(&mut laid),
                Item::Space => laid.push(Laid::default()),
                Item::Note(words) => {
                    let mut line = Line::default();
                    pad_to(&mut line, NAME_COL);
                    push(&mut line, *words, theme.muted(), width);
                    laid.push(Laid::plain(line));
                }
                Item::Agent { row, flat } => {
                    let chosen = selected == Target::Agent(row.card.agent.clone());
                    let renaming = match &self.overlay {
                        Some(Overlay::Rename { agent, editor }) if *agent == row.card.agent => {
                            Some(editor)
                        }
                        _ => None,
                    };
                    if let Some(editor) = renaming {
                        rename_line = Some((laid.len(), NAME_COL + editor.cursor_chars()));
                    }
                    let mut lines =
                        agent_lines(row, chosen, renaming, now_ms, width, theme, &self.place);
                    if *flat {
                        lines.truncate(1);
                    }
                    laid.extend(lines);
                    if roomy && !flat {
                        blank(&mut laid);
                    }
                }
            }
            let is_selected = match item {
                Item::New => selected == Target::New,
                Item::Ask(ask) => selected == Target::Ask(ask.token.clone()),
                Item::Finish(_) => selected == Target::Finish,
                Item::Card(at) => selected == Target::Card(*at),
                Item::Heading(section, ..) => selected == Target::Section(*section),
                Item::Agent { row, .. } => selected == Target::Agent(row.card.agent.clone()),
                _ => false,
            };
            if is_selected {
                highlight = (start, laid.len());
                in_view = highlight;
            }
            if matches!(item, Item::Agent { .. }) && section_open {
                in_view.1 = laid.len();
            }
            if let Item::Heading(section, ..) = item {
                section_open = selected == Target::Section(*section);
            }
        }
        while laid
            .last()
            .is_some_and(|laid| laid.spots.is_empty() && laid.line.spans.is_empty())
        {
            laid.pop();
        }
        pad_highlight(&mut laid, highlight, width, theme);
        let highlighted = highlight;
        let highlight = in_view;
        if self.reveal {
            if highlight.0 < self.top {
                self.top = highlight.0;
            } else if highlight.1 > self.top + room {
                // Never scroll the highlight's own first line out of view.
                self.top = (highlight.1 - room).min(highlight.0);
            }
            // The first rows sit under "+ New Agent" and a heading: keep
            // those in view with them.
            if targets.iter().position(|t| *t == selected).unwrap_or(0) <= 1 {
                self.top = 0;
            }
            self.reveal = false;
        }
        self.top = self.top.min(laid.len().saturating_sub(room));
        self.rename_at = rename_line
            .filter(|(line, _)| (self.top..self.top + room).contains(line))
            .map(|(line, col)| (col, line - self.top));
        let mut shown: Vec<Laid> = laid.into_iter().skip(self.top).take(room).collect();
        // A card's padding shows only with its card.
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
        // A highlight on the first shown row has no blank line of the list's
        // above it, so its upper edge goes in the one the caller lays there.
        let edge_above = (highlighted.1 > highlighted.0 && highlighted.0 == self.top)
            .then(|| highlight_edge("▄", width, theme))
            .flatten();
        (shown, edge_above)
    }

    /// The composer of a new agent's chat, boxed, with what the agent will
    /// be on its bottom edge. Returns the lines and the cursor as (column,
    /// line).
    fn composer(
        &self,
        fleet: &FleetState,
        width: usize,
        height: usize,
        theme: Theme,
    ) -> (Vec<Laid>, Option<(usize, usize)>) {
        let place = &self.place;
        let inner = width - 2 * MARGIN - 4;
        let (mut body, (row, col)) = editor_lines(
            &self.draft.editor,
            "What should the new agent work on?",
            inner,
            theme,
        );
        // The box already says where to type, so the composer's own edge
        // mark becomes a prompt.
        for (i, line) in body.iter_mut().enumerate() {
            if let Some(first) = line.spans.first_mut() {
                *first = Span::styled(if i == 0 { "› " } else { "  " }, theme.muted());
            }
        }
        let most = (height / COMPOSER_SHARE).saturating_sub(2).max(1);
        let skip = body.len().saturating_sub(most).min(row);
        let edge = theme.muted();
        let mut out = Vec::new();
        let mut top = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut top, "╭", edge, width);
        push(&mut top, "─".repeat(width - 2 * MARGIN - 2), edge, width);
        push(&mut top, "╮", edge, width);
        out.push(Laid::plain(top));
        for line in body.into_iter().skip(skip).take(most) {
            let mut boxed = Line::from(Span::raw(" ".repeat(MARGIN)));
            push(&mut boxed, "│ ", edge, width);
            boxed.spans.extend(line.spans);
            pad_to(&mut boxed, width - MARGIN - 1);
            push(&mut boxed, "│", edge, width);
            out.push(Laid::plain(boxed));
        }
        // What the agent will be, on the bottom edge: what runs it, where it
        // works, and on which machine. Each item is a click target, lit
        // as a chip under the pointer.
        let setup = self.draft.setup.clone().unwrap_or_else(|| place.setup());
        let mut groups = setup.edge(fleet);
        let room = (width - 2 * MARGIN - 2).saturating_sub(6);
        let measure = |groups: &Vec<Vec<(Setting, String)>>| {
            groups
                .iter()
                .map(|group| {
                    group.iter().map(|(_, w)| text::str_width(w)).sum::<usize>()
                        + 3 * group.len().saturating_sub(1)
                })
                .sum::<usize>()
                + 3 * groups.len().saturating_sub(1)
        };
        // Too long for the edge: the folder shortens in the middle first,
        // then the name at its end, since the model and the permission are
        // what the person is about to start the agent with. Still too long,
        // the mode drops, then the model, then the permission (ctrl+s
        // still reaches them), but never what Shift+Tab steps: a key whose
        // effect nothing shows is a setting changed blind.
        for shortened in [Setting::Folder, Setting::Name] {
            let over = measure(&groups).saturating_sub(room);
            if over == 0 {
                break;
            }
            for group in &mut groups {
                for (item, words) in group.iter_mut() {
                    if *item == shortened {
                        let keep = text::str_width(words).saturating_sub(over).max(12);
                        *words = if shortened == Setting::Folder {
                            text::ellipsize_middle(words, keep)
                        } else {
                            text::ellipsize(words, keep)
                        };
                    }
                }
            }
        }
        let stepped = if setup.cycles() == Some("mode") {
            Setting::Mode
        } else {
            Setting::Permission
        };
        for dropped in [Setting::Mode, Setting::Model, Setting::Permission] {
            if dropped != stepped && measure(&groups) > room {
                for group in &mut groups {
                    group.retain(|(item, _)| *item != dropped);
                }
                groups.retain(|group| !group.is_empty());
            }
        }
        let label = measure(&groups);
        let rule = (width - 2 * MARGIN - 2).saturating_sub(label + 3);
        let mut bottom = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut bottom, "╰", edge, width);
        push(&mut bottom, "─".repeat(rule.max(1)), edge, width);
        push(&mut bottom, " ", edge, width);
        let mut spots = Vec::new();
        for (g, group) in groups.into_iter().enumerate() {
            if g > 0 {
                push(&mut bottom, " │ ", edge, width);
            }
            for (i, (item, words)) in group.into_iter().enumerate() {
                if i > 0 {
                    push(&mut bottom, " · ", edge, width);
                }
                let from = text::line_width(&bottom);
                let ink = if self.draft.hover == Some(item) {
                    theme.chip()
                } else {
                    theme.text()
                };
                push(&mut bottom, words, ink, width);
                spots.push((Some((from, text::line_width(&bottom))), Hit::Setting(item)));
            }
        }
        push(&mut bottom, " ─", edge, width);
        pad_to(&mut bottom, width - MARGIN - 1);
        push(&mut bottom, "╯", edge, width);
        out.push(Laid {
            line: bottom,
            spots,
        });
        let cursor = (!self.draft.starting).then_some((MARGIN + 2 + col, 1 + row - skip));
        (out, cursor)
    }

    /// The bottom line: an open question or a notice when there is one,
    /// else the keys for what is highlighted. Returns the cursor's column
    /// while the rename field has the keys.
    /// `section_folded`: the highlighted section heading's section is
    /// folded.
    fn hint_line(
        &self,
        footer: Option<Line<'static>>,
        width: usize,
        theme: Theme,
        section_folded: bool,
    ) -> (Laid, Option<usize>) {
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        let key = |code| Hit::Key(plain_key(code));
        let hints: Vec<(&str, &str, Hit)> = match &self.overlay {
            // Renaming in place: only its keys, or why the name will not do.
            Some(Overlay::Rename { editor, .. }) => {
                if let Some(problem) = wire::agent_name_problem(editor.text().trim()) {
                    // The way out stays on the line; the reason gives way,
                    // a whole word at a time.
                    let room = width.saturating_sub(MARGIN + text::str_width(" · esc cancel"));
                    push(
                        &mut line,
                        text::ellipsize_words(&crate::words::name_problem(problem), room),
                        theme.warning(),
                        width,
                    );
                    push(&mut line, " · ", theme.muted(), width);
                    vec![("esc", "cancel", key(KeyCode::Esc))]
                } else {
                    vec![
                        ("enter", "save", key(KeyCode::Enter)),
                        ("esc", "cancel", key(KeyCode::Esc)),
                    ]
                }
            }
            // A modal carries its own keys.
            Some(Overlay::Confirm { .. }) => return (Laid::plain(line), None),
            Some(Overlay::Devices(_) | Overlay::Pair { .. } | Overlay::AddMachine { .. }) => {
                return (Laid::plain(line), None);
            }
            None if footer.is_some() => {
                // The app's words start with their own margin.
                let footer = footer.unwrap_or_default();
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
            None if self.draft.open && self.draft.starting => {
                push(&mut line, "starting the agent…", theme.muted(), width);
                return (Laid::plain(line), None);
            }
            None if self.draft.open => match (self.draft.flyover_hints(), self.draft.prefix) {
                (Some(hints), _) => hints
                    .into_iter()
                    .map(|(keys, action)| {
                        let code = match keys {
                            "enter" => KeyCode::Enter,
                            "esc" => KeyCode::Esc,
                            "tab" => KeyCode::Tab,
                            "←" => KeyCode::Left,
                            "ctrl+x" => {
                                let remove =
                                    KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL);
                                return (keys, action, Hit::Key(remove));
                            }
                            _ => KeyCode::Down,
                        };
                        (keys, action, key(code))
                    })
                    .collect(),
                // In the edge's order; the worktree, not on the edge until
                // it is on, gives way first.
                (None, true) => {
                    let setup = self.draft.setup.as_ref();
                    let offers = |item| setup.is_none_or(|setup| setup.offers(item));
                    // p opens the permission and the mode, as many as the
                    // agent has.
                    let permission = setup
                        .and_then(Setup::controls_words)
                        .unwrap_or("permission");
                    [
                        ("n", "name", Setting::Name),
                        ("a", "agent", Setting::Kind),
                        ("m", "model", Setting::Model),
                        ("e", "effort", Setting::Effort),
                        ("p", permission, Setting::Permission),
                        ("d", "folder", Setting::Folder),
                        ("h", "device", Setting::Host),
                        ("w", "workspace", Setting::Worktree),
                    ]
                    .into_iter()
                    .filter(|(_, _, item)| offers(*item))
                    .map(|(letter, words, _)| {
                        let code = KeyCode::Char(letter.chars().next().unwrap_or(' '));
                        (letter, words, key(code))
                    })
                    .chain([("esc", "back", key(KeyCode::Esc))])
                    .collect()
                }
                (None, false) => {
                    let mut hints = vec![
                        ("enter", "start", key(KeyCode::Enter)),
                        (
                            "ctrl+s",
                            "settings",
                            Hit::Key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)),
                        ),
                    ];
                    // Shift+Tab is named only where it steps something.
                    if let Some(stepped) = self.draft.setup.as_ref().and_then(|s| s.cycles()) {
                        hints.push(("shift+tab", stepped, key(KeyCode::BackTab)));
                    }
                    hints.push(("esc", "back", key(KeyCode::Esc)));
                    hints
                }
            },
            None if self.filtering => vec![
                ("enter", "keep", key(KeyCode::Enter)),
                ("esc", "clear", key(KeyCode::Esc)),
                ("↑↓", "move", key(KeyCode::Down)),
            ],
            None => {
                let mut hints = match &self.selected {
                    Some(Target::Ask(_)) => vec![("enter", "answer", key(KeyCode::Enter))],
                    Some(Target::New) => vec![("enter", "start", key(KeyCode::Enter))],
                    Some(Target::Finish) => vec![
                        ("enter", "finish", key(KeyCode::Enter)),
                        ("x", "dismiss", key(KeyCode::Char('x'))),
                    ],
                    Some(Target::Card(at))
                        if matches!(self.cards.get(*at), Some(ui_view::HomeCard::Trial { .. })) =>
                    {
                        vec![
                            ("enter", "see the trial", key(KeyCode::Enter)),
                            ("x", "dismiss", key(KeyCode::Char('x'))),
                        ]
                    }
                    Some(Target::Card(_)) => vec![("x", "dismiss", key(KeyCode::Char('x')))],
                    Some(Target::Section(_)) if section_folded => {
                        vec![("enter", "show", key(KeyCode::Enter))]
                    }
                    Some(Target::Section(_)) => vec![("enter", "hide", key(KeyCode::Enter))],
                    _ => vec![("enter", "open", key(KeyCode::Enter))],
                };
                if self.needle().is_some() {
                    hints.push(("esc", "clear filter", key(KeyCode::Esc)));
                } else {
                    hints.push(("/", "filter", key(KeyCode::Char('/'))));
                }
                if !matches!(self.selected, Some(Target::New)) {
                    hints.push(("n", "new", key(KeyCode::Char('n'))));
                }
                hints.push(("?", "keys", key(KeyCode::Char('?'))));
                hints
            }
        };
        // `? keys` is last and the first to go.
        let pairs: Vec<(&str, &str)> = hints.iter().map(|(key, word, _)| (*key, *word)).collect();
        let room = width.saturating_sub(MARGIN + text::line_width(&line));
        let spots = text::push_hints(&mut line, &pairs, room, theme)
            .into_iter()
            .map(|(at, columns)| (Some(columns), hints[at].2.clone()))
            .collect();
        (Laid { line, spots }, None)
    }
}

/// What a settle cuts short, when anything: its turn under way, its
/// background jobs and its subagents ("is working and has 2 background
/// jobs and 1 subagent").
fn close_cuts(warning: &ui_view::SettleWarning) -> Option<String> {
    let jobs = |n: u32| format!("{n} background job{}", if n == 1 { "" } else { "s" });
    let subs = |n: u32| format!("{n} subagent{}", if n == 1 { "" } else { "s" });
    Some(match warning.cuts_summary? {
        ui_view::SettleCuts::Working => "is working".to_owned(),
        ui_view::SettleCuts::WorkingAndJobs { jobs: j } => {
            format!("is working and has {}", jobs(j))
        }
        ui_view::SettleCuts::WorkingAndSubagents { subagents: s } => {
            format!("is working and has {}", subs(s))
        }
        ui_view::SettleCuts::WorkingAndBoth {
            jobs: j,
            subagents: s,
        } => format!("is working and has {} and {}", jobs(j), subs(s)),
        ui_view::SettleCuts::NeedsYou => "needs you mid-turn".to_owned(),
        ui_view::SettleCuts::NeedsYouAndJobs { jobs: j } => {
            format!("needs you mid-turn and has {}", jobs(j))
        }
        ui_view::SettleCuts::NeedsYouAndSubagents { subagents: s } => {
            format!("needs you mid-turn and has {}", subs(s))
        }
        ui_view::SettleCuts::NeedsYouAndBoth {
            jobs: j,
            subagents: s,
        } => format!("needs you mid-turn and has {} and {}", jobs(j), subs(s)),
        ui_view::SettleCuts::Jobs { jobs: j } => format!("has {}", jobs(j)),
        ui_view::SettleCuts::Subagents { subagents: s } => format!("has {}", subs(s)),
        ui_view::SettleCuts::JobsAndSubagents {
            jobs: j,
            subagents: s,
        } => format!("has {} and {}", jobs(j), subs(s)),
    })
}

/// What asking before a delete says: the delete, then, while its host is
/// asked, that it is checking; when the agent's workspace goes with it,
/// that the worktree goes with its uncommitted changes and what becomes of
/// its branch; and when the host could not be asked, that a worktree with
/// changes stays.
fn delete_sentences(name: &str, warning: Option<&DeleteWarning>) -> Vec<String> {
    let mut sentences = vec![format!("Delete {name} and its history?")];
    let goes = match warning {
        None => return sentences,
        Some(DeleteWarning::Checking) => {
            sentences.push("Checking whether its worktree goes too\u{2026}".to_owned());
            return sentences;
        }
        Some(DeleteWarning::Unknown) => {
            sentences.push(
                "Its worktree could not be checked: if one goes too, it stays on disk \
                 while it has uncommitted changes."
                    .to_owned(),
            );
            return sentences;
        }
        Some(DeleteWarning::Goes(goes)) => {
            sentences.push(match goes.uncommitted {
                Some(totals) => format!(
                    "Its worktree goes too, with {} uncommitted {} (+{} \u{2212}{}).",
                    totals.files,
                    if totals.files == 1 { "file" } else { "files" },
                    totals.added,
                    totals.removed
                ),
                None => "Its worktree goes too.".to_owned(),
            });
            goes
        }
    };
    if let Some(branch) = branch_sentence(goes) {
        sentences.push(branch);
    }
    sentences
}

/// What a delete does to the workspace's branch: the host deletes one with
/// no commits of its own and keeps any other. When the host could not count
/// them, words true either way.
fn branch_sentence(goes: &ui_state::WorkspaceGoes) -> Option<String> {
    let branch = goes.branch.as_ref()?;
    Some(match goes.branch_commits {
        Some(0) => format!("The branch {branch} goes too, since nothing was committed to it."),
        Some(1) => format!("The branch {branch} keeps its 1 commit."),
        Some(commits) => format!("The branch {branch} keeps its {commits} commits."),
        None => format!("The branch {branch} stays if anything was committed to it."),
    })
}

/// Whether confirming a delete agrees to lose uncommitted changes: only
/// when the warning drawn named them.
fn discards(shown: Option<&DeleteWarning>) -> bool {
    shown.is_some_and(DeleteWarning::discards)
}

/// What the settle window asks: what settling cuts short ("desk-1 is
/// working and has 2 background jobs and 1 subagent. Settling stops it
/// now."), else the plain question; then whether a message resumes it, or
/// that settling ends its conversation for good when nothing can.
fn close_sentence(fleet: &FleetState, agent: &AgentKey, name: &str) -> String {
    let warning = ui_view::settle_warning(fleet, agent).unwrap_or_default();
    let ends = "It can't be resumed, so settling ends its conversation for good.";
    match (close_cuts(&warning), warning.ends_for_good()) {
        (Some(cuts), false) => format!("{name} {cuts}. Settling stops it now."),
        (Some(cuts), true) => format!("{name} {cuts}. Settling stops it now. {ends}"),
        (None, true) => format!("Settle {name}? {ends}"),
        // A provider subagent takes no messages, so nothing resumes it.
        (None, false) if warning.provider_subagent => format!("Settle {name}?"),
        (None, false) => format!("Settle {name}? A message resumes it."),
    }
}

/// Home's part of the key help.
pub fn help_rows() -> Vec<(&'static str, String)> {
    vec![
        ("Home", String::new()),
        (
            "j / k, ↑ / ↓",
            "move; the mouse highlights what it is over".into(),
        ),
        ("enter, click", "open the chat".into()),
        (
            "/",
            "filter by name, agent, folder or device; esc clears".into(),
        ),
        (
            "n",
            "new agent: its first prompt, then enter".into(),
        ),
        (
            "ctrl+s then a letter",
            "a new agent's name, model, effort, folder, device, agent".into(),
        ),
        ("→ / ←, space", "show or hide a family's agents".into()),
        ("r", "rename, in place".into()),
        (
            "x",
            "settle (a message resumes it), or delete once settled; asks before cutting work short or deleting".into(),
        ),
        ("p", "pin to the top, or unpin".into()),
        ("h", "devices".into()),
        (
            "u",
            "usage: what is left of each subscription, and what the agents used".into(),
        ),
        (
            ",",
            "settings: this device, repositories, chats, usage counts, the account".into(),
        ),
        (
            "b",
            "report a problem: mark the screen, write a note".into(),
        ),
        ("q", "quit to the shell; agents keep running".into()),
    ]
}

/// What home needs from the app that is not the fleet's.
#[derive(Debug, Default)]
pub struct Place {
    /// The host whose daemon this client talks to.
    pub local_host: Vec<u8>,
    /// This build's version, compared with the daemon's.
    pub version: String,
    /// Where a new agent works, as the person would write it.
    pub working_dir: String,
}

impl Place {
    /// A new agent's setup before the person changes any of it.
    fn setup(&self) -> Setup {
        Setup::defaults(&self.working_dir, &self.local_host)
    }
}

/// Half a line of the highlight's tint above and below it, drawn with half
/// blocks into the blank lines around the row, so the highlighted row reads
/// as a card with room around its words. Where rows are packed with no
/// blank line between them, the highlight stays flat.
fn pad_highlight(laid: &mut Vec<Laid>, (start, end): (usize, usize), width: usize, theme: Theme) {
    let Some(surface) = theme.row_surface().and_then(|style| style.bg) else {
        return;
    };
    if end <= start {
        return;
    }
    let is_blank = |laid: &Laid| laid.spots.is_empty() && laid.line.spans.is_empty();
    // The range may take in the blank line laid after a row.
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
        // The list's last row: its lower edge is a line of its own.
        None => laid.push(Laid::plain(edge("▀"))),
        Some(_) => {}
    }
}

/// Half a line of the highlight's tint across the tint's own extent, the
/// outer margin on each side.
fn edge_line(glyph: &str, surface: Color, width: usize) -> Line<'static> {
    Line::from(vec![
        Span::raw(" ".repeat(MARGIN)),
        Span::styled(
            glyph.repeat(width.saturating_sub(2 * MARGIN)),
            Style::default().fg(surface),
        ),
    ])
}

/// The highlight's edge, or nothing in a theme without a row surface.
fn highlight_edge(glyph: &str, width: usize, theme: Theme) -> Option<Line<'static>> {
    let surface = theme.row_surface().and_then(|style| style.bg)?;
    Some(edge_line(glyph, surface, width))
}

/// One blank line, unless the list already ends in one.
fn blank(laid: &mut Vec<Laid>) {
    let ends_blank = laid
        .last()
        .is_some_and(|last| last.spots.is_empty() && last.line.spans.is_empty());
    if !ends_blank {
        laid.push(Laid::default());
    }
}

/// Places `right` against the right margin, or drops it when it would
/// touch what is already on the line.
fn place_right(line: &mut Line<'static>, right: Line<'static>, width: usize) {
    let used = text::line_width(line);
    let need = text::line_width(&right);
    if need == 0 || used + 2 + need + MARGIN > width {
        return;
    }
    pad_to(line, width - MARGIN - need);
    line.spans.extend(right.spans);
}

/// A highlightable line's first cells: blank, or `›` at the heading column
/// when the terminal gave no ground to tint.
fn lead(chosen: bool, theme: Theme) -> Line<'static> {
    let mut line = Line::default();
    if chosen && theme.row_surface().is_none() {
        pad_to(&mut line, HEAD_COL);
        line.spans.push(Span::styled("›", theme.text()));
    }
    line
}

/// A control's first cells ("+ New Agent", a section heading), which
/// highlight as an agent row does: tinted where the terminal gave a ground
/// to tint, else marked. The control's own glyph holds the heading column,
/// so its `›` sits in the margin before it.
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

/// The highlighted row's tint, from the outer margin on one side to the
/// outer margin on the other. Every highlightable line starts with at least
/// a margin of blank padding, so the tint's start is taken from that.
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

/// An agent's mark, for the few states worth one: it needs you, it failed,
/// it is done and you have not looked, or it is at work. An agent at rest has
/// none, nor has one with something still running in the background, which
/// will go on by itself. A live agent on a host out of reach is only as it
/// last said, so its mark is as faint as its words.
fn mark(row: &FleetRow, theme: Theme) -> (&'static str, Style) {
    match row.card.state {
        RowState::NeedsYou => ("●", theme.attention()),
        RowState::Exited(ExitCause::Failed(_)) => ("●", theme.error()),
        RowState::Working | RowState::Starting => ("⋯", theme.muted()),
        _ if row.card.done => ("✓", theme.bright()),
        RowState::HostAway | RowState::HostOffline => ("○", theme.faint()),
        _ => (" ", theme.faint()),
    }
}

/// Whether a row's name reads quieter: all but one that needs you, or that
/// finished something you have not seen.
fn quiet(row: &FleetRow) -> bool {
    row.card.state != RowState::NeedsYou && !row.card.unseen
}

/// What an ask asks, in a line: the command, the file, the question.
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

/// What stops an agent, or what it asks, as its row says it.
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
    }
}

/// A row's second line in words and ink, or None when there is nothing to
/// say (starting, or nothing known yet).
fn second_words(
    line: &SecondLine,
    row: &FleetRow,
    now_ms: i64,
    theme: Theme,
) -> Option<(String, Style)> {
    // A stop the person gave while the host was out of reach waits to be
    // sent; `x` takes it back.
    if row.card.close_held {
        let host = match row.card.host.as_str() {
            "" => "its device",
            host => host,
        };
        return Some((
            format!("settle held · it goes when {host} is back · x cancels"),
            theme.warning(),
        ));
    }
    Some(match line {
        // What it asks is the most important line on home.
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
        // The Settled heading already says what a settled agent is.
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

/// An agent's lines. The first: its mark, its name, and faint what runs it
/// and where (see `where_it_runs`), with `[x]` at the right of the
/// highlighted row. The second says what its state calls for in the agent's own words (see `ui_view::SecondLine`),
/// a subagent's question standing in for its own when one waits on the
/// person; never its state again in words. Ink follows importance: an ask
/// and the name of an agent with news read brightest, every other name and
/// the second line grey, and where it runs faint.
fn agent_lines(
    row: &FleetRow,
    chosen: bool,
    renaming: Option<&Editor>,
    now_ms: i64,
    width: usize,
    theme: Theme,
    place: &Place,
) -> Vec<Laid> {
    let card = &row.card;
    let target = Target::Agent(card.agent.clone());
    // Text sits a margin inside the card's edge, on the right as on the left.
    let end = width - 2 * MARGIN;

    let mut first = lead(chosen, theme);
    let mut spots = vec![(None, Hit::Row(target.clone()))];
    pad_to(&mut first, MARK_COL);
    let (glyph, glyph_style) = mark(row, theme);
    first.spans.push(Span::styled(glyph, glyph_style));
    pad_to(&mut first, NAME_COL);
    // The right edge: on the highlighted row its `[x]`.
    // A settled provider subagent is not deleted on its own, so it offers
    // no `[x]`.
    let closable = !(card.native && card.filing == wire::Filing::Closed);
    let right = if chosen && closable { CLOSE } else { "" };
    let right_at = end.saturating_sub(text::str_width(right));
    let elsewhere = (card.agent.host != place.local_host && !card.host.is_empty())
        .then_some(card.host.as_str());
    let room = right_at.saturating_sub(NAME_COL + 2);
    // Renaming, the name is a field in its own place, underlined.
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
            // It has no folder: it works in its parent's.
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
    if chosen && closable {
        first.spans.push(Span::styled(right, theme.text()));
        spots.push((Some((right_at, end)), Hit::Close(card.agent.clone())));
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
    vec![first, Laid::row(tint(second, chosen, width, theme), target)]
}

#[cfg(test)]
mod tests {
    use super::where_it_runs;

    /// Short of room, a folder gives way at its own separators, whichever
    /// slash it was written with: a Windows host's folder shown anywhere is
    /// cut at its backslashes, as a Unix one is at its slashes.
    #[test]
    fn a_folder_gives_way_at_the_separators_it_was_written_with() {
        assert_eq!(
            where_it_runs("Claude", r"D:\work\src\amux", None, 20),
            r"Claude · …\src\amux"
        );
        assert_eq!(
            where_it_runs("Claude", r"D:\work\src\amux\", None, 13),
            "Claude · amux"
        );
        assert_eq!(
            where_it_runs("Claude", "/srv/work/src/amux", None, 19),
            "Claude · …/src/amux"
        );
        assert_eq!(
            where_it_runs("Claude", "/srv/work/src/amux/", None, 13),
            "Claude · amux"
        );
    }
}
