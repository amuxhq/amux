//! Everything a change touches, over the review: its files under their
//! folders, each opening to the functions and types changed in it, and a
//! search of them all. Whatever is pressed is gone to.

use std::rc::Rc;

use app_core::kit::ChatId;
use app_core::review::{ReviewAct, ReviewHere, ReviewMap, ReviewPageView, SharedFound};
use app_core::{FieldId, FileStatus, LinesChanged};
use gui::el::{El, Offer, column, mark, maybe, nothing, rich, row, words};
use gui::list::{Go, Spot, To, list_of};
use gui::text::{Span, span};
use ui_format::FoundRun;
use ui_parts::found::{said, text};
use ui_parts::map::{At, Is, file_row, files, found, parts};
use ui_parts::{icons, middle, review as say};

use super::does;
use crate::FromApp;
use crate::does::Do;
use crate::fields::Written;
use crate::files::{changes, heading, lit, note, searches};
use crate::foot::over_foot;
use crate::look::*;

/// The room at a file's start for what opens it.
const TWIST: f32 = 40.0;
/// Between the ground of the file being read and the page's edge.
const IN: f32 = 8.0;

pub fn map(id: &ChatId, page: &ReviewPageView, map: &ReviewMap, app: &FromApp) -> El<Do> {
    let given = &page.search.words.text;
    let clear = (!given.is_empty()).then(|| super::act(id, ReviewAct::ClearSearch));
    let field = FieldId::ReviewSearch(id.clone());
    let foot = searches(app.look, &field, clear, nothing(), Offer::Hidden);
    over_foot(app, [Some(foot)], false, |clear| {
        match given.trim().is_empty() {
            true => all(id, page, map, app, clear),
            false => searched(id, page, app, clear),
        }
    })
}

/// The field that searches the changes.
pub fn written(id: &ChatId, page: &ReviewPageView) -> Vec<Written> {
    let field = FieldId::ReviewSearch(id.clone());
    vec![Written::new(field, page.search.clone(), say::SEARCH)]
}

/// A row of the map with all it shows.
struct Row {
    look: Rc<Look>,
    chat: ChatId,
    map: ReviewMap,
    here: Option<ReviewHere>,
    /// What changed in this file is listed under it.
    open: bool,
    is: Is,
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        self.map.is(&other.map)
            && (&self.look, &self.here, self.open, self.is)
                == (&other.look, &other.here, other.open, other.is)
    }
}

fn all(
    id: &ChatId,
    page: &ReviewPageView,
    map: &ReviewMap,
    app: &FromApp,
    clear: [f32; 4],
) -> El<Do> {
    let look = app.look;
    // It comes up at the file being read, and stays where it is after.
    let go = page.here.as_ref().map(|here| {
        let row = file_row(&here.path);
        let to = To::Row {
            row,
            at: Spot::Near,
            glides: false,
        };
        Go::once(row, to)
    });
    let shown = (look.clone(), id.clone(), map.clone(), page.here.clone());
    let opened = page.outlines.clone();
    let value = move |rows: &[At], at: usize| {
        let (look, chat, map, here) = &shown;
        let is = rows[at].1;
        Row {
            look: look.clone(),
            chat: chat.clone(),
            map: map.clone(),
            here: here.clone(),
            open: matches!(is, Is::File(at) if opened.contains(&map[at].path)),
            is,
        }
    };
    let rows = Rc::new(files(map, &page.outlines));
    let list = list_of(("review map", id), rows, |row: &At| row.0, value, one);
    let list = list.about(look.grown(46.0)).go(go);
    list.el().pads(clear).name("Changed files")
}

