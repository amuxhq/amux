//! An open file: its lines numbered and coloured, its prose as it reads, or
//! the picture it is.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use app_core::files::{
    FileAct, FileAt, FileFind, FileShows, FileView, FilesAct, FilesOf, LineRange,
};
use app_core::kit::{ChatId, KeysTarget};
use app_core::{Act, ByteKey, FieldId, MarkedLines};
use app_desk::CODE_USUAL;
use gui::code::Inks;
use gui::color::Shade;
use gui::el::{
    Align, El, Offer, by_hand, column, layers, maybe, nothing, picture, row, scroll, words,
};
use gui::geom::rect;
use gui::list::{Go, Reading, RowId, Spot, To, list_of};
use gui::paint::Pixels;
use gui::text::span;
use gui::window::{Key, Modifiers};
use ui_format::ProseBlock;

use super::files::{Look, problem_note};
use super::{centre, foot_bar};
use crate::contents::{Code, Found, Line, Lines, Prose, Shown};
use crate::controls::{Tone, icon_button, line_across, small_button, typed_in, waiting};
use crate::fields::{line_field, search_box};
use crate::lines::{Set, line, picked};
use crate::prose::{Leads, part};
use crate::theme::*;
use crate::words::{files as say, offer};
use crate::{Do, icons};

/// Above a file's first line and below its last.
const MARGIN: f32 = 8.0;
/// Behind what a search found, and behind the one gone to.
const FOUND: Shade = Shade::hex(0xF5B83D, 0xE0A20B).alpha(80, 90);
const GONE_TO: Shade = Shade::hex(0xF5B83D, 0xE0A20B).alpha(220, 200);

pub(super) fn body(look: &Look<'_>, file: &FileView) -> El<Do> {
    let shown = |key: &ByteKey| look.drawn.files.shown(key);
    let says =
        |said: String| centre([words(span(said, BODY, SECONDARY)).lines_stand(Align::Middle)]);
    let drawn = match &file.shows {
        FileShows::Reading => waiting(say::LOADING),
        FileShows::Not(why) => problem_note(why, look.device, false, offer(&file.again)),
        FileShows::Empty => says(say::EMPTY.to_owned()),
        FileShows::Nothing => says(say::no_preview(file.size)),
        FileShows::Lines(key) => match shown(key) {
            Some(Shown::Lines(lines)) => code_lines(look, file, key, lines),
            _ => waiting(say::LOADING),
        },
        FileShows::Prose(key) => match shown(key) {
            Some(Shown::Prose(prose)) => reads(look, file, prose),
            _ => waiting(say::LOADING),
        },
        FileShows::Picture { content, .. } => match shown(content) {
            Some(Shown::Picture(pixels)) => drawing(look.of, file, pixels),
            Some(Shown::Not) => says(say::no_preview(file.size)),
            _ => waiting(say::LOADING),
        },
    };
    column([find(look, file), layers([drawn, foot(file)]).grow_down()]).grow_down()
}

/// The functions and types the line at the top is in.
pub(super) fn scope<'a>(look: &Look<'a>, file: &FileView) -> &'a [String] {
    let code = match &file.shows {
        FileShows::Lines(key) => look.drawn.files.code(key),
        _ => None,
    };
    let at = file.left_at.as_ref();
    code.zip(at).map_or(&[], |(code, at)| code.scope(at.row))
}

// --- its lines -----------------------------------------------------------

/// A line with all it shows.
struct Row {
    lines: Arc<Lines>,
    code: Option<Arc<Code>>,
    line: Line,
    set: Set,
    picked: bool,
    change: Change,
    found: Vec<(Range<usize>, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Not,
    Changed,
    /// Lines were taken out before it.
    RemovedBefore,
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        let same = |a: &Option<Arc<Code>>, b: &Option<Arc<Code>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        Arc::ptr_eq(&self.lines, &other.lines)
            && same(&self.code, &other.code)
            && (self.line, self.set, self.picked) == (other.line, other.set, other.picked)
            && (self.change, &self.found) == (other.change, &other.found)
    }
}

