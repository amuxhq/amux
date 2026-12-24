//! Looking through files, an agent's or a device's own: a folder's page, what
//! a search from it finds, and an open file.

mod file;
mod found;

use std::rc::Rc;

use app_core::files::{
    FilesAct, FilesOf, FilesPane, FindAct, FindView, Finder, FolderView, Listing,
};
use app_core::kit::Shared;
use app_core::{Act, FieldId, FileCrumb, FilesProblem, FolderRow, FolderRowOf, LinesChanged};
use app_phone::PhoneScreen;
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{
    Align, El, Item, Offer, column, hosted, mark, maybe, nothing, row, sideways_from_end, words,
};
use gui::list::{RowId, list_of};
use gui::text::span;
use ui_parts::found::{counted, link, said, whole};
use ui_parts::look::SEMIBOLD;
use ui_parts::said::offer;
use ui_parts::{files as say, icons, middle};

pub use self::file::{file, written as file_written};
pub use self::found::{heading, lit};
use crate::FromApp;
use crate::composer::device;
use crate::controls::{Tone, button, cross, panel};
use crate::does::Do;
use crate::fields::{Written, number};
use crate::foot::{floats, over_foot, shuts};
use crate::look::*;

fn act(of: &FilesOf, act: FilesAct) -> Do {
    Act::Files(of.clone(), act).into()
}

/// What the device is called that the files are on.
fn on<'a>(screen: &'a PhoneScreen, of: &FilesOf) -> &'a str {
    let named = match of {
        FilesOf::Agent(chat) => screen.chats.get(chat).map(device),
        FilesOf::Device { host, .. } => {
            let devices = screen.pages.devices.as_ref();
            let mut rows = devices.into_iter().flat_map(|devices| &devices.rows);
            rows.find(|row| row.host == *host).map(|row| &*row.name)
        }
    };
    named
        .filter(|name| !name.is_empty())
        .unwrap_or("its device")
}

/// A folder by the path it was asked for.
pub fn folder(screen: &PhoneScreen, of: &FilesOf, path: &str, app: &FromApp) -> El<Do> {
    let look = app.look;
    let device = on(screen, of);
    let at = Listing::Folder(path.to_owned());
    let pane = screen.files.get(of);
    let view = pane.and_then(|pane| pane.folders.iter().find(|it| it.at == at));
    let rows = pane.and_then(|pane| pane.rows.get(&at));
    let finder = Finder::In(at);
    let find = pane.and_then(|pane| pane.finds.iter().find(|it| it.at == finder));
    let prompt = say::search(view.is_some_and(|view| view.repository));
    let foot = match find {
        Some(find) => finding(look, of, find),
        None => {
            let open = act(of, FilesAct::Find(finder, FindAct::Open));
            let pill = row([
                mark(icons::SEARCH, look.grown(20.0), MUTED).stiff(),
                words(span(prompt, look.body, MUTED)).lines(1).grow(),
            ]);
            let pill = pill.gap(10.0).pad_xy(16.0, 0.0).held(HELD);
            floats(look, pill.name(prompt).press(Offer::Ready(open)))
        }
    };
    let writes = find.is_some();
    over_foot(app, [Some(foot)], writes, |[top, right, bottom, left]| {
        let clear = [0.0, right, bottom, left];
        let listed = match (find, rows) {
            (Some(find), _) => found::found(look, of, device, find, clear),
            (None, None) => note(look, say::LOADING).pads(clear),
            (None, Some(rows)) => match whole(rows) {
                Some(why) => {
                    let refresh = pane.map(|pane| offer(&pane.refresh.press));
                    let refresh = refresh.unwrap_or(Offer::Hidden);
                    problem(look, why, device, true, refresh).pads(clear)
                }
                None => folders(look, of, device, view, rows, clear),
            },
        };
        let crumbs = view.filter(|_| find.is_none()).map(|view| &*view.crumbs);
        let above = [
            maybe(crumbs, |crumbs| trail(look, of, crumbs)),
            pane.map_or_else(nothing, |pane| {
                let again = view.and_then(|view| view.not_again.as_ref());
                strips(
                    look,
                    pane,
                    again.map(|why| say::not_again(why, device, true)),
                    device,
                )
            }),
        ];
        column([
            column(above).pads([top, right, 0.0, left]),
            listed.grow_down(),
        ])
    })
}

/// The field a folder's search is written in.
pub fn written(screen: &PhoneScreen, of: &FilesOf, path: &str) -> Vec<Written> {
    let finder = Finder::In(Listing::Folder(path.to_owned()));
    let pane = screen.files.get(of);
    let find = pane.and_then(|pane| pane.finds.iter().find(|it| it.at == finder));
    let written = find.map(|find| {
        let field = FieldId::FindFiles(of.clone(), finder);
        Written::new(field, find.words.clone(), say::search(find.all))
    });
    written.into_iter().collect()
}