fn one(row: &Row) -> El<Do> {
    let look = &*row.look;
    match row.is {
        Is::Folder(at) => folder(
            look,
            match parts(&row.map[at].path).0 {
                "" => say::NO_FOLDER,
                folder => folder,
            },
        ),
        Is::File(at) => file(row, at),
        Is::Entry(at, entry) => {
            let file = &row.map[at];
            let it = &file.outline[entry];
            let (word, name) = match look.system {
                System::Iphone => (FAINT, MUTED),
                System::Android => (MUTED, INK),
            };
            let name = span(it.name.clone(), look.detail, name);
            let word =
                (!it.word.is_empty()).then(|| span(format!("{} ", it.word), look.detail, word));
            let name = word.into_iter().chain([struck(name, it.gone)]);
            let changed = lines(it.added, it.removed);
            let name = rich(name.collect::<Vec<_>>()).lines(1).grow();
            line_of(look, [name, changes(look, changed)])
                .pads([4.0, MARGIN, 4.0, IN + TWIST])
                .name(said(&it.scope.join(" › "), "", changed))
                .press(goes(&row.chat, &file.path, Some(&it.target)))
        }
        _ => nothing(),
    }
}

/// Where the files under it are, or the lines found.
fn folder(look: &Look, said: &str) -> El<Do> {
    let set = match look.system {
        System::Iphone => look.caption,
        System::Android => look.detail,
    };
    let said = words(span(said.to_owned(), set, MUTED)).cut_start();
    column([said]).pads([16.0, MARGIN, 4.0, MARGIN])
}

fn file(row: &Row, at: usize) -> El<Do> {
    let look = &*row.look;
    let file = &row.map[at];
    let here = row.here.as_ref().is_some_and(|it| it.path == file.path);
    let height = look.grown(46.0);
    let twist = match file.outline.is_empty() {
        true => column([]).width(TWIST).stiff(),
        false => {
            let icon = match row.open {
                true => icons::CHEVRON_DOWN,
                false => icons::CHEVRON_RIGHT,
            };
            let opens = ReviewAct::Outline {
                path: file.path.clone(),
                open: !row.open,
            };
            let name = match row.open {
                true => format!("Fold {}", file.path),
                false => format!("Open {}", file.path),
            };
            middle(mark(icon, look.grown(16.0), FAINT))
                .size(TWIST, height)
                .stiff()
                .round(CONTROL)
                .held(HELD)
                .name(name)
                .press(does(&row.chat, opens))
        }
    };
    let quiet = file.read || !file.in_change;
    let name = span(
        parts(&file.path).1.to_owned(),
        look.body,
        if quiet { MUTED } else { INK },
    );
    let name = rich(vec![struck(name, file.status == FileStatus::Deleted)]);
    let name = if look.stacks() {
        name
    } else {
        name.lines(1).cut_middle()
    };
    let comments = (file.comments > 0).then(|| {
        let count = span(file.comments.to_string(), look.caption, ACCENT);
        let icon = mark(icons::MESSAGE_SQUARE_TEXT, look.grown(15.0), ACCENT);
        row_of(3.0, [icon, words(count).lines(1)])
    });
    let ends = [
        maybe(file.read.then_some(()), |()| {
            mark(icons::CHECK, look.grown(16.0), FAINT)
        }),
        comments.unwrap_or_else(nothing),
        changes(look, lines(file.added, file.removed)),
    ];
    let ends: Vec<_> = ends.into_iter().filter(|it| !it.is_nothing()).collect();
    let ends = match ends.is_empty() {
        true => nothing(),
        false => row_of(10.0, ends).stiff(),
    };
    let what = match look.stacks() {
        true => column([name, ends]).gap(2.0),
        false => row_of(10.0, [name.grow(), ends]),
    };
    let state = say::state(
        file.status,
        (file.added, file.removed),
        file.comments,
        file.read,
    );
    let what = what
        .least(0.0, height)
        .pads([4.0, MARGIN - IN, 4.0, 0.0])
        .round(CONTROL)
        .held(HELD)
        .name(match &*state {
            "" => file.path.clone(),
            state => format!("{}, {state}", file.path),
        })
        .on(here)
        .press(goes(&row.chat, &file.path, None))
        .grow();
    let both = row_of(0.0, [twist, what]).round(CONTROL);
    let both = if here { both.fill(SUNKEN) } else { both };
    column([both]).pad_xy(IN, 0.0)
}

/// What a search found, a row with all it shows.
struct Hit {
    look: Rc<Look>,
    chat: ChatId,
    found: SharedFound,
    is: Is,
}

