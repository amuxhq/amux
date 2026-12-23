//! Folders on a device and what a search of them finds, down one list; and
//! the same search over the window.

use std::rc::Rc;

use app_core::files::{FilesAct, FilesOf, FindAct, FindView, Finder, FolderView, Listing};
use app_core::kit::{KeysTarget, Shared};
use app_core::{
    Act, FieldId, FilesFound, FilesProblem, FolderRow, FolderRowOf, FoundFile, FoundText,
    LinesChanged,
};
use app_desk::DeskScreen;
use gui::el::{Align, Beside, El, Item, Offer, Opens, column, mark, nothing, row, space, words};
use gui::list::{List, RowId, list_of};
use gui::text::span;
use gui::window::{Key, Modifiers};
use ui_format::{FileLink, FoundRun};

use super::files::{Look, problem_note};
use super::listing::{Row, Shape, Twist, plain};
use super::near;
use crate::controls::{line_across, popover, typed_in};
use crate::fields::{line_field, search};
use crate::theme::*;
use crate::words::{files as say, keys_said, offer};
use crate::{Do, icons};

/// A row by what it is of.
#[derive(Clone, Copy, Debug, PartialEq)]
struct At(RowId, Is);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Is {
    Heading(&'static str, Count),
    File(usize),
    Lately(usize),
    /// The file of these lines.
    In(usize),
    Line(usize, usize),
    More(usize),
    Problem,
    Loading,
    Nothing,
}

/// How many there are, where that is more than are listed.
type Count = Option<(u32, bool)>;

fn act(of: &FilesOf, act: FilesAct) -> Do {
    Act::Files(of.clone(), act).into()
}

fn link(path: &str, line: Option<u32>) -> FileLink {
    FileLink {
        line,
        ..FileLink::whole(path)
    }
}

/// What pressing something found does, and what it does aside.
fn opens(of: &FilesOf, folders: &Around, path: &str, line: Option<u32>) -> [Option<Do>; 2] {
    let open = |aside| {
        let link = link(path, line);
        act(of, FilesAct::Open { link, aside })
    };
    [Some(open(false)), folders.aside.then(|| open(true))]
}

/// What the rows of a list have in common.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Around {
    /// An agent can be started in a folder listed.
    agents: bool,
    /// A file can be opened in a tab of its own.
    aside: bool,
}

impl Around {
    fn of(folder: Option<&FolderView>) -> Self {
        folder.map_or(Self::default(), |folder| Self {
            agents: folder.agents_in_folders,
            aside: folder.files_aside,
        })
    }

    fn menu(&self, of: &FilesOf, path: &str, folder: bool) -> Vec<Item<Do>> {
        let item = |name: &str, does| Item::Do {
            name: name.to_owned(),
            offer: Offer::Ready(does),
            ticked: false,
            shortcut: None,
        };
        let mut menu = Vec::new();
        if folder && self.agents {
            let new = act(of, FilesAct::NewAgent(path.to_owned()));
            menu.push(item(say::NEW_AGENT, new));
        }
        if !folder && let [_, Some(aside)] = opens(of, self, path, None) {
            menu.push(item("Open in New Tab", aside));
        }
        menu.push(item("Copy Path", Do::Copy(path.to_owned())));
        menu
    }
}

fn finding<'a>(look: &Look<'a>) -> Option<&'a FindView> {
    let tree = Finder::In(Listing::Tree);
    look.pane?.finds.iter().find(|find| find.at == tree)
}

fn is_typed(find: &FindView) -> bool {
    !find.words.words.text.trim().is_empty()
}

/// The folders, or what is found in them, under the search.
pub(super) fn folders(look: &Look<'_>) -> El<Do> {
    let find = finding(look);
    let folder = look.pane.and_then(|pane| pane.folders.first());
    let prompt = say::search(folder.is_some_and(|folder| folder.repository));
    let hint = keys_said("⌘F", look.command);
    let field = match find {
        Some(find) => {
            let field = field(look.of, find, look.command, BODY);
            search(
                field,
                prompt,
                find.words.words.text.is_empty(),
                &hint,
                Offer::Ready(act(
                    look.of,
                    FilesAct::Find(find.at.clone(), FindAct::Clear),
                )),
                target(look.of, &find.at),
                look.desk.pages.keys.as_ref(),
            )
        }
        None => match &look.find {
            Offer::Hidden => nothing(),
            does => row([
                mark(icons::SEARCH, 14.0, TERTIARY),
                words(span(prompt, BODY, TERTIARY)).lines(1).grow(),
                words(span(hint, CAPTION, TERTIARY)).lines(1).stiff(),
            ])
            .gap(8.0)
            .height(30.0)
            .pad_xy(9.0, 0.0)
            .fill(WELL)
            .round(CONTROL)
            .name(prompt)
            .press(does.clone()),
        },
    };
    let field = match field.is_nothing() {
        true => field,
        false => column([field]).pad(8.0),
    };
    let around = Around::of(folder);
    let tree = look.pane.and_then(|pane| pane.rows.get(&Listing::Tree));
    let list = match (find.filter(|find| is_typed(find)), tree) {
        (Some(find), _) => found(look.of, look.device, find, around).0,
        (None, None) => column([Row {
            busy: true,
            ..Row::note(say::LOADING)
        }
        .el()])
        .pad_xy(0.0, 6.0)
        .grow_down(),
        (None, Some(rows)) => match whole(rows) {
            Some(why) => {
                let refresh = look.pane.map(|pane| offer(&pane.refresh.press));
                problem_note(why, look.device, true, refresh.unwrap_or(Offer::Hidden))
            }
            None => listed(look, rows, find.and_then(|find| find.chosen), around),
        },
    };
    column([field, list]).grow_down()
}

