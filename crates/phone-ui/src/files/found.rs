//! What a search of files found: names, files opened lately, and the lines
//! that hold the words.

use std::rc::Rc;

use app_core::files::{FilesAct, FilesOf, FindAct, FindView, Finder};
use app_core::{FilesFound, FoundFile};
use gui::color::Shade;
use gui::el::{Align, El, Item, Offer, column, nothing, rich, row, words};
use gui::list::list_of;
use gui::text::{Span, Type, span};
use ui_format::FoundRun;
use ui_parts::found::{At, Is, link, listing, said, text};
use ui_parts::look::SEMIBOLD;
use ui_parts::{files as say, icons};

use super::{act, changes, listed, note};
use crate::does::Do;
use crate::look::*;

/// A row with all it shows.
struct Row {
    look: Rc<Look>,
    of: FilesOf,
    at: Finder,
    device: Rc<str>,
    found: app_core::kit::Shared<FilesFound>,
    is: Is,
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        self.found.is(&other.found) && self.is == other.is && self.look == other.look
    }
}

pub fn found(
    look: &Rc<Look>,
    of: &FilesOf,
    device: &str,
    find: &FindView,
    clear: [f32; 4],
) -> El<Do> {
    let words = find.words.words.text.trim();
    let (rows, _) = listing(&find.found, !words.is_empty());
    let shown = (look.clone(), of.clone(), find.at.clone(), Rc::from(device));
    let found = find.found.clone();
    let value = move |rows: &[At], at: usize| {
        let (look, of, finder, device) = &shown;
        Row {
            look: look.clone(),
            of: of.clone(),
            at: finder.clone(),
            device: Rc::clone(device),
            found: found.clone(),
            is: rows[at].1,
        }
    };
    // What other words find starts from its nearest again.
    let key = ("found", of, &find.at, words);
    let list = list_of(key, Rc::new(rows), |row: &At| row.0, value, one);
    let list = list.about(look.grown(48.0)).from_start();
    list.el().pads(clear).name("Found")
}

fn one(row: &Row) -> El<Do> {
    let (look, found) = (&*row.look, &row.found);
    let opens = |path: &str, line| {
        let link = link(path, line);
        Offer::Ready(act(&row.of, FilesAct::Open { link, aside: false }))
    };
    match row.is {
        Is::Heading(title, count) => {
            let count = count.map(|(total, more)| say::count(total, more));
            heading(look, title, count)
        }
        Is::File(at) => named(row, &found.files[at], at == 0),
        Is::Lately(at) => named(row, &found.lately[at], at == 0),
        Is::In(at) => {
            let file = &found.text[at];
            let count = file.lines.len() as u32 + file.more;
            let place = span(file.place.clone(), look.caption, FAINT);
            row_of([
                words(span(file.name.clone(), look.detail.weight(SEMIBOLD), INK)).lines(1),
                words(place).cut_start().grow(),
                words(span(count.to_string(), look.caption, FAINT))
                    .lines(1)
                    .stiff(),
            ])
            .least(0.0, look.least())
            .pads([12.0, MARGIN, 4.0, MARGIN])
            .held(HELD)
            .name(said(&file.name, &file.place, None))
            .press(opens(&file.path, None))
        }
        Is::Line(at, line) => {
            let file = &found.text[at];
            let it = &file.lines[line];
            let number = span(it.line.to_string(), look.small_mono, FAINT);
            row_of([
                words(number)
                    .lines(1)
                    .lines_stand(Align::End)
                    .width(look.grown(NUMBERS))
                    .stiff(),
                runs(&it.runs, look.mono, INK).lines(1).grow(),
            ])
            .gap(12.0)
            .least(0.0, look.grown(44.0).max(look.least()))
            .pad_xy(MARGIN, 4.0)
            .held(HELD)
            .name(text(&it.runs))
            .press(opens(&file.path, Some(it.line)))
        }
        Is::More(at) => {
            let file = &found.text[at];
            let whole = FindAct::Whole(file.path.clone());
            let does = act(&row.of, FilesAct::Find(row.at.clone(), whole));
            let said = span(say::more_lines(file.more), look.detail, MUTED);
            let from = MARGIN + look.grown(NUMBERS) + 12.0;
            row_of([words(said)])
                .least(0.0, look.grown(44.0).max(look.least()))
                .pads([4.0, MARGIN, 4.0, from])
                .held(HELD)
                .press(Offer::Ready(does))
        }
        Is::Problem => {
            let why = found.problem.as_ref();
            let why = why.map_or(String::new(), |why| say::problem(why, &row.device, true));
            note(look, &why)
        }
        Is::Loading => note(look, say::LOADING),
        Is::Nothing => note(look, say::NOTHING),
    }
}

/// The room the numbers of the lines found take.
const NUMBERS: f32 = 32.0;

fn row_of(kids: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    row(kids).gap(8.0)
}

/// What the rows found under it are, and how many there are.
pub fn heading(look: &Look, title: &'static str, count: Option<String>) -> El<Do> {
    let count = count.map(|count| words(span(count, look.detail, FAINT)).lines(1).stiff());
    row_of([
        words(span(title, look.detail, MUTED)).grow(),
        count.unwrap_or_else(nothing),
    ])
    .pads([16.0, MARGIN, 8.0, MARGIN])
}

fn runs(runs: &[FoundRun], set: Type, ink: Shade) -> El<Do> {
    rich(lit(runs, set, ink))
}

/// Words with what was searched for lit.
pub fn lit(runs: &[FoundRun], set: Type, ink: Shade) -> Vec<Span> {
    let runs = runs.iter().map(|run| match run.lit {
        true => span(run.text.clone(), set.weight(SEMIBOLD), ACCENT),
        false => span(run.text.clone(), set, ink),
    });
    runs.collect()
}

fn named(row: &Row, file: &FoundFile, first: bool) -> El<Do> {
    let look = &*row.look;
    let does = match file.folder {
        true => FilesAct::Folder(file.path.clone()),
        false => FilesAct::Open {
            link: link(&file.path, None),
            aside: false,
        },
    };
    let place = match file.place.is_empty() {
        true => nothing(),
        false => runs(&file.place, look.caption, FAINT).lines(1),
    };
    let what = [
        column([runs(&file.name, look.body, INK).lines(1), place])
            .gap(2.0)
            .grow(),
        changes(look, file.changed),
    ];
    let icon = file.folder.then_some((icons::FOLDER, MUTED));
    listed(look, icon, what, first)
        .name(said(&text(&file.name), &text(&file.place), file.changed))
        .second_menu(vec![Item::new(
            "Copy Path",
            Offer::Ready(Do::Copy(file.path.clone())),
        )])
        .press(Offer::Ready(act(&row.of, does)))
}
