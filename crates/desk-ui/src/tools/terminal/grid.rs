//! A terminal's cells, as one thing that takes the keyboard.
//!
//! The core keeps the screen and the history; the grid keeps what is only
//! the reader's: how far back they are, what they selected, and what an
//! input method has not finished. Rows are counted from the first of the
//! history on, so a selection stays on its words as more is printed.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use app_core::Act;
use app_core::kit::{ChatId, Shared};
use app_core::terminals::{
    TerminalCaptureOf, TerminalCopyOf, TerminalCursorShape, TerminalCursorView, TerminalKeyPress,
    TerminalLine, TerminalLines, TerminalLink, TerminalLinkKind, TerminalMarkView,
    TerminalNamedKey, TerminalPoint, TerminalScreenView, TerminalSelection, TerminalsAct, stopped,
};
use gui::brush::Brush;
use gui::color::Shade;
use gui::edit::{Given, Writing};
use gui::el::{Came, Filling, Id, Item, Kept, Offer, Stands, Told};
use gui::geom::{Point, Rect, point, rect};
use gui::layout::Shop;
use gui::text::{Lines, Paragraph, span};
use gui::window::accesskit::{Action, ActionData, CustomAction, Node, Role};
use gui::window::{
    Ask, Button, Cursor, Edit, Input, Key, KeyPress, Modifiers, Press, Selection, Time, Typing,
};

use super::boxes::Curves;
use super::rows::{Cells, Row, under};
use crate::Do;
use crate::ansi::{FAILED, INK, lifted};
use crate::theme::*;

/// The room beside the cells, where commands are marked.
pub const GUTTER: f32 = 16.0;
const MARK: Shade = Shade::hex(0xC6C6CC, 0x48484C);
const WASH: Shade = Shade::hex(0x0071C2, 0x3B90DF).alpha(64, 82);
const BLINK: Duration = Duration::from_millis(550);
/// How often a row goes by while a selection is dragged past an edge.
const PULL: Duration = Duration::from_millis(50);
/// How far up the command that printed a row is looked for.
const LOOKS: u64 = 4000;

/// What the grid is described with.
pub struct Grid {
    pub chat: ChatId,
    pub screen: TerminalScreenView,
    pub lines: TerminalLines,
    /// Of its letters, in points.
    pub size: f32,
    pub dark: bool,
}

/// What is typed, on its way to the core. An input method sees only what it
/// has not finished: a terminal has no words to go back to.
#[derive(Default)]
struct Typed {
    writing: RefCell<Writing>,
    /// How much of it the core has, in bytes.
    taken: Cell<usize>,
    /// Where the cursor's cell is, in pixels.
    place: Cell<Rect>,
    /// Moves with that.
    moved: Cell<u64>,
}

impl Typed {
    fn composing(&self) -> String {
        let writing = self.writing.borrow();
        let range = writing.composing();
        range.map_or(String::new(), |range| writing.words()[range].to_owned())
    }

    /// What was finished since it was last asked.
    fn take(&self) -> String {
        let mut writing = self.writing.borrow_mut();
        let composing = writing.composing();
        let end = composing
            .as_ref()
            .map_or(writing.words().len(), |it| it.start);
        let from = self.taken.replace(end).min(end);
        let said = writing.words()[from..end].to_owned();
        if composing.is_none() && !writing.words().is_empty() {
            let moved = writing.words_moved;
            *writing = Writing::new(Given::default());
            writing.words_moved = moved + 1;
            self.taken.set(0);
        }
        said
    }
}

impl Typing for Typed {
    fn len(&self) -> usize {
        let writing = self.writing.borrow();
        writing.units(writing.words().len())
    }

    fn words(&self, range: Range<usize>) -> String {
        let writing = self.writing.borrow();
        let start = writing.bytes(range.start);
        let end = writing.bytes(range.end).max(start);
        writing.words()[start..end].to_owned()
    }

    fn selection(&self) -> Selection {
        self.writing.borrow().selection()
    }

    fn composing(&self) -> Option<Range<usize>> {
        let writing = self.writing.borrow();
        let range = writing.composing()?;
        Some(writing.units(range.start)..writing.units(range.end))
    }

    fn place(&self, _: Range<usize>) -> Rect {
        self.place.get()
    }

    fn nearest(&self, _: Point) -> usize {
        0
    }

    fn replace(&self, range: Option<Range<usize>>, with: &str) {
        self.writing.borrow_mut().typed(range, with.to_owned());
    }

    fn compose(&self, range: Option<Range<usize>>, with: &str, selected: Range<usize>) {
        self.writing.borrow_mut().compose(range, with, selected);
    }

    fn recompose(&self, _: Range<usize>) {}

    fn finish(&self) {
        self.writing.borrow_mut().finish();
    }

    fn select(&self, _: Selection) {}

    fn raw(&self) -> bool {
        true
    }
}

/// The button is down.
#[derive(Clone, Copy)]
struct Drag {
    from: TerminalPoint,
    /// It selects. Until it leaves the cell it began in it is a click.
    selects: bool,
    /// Something was selected, which the press let go of.
    lets_go: bool,
    pulled: Time,
}