/// Why there is nothing in the list but the reason.
fn whole(rows: &[Shared<FolderRow>]) -> Option<&FilesProblem> {
    match rows {
        [only] => match &only.of {
            FolderRowOf::Problem { problem } => Some(problem),
            _ => None,
        },
        _ => None,
    }
}

/// How tall the list is with all of it in sight.
pub(super) fn tall(look: &Look<'_>) -> f32 {
    let tree = look.pane.and_then(|pane| pane.rows.get(&Listing::Tree));
    46.0 + 12.0 + tree.map_or(1, |rows| rows.len()).max(8) as f32 * 26.0
}

fn target(of: &FilesOf, at: &Finder) -> KeysTarget {
    KeysTarget::Field(FieldId::FindFiles(of.clone(), at.clone()))
}

fn field(
    of: &FilesOf,
    find: &FindView,
    command: bool,
    set: gui::text::Type,
) -> gui::field::Field<Do> {
    let does = |it| Some(act(of, FilesAct::Find(find.at.clone(), it)));
    let typed = {
        let (of, at) = (of.clone(), find.at.clone());
        move |edit| Act::Files(of.clone(), FilesAct::Find(at.clone(), FindAct::Typed(edit)))
    };
    let held = Modifiers {
        command,
        control: !command,
        ..Modifiers::default()
    };
    line_field(("find files", of, &find.at), &find.words, set, typed)
        .on(Key::Up, does(FindAct::Choose(false)))
        .on(Key::Down, does(FindAct::Choose(true)))
        .on(Key::Enter, does(FindAct::Go { aside: false }))
        .on_held(Key::Enter, held, does(FindAct::Go { aside: true }))
        .on(Key::Escape, offer(&find.close).ready().cloned())
}

// --- the tree ------------------------------------------------------------

fn listed(
    look: &Look<'_>,
    rows: &Shared<Vec<Shared<FolderRow>>>,
    chosen: Option<u32>,
    around: Around,
) -> El<Do> {
    let id = |row: &Shared<FolderRow>| RowId::of((&row.path, row.name.is_empty()));
    let mut stops = rows.iter().filter(|row| !row.name.is_empty());
    let chosen = chosen.and_then(|at| stops.nth(at as usize)).map(id);
    let open = look.file.map(|file| file.path.clone());
    let (of, device) = (look.of.clone(), look.device.to_owned());
    let list = list_of(
        ("folders", look.of),
        rows.clone(),
        id,
        move |rows, at| {
            let row = &rows[at];
            let lit = match chosen {
                Some(chosen) => chosen == id(row),
                None => open.as_ref() == Some(&row.path) && !row.name.is_empty(),
            };
            Row {
                lit,
                ..folder_row(&of, &device, row, around)
            }
        },
        Row::el,
    );
    let list = list.under(|row| row.depth as usize);
    placed(list.go(chosen.map(near))).name("Folders")
}

fn placed<T: PartialEq + 'static>(list: List<Do, T>) -> El<Do> {
    let list = list.about(26.0).pages().steps().from_start();
    list.el().pad_xy(0.0, 6.0)
}

fn folder_row(of: &FilesOf, device: &str, row: &FolderRow, around: Around) -> Row {
    let depth = row.depth as usize;
    if let Some(said) = say::about(&row.of, device) {
        return Row {
            depth,
            busy: row.of == FolderRowOf::Loading,
            ..Row::note(&said)
        };
    }
    let open = match row.of {
        FolderRowOf::Folder { open } => Some(open),
        _ => None,
    };
    let [press, aside] = match open {
        Some(_) => [Some(act(of, FilesAct::Toggle(row.path.clone()))), None],
        None => opens(of, &around, &row.path, None),
    };
    Row {
        depth,
        twist: open.map(|open| Twist { open, does: None }),
        name: plain(&row.name),
        changed: counted(row.changed),
        dot: row.changed_inside && open != Some(true),
        quiet: row.ignored,
        press,
        aside,
        menu: around.menu(of, &row.path, open.is_some()),
        said: said(&row.name, "", row.changed),
        path: row.path.clone(),
        ..Row::default()
    }
}