fn change(marks: &[MarkedLines], line: u32) -> Change {
    let next = marks.partition_point(|it| it.start <= line);
    match next.checked_sub(1).map(|at| marks[at]) {
        Some(it) if it.count == 0 && it.start == line => Change::RemovedBefore,
        Some(it) if line < it.start + it.count => Change::Changed,
        _ => Change::Not,
    }
}

fn id(line: &Line) -> RowId {
    RowId::of(line.number)
}

fn code_lines(look: &Look<'_>, file: &FileView, key: &ByteKey, lines: &Arc<Lines>) -> El<Do> {
    let last = lines.all.last().map_or(0, |line| line.number);
    let set = Set::of(LOOK.numbers, look.desk.frame.code_size as f32, last);
    let searched = found(look, file, key);
    let code = look.drawn.files.code(key).cloned();
    let value = {
        let (lines, marks, picks) = (lines.clone(), file.marks.clone(), file.picked);
        let searched = searched.clone();
        move |rows: &[Line], at: usize| {
            let line = rows[at];
            let found = searched.iter().flat_map(|(found, gone_to)| {
                let here = found.on(line.number);
                here.map(|(place, number)| (place, Some(number) == *gone_to))
            });
            Row {
                lines: lines.clone(),
                code: code.clone(),
                line,
                set,
                picked: picks.is_some_and(|it| (it.first..=it.last).contains(&line.number)),
                change: change(&marks, line.number),
                found: found.collect(),
            }
        }
    };
    let does = {
        let (of, id) = (look.of.clone(), file.id);
        move |act| Do::from(Act::Files(of.clone(), FilesAct::File(id, act)))
    };
    let (tells, only) = (does.clone(), file.picked);
    let mut list = list_of(
        ("lines", look.of, file.id),
        lines.all.clone(),
        id,
        value,
        one,
    )
    .about(set.tall())
    .pages()
    .go(goes(key, searched.as_ref()))
    .tells(move |reading| {
        let row = |line: &Line| line.number;
        at(&reading, row).map(&tells).into_iter().collect()
    })
    .picks(move |pick| {
        let line = pick.to.number;
        let begins = pick.dragged && pick.from == pick.to;
        // A drag from the one line picked goes on from it; pressed by
        // itself that is let go.
        let has = only
            == Some(LineRange {
                first: line,
                last: line,
            });
        (!(begins && has)).then(|| {
            does(FileAct::Pick {
                line,
                stretch: pick.modifiers.shift || pick.dragged && !begins,
            })
        })
    });
    if let Some(to) = opens_at(file) {
        list = list.starts(move |_| to);
    }
    list.el()
        .pad_xy(0.0, MARGIN)
        .selects()
        .name(file.name.clone())
}

fn one(row: &Row) -> El<Do> {
    let text = row.lines.text(row.line);
    let inks = row.code.as_ref().map(|code| code.inks(&LOOK, row.line));
    let marks = row.found.iter().map(|(place, gone_to)| {
        let shade = if *gone_to { GONE_TO } else { FOUND };
        (place.clone(), shade)
    });
    let marks: Inks = Arc::new(marks.collect());
    let ink = if row.picked { ACCENT } else { TERTIARY };
    let number = Some((row.line.number, ink));
    let shown = line(
        &LOOK,
        row.set,
        number,
        None,
        text,
        inks.unwrap_or_default(),
        marks,
    );
    let shown = match row.picked {
        true => picked(&LOOK, shown),
        false => shown,
    };
    let edge = |from: f32, height: Option<f32>, shade| {
        let mark = column([]).width(3.0).fill(shade);
        let mark = match height {
            Some(height) => mark.height(height),
            None => mark.grow_down(),
        };
        column([mark]).pads([from, 0.0, 0.0, row.set.gutter - 8.0])
    };
    match row.change {
        Change::Not => shown,
        Change::Changed => layers([shown, edge(0.0, None, ADDED).aside()]),
        Change::RemovedBefore => layers([shown, edge(0.0, Some(4.0), REMOVED).aside()]),
    }
}