/// The search, in its field, and the way out of it.
fn finding(look: &Look, of: &FilesOf, find: &FindView) -> El<Do> {
    let field = FieldId::FindFiles(of.clone(), find.at.clone());
    let clears = !find.words.words.text.is_empty();
    let clear = act(of, FilesAct::Find(find.at.clone(), FindAct::Clear));
    searches(
        look,
        &field,
        clears.then_some(clear),
        nothing(),
        offer(&find.close),
    )
}

/// A field at the foot to search with: what clears it, what else there is to
/// do with what it finds, and what shuts it, where it was opened to be typed
/// in at once.
pub fn searches(
    look: &Look,
    field: &FieldId,
    clears: Option<Do>,
    does: El<Do>,
    shut: Offer<Do>,
) -> El<Do> {
    let number = number(field);
    let opened = !matches!(shut, Offer::Hidden);
    let field = hosted(number)
        .least(0.0, look.grown(22.0))
        .takes_keys(opened.then_some(number))
        .name("Search")
        .grow();
    let clears = clears.map_or(Offer::Hidden, Offer::Ready);
    let below = look.stacks() && !does.is_nothing();
    let (beside, under) = if below {
        (nothing(), does)
    } else {
        (does, nothing())
    };
    let bar = row([
        mark(icons::SEARCH, look.grown(20.0), MUTED).stiff(),
        field,
        cross(look, "Clear", clears),
        beside,
        shuts(look, "Close Search", shut),
    ]);
    let bar = bar.gap(8.0).pads([0.0, 2.0, 0.0, 16.0]);
    if below {
        return panel(look, [bar.leads_to_field(), row([under]).pad_xy(16.0, 0.0)]);
    }
    floats(look, bar).leads_to_field()
}

/// Something said where rows would be.
pub fn note(look: &Look, said: &str) -> El<Do> {
    let said = words(span(said.to_owned(), look.body, MUTED));
    column([said.pad_xy(MARGIN, 14.0)])
}

/// Why there is nothing to show, where it would have been. A device that is
/// away is asked again by itself once it is back.
fn problem(
    look: &Look,
    why: &FilesProblem,
    device: &str,
    folder: bool,
    again: Offer<Do>,
) -> El<Do> {
    let title = say::problem(why, device, folder);
    let said = [
        words(span(title, look.body.weight(SEMIBOLD), INK)),
        maybe(say::detail(why), |detail| {
            words(span(detail, look.detail, MUTED))
        }),
    ];
    let again = match why {
        FilesProblem::Offline => nothing(),
        _ => row([button(look, "Try Again", Tone::Beside, again)]),
    };
    let said = column([column(said).gap(4.0), again]).gap(14.0);
    column([said.pad_xy(MARGIN, 14.0)])
}

/// The folders to what the page shows, each leading there.
fn trail(look: &Look, of: &FilesOf, crumbs: &[FileCrumb]) -> El<Do> {
    if crumbs.len() < 2 {
        return nothing();
    }
    let last = crumbs.len() - 1;
    let crumbs = crumbs.iter().enumerate().map(|(at, crumb)| {
        let name = if crumb.name == "~" {
            "Home"
        } else {
            &crumb.name
        };
        let ink = match (at == last, look.system) {
            (false, _) => MUTED,
            (true, System::Iphone) => FAINT,
            (true, System::Android) => INK,
        };
        let name = words(span(name.to_owned(), look.detail, ink)).lines(1);
        let height = look.grown(40.0);
        if at == last {
            return row([name])
                .height(height)
                .pads([0.0, MARGIN, 0.0, 4.0])
                .stiff();
        }
        let next = mark(icons::CHEVRON_RIGHT, look.grown(13.0), FAINT).stiff();
        row([name, next])
            .gap(6.0)
            .height(height)
            .pad_xy(4.0, 0.0)
            .stiff()
            .round(6.0)
            .held(HELD)
            .name(crumb.name.clone())
            .press(Offer::Ready(act(of, FilesAct::Folder(crumb.path.clone()))))
    });
    let crumbs: Vec<_> = crumbs.collect();
    // Another place has another trail, which starts at its end again.
    let key = ("trail", of, crumbs.len());
    let crumbs = row(crumbs).pads([0.0, 0.0, 0.0, MARGIN - 4.0]);
    sideways_from_end(key, crumbs.id("trail"))
}

/// What there is to say of all that is under it, one line under another:
/// that it was not read again, and copies that came to nothing.
fn strips(look: &Look, pane: &FilesPane, first: Option<String>, device: &str) -> El<Do> {
    let failed = pane.failed.iter().map(|failed| {
        let why = say::problem(&failed.why, device, false);
        (format!("{}: {why}", failed.name), offer(&failed.put_away))
    });
    let first = first.map(|said| (said, Offer::Hidden));
    let all = first.into_iter().chain(failed).map(|(said, away)| {
        row([
            words(span(said, look.detail, MUTED)).grow(),
            cross(look, "Dismiss", away).level(Align::Start),
        ])
        .gap(8.0)
        .pad_xy(MARGIN, 8.0)
        .fill(SUNKEN)
    });
    column(all.collect::<Vec<_>>())
}

// A folder's rows.