fn counted(changed: Option<LinesChanged>) -> (u32, u32) {
    changed.map_or((0, 0), |it| (it.added, it.removed))
}

/// A file or folder aloud: its name, the folder it is in where that is
/// written beside it, and what changed.
fn said(name: &str, place: &str, changed: Option<LinesChanged>) -> String {
    let mut said = name.to_owned();
    if !place.is_empty() {
        said += &format!(", in {place}");
    }
    let (added, removed) = counted(changed);
    if added + removed > 0 {
        said += &format!(", {added} added, {removed} removed");
    }
    said
}

fn text(runs: &[FoundRun]) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}

// --- what a search found -------------------------------------------------

/// The rows, how tall they are, and which the arrows go through.
fn rows(found: &FilesFound, typed: bool) -> (Vec<At>, f32, Vec<RowId>) {
    let (mut rows, mut stops) = (Vec::new(), Vec::new());
    let heading = |said, count| At(RowId::of(said), Is::Heading(said, count));
    let files = |found: &[FoundFile], is: fn(usize) -> Is, of: &str| -> Vec<At> {
        let ids = found.iter().map(|file| RowId::of((of, &file.path)));
        ids.enumerate().map(|(at, id)| At(id, is(at))).collect()
    };
    if !found.files.is_empty() {
        let more = typed && found.files_total > found.files.len() as u32;
        let count = more.then_some((found.files_total, found.files_more));
        let title = if typed { "Files" } else { say::CHANGED };
        rows.push(heading(title, count));
        rows.extend(files(&found.files, Is::File, "found"));
    }
    if !found.lately.is_empty() {
        rows.push(heading(say::LATELY, None));
        rows.extend(files(&found.lately, Is::Lately, "lately"));
    }
    if !found.text.is_empty() {
        let count = Some((found.lines_total, found.lines_more));
        rows.push(heading(say::IN_FILES, count));
    }
    for (at, file) in found.text.iter().enumerate() {
        rows.push(At(RowId::of(("in", &file.path)), Is::In(at)));
        let lines = file.lines.iter().enumerate();
        rows.extend(lines.map(|(line, it)| {
            let id = RowId::of(("line", &file.path, it.line));
            At(id, Is::Line(at, line))
        }));
        if file.more > 0 {
            rows.push(At(RowId::of(("more", &file.path)), Is::More(at)));
        }
    }
    if found.problem.is_some() {
        rows.push(At(RowId::of("problem"), Is::Problem));
    } else if found.searching {
        rows.push(At(RowId::of("loading"), Is::Loading));
    } else if rows.is_empty() && typed {
        rows.push(At(RowId::of("nothing"), Is::Nothing));
    }
    let mut tall = 0.0;
    for At(id, is) in &rows {
        tall += match is {
            Is::File(_) | Is::Lately(_) => 42.0,
            Is::In(_) => 26.0,
            Is::Line(..) => 24.0,
            _ => 28.0,
        };
        if matches!(is, Is::File(_) | Is::Lately(_) | Is::Line(..)) {
            stops.push(*id);
        }
    }
    (rows, tall, stops)
}

fn found(of: &FilesOf, device: &str, find: &FindView, around: Around) -> (El<Do>, f32) {
    let typed = is_typed(find);
    let (all, tall, stops) = rows(&find.found, typed);
    // The first is as good as chosen: Return opens it.
    let chosen = stops.get(find.chosen.unwrap_or(0) as usize).copied();
    let goes = find.chosen.and(chosen).map(near);
    let any = !all.is_empty();
    let (of, at, device) = (of.clone(), find.at.clone(), device.to_owned());
    let found = find.found.clone();
    let key = ("files found", &of, &find.at);
    let list = list_of(
        key,
        Rc::new(all),
        |row: &At| row.0,
        {
            let of = of.clone();
            move |rows, place| {
                let At(id, is) = rows[place];
                Row {
                    lit: chosen == Some(id),
                    ..found_row(&of, &at, &device, &found, is, around)
                }
            }
        },
        Row::el,
    );
    let list = placed(list.go(goes)).name("Found");
    (list, if any { tall + 12.0 } else { 0.0 })
}