pub struct GridKept {
    said: Grid,
    /// The history read back to, by its rows.
    history: HashMap<u64, Shared<TerminalLine>>,
    /// Its cells, at the size they were measured at.
    cells: Option<Cells>,
    /// As it was last laid out.
    at: Rect,
    stands: Stands,
    /// How many columns and rows the core was last told.
    told: Option<(u32, u32)>,
    /// The row at the top while they are back in the history. None while it
    /// follows what is printed.
    back_at: Option<u64>,
    reading: Option<(u64, u64)>,
    selection: Option<TerminalSelection>,
    drag: Option<Drag>,
    /// A double click asked the core for the word there, which is selected
    /// once it answers.
    asked_word: bool,
    pointer: Point,
    /// The link a press would open, and its row.
    over: Option<(u64, TerminalLink)>,
    /// Of a wheel, what does not make a row yet.
    wheel: f32,
    typed: Rc<Typed>,
    composing: Option<(String, Lines)>,
    has_keys: bool,
    /// Since when the cursor stands where it does.
    still_since: Time,
    lit: bool,
    /// What the core is to hear that no input of its own said.
    news: Vec<TerminalsAct>,
    rows: HashMap<u64, (Shared<TerminalLine>, Row)>,
    curves: Curves,
    /// The letter under the cursor.
    under: Row,
    other: bool,
}

impl Filling<Do> for Grid {
    type Kept = GridKept;

    fn make(&self) -> GridKept {
        let mut kept = GridKept {
            said: self.again(),
            history: HashMap::new(),
            cells: None,
            at: Rect::default(),
            stands: Stands::default(),
            told: None,
            back_at: None,
            reading: None,
            selection: None,
            drag: None,
            asked_word: false,
            pointer: Point::default(),
            over: None,
            wheel: 0.0,
            typed: Rc::default(),
            composing: None,
            has_keys: false,
            still_since: Time::ZERO,
            lit: true,
            news: Vec::new(),
            rows: HashMap::new(),
            curves: Curves::default(),
            under: Row::default(),
            other: true,
        };
        kept.read_back();
        kept.tell_appearance();
        kept
    }

    fn update(&self, kept: &mut GridKept) {
        let was = std::mem::replace(&mut kept.said, self.again());
        let (was, now) = (was, &kept.said);
        if (&was.screen, was.size) == (&now.screen, now.size)
            && was.dark == now.dark
            && was.lines.is(&now.lines)
        {
            return;
        }
        kept.other = true;
        if kept.asked_word && now.screen.held != was.screen.held {
            kept.asked_word = false;
            kept.selection = now.screen.held.and_then(|held| held.word);
        }
        if now.screen.cursor != was.screen.cursor {
            kept.still_since = kept.stands.now;
        }
        let (dark, size) = (now.dark != was.dark, now.size != was.size);
        if was.screen.history != now.screen.history {
            kept.read_back();
        }
        if dark {
            kept.tell_appearance();
        }
        if size {
            kept.cells = None;
        }
        if kept.back_at.is_some_and(|top| top >= kept.scrollback()) {
            kept.back_at = None;
        }
    }
}

impl Grid {
    fn again(&self) -> Self {
        Self {
            chat: self.chat.clone(),
            screen: self.screen.clone(),
            lines: self.lines.clone(),
            ..*self
        }
    }
}

impl GridKept {
    fn view(&self) -> u64 {
        self.said.screen.view
    }

    fn does(&self, act: TerminalsAct) -> Do {
        Act::Terminals(self.said.chat.clone(), act).into()
    }

    fn read_back(&mut self) {
        let lines = self.said.screen.history.iter();
        let lines = lines.map(|line| (line.row, Shared::new(line.clone())));
        self.history = lines.collect();
    }

    fn tell_appearance(&mut self) {
        let (view, dark) = (self.view(), self.said.dark);
        self.news.push(TerminalsAct::Appearance { view, dark });
    }

    // The screen and its history.

    fn scrollback(&self) -> u64 {
        self.said.screen.scrollback
    }

    fn cells(&self) -> Cells {
        self.cells.expect("measured before it is asked")
    }

    /// How many rows there is room to show.
    fn shown(&self) -> u64 {
        ((self.at.height / self.cells().tall).floor() as u64).max(1)
    }

    /// The top row while it follows: the screen's first, or far enough down
    /// it for the cursor to show where there is less room than it has rows.
    fn follows_at(&self) -> u64 {
        let (long, shown) = (self.said.lines.len() as u64, self.shown());
        let Some(over) = long.checked_sub(shown) else {
            return self.scrollback();
        };
        let cursor = self.said.screen.cursor;
        let cursor = cursor.map_or(long.saturating_sub(1), |it| u64::from(it.line));
        self.scrollback() + over.min((cursor + 1).saturating_sub(shown))
    }

    fn top(&self) -> u64 {
        self.back_at.unwrap_or_else(|| self.follows_at())
    }