/// Where a file opens: as its reader left it, or with what leads up to the
/// line it was opened for in sight.
fn opens_at(file: &FileView) -> Option<To> {
    let to = |row: u32, at| To::Row {
        row: RowId::of(row),
        at,
        glides: false,
    };
    match (&file.left_at, &file.opens_at) {
        (Some(left), _) => Some(to(left.row, Spot::Line(left.below as f32))),
        (None, lines) => lines.as_ref().map(|lines| to(lines.first, Spot::Third)),
    }
}

/// Where the reader is, for the core.
fn at<T>(reading: &Reading<'_, T>, row: impl Fn(&T) -> u32) -> Option<FileAct> {
    let row = row(reading.row?);
    let below = reading.below.round() as i32;
    Some(FileAct::At(FileAt { row, below }))
}

// --- finding in it -------------------------------------------------------

/// What was found, and which of it is gone to. What was found for the words
/// before stays in sight until the new ones are answered, with none of it
/// gone to.
fn found(look: &Look<'_>, file: &FileView, key: &ByteKey) -> Option<(Arc<Found>, Option<usize>)> {
    let search = file.search.as_ref()?;
    if search.words.words.text.is_empty() {
        return None;
    }
    let found = look.drawn.files.found(key)?.clone();
    let at = found.at(search.at);
    let at = at.filter(|_| found.answers(&search.words.words.text));
    Some((found, at))
}

fn goes(key: &ByteKey, found: Option<&(Arc<Found>, Option<usize>)>) -> Option<Go> {
    let (found, at) = found?;
    let place = found.places.get((*at)?)?;
    let to = To::Row {
        row: RowId::of(place.0),
        at: Spot::Near,
        glides: false,
    };
    Some(Go::once(("found", key, &found.words, at), to))
}

fn find(look: &Look<'_>, file: &FileView) -> El<Do> {
    let Some(search) = &file.search else {
        return nothing();
    };
    let key = match &file.shows {
        FileShows::Lines(key) => Some(key),
        _ => None,
    };
    let found = key.and_then(|key| found(look, file, key));
    let searching = !search.words.words.text.is_empty();
    let answered = found.filter(|(found, _)| found.answers(&search.words.words.text));
    let hint = answered.as_ref();
    let hint = hint.map(|(found, at)| say::matches(*at, found.count));
    let steps = |on| match &answered {
        Some((_, Some(_))) => {
            let step = FileAct::Find(FileFind::Step(on));
            Offer::Ready(look.act(FilesAct::File(file.id, step)))
        }
        None if searching => Offer::Off("Searching…".to_owned()),
        _ => Offer::Off("Nothing found".to_owned()),
    };
    let step = |on| steps(on).ready().cloned();
    let (of, id) = (look.of.clone(), file.id);
    let typed = move |edit| {
        let find = FileAct::Find(FileFind::Typed(edit));
        Act::Files(of.clone(), FilesAct::File(id, find))
    };
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let command = Modifiers {
        command: look.mac,
        control: !look.mac,
        ..Modifiers::default()
    };
    let back = Modifiers {
        shift: true,
        ..command
    };
    let field = line_field(
        ("find in file", look.of, file.id),
        &search.words,
        BODY,
        typed,
    )
    .on(Key::Down, step(true))
    .on(Key::Up, step(false))
    .on(Key::Enter, step(true))
    .on_held(Key::Enter, shift, step(false))
    .on(Key::Escape, offer(&search.close).ready().cloned())
    .placeholder(say::FIND)
    .el([])
    .name(say::FIND)
    .grow();
    let target = KeysTarget::Field(FieldId::FileSearch(look.of.clone(), file.id));
    let field = typed_in(field, target, look.desk.pages.keys.as_ref());
    let hint = maybe(hint, |hint| {
        words(span(hint, CAPTION, TERTIARY)).lines(1).stiff()
    });
    let steps = |icon, name, keys, held, on| {
        let button = icon_button(
            icon,
            name,
            &crate::words::keys_said(keys, look.mac),
            steps(on),
        );
        button.key(gui::window::Shortcut {
            key: Key::Char('g'),
            modifiers: held,
        })
    };
    column([
        row([
            search_box(field, hint).grow(),
            steps(icons::CHEVRON_UP, "Previous match", "⇧⌘G", back, false),
            steps(icons::CHEVRON_DOWN, "Next match", "⌘G", command, true),
            small_button("Done", Tone::Quiet, offer(&search.close)),
        ])
        .gap(4.0)
        .pad_xy(8.0, 6.0),
        line_across(),
    ])
}

