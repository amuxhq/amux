//! The chooser of a new agent's folder: those used lately and the
//! repositories kept, what the words found, or what is in the folder looked
//! in. The field that searches, and completes a path, is at the foot where a
//! thumb is.

use std::rc::Rc;

use app_core::kit::Offer as Offered;
use app_core::new_agent::{FolderGroupOf, FoldersView, NewAgentView, PlaceRow};
use app_core::{ByteKey, FieldId};
use gui::el::{El, Item, Offer, column, mark, maybe, nothing, rich, row, words};
use gui::list::{RowId, list_of};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::look::SEMIBOLD;
use ui_parts::said::offer;
use ui_parts::tile::tile;
use ui_parts::{icons, middle, new_agent as says};

use super::{led, on};
use crate::FromApp;
use crate::controls::{Tone, button, search_field};
use crate::does::Do;
use crate::look::*;
use crate::rows::{chevron, section};

#[derive(Clone, PartialEq)]
enum Entry {
    Heading(String),
    /// Whether it is among what is in the folder looked in, which needs no
    /// telling where it is.
    Folder(Box<PlaceRow>, bool),
    /// Over a folder that is not the first, on the iPhone.
    Line(ByteKey, String),
    Browse(String, Offer<Do>),
    Said(String),
    Again(Offer<Do>),
}

impl Entry {
    fn id(&self) -> RowId {
        match self {
            Entry::Heading(said) => RowId::of(("heading", said)),
            Entry::Folder(row, _) => RowId::of((&row.device, &row.folder.path)),
            Entry::Line(device, path) => RowId::of(("line", device, path)),
            Entry::Browse(..) => RowId::of("browse"),
            Entry::Said(_) => RowId::of("said"),
            Entry::Again(_) => RowId::of("again"),
        }
    }
}

pub fn folders(view: &NewAgentView, choosing: &FoldersView, app: &FromApp) -> El<Do> {
    let look = app.look;
    let [top, right, bottom, left] = app.around.clear();
    let key = match &choosing.inside {
        Some(inside) => ("folders", inside.path.clone()),
        None => ("folders", String::new()),
    };
    let device = on(view).unwrap_or("the device");
    let entries = Rc::new(entries(choosing, device, look.system));
    let with = look.clone();
    let list = list_of(
        key,
        entries,
        Entry::id,
        move |entries, at| (with.clone(), entries[at].clone()),
        |(look, entry)| described(look, entry),
    );
    let list = list.about(62.0).el().pads([top + 4.0, right, 16.0, left]);
    let take = maybe(choosing.take.as_ref(), |take| {
        let name = says::take(&plain(&take.folder.name));
        button(look, &name, Tone::First, offer(&take.take))
    });
    let field = FieldId::NewAgentFolder(view.profile.clone());
    let search = search_field(look, &field, false, Offer::Hidden, Offer::Hidden);
    let foot =
        column([take, search])
            .gap(10.0)
            .pads([8.0, right + MARGIN, bottom + 10.0, left + MARGIN]);
    column([list.grow_down(), foot]).grow_down()
}

fn entries(view: &FoldersView, device: &str, system: System) -> Vec<Entry> {
    let mut all = Vec::new();
    for group in view.groups.iter().filter(|it| !it.rows.is_empty()) {
        all.extend(says::group(&group.of, view).map(Entry::Heading));
        let inside = group.of == FolderGroupOf::Inside;
        for (at, row) in group.rows.iter().enumerate() {
            if at > 0 && system == System::Iphone {
                all.push(Entry::Line(row.device.clone(), row.folder.path.clone()));
            }
            all.push(Entry::Folder(Box::new(row.clone()), inside));
        }
    }
    all.extend(says::none(view, device).map(Entry::Said));
    if view.ask_again != Offered::Hidden {
        all.push(Entry::Again(offer(&view.ask_again)));
    }
    if view.browse != Offered::Hidden {
        all.push(Entry::Browse(says::browse(device), offer(&view.browse)));
    }
    all
}