    fn line(&self, row: u64) -> Option<&Shared<TerminalLine>> {
        match row.checked_sub(self.scrollback()) {
            Some(on) => self.said.lines.get(on as usize),
            None => self.history.get(&row),
        }
    }

    /// Goes on by so many rows, or back where they are below zero. History
    /// that comes into sight is asked for.
    fn scroll(&mut self, by: i64) {
        let newest = self.follows_at();
        let to = self.top().saturating_add_signed(by).min(newest);
        self.back_at = (to < newest).then_some(to);
        self.other = true;
        let asks = self.back_at.map(|first| (first, self.shown()));
        if let Some((first, count)) = asks.filter(|_| asks != self.reading) {
            self.reading = asks;
            let view = self.view();
            self.news.push(TerminalsAct::Read { view, first, count });
        }
    }

    /// What is typed goes to the screen, and the reader with it.
    fn follows_again(&mut self) {
        (self.selection, self.back_at) = (None, None);
        self.still_since = self.stands.now;
        self.other = true;
    }

    /// The command that a row belongs to, and the row it is marked on.
    fn command(&self, row: u64) -> Option<(u64, &TerminalMarkView)> {
        let rows = (row.saturating_sub(LOOKS)..=row).rev();
        let mut lines = rows.map_while(|row| Some((row, self.line(row)?)));
        lines.find_map(|(row, line)| Some((row, line.mark.as_ref()?)))
    }

    fn link(&self, at: TerminalPoint) -> Option<&TerminalLink> {
        let mut links = self.line(at.row)?.links.iter();
        links.find(|link| (link.column..link.column + link.cells).contains(&at.column))
    }

    fn last_column(&self) -> u32 {
        self.said.screen.cols.max(1) - 1
    }

    /// The cell at a place, or the nearest one.
    fn cell_at(&self, at: Point) -> TerminalPoint {
        let cells = self.cells();
        let down = ((at.y - self.at.y) / cells.tall).max(0.0) as u64;
        let across = ((at.x - self.at.x - GUTTER) / cells.wide).max(0.0) as u32;
        TerminalPoint {
            row: self.top() + down.min(self.shown() - 1),
            column: across.min(self.last_column()),
        }
    }

    /// The cursor, and how many rows down it shows.
    fn cursor_shown(&self) -> Option<(TerminalCursorView, u64)> {
        let cursor = self.said.screen.cursor?;
        let row = self.scrollback() + u64::from(cursor.line);
        let down = row.checked_sub(self.top())?;
        (down < self.shown()).then_some((cursor, down))
    }

    /// Where a cell that shows is.
    fn place(&self, column: u32, down: u64) -> Rect {
        let cells = self.cells();
        rect(
            self.at.x + GUTTER + column as f32 * cells.wide,
            self.at.y + down as f32 * cells.tall,
            cells.wide,
            cells.tall,
        )
    }

    fn blinks(&self) -> bool {
        let asks = self.said.screen.cursor.is_some_and(|it| it.blinking);
        asks && self.in_front() && !self.stands.still
    }

    fn in_front(&self) -> bool {
        self.stands.focused && self.stands.active
    }

    fn holds_link_key(&self, held: Modifiers) -> bool {
        match self.stands.command {
            true => held.command,
            false => held.control,
        }
    }

    // Keys.

    fn key(&mut self, press: &KeyPress, came: &mut Came<Do>) {
        let mac = self.stands.command;
        let held = press.modifiers;
        let own = match mac {
            true => held.command && !held.shift,
            false => held.control && held.shift && !held.alt,
        };
        let back = held.shift && !held.control && !held.alt && !self.said.screen.alt_screen;
        let page = self.shown().saturating_sub(1).max(1) as i64;
        let edit = match press.key {
            Key::Char('k') if own => return self.clear(came),
            Key::Char('c') if own && !mac => Edit::Copy,
            Key::Char('v') if own && !mac => Edit::Paste,
            Key::Char('a') if own && !mac => Edit::SelectAll,
            Key::Insert if back => Edit::Paste,
            Key::PageUp if back => return self.scroll(-page),
            Key::PageDown if back => return self.scroll(page),
            Key::Menu => return self.menu_by_keys(came),
            Key::F(10) if held.shift => return self.menu_by_keys(came),
            _ => return self.send(press, came),
        };
        let more = self.edit(edit);
        came.actions.extend(more.actions);
        came.asks.extend(more.asks);
    }

    fn send(&mut self, press: &KeyPress, came: &mut Came<Do>) {
        let Modifiers {
            shift,
            control,
            alt,
            command,
        } = press.modifiers;
        if command {
            return;
        }
        let press = match (named(press.key), press.key) {
            (Some(key), _) => TerminalKeyPress::Named {
                key,
                shift,
                control,
                alt,
                command,
            },
            (None, Key::Char(sign)) if control || alt => TerminalKeyPress::Chord {
                character: match shift {
                    true => shifted(sign),
                    false => sign,
                }
                .to_string(),
                shift,
                control,
                alt,
                command,
            },
            (None, Key::Space) if control || alt => TerminalKeyPress::Chord {
                character: " ".to_owned(),
                shift,
                control,
                alt,
                command,
            },
            _ => return,
        };
        self.follows_again();
        let view = self.view();
        came.actions
            .push(self.does(TerminalsAct::Key { view, press }));
    }