/// What can be done with the lines picked.
fn foot(file: &FileView) -> El<Do> {
    let lines = file
        .picked
        .filter(|_| matches!(file.shows, FileShows::Lines(_)));
    maybe(lines, |lines| {
        foot_bar(
            say::picked(lines),
            offer(&file.let_go).ready().cloned(),
            [
                small_button("Copy", Tone::Quiet, offer(&file.copy)),
                small_button("Add to Message", Tone::Primary, offer(&file.refer)),
            ],
        )
        .level(Align::End)
    })
}

// --- prose and pictures --------------------------------------------------

/// A block of prose, by its place.
#[derive(PartialEq)]
struct Block {
    blocks: Arc<Vec<ProseBlock>>,
    /// How much larger than in a chat.
    scale: f32,
    leads: Rc<Leads>,
    at: usize,
}

fn reads(look: &Look<'_>, file: &FileView, prose: &Prose) -> El<Do> {
    let chat: Option<&ChatId> = match look.of {
        FilesOf::Agent(chat) => Some(chat),
        FilesOf::Device { .. } => None,
    };
    let leads = Rc::new(Leads {
        files: look.of.clone(),
        chat: chat.cloned(),
        preview: chat.and_then(|chat| {
            let previews = look.desk.chats.get(chat)?.previews.as_ref()?;
            previews.device.clone()
        }),
    });
    let blocks = prose.blocks.clone();
    let scale = look.desk.frame.code_size as f32 / CODE_USUAL as f32;
    let value = move |rows: &[u32], at: usize| Block {
        blocks: blocks.clone(),
        scale,
        leads: leads.clone(),
        at: rows[at] as usize - 1,
    };
    let view = |block: &Block| {
        let part = part(&LOOK, &block.blocks, block.at, &block.leads);
        column([column([part])
            .pad_xy(BESIDE, 0.0)
            .grow()
            .most_width(READING_WIDTH + 2.0 * BESIDE)
            .side(Align::Middle)])
        .scaled(block.scale)
    };
    let (of, id) = (look.of.clone(), file.id);
    let mut list = list_of(
        ("prose", look.of, file.id),
        prose.numbers.clone(),
        |at| RowId::of(at),
        value,
        view,
    )
    .pages()
    .tells(move |reading| {
        let at = at(&reading, |at| *at);
        let does = |act| Act::Files(of.clone(), FilesAct::File(id, act)).into();
        at.map(does).into_iter().collect()
    });
    if let Some(to) = opens_at(file) {
        list = list.starts(move |_| to);
    }
    list.el()
        .pads([18.0 * scale, 0.0, 30.0 * scale, 0.0])
        .selects()
        .name(file.name.clone())
}

/// To either side of prose.
const BESIDE: f32 = 20.0;

/// In the middle, as large as it is or as there is room across. Two of its
/// pixels make a point, as on the screens most were taken from.
fn drawing(of: &FilesOf, file: &FileView, pixels: &Arc<Pixels>) -> El<Do> {
    let (wide, tall) = (pixels.width as f32 / 2.0, pixels.height as f32 / 2.0);
    let named = picture(pixels.clone()).name(file.name.clone());
    let shown = by_hand([named], move |room| {
        let width = wide.min(room.width);
        let height = tall * width / wide;
        room.put(0, rect((room.width - width) / 2.0, 0.0, width, height));
        height
    });
    let shown = column([shown.level(Align::Middle)]).pad(16.0);
    scroll(("picture", of, file.id), shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_marked_by_the_change_it_is_in_and_the_one_after_what_was_removed() {
        let marks = [(3, 2, 1), (8, 0, 4)].map(|(start, count, removed)| MarkedLines {
            start,
            count,
            removed,
        });
        let changes = [2, 3, 4, 5, 8, 9].map(|line| change(&marks, line));
        use Change::*;
        assert_eq!(changes, [Not, Changed, Changed, Not, RemovedBefore, Not]);
    }
}