fn found_row(
    of: &FilesOf,
    at: &Finder,
    device: &str,
    found: &FilesFound,
    is: Is,
    around: Around,
) -> Row {
    let file = |file: &FoundFile| {
        let [press, aside] = match file.folder {
            true => [Some(act(of, FilesAct::Folder(file.path.clone()))), None],
            false => opens(of, &around, &file.path, None),
        };
        Row {
            shape: Shape::Found,
            icon: file.folder.then_some(icons::FOLDER),
            name: file.name.clone(),
            place: file.place.clone(),
            changed: counted(file.changed),
            press,
            aside,
            menu: around.menu(of, &file.path, file.folder),
            said: said(&text(&file.name), &text(&file.place), file.changed),
            path: file.path.clone(),
            ..Row::default()
        }
    };
    let of_text = |file: &FoundText, shape| Row {
        shape,
        menu: around.menu(of, &file.path, false),
        ..Row::default()
    };
    match is {
        Is::Heading(title, count) => Row {
            number: count.map_or(String::new(), |(total, more)| say::count(total, more)),
            ..Row::heading(title)
        },
        Is::File(at) => file(&found.files[at]),
        Is::Lately(at) => file(&found.lately[at]),
        Is::In(at) => {
            let file = &found.text[at];
            let [press, aside] = opens(of, &around, &file.path, None);
            Row {
                name: plain(&file.name),
                place: plain(&file.place),
                number: (file.lines.len() as u32 + file.more).to_string(),
                press,
                aside,
                said: said(&file.name, &file.place, None),
                path: file.path.clone(),
                ..of_text(file, Shape::Group)
            }
        }
        Is::Line(at, line) => {
            let file = &found.text[at];
            let it = &file.lines[line];
            let [press, aside] = opens(of, &around, &file.path, Some(it.line));
            Row {
                name: it.runs.clone(),
                number: it.line.to_string(),
                press,
                aside,
                said: text(&it.runs),
                ..of_text(file, Shape::Text)
            }
        }
        Is::More(row) => {
            let file = &found.text[row];
            let whole = FindAct::Whole(file.path.clone());
            Row {
                depth: 2,
                press: Some(act(of, FilesAct::Find(at.clone(), whole))),
                ..Row::note(&say::more_lines(file.more))
            }
        }
        Is::Problem => {
            let why = found.problem.as_ref();
            Row::note(&why.map_or(String::new(), |why| say::problem(why, device, true)))
        }
        Is::Loading => Row {
            busy: true,
            ..Row::note(say::LOADING)
        },
        Is::Nothing => Row::note(say::NOTHING),
    }
}

// --- over the window -----------------------------------------------------

const WIDE: f32 = 560.0;
const HEAD: f32 = 46.0;
const TALLEST: f32 = 470.0;
/// From the window's top.
const DOWN: f32 = 96.0;

/// Finds a file of the open agent's without leaving its chat. Nothing under
/// it is reached until it is gone.
pub(super) fn go_to_file(desk: &DeskScreen, command: bool) -> El<Do> {
    let Some(tools) = &desk.frame.tools else {
        return nothing();
    };
    let of = FilesOf::Agent(tools.chat.clone());
    let finds = desk.files.get(&of).map(|pane| &pane.finds);
    let find = finds.and_then(|finds| finds.iter().find(|find| find.at == Finder::Over));
    let Some((find, close)) = find.map(|find| (find, offer(&find.close))) else {
        return nothing();
    };
    let around = Around {
        agents: false,
        aside: true,
    };
    let (list, tall) = found(&of, &tools.device, find, around);
    let field = field(&of, find, command, READING)
        .placeholder(say::SEARCH)
        .el([])
        .name(say::SEARCH)
        .grow();
    let head = row([
        mark(icons::SEARCH, 16.0, TERTIARY).stiff(),
        typed_in(field, target(&of, &find.at), desk.pages.keys.as_ref()),
        words(span(tools.device.clone(), SMALL, TERTIARY))
            .lines(1)
            .stiff(),
    ])
    .gap(10.0)
    .height(HEAD)
    .pad_xy(14.0, 0.0);
    let under = match tall > 0.0 {
        true => {
            let tall = (tall - 6.0).min(TALLEST - HEAD - 1.0);
            column([line_across(), list.pads([0.0, 0.0, 6.0, 0.0]).height(tall)])
        }
        false => nothing(),
    };
    let Some(close) = close.ready().cloned() else {
        return nothing();
    };
    let panel = popover("Go to File", column([head, under]))
        .width(WIDE)
        .round(PANEL);
    let below = Beside {
        below: true,
        align: Align::Middle,
    };
    // It hangs from here, clear of the title row.
    let from = row([space()])
        .height(DOWN - 6.0)
        .opens(Opens::Beside(below), close, panel);
    column([from])
}