    fn clear(&mut self, came: &mut Came<Do>) {
        self.follows_again();
        came.actions.push(self.clears());
    }

    /// As a shell has it, by Control-L.
    fn clears(&self) -> Do {
        let press = TerminalKeyPress::Chord {
            character: "l".to_owned(),
            shift: false,
            control: true,
            alt: false,
            command: false,
        };
        let view = self.view();
        self.does(TerminalsAct::Key { view, press })
    }

    // The pointer.

    fn down(&mut self, press: &Press, now: Time, came: &mut Came<Do>) {
        let at = self.cell_at(press.at);
        self.pointer = press.at;
        self.other = true;
        if press.button == Button::Second {
            came.menu = Some((self.menu(at), press.at));
            return;
        }
        if press.button != Button::Main {
            return;
        }
        let view = self.view();
        if self.holds_link_key(press.modifiers)
            && let Some(link) = self.link(at).cloned()
        {
            came.actions
                .push(self.does(TerminalsAct::OpenLink { view, link }));
            return;
        }
        let lets_go = self.selection.take().is_some();
        self.drag = None;
        match press.clicks {
            0 | 1 => {
                self.drag = Some(Drag {
                    from: at,
                    selects: false,
                    lets_go,
                    pulled: now,
                });
            }
            // What a word is on the screen is the core's to say.
            2 => {
                self.asked_word = true;
                came.actions
                    .push(self.does(TerminalsAct::Hold { view, at }));
            }
            _ => {
                self.selection = Some(TerminalSelection {
                    start: TerminalPoint { column: 0, ..at },
                    end: TerminalPoint {
                        column: self.last_column(),
                        ..at
                    },
                });
            }
        }
    }

    fn drag_on(&mut self) {
        let end = self.cell_at(self.pointer);
        if let Some(drag) = &mut self.drag
            && (drag.selects || drag.from != end)
        {
            drag.selects = true;
            let start = drag.from;
            self.selection = Some(TerminalSelection { start, end });
            self.other = true;
        }
    }

    /// Which way a drag past an edge goes on.
    fn pulls(&self) -> Option<i64> {
        self.drag.filter(|drag| drag.selects)?;
        match self.pointer.y {
            y if y < self.at.y => Some(-1),
            y if y > self.at.bottom() => Some(1),
            _ => None,
        }
    }

    fn up(&mut self, press: &Press, came: &mut Came<Do>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if drag.selects || drag.lets_go {
            return;
        }
        let at = self.cell_at(press.at);
        let marked = self.command(at.row).filter(|(row, _)| *row == at.row);
        if press.at.x < self.at.x + GUTTER
            && let Some((row, mark)) = marked
        {
            came.menu = Some((self.of_command(row, mark), press.at));
            return;
        }
        // Back in the history there is nothing being typed.
        let line = at.row.checked_sub(self.scrollback());
        if let (None, Some(line)) = (self.back_at, line) {
            let tap = TerminalsAct::Tap {
                view: self.view(),
                line: line as u32,
                column: at.column,
            };
            came.actions.push(self.does(tap));
        }
    }

    /// The wheel goes to a program that takes the mouse, or has the whole
    /// screen; otherwise it goes back through the history.
    fn wheel(&mut self, at: Point, by: f32, came: &mut Came<Do>) {
        self.wheel += by / self.cells().tall;
        let rows = self.wheel.trunc();
        self.wheel -= rows;
        if rows == 0.0 {
            return;
        }
        if !self.said.screen.mouse && !self.said.screen.alt_screen {
            self.scroll(-(rows as i64));
            return;
        }
        let at = self.cell_at(at);
        let wheel = TerminalsAct::Wheel {
            view: self.view(),
            up: rows > 0.0,
            line: at.row.saturating_sub(self.scrollback()) as u32,
            column: at.column,
        };
        for _ in 0..rows.abs() as u32 {
            came.actions.push(self.does(wheel.clone()));
        }
    }

    // Menus.

    fn item(&self, name: &str, act: TerminalsAct) -> Item<Do> {
        plain(name, Offer::Ready(self.does(act)))
    }

    fn sends(&self) -> bool {
        self.said.screen.send_screen.ready().is_some()
    }

    fn sending(&self, name: &str, of: TerminalCaptureOf) -> Option<Item<Do>> {
        let view = self.view();
        let send = TerminalsAct::Send { view, of };
        self.sends().then(|| self.item(name, send))
    }

    fn of_command(&self, row: u64, mark: &TerminalMarkView) -> Vec<Item<Do>> {
        let copy = Offer::Ready(Do::Copy(mark.command.clone()));
        let mut items = vec![
            plain("Copy Command", copy),
            self.item("Copy Output", self.copies_output(row)),
        ];
        items.extend(self.sending("Send to Chat", TerminalCaptureOf::Command { row }));
        items
    }

