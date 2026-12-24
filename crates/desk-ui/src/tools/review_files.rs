//! The files a review is of, with the functions and types changed in them,
//! and what a search of the changes finds.

use std::rc::Rc;

use app_core::kit::{ChatId, KeysTarget};
use app_core::review::{
    ReviewAct, ReviewHere, ReviewMap, ReviewMapFile, ReviewPageView, SharedFound,
};
use app_core::{Act, FieldId, FileStatus};
use app_desk::ToolsAct;
use gui::el::{El, Offer, column};
use gui::list::list_of;
use gui::window::Key;
use ui_parts::found::text;
use ui_parts::map::{At, Is, file_row, files as files_in, found as found_in, parts};

use super::listing::{Row, Shape, Twist, plain};
use super::{Of, near};
use crate::Do;
use crate::fields::{line_field, search};
use crate::theme::*;
use crate::words::review as say;

/// The files to go to, and how tall they are with nothing searched for, which
/// what they are in stays while something is.
pub(super) fn files(of: &Of<'_>, page: &ReviewPageView) -> (El<Do>, f32) {
    let given = &page.search;
    let searching = !given.words.text.trim().is_empty();
    let chat = of.id.clone();
    let act = |it| Do::from(Act::Review(chat.clone(), it));
    let typed = {
        let chat = chat.clone();
        move |edit| Act::Review(chat.clone(), ReviewAct::Search(edit))
    };
    let clear = act(ReviewAct::ClearSearch);
    let away = match searching {
        true => clear.clone(),
        false => of.tools_do(ToolsAct::Over(false)),
    };
    let field = line_field(("review search", of.id), given, BODY, typed)
        .on(Key::Up, Some(act(ReviewAct::Choose(false))))
        .on(Key::Down, Some(act(ReviewAct::Choose(true))))
        .on(Key::Enter, Some(act(ReviewAct::GoToFound)))
        .on(Key::Escape, Some(away));
    let at = KeysTarget::Field(FieldId::ReviewSearch(chat.clone()));
    let field = search(
        field,
        say::SEARCH,
        given.words.text.is_empty(),
        &of.keys("⌘F"),
        Offer::Ready(clear),
        at,
        of.desk.pages.keys.as_ref(),
    );
    let map = &of.chat.parts.review_map;
    let rows = files_in(map, &page.outlines);
    let tall = tall(&rows);
    let list = match searching {
        true => found(of, page),
        false => listed(of, page, rows),
    };
    (column([column([field]).pad(8.0), list]), tall)
}

fn tall(rows: &[At]) -> f32 {
    let row = |At(_, is): &At| match is {
        Is::Folder(_) => 28.0,
        Is::Entry(..) => 24.0,
        _ => 26.0,
    };
    46.0 + 12.0 + rows.iter().map(row).sum::<f32>()
}

fn listed(of: &Of<'_>, page: &ReviewPageView, rows: Vec<At>) -> El<Do> {
    let go = page.here.as_ref().map(|here| near(file_row(&here.path)));
    let shown = Listed {
        chat: of.id.clone(),
        map: of.chat.parts.review_map.clone(),
        here: page.here.clone(),
        outlines: page.outlines.clone(),
    };
    let list = list_of(
        ("review files", of.id),
        Rc::new(rows),
        |row: &At| row.0,
        move |rows, at| shown.row(&rows[at].1),
        Row::el,
    );
    let under = |At(_, is): &At| usize::from(matches!(is, Is::Entry(..)));
    let list = list.about(26.0).pages().steps().under(under).go(go);
    list.el().pad_xy(0.0, 6.0).name("Changed files")
}

struct Listed {
    chat: ChatId,
    map: ReviewMap,
    here: Option<ReviewHere>,
    outlines: Vec<String>,
}

fn goes(chat: &ChatId, path: &str, row: Option<&str>) -> Option<Do> {
    let to = ReviewAct::GoTo {
        path: path.to_owned(),
        row: row.map(str::to_owned),
    };
    Some(Act::Review(chat.clone(), to).into())
}