impl PartialEq for Hit {
    fn eq(&self, other: &Self) -> bool {
        self.found.is(&other.found) && self.is == other.is && self.look == other.look
    }
}

fn searched(id: &ChatId, page: &ReviewPageView, app: &FromApp, clear: [f32; 4]) -> El<Do> {
    let look = app.look;
    let (rows, _) = found(&page.found);
    let shown = (look.clone(), id.clone(), page.found.clone());
    let value = move |rows: &[At], at: usize| {
        let (look, chat, found) = &shown;
        Hit {
            look: look.clone(),
            chat: chat.clone(),
            found: found.clone(),
            is: rows[at].1,
        }
    };
    // What other words find starts from its first again.
    let key = ("review found", id, page.search.words.text.trim());
    let list = list_of(key, Rc::new(rows), |row: &At| row.0, value, hit);
    let list = list.about(look.grown(48.0)).el();
    list.pads(clear).name("Found in the changes")
}

fn hit(row: &Hit) -> El<Do> {
    let look = &*row.look;
    let named = |name: Vec<Span>, place: &[FoundRun], changed| {
        let place = match place.is_empty() {
            true => nothing(),
            false => rich(lit(place, look.caption, FAINT)).cut_start(),
        };
        let name = column([rich(name).lines(1), place]).gap(2.0).grow();
        line_of(look, [name, changes(look, changed)]).pad_xy(MARGIN, 6.0)
    };
    match row.is {
        Is::Heading(title, count) => heading(look, title, count.map(|count| count.to_string())),
        Is::FoundFile(at) => {
            let file = &row.found.files[at];
            let changed = lines(file.added, file.removed);
            named(lit(&file.name, look.body, INK), &file.folder, changed)
                .name(said(&text(&file.name), &text(&file.folder), changed))
                .press(goes(&row.chat, &file.path, None))
        }
        Is::FoundDefinition(at) => {
            let it = &row.found.definitions[at];
            let changed = lines(it.added, it.removed);
            let word =
                (!it.word.is_empty()).then(|| span(format!("{} ", it.word), look.body, FAINT));
            let name = lit(&it.name, look.body, INK).into_iter();
            let name = name.map(|name| struck(name, it.gone));
            let place = [FoundRun {
                text: it.path.clone(),
                lit: false,
            }];
            named(word.into_iter().chain(name).collect(), &place, changed)
                .name(said(&text(&it.name), &it.path, changed))
                .press(goes(&row.chat, &it.path, Some(&it.target)))
        }
        Is::FoundIn(at) => folder(look, &row.found.lines[at].path),
        Is::FoundLine(at) => {
            let line = &row.found.lines[at];
            let (sign, ink, side) = match line.added {
                true => ("+", ADDED, "Added"),
                false => ("−", REMOVED, "Removed"),
            };
            let sign = words(span(sign, look.small_mono, ink)).lines(1).stiff();
            let said = rich(lit(&line.text, look.small_mono, INK)).lines(1);
            line_of(look, [sign, said.grow()])
                .pad_xy(MARGIN, 4.0)
                .name(format!("{side}: {}", text(&line.text)))
                .press(goes(&row.chat, &line.path, Some(&line.target)))
        }
        Is::Nothing => note(look, say::NOTHING_FOUND),
        Is::Folder(_) | Is::File(_) | Is::Entry(..) => nothing(),
    }
}

fn goes(chat: &ChatId, path: &str, row: Option<&str>) -> Offer<Do> {
    let to = ReviewAct::GoTo {
        path: path.to_owned(),
        row: row.map(str::to_owned),
    };
    does(chat, to)
}

fn lines(added: u32, removed: u32) -> Option<LinesChanged> {
    Some(LinesChanged { added, removed })
}

fn struck(said: Span, gone: bool) -> Span {
    if gone { said.through(MUTED) } else { said }
}

fn row_of(gap: f32, kids: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    row(kids).gap(gap)
}

/// A row to press, as tall as a finger needs.
fn line_of(look: &Look, kids: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    row_of(10.0, kids).least(0.0, look.grown(44.0)).held(HELD)
}