    fn copies_output(&self, row: u64) -> TerminalsAct {
        TerminalsAct::Copy {
            view: self.view(),
            of: TerminalCopyOf::Output { row },
        }
    }

    fn menu(&self, at: TerminalPoint) -> Vec<Item<Do>> {
        let mut menu = Vec::new();
        if let Some(link) = self.link(at) {
            let name = match link.kind {
                TerminalLinkKind::Url => "Open Link",
                TerminalLinkKind::Path => "Open File",
            };
            let (view, link) = (self.view(), link.clone());
            menu.push(self.item(name, TerminalsAct::OpenLink { view, link }));
            menu.push(Item::Line);
        }
        let edit = |name: &str, edit| Item::Edit {
            name: name.to_owned(),
            edit,
            on: true,
            shortcut: None,
        };
        if let Some(it) = self.selection {
            menu.push(edit("Copy", Edit::Copy));
            let (first, last) = (it.start.row.min(it.end.row), it.start.row.max(it.end.row));
            let rows = TerminalCaptureOf::Rows { first, last };
            menu.extend(self.sending("Send Selected Lines to Chat", rows));
            menu.push(Item::Line);
        } else if let Some((row, mark)) = self.command(at.row)
            && !mark.command.is_empty()
        {
            menu.push(plain(&mark.command, Offer::Off(String::new())));
            menu.extend(self.of_command(row, mark));
            menu.push(Item::Line);
        }
        menu.push(edit("Paste", Edit::Paste));
        menu.extend(self.sending("Send Screen to Chat", TerminalCaptureOf::Screen));
        menu.push(plain("Clear", Offer::Ready(self.clears())));
        menu
    }

    /// The same, by the key for it: about what is at the cursor.
    fn menu_by_keys(&mut self, came: &mut Came<Do>) {
        let (cursor, down) = match self.cursor_shown() {
            Some((cursor, down)) => (cursor.column, down),
            None => (0, 0),
        };
        let at = TerminalPoint {
            row: self.top() + down,
            column: cursor,
        };
        let place = self.place(cursor, down);
        came.menu = Some((self.menu(at), point(place.x, place.bottom())));
    }

    /// The lines in sight, from the top.
    fn in_sight(&self) -> impl DoubleEndedIterator<Item = &Shared<TerminalLine>> {
        (self.top()..self.top() + self.shown()).filter_map(|row| self.line(row))
    }

    /// What somebody who cannot point can do: with the commands in sight,
    /// the last first, and the links.
    fn aside(&self) -> Vec<(String, TerminalsAct)> {
        let view = self.view();
        let lines = || self.in_sight().rev();
        let marked = lines().filter_map(|line| Some((line.row, line.mark.as_ref()?)));
        let commands = marked.flat_map(|(row, mark)| {
            let of = TerminalCaptureOf::Command { row };
            let send = (
                format!("Send “{}” to Chat", mark.command),
                TerminalsAct::Send { view, of },
            );
            let copy = (
                format!("Copy the output of “{}”", mark.command),
                self.copies_output(row),
            );
            [self.sends().then_some(send), Some(copy)]
        });
        let mut all: Vec<_> = commands.flatten().collect();
        for link in lines().flat_map(|line| line.links.iter().rev()) {
            let name = format!("Open “{}”", link.target);
            if all.iter().all(|(its, _)| *its != name) {
                let link = link.clone();
                all.push((name, TerminalsAct::OpenLink { view, link }));
            }
        }
        all
    }

    // Drawing.

    /// What is selected on a row, from which column to which.
    fn washed(&self, row: u64) -> Option<Range<u32>> {
        let it = self.selection?;
        let place = |at: TerminalPoint| (at.row, at.column);
        let (start, end) = match place(it.start) <= place(it.end) {
            true => (it.start, it.end),
            false => (it.end, it.start),
        };
        if !(start.row..=end.row).contains(&row) {
            return None;
        }
        let from = if row == start.row { start.column } else { 0 };
        let filled = self.line(row).and_then(|line| line.spans.last());
        let filled = filled.map_or(0, |last| last.column + last.cells);
        // One wholly selected ends with its words, and a cell for the line
        // break a copy has there.
        let to = match row == end.row {
            true => end.column + 1,
            false => filled.max(from) + 1,
        };
        Some(from..to)
    }

    fn make_rows(&mut self, shop: &mut Shop) {
        let cells = self.cells();
        let mut were = std::mem::take(&mut self.rows);
        for row in self.top()..self.top() + self.shown() {
            let Some(line) = self.line(row).cloned() else {
                continue;
            };
            let made = were.remove(&row).filter(|(was, _)| was.is(&line));
            let made = made.unwrap_or_else(|| {
                let made = Row::of(&line, &cells, &mut shop.fonts);
                (line, made)
            });
            self.rows.insert(row, made);
        }
        let words = self.typed.composing();
        self.composing = (!words.is_empty()).then(|| {
            let said = Paragraph::of(vec![span(words.clone(), cells.set, INK)]);
            let mut shaped = shop.fonts.shape(said);
            let natural = shaped.natural;
            (words, shop.fonts.lines(&mut shaped, natural))
        });
        let place = match self.cursor_shown() {
            Some((cursor, down)) => self.place(cursor.column, down),
            None => self.place(0, 0),
        };
        let place = place * self.stands.scale;
        if self.typed.place.replace(place) != place {
            self.typed.moved.set(self.typed.moved.get() + 1);
        }
    }