fn described(look: &Look, entry: &Entry) -> El<Do> {
    match entry {
        Entry::Heading(said) => column([section(look, said, None)]).pads([12.0, 0.0, 4.0, 0.0]),
        Entry::Line(..) => {
            let from = MARGIN + side(look) + 14.0;
            column([column([]).height(look.hair).fill(LINE)]).pads([0.0, 0.0, 0.0, from])
        }
        Entry::Folder(row, inside) => folder(look, row, *inside),
        Entry::Browse(name, does) => {
            let named = words(span(name.clone(), look.body, INK));
            row([
                middle(led(icons::FOLDER, look, MUTED))
                    .width(side(look))
                    .stiff(),
                named.grow(),
                chevron(look).stiff(),
            ])
            .gap(14.0)
            .least(0.0, look.grown(56.0))
            .pad_xy(MARGIN, 8.0)
            .held(HELD)
            .press(does.clone())
        }
        Entry::Said(said) => words(span(said.clone(), look.detail, MUTED)).pad_xy(MARGIN, 14.0),
        Entry::Again(does) => row([button(look, "Try Again", Tone::Beside, does.clone())])
            .pads([0.0, MARGIN, 14.0, MARGIN]),
    }
}

/// How large a repository's tile is.
fn side(look: &Look) -> f32 {
    look.grown(32.0).min(48.0)
}

/// A press takes a repository or a folder used before, and looks in any
/// other; while walking, an arrow looks in the first kind too. Held, it is
/// kept or let go of.
fn folder(look: &Look, it: &PlaceRow, inside: bool) -> El<Do> {
    let folder = &it.folder;
    let picture = match &folder.mark {
        Some(mark) => tile(&look.parts, Some(mark), false, side(look)),
        None => middle(led(icons::FOLDER, look, MUTED))
            .width(side(look))
            .stiff(),
    };
    let name = plain(&folder.name);
    let named = rich(folder.name.iter().map(|run| match run.lit {
        true => span(run.text.clone(), look.body.weight(SEMIBOLD), ACCENT),
        false => span(run.text.clone(), look.body, INK),
    }));
    let place = maybe((!inside).then_some(&folder.shown), |shown| {
        words(span(shown.clone(), look.detail, MUTED)).cut_start()
    });
    let chosen = maybe(it.chosen.then_some(icons::CHECK), |check| {
        mark(check, look.grown(18.0), ACCENT).stiff()
    });
    let look_in = match (folder.takes, inside) {
        (false, _) => chevron(look).stiff(),
        (true, true) => middle(chevron(look))
            .size(44.0, 44.0)
            .stiff()
            .round(CONTROL)
            .held(HELD)
            .name(format!("Look in {name}"))
            .press(offer(&it.look_in)),
        (true, false) => nothing(),
    };
    let does = [
        (says::KEEP, &it.keep),
        (says::LET_GO, &it.let_go),
        (says::REMOVE, &it.remove),
    ];
    let does = does
        .into_iter()
        .filter(|(_, does)| **does != Offered::Hidden);
    let does = does.map(|(name, does)| Item::Do {
        name: name.to_owned(),
        offer: offer(does),
        ticked: false,
        shortcut: None,
    });
    row([
        picture,
        column([named, place]).gap(1.0).grow(),
        chosen,
        look_in,
    ])
    .gap(14.0)
    .least(0.0, look.grown(if inside { 52.0 } else { 62.0 }))
    .pad_xy(MARGIN, 7.0)
    .held(HELD)
    .name(name)
    .role(Role::ListBoxOption)
    .on(it.chosen)
    .second_menu(does.collect())
    .press(offer(&it.press))
}

fn plain(name: &[ui_format::FoundRun]) -> String {
    name.iter().map(|run| run.text.as_str()).collect()
}