/// A row with all it shows.
#[derive(PartialEq)]
struct Row {
    look: Rc<Look>,
    of: FilesOf,
    device: Rc<str>,
    row: Shared<FolderRow>,
    first: bool,
    /// An agent can be started in a folder listed.
    agents: bool,
}

fn folders(
    look: &Rc<Look>,
    of: &FilesOf,
    device: &str,
    view: Option<&FolderView>,
    rows: &Shared<Vec<Shared<FolderRow>>>,
    clear: [f32; 4],
) -> El<Do> {
    let (own, drawn, device) = (of.clone(), look.clone(), Rc::from(device));
    let agents = view.is_some_and(|view| view.agents_in_folders);
    let value = move |rows: &[Shared<FolderRow>], at: usize| Row {
        look: drawn.clone(),
        of: own.clone(),
        device: Rc::clone(&device),
        row: rows[at].clone(),
        first: at == 0,
        agents,
    };
    let path = view.map(|view| &view.path);
    let list = list_of(
        ("folder", of, path),
        rows.clone(),
        |row: &Shared<FolderRow>| RowId::of((&row.path, row.name.is_empty())),
        value,
        entry,
    );
    list.about(look.grown(48.0)).el().pads(clear).name("Folder")
}

fn entry(shown: &Row) -> El<Do> {
    let (look, row) = (&*shown.look, &shown.row);
    if let Some(said) = say::about(&row.of, &shown.device) {
        return note(look, &said);
    }
    let folder = matches!(row.of, FolderRowOf::Folder { .. });
    let icon = match folder {
        true if row.repository => icons::FOLDER_GIT_2,
        true => icons::FOLDER,
        false => icon_of(&row.name),
    };
    let copy = Do::Copy(row.path.clone());
    let mut menu = vec![item("Copy Path", copy)];
    let does = match row.of {
        FolderRowOf::Folder { .. } => {
            if shown.agents {
                let new = act(&shown.of, FilesAct::NewAgent(row.path.clone()));
                menu.insert(0, item(say::NEW_AGENT, new));
            }
            Some(FilesAct::Folder(row.path.clone()))
        }
        FolderRowOf::File { .. } => Some(FilesAct::Open {
            link: link(&row.path, None),
            aside: false,
        }),
        _ => None,
    };
    let ink = if row.ignored { FAINT } else { INK };
    let name = words(span(row.name.clone(), look.body, ink));
    let name = if look.stacks() { name } else { name.lines(1) };
    let dot = row.changed_inside.then(|| {
        let dot = column([]).size(6.0, 6.0).round(3.0).fill(MUTED);
        dot.stiff()
    });
    let what = [
        name.grow(),
        changes(look, row.changed),
        maybe(dot, |dot| dot),
        match folder {
            true => crate::rows::chevron(look).stiff(),
            false => nothing(),
        },
    ];
    let quiet = if row.ignored { FAINT } else { MUTED };
    let name = said(&row.name, "", row.changed);
    listed(look, Some((icon, quiet)), what, shown.first)
        .name(name)
        .second_menu(menu)
        .press(does.map_or(Offer::Hidden, |does| Offer::Ready(act(&shown.of, does))))
}

/// A row under a line that starts where its words do.
fn listed(
    look: &Look,
    icon: Option<(Drawing, Shade)>,
    what: impl IntoIterator<Item = El<Do>>,
    first: bool,
) -> El<Do> {
    let side = look.grown(20.0);
    let icon = icon.map(|(icon, ink)| middle(mark(icon, side, ink)).width(side).stiff());
    let from = if icon.is_some() { side + 14.0 } else { 0.0 };
    let what = icon.into_iter().chain(what).filter(|it| !it.is_nothing());
    let what = row(what.collect::<Vec<_>>())
        .gap(14.0)
        .least(0.0, look.grown(48.0))
        .pad_xy(MARGIN, 8.0)
        .held(HELD);
    let line = column([]).height(if first { 0.0 } else { look.hair });
    let line = column([line.fill(LINE)]).pads([0.0, MARGIN, 0.0, MARGIN + from]);
    column([line, what])
}

/// What the agent changed in a file.
pub fn changes(look: &Look, changed: Option<LinesChanged>) -> El<Do> {
    let (added, removed) = counted(changed);
    let one = |said: String, ink| words(span(said, look.detail.even_digits(), ink)).lines(1);
    let all = [
        (added > 0).then(|| one(format!("+{added}"), ADDED)),
        (removed > 0).then(|| one(format!("−{removed}"), REMOVED)),
    ];
    let all: Vec<_> = all.into_iter().flatten().collect();
    match all.is_empty() {
        true => nothing(),
        false => row(all).gap(5.0).stiff(),
    }
}

/// Something to be read has an icon of its own.
fn icon_of(name: &str) -> Drawing {
    let kind = name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
    match kind.as_deref() {
        Some("md" | "markdown" | "mdx" | "txt") => icons::FILE_TEXT,
        _ => icons::FILE,
    }
}

fn item(name: &str, does: Do) -> Item<Do> {
    Item::Do {
        name: name.to_owned(),
        offer: Offer::Ready(does),
        ticked: false,
        shortcut: None,
    }
}