    fn paint_mark(&self, mark: &TerminalMarkView, down: u64, brush: &mut Brush) {
        if mark.command.is_empty() {
            return;
        }
        let failed = mark
            .exit_code
            .is_some_and(|code| code != 0 && !stopped(code));
        let row = self.place(0, down);
        let tall = (row.height * 0.6).round();
        let at = rect(
            self.at.x + GUTTER / 2.0 - 2.0,
            row.y + (row.height - tall) / 2.0,
            3.0,
            tall,
        );
        brush.fill(at, [1.5; 4], if failed { FAILED } else { MARK });
    }

    fn paint_cursor(&mut self, shop: &mut Shop, brush: &mut Brush) {
        let cells = self.cells();
        let Some((cursor, down)) = self.cursor_shown() else {
            return;
        };
        let at = self.place(cursor.column, down);
        if let Some((_, lines)) = &self.composing {
            let at = Rect {
                width: lines.size.width,
                ..at
            };
            brush.fill(at, [0.0; 4], CONTENT);
            let base = lines.lines.first().map_or(0.0, |line| line.baseline);
            brush.words(point(at.x, at.y + cells.base - base), lines, None);
            let line = rect(at.x, at.y + cells.base + 2.0, at.width, 1.0);
            brush.fill(line, [0.0; 4], INK);
            return;
        }
        let row = self.scrollback() + u64::from(cursor.line);
        let on = self.line(row).and_then(|line| under(line, cursor.column));
        let (column, count) = on.as_ref().map_or((cursor.column, 1), |it| (it.0, it.1));
        let first = self.place(0, down).at();
        let at = cells.columns(first, column..column + count, self.stands.scale);
        if !self.in_front() {
            // Quiet while the keys go elsewhere.
            let edge = Some((1.0, INK.towards(CONTENT, 0.5)));
            brush.shape(at, [0.0; 4], [Shade::CLEAR; 2], edge);
            return;
        }
        if !self.lit {
            return;
        }
        match cursor.shape {
            TerminalCursorShape::Bar => brush.fill(Rect { width: 2.0, ..at }, [0.0; 4], INK),
            TerminalCursorShape::Underline => {
                let line = rect(at.x, at.bottom() - 2.0, at.width, 2.0);
                brush.fill(line, [0.0; 4], INK);
            }
            TerminalCursorShape::Block => {
                brush.fill(at, [0.0; 4], INK);
                if let Some((.., of)) = on {
                    let ink = lifted(CONTENT, INK);
                    self.under = Row::alone(&of, ink, &cells, &mut shop.fonts);
                    let how = (&cells, self.stands.scale);
                    self.under.paint_words(first, how, &mut self.curves, brush);
                }
            }
        }
    }
}