impl Listed {
    fn row(&self, is: &Is) -> Row {
        match *is {
            Is::Folder(at) => Row::heading(match parts(&self.map[at].path).0 {
                "" => say::NO_FOLDER,
                folder => folder,
            }),
            Is::File(at) => self.file(&self.map[at]),
            Is::Entry(at, entry) => {
                let file = &self.map[at];
                let it = &file.outline[entry];
                let here = self.here.as_ref().filter(|here| here.path == file.path);
                Row {
                    shape: Shape::Definition,
                    word: it.word.clone(),
                    name: plain(&it.name),
                    changed: (it.added, it.removed),
                    gone: it.gone,
                    strong: here.is_some_and(|here| here.scope == it.scope),
                    press: goes(&self.chat, &file.path, Some(&it.target)),
                    said: it.scope.join(" › "),
                    ..Row::default()
                }
            }
            _ => Row::default(),
        }
    }

    fn file(&self, file: &ReviewMapFile) -> Row {
        let path = &file.path;
        let open = self.outlines.contains(path);
        let twist = (!file.outline.is_empty()).then(|| {
            let opens = ReviewAct::Outline {
                path: path.clone(),
                open: !open,
            };
            Twist {
                open,
                does: Some(Act::Review(self.chat.clone(), opens).into()),
            }
        });
        let changed = (file.added, file.removed);
        let state = say::state(file.status, changed, file.comments, file.read);
        Row {
            twist,
            name: plain(parts(path).1),
            changed,
            comments: file.comments,
            read: file.read,
            gone: file.status == FileStatus::Deleted,
            lit: self.here.as_ref().is_some_and(|here| here.path == *path),
            press: goes(&self.chat, path, None),
            said: match &*state {
                "" => path.clone(),
                state => format!("{path}, {state}"),
            },
            ..Row::default()
        }
    }
}

// --- what a search found -------------------------------------------------

fn found(of: &Of<'_>, page: &ReviewPageView) -> El<Do> {
    let found = page.found.clone();
    let (rows, stops) = found_in(&found);
    let chosen = page.chosen.and_then(|at| stops.get(at as usize).copied());
    let chat = of.id.clone();
    let list = list_of(
        ("review found", of.id),
        Rc::new(rows),
        |row: &At| row.0,
        move |rows, at| Row {
            lit: chosen == Some(rows[at].0),
            ..found_row(&rows[at].1, &found, &chat)
        },
        Row::el,
    );
    let list = list.about(26.0).pages().steps().from_start();
    list.go(chosen.map(near))
        .el()
        .pad_xy(0.0, 6.0)
        .name("Found in the changes")
}

fn found_row(is: &Is, found: &SharedFound, chat: &ChatId) -> Row {
    match *is {
        Is::Heading(said, _) => Row::heading(said),
        Is::Nothing => Row::note(say::NOTHING_FOUND),
        Is::FoundIn(at) => Row::heading(&found.lines[at].path),
        Is::FoundFile(at) => {
            let file = &found.files[at];
            Row {
                shape: Shape::Found,
                name: file.name.clone(),
                place: file.folder.clone(),
                changed: (file.added, file.removed),
                press: goes(chat, &file.path, None),
                said: file.path.clone(),
                ..Row::default()
            }
        }
        Is::FoundDefinition(at) => {
            let it = &found.definitions[at];
            Row {
                shape: Shape::Found,
                word: it.word.clone(),
                name: it.name.clone(),
                place: plain(&it.path),
                changed: (it.added, it.removed),
                gone: it.gone,
                press: goes(chat, &it.path, Some(&it.target)),
                said: text(&it.name),
                ..Row::default()
            }
        }
        Is::FoundLine(at) => {
            let line = &found.lines[at];
            Row {
                shape: Shape::Text,
                number: if line.added { "+" } else { "−" }.to_owned(),
                name: line.text.clone(),
                press: goes(chat, &line.path, Some(&line.target)),
                said: text(&line.text),
                ..Row::default()
            }
        }
        Is::Folder(_) | Is::File(_) | Is::Entry(..) => Row::default(),
    }
}