impl Kept<Do> for GridKept {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        (0.0, 0.0)
    }

    fn height(&mut self, _: &mut Shop, _: f32) -> f32 {
        0.0
    }

    fn settle(&mut self, shop: &mut Shop, at: Rect, stands: &Stands) -> bool {
        let (was, was_at) = (self.stands, self.at);
        (self.stands, self.at) = (*stands, at);
        let measured = self.cells.is_none();
        if measured || was.scale != stands.scale {
            self.rows.clear();
            self.curves.clear();
        }
        let cells = *self
            .cells
            .get_or_insert_with(|| Cells::of(&mut shop.fonts, self.said.size));
        if at.width > 1.0 && at.height > 1.0 {
            let fits = |room: f32, one: f32| ((room / one).floor() as u32).max(1);
            let cols = fits(at.width - 2.0 * GUTTER, cells.wide);
            let rows = fits(at.height - GUTTER, cells.tall);
            if self.told.replace((cols, rows)) != Some((cols, rows)) {
                let view = self.view();
                self.news.push(TerminalsAct::Sized { view, cols, rows });
            }
        }
        if self.has_keys != stands.focused {
            self.has_keys = stands.focused;
            let (view, focused) = (self.view(), stands.focused);
            self.news.push(TerminalsAct::Focus { view, focused });
        }
        if let Some(way) = self.pulls()
            && self.drag.is_some_and(|it| it.pulled + PULL <= stands.now)
        {
            self.scroll(way);
            self.drag_on();
            self.drag = self.drag.map(|drag| Drag {
                pulled: stands.now,
                ..drag
            });
        }
        let over = stands.over.filter(|_| self.holds_link_key(stands.held));
        let over = over.map(|at| self.cell_at(at));
        let over = over.and_then(|at| Some((at.row, self.link(at)?.clone())));
        let beats = stands.now.saturating_sub(self.still_since).as_millis() / BLINK.as_millis();
        let lit = !self.blinks() || beats.is_multiple_of(2);
        let composing = self.composing.as_ref().map_or("", |(words, _)| words);
        let changed = std::mem::take(&mut self.other)
            || measured
            || was_at != at
            || (was.scale, was.focused, was.active)
                != (stands.scale, stands.focused, stands.active)
            || over != self.over
            || lit != self.lit
            || composing != self.typed.composing();
        (self.over, self.lit) = (over, lit);
        if changed {
            self.make_rows(shop);
        }
        changed
    }

    fn paint(&mut self, shop: &mut Shop, _: Rect, brush: &mut Brush) {
        let (cells, scale) = (self.cells(), self.stands.scale);
        let shown: Vec<(u64, u64)> = (self.top()..self.top() + self.shown())
            .enumerate()
            .map(|(down, row)| (down as u64, row))
            .collect();
        for &(down, row) in &shown {
            if let Some((line, made)) = self.rows.get(&row) {
                if let Some(mark) = &line.mark {
                    self.paint_mark(mark, down, brush);
                }
                made.paint_grounds(self.place(0, down).at(), (&cells, scale), brush);
            }
        }
        for &(down, row) in &shown {
            if let Some(columns) = self.washed(row) {
                let at = cells.columns(self.place(0, down).at(), columns, scale);
                brush.fill(at, [0.0; 4], WASH);
            }
        }
        for &(down, row) in &shown {
            let from = self.place(0, down).at();
            if let Some((_, made)) = self.rows.get_mut(&row) {
                let how = (&cells, scale);
                made.paint_words(from, how, &mut self.curves, brush);
            }
        }
        if let Some((row, link)) = &self.over
            && let Some(down) = row.checked_sub(self.top())
        {
            let from = self.place(link.column, down);
            let wide = cells.wide * link.cells as f32;
            let line = rect(from.x, from.y + cells.base + 2.0, wide, 1.0);
            brush.fill(line, [0.0; 4], INK);
        }
        self.paint_cursor(shop, brush);
    }

    fn input(&mut self, input: &Input, at: Rect, now: Time) -> Came<Do> {
        let mut came = Came::default();
        self.at = at;
        if self.cells.is_none() {
            return came;
        }
        match input {
            Input::Down(press) => self.down(press, now, &mut came),
            Input::Moved(to) => {
                self.pointer = *to;
                self.drag_on();
            }
            Input::Up(press) if press.button == Button::Main => self.up(press, &mut came),
            Input::Scroll(scroll) => self.wheel(scroll.at, scroll.by.y, &mut came),
            Input::Key(press) => self.key(press, &mut came),
            Input::Pasted(clip) => {
                if let Some(text) = clip.text.clone().filter(|text| !text.is_empty()) {
                    self.follows_again();
                    let view = self.view();
                    let paste = TerminalsAct::Paste { view, text };
                    came.actions.push(self.does(paste));
                }
            }
            Input::Access(request) => {
                // Another command may have come since it was offered: one no
                // longer there does nothing.
                if let Some(ActionData::CustomAction(id)) = request.data {
                    let mut offered = self.aside().into_iter();
                    let asked = offered.find(|aside| action_id(aside) == id);
                    came.actions.extend(asked.map(|(_, act)| self.does(act)));
                }
            }
            _ => {}
        }
        came
    }

    fn edit(&mut self, edit: Edit) -> Came<Do> {
        let mut came = Came::default();
        let view = self.view();
        match edit {
            Edit::Copy => {
                let copies = self.selection.map(|selection| TerminalsAct::Copy {
                    view,
                    of: TerminalCopyOf::Selection { selection },
                });
                came.actions.extend(copies.map(|act| self.does(act)));
            }
            Edit::Paste => came.asks.push(Ask::Paste),
            Edit::SelectAll => {
                let last = self.scrollback() + (self.said.lines.len() as u64).saturating_sub(1);
                self.selection = Some(TerminalSelection {
                    start: TerminalPoint { row: 0, column: 0 },
                    end: TerminalPoint {
                        row: last,
                        column: self.last_column(),
                    },
                });
                self.other = true;
            }
            _ => {}
        }
        came
    }

    fn drain(&mut self) -> Vec<Do> {
        let text = self.typed.take();
        if !text.is_empty() {
            self.follows_again();
            let press = TerminalKeyPress::Text { text };
            let view = self.view();
            self.news.push(TerminalsAct::Key { view, press });
        }
        let news = std::mem::take(&mut self.news);
        news.into_iter().map(|act| self.does(act)).collect()
    }

    fn has_news(&self) -> bool {
        !self.news.is_empty()
    }

    /// What was being composed stands as typed.
    fn leave(&mut self) {
        self.typed.finish();
        self.drag = None;
        if std::mem::take(&mut self.has_keys) {
            let (view, focused) = (self.view(), false);
            self.news.push(TerminalsAct::Focus { view, focused });
        }
    }

    fn takes_keys(&self) -> bool {
        true
    }

    fn takes_key(&self, press: &KeyPress) -> bool {
        // On the Mac Command is the app's, but for clearing the screen.
        let clears = press.key == Key::Char('k') && self.stands.command;
        !press.modifiers.command || clears
    }

    /// Where shortcuts are made with Control, those with a letter are the
    /// shell's before the app's.
    fn keeps_key(&self, press: &KeyPress) -> bool {
        let held = press.modifiers;
        if self.stands.command || held.shift || held.command {
            return false;
        }
        match (held.control, held.alt) {
            (true, false) => match press.key {
                Key::Char(sign) => sign.is_alphabetic() || "[]\\/^_@".contains(sign),
                Key::Tab => false,
                _ => true,
            },
            (false, true) => matches!(press.key, Key::Char(_)),
            _ => false,
        }
    }

    fn typing(&self) -> Option<Rc<dyn Typing>> {
        Some(self.typed.clone())
    }

    fn now(&self) -> (u64, u64) {
        let writing = self.typed.writing.borrow();
        (writing.words_moved, self.typed.moved.get())
    }

    fn cursor(&self) -> Option<Cursor> {
        self.over.as_ref().map(|_| Cursor::Hand)
    }

    fn wakes(&self, now: Time) -> Option<Time> {
        let pulls = self.pulls().and(self.drag).map(|drag| drag.pulled + PULL);
        let beat = self.blinks().then(|| {
            let gone = now.saturating_sub(self.still_since).as_millis() / BLINK.as_millis();
            self.still_since + BLINK * (gone as u32 + 1)
        });
        pulls.into_iter().chain(beat).min()
    }

    fn role(&self) -> Role {
        Role::Terminal
    }

    fn lines_told(&self, _: Id, field: &mut Node) -> Vec<Told> {
        field.set_value(self.said());
        field.set_description("Control-Tab leaves the terminal");
        let action = |aside: (String, TerminalsAct)| CustomAction {
            id: action_id(&aside),
            description: aside.0,
        };
        let actions: Vec<_> = self.aside().into_iter().map(action).collect();
        if !actions.is_empty() {
            field.set_custom_actions(actions);
            field.add_action(Action::CustomAction);
        }
        Vec::new()
    }

    fn said(&self) -> String {
        let lines: Vec<String> = self.in_sight().map(|line| words(line)).collect();
        lines.join("\n").trim().to_owned()
    }
}

/// What an action is asked for by: what it is about, not where it stands
/// among the others.
fn action_id((name, act): &(String, TerminalsAct)) -> i32 {
    let row = match act {
        TerminalsAct::Send {
            of: TerminalCaptureOf::Command { row },
            ..
        }
        | TerminalsAct::Copy {
            of: TerminalCopyOf::Output { row },
            ..
        } => Some(*row),
        _ => None,
    };
    let mut hasher = DefaultHasher::new();
    (name, row).hash(&mut hasher);
    hasher.finish() as i32
}

/// A line's words, with the room between them and in place of what a program
/// hides.
fn words(line: &TerminalLine) -> String {
    let mut said = String::new();
    let mut at = 0;
    for span in line.spans.iter().filter(|span| !span.invisible) {
        said.extend(std::iter::repeat_n(
            ' ',
            span.column.saturating_sub(at) as usize,
        ));
        said += &span.text;
        at = span.column + span.cells;
    }
    said.truncate(said.trim_end().len());
    said
}

fn plain(name: &str, offer: Offer<Do>) -> Item<Do> {
    Item::Do {
        name: name.to_owned(),
        offer,
        ticked: false,
        shortcut: None,
    }
}

fn named(key: Key) -> Option<TerminalNamedKey> {
    use TerminalNamedKey as Named;
    const NUMBERED: [Named; 12] = [
        Named::F1,
        Named::F2,
        Named::F3,
        Named::F4,
        Named::F5,
        Named::F6,
        Named::F7,
        Named::F8,
        Named::F9,
        Named::F10,
        Named::F11,
        Named::F12,
    ];
    Some(match key {
        Key::Enter => Named::Enter,
        Key::Tab => Named::Tab,
        Key::Backspace => Named::Backspace,
        Key::Escape => Named::Escape,
        Key::Up => Named::Up,
        Key::Down => Named::Down,
        Key::Left => Named::Left,
        Key::Right => Named::Right,
        Key::Home => Named::Home,
        Key::End => Named::End,
        Key::PageUp => Named::PageUp,
        Key::PageDown => Named::PageDown,
        Key::Delete => Named::Delete,
        Key::Insert => Named::Insert,
        Key::F(number) => *NUMBERED.get(usize::from(number).checked_sub(1)?)?,
        Key::Char(_) | Key::Space | Key::Menu => return None,
    })
}

/// The signs Control makes something of that most keyboards have over
/// another: a key is told by what it types with nothing held.
fn shifted(sign: char) -> char {
    match sign {
        '-' => '_',
        '2' => '@',
        '6' => '^',
        '/' => '?',
        sign => sign,
    }
}
