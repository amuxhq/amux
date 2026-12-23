//! Where a new agent is to run, its device and its folder picked together:
//! the places down the left, every device and then each, and the folders
//! beside them. One field finds a folder by its name, or completes a path as
//! it is typed; or they are walked from home.
//!
//! The keys do what the pointer does: the arrows move what Return takes, Tab
//! looks in it, and with nothing typed so does the right arrow, the left one
//! going back up.

use std::rc::Rc;

use app_core::kit::{KeysTarget, KeysWanted, Offer as Offered};
use app_core::new_agent::{
    FolderGroupOf, FolderPlace, FoldersAct, FoldersView, NewAgentAct, PlaceRow,
};
use app_core::{Act, ByteKey, FieldId, Why};
use gui::brush::Drawing;
use gui::el::{
    Align, El, Item, Offer, column, layers, mark, maybe, nothing, rich, row, scroll, space, words,
};
use gui::list::{Go, RowId, Spot, To, list};
use gui::text::span;
use gui::window::Key;
use gui::window::accesskit::Role;

use crate::controls::{Tone, line_across, popover, small_button, typed_in};
use crate::fields::line_field;
use crate::theme::*;
use crate::tile::tile;
use crate::words::{self as say, devices, new_agent as said, offer};
use crate::{Do, icons, middle};

/// One size whatever is listed, so that it keeps still under the pointer.
const TALL: f32 = 400.0;
const PLACES: f32 = 158.0;
const FOLDERS: f32 = 402.0;
const ROW_TALL: f32 = 30.0;

type Offers = Offered<Act, Why>;

pub fn places(profile: &ByteKey, view: &FoldersView, keys: Option<&KeysWanted>) -> El<Do> {
    let several = view.places.len() > 1;
    let beside = match several {
        true => row([
            devices_of(view).width(PLACES),
            column([]).width(1.0).fill(LINE),
        ])
        .cross(Align::Stretch)
        .stiff(),
        false => nothing(),
    };
    let take = maybe(view.take.as_ref(), |take| {
        let name = say::new_agent::take(&plain(&take.folder.name));
        let take = small_button(&name, Tone::Primary, offer(&take.take));
        let take = take.most_width(FOLDERS - 20.0);
        column([
            line_across(),
            row([space(), take]).height(44.0).pad_xy(10.0, 0.0),
        ])
    });
    let folders = column([folders(view), take]).width(FOLDERS);
    let columns = row([beside, folders]).cross(Align::Stretch).grow_down();
    let panel = column([search(profile, view, keys), line_across(), columns]);
    popover(said::CHOOSE, panel.height(TALL))
}

fn search(profile: &ByteKey, view: &FoldersView, keys: Option<&KeysWanted>) -> El<Do> {
    let to = profile.clone();
    let act = move |act| Act::NewAgent(to.clone(), NewAgentAct::Folders(act));
    let does = |it| Some(Do::from(act(it)));
    let typed = act.clone();
    let field = line_field(("folders", profile), &view.words, BODY, move |edit| {
        typed(FoldersAct::Typed(edit))
    });
    let mut field = field
        .placeholder(said::search(view))
        .on(Key::Up, does(FoldersAct::Move(-1)))
        .on(Key::Down, does(FoldersAct::Move(1)))
        .on(Key::Enter, offer(&view.enter).ready().cloned());
    let blank = view.words.words.text.is_empty();
    let ways = [
        (Key::Tab, &view.look_in, true),
        (Key::Right, &view.look_in, blank),
        (Key::Left, &view.up, blank),
    ];
    for (key, way, while_so) in ways {
        // Where it leads nowhere the key is the field's own.
        if let Some(does) = offer(way).ready().filter(|_| while_so) {
            field = field.on(key, Some(does.clone()));
        }
    }
    let at = KeysTarget::Field(FieldId::NewAgentFolder(profile.clone()));
    let field = typed_in(field.el([]).name(said::search(view)), at, keys);
    row([mark(icons::SEARCH, 15.0, SECONDARY).stiff(), field.grow()])
        .gap(8.0)
        .height(42.0)
        .pad_xy(14.0, 0.0)
        .leads_to_field()
}

/// The places folders are from.
fn devices_of(view: &FoldersView) -> El<Do> {
    let typed = !view.words.words.text.is_empty();
    let each = view.places.iter().map(|place| {
        let (icon, name) = match place.platform {
            Some(platform) => (devices::icon(platform), say::device(&place.name)),
            None if typed => (icons::DEVICES, said::EVERYWHERE),
            None => (icons::CLOCK, said::EVERYWHERE),
        };
        let end = match place.found {
            Some(count) => words(span(count.to_string(), SMALL, TERTIARY)).stiff(),
            None if !place.reachable => mark(icons::OFFLINE, 13.0, TERTIARY).stiff(),
            None => nothing(),
        };
        let faint = !place.reachable || place.found == Some(0);
        let row = row([
            mark(icon, 15.0, SECONDARY).stiff(),
            words(span(name.to_owned(), BODY, TEXT)).lines(1).grow(),
            end,
        ])
        .gap(8.0)
        .fade(if faint { 0.5 } else { 1.0 });
        let row = layers([row.level(Align::Middle)])
            .height(ROW_TALL)
            .pad_xy(8.0, 0.0)
            .round(CONTROL)
            .name(name)
            .role(Role::ListBoxOption)
            .on(place.shown)
            .hover(HOVER)
            .held(PRESSED)
            .press(offer(&place.show));
        let row = if place.shown { row.fill(CHIP) } else { row };
        match place.device {
            Some(_) => row,
            None => column([row, column([line_across()]).pad_xy(8.0, 6.0)]),
        }
    });
    scroll("places", column(each.collect::<Vec<_>>()).gap(1.0).pad(6.0)).grow_down()
}

#[derive(Clone, PartialEq)]
enum Row {
    /// Back from the folder looked in.
    Up(String, Offers),
    Heading(String, bool),
    Folder {
        row: Box<PlaceRow>,
        /// The device it is on, where they are of several.
        on: Option<(String, Drawing)>,
        /// It says where it is.
        placed: bool,
        /// It is listed with folders of other devices.
        everywhere: bool,
    },
    Browse {
        name: String,
        lit: bool,
        does: Offers,
    },
    Said(String),
    Again(Offers),
}

impl Row {
    fn id(&self) -> RowId {
        match self {
            Row::Up(..) => RowId::of("up"),
            Row::Heading(said, _) => RowId::of(("heading", said)),
            Row::Folder { row, .. } => RowId::of((&row.device, &row.folder.path)),
            Row::Browse { .. } => RowId::of("browse"),
            Row::Said(_) => RowId::of("said"),
            Row::Again(_) => RowId::of("again"),
        }
    }

    fn lit(&self) -> bool {
        match self {
            Row::Folder { row, .. } => row.lit,
            Row::Browse { lit, .. } => *lit,
            _ => false,
        }
    }
}

fn folders(view: &FoldersView) -> El<Do> {
    let shown = view.places.iter().find(|place| place.shown);
    let device = shown.map(|place| say::device(&place.name));
    let mut rows = Vec::new();
    if let Some(inside) = view.inside.as_ref().filter(|_| view.up != Offered::Hidden) {
        rows.push(Row::Up(inside.name.clone(), view.up.clone()));
    }
    let walking = |of: &FolderGroupOf| *of == FolderGroupOf::Inside;
    for group in &view.groups {
        if let Some(said) = said::group(&group.of, view) {
            rows.push(Row::Heading(said, rows.is_empty()));
        }
        let everywhere = group.of == FolderGroupOf::LatelyEverywhere;
        rows.extend(group.rows.iter().map(|row| {
            let is_its = |place: &&FolderPlace| place.device.as_ref() == Some(&row.device);
            let several = view.places.len() > 1;
            let its = view.places.iter().find(is_its).filter(|_| several);
            Row::Folder {
                on: its.and_then(|place| {
                    let icon = devices::icon(place.platform?);
                    Some((say::device(&place.name).to_owned(), icon))
                }),
                row: Box::new(row.clone()),
                placed: !walking(&group.of),
                everywhere,
            }
        }));
    }
    if view.browse != Offered::Hidden {
        rows.push(Row::Browse {
            name: said::browse(device.unwrap_or("this device")),
            lit: view.browse_lit,
            does: view.browse.clone(),
        });
    }
    rows.extend(said::none(view, device.unwrap_or("the device")).map(Row::Said));
    if view.ask_again != Offered::Hidden {
        rows.push(Row::Again(view.ask_again.clone()));
    }
    let lit = rows.iter().find(|row| row.lit()).map(Row::id);
    let go = lit.map(|row| {
        let to = To::Row {
            row,
            at: Spot::Near,
            glides: false,
        };
        Go::once(row, to)
    });
    let list = list("folders", Rc::new(rows), Row::id, drawn);
    list.about(ROW_TALL + 1.0).go(go).el().pad(6.0).grow_down()
}

fn drawn(shown: &Row) -> El<Do> {
    let boxed = |icon, side, ink| middle(mark(icon, side, ink)).size(16.0, 16.0).stiff();
    let row = match shown {
        Row::Heading(said, first) => {
            let said = span(said.clone(), CAPTION.weight(SEMIBOLD), TERTIARY);
            let over = if *first { 8.0 } else { 16.0 };
            return words(said).lines(1).pads([over, 8.0, 5.0, 8.0]);
        }
        Row::Said(said) => {
            return words(span(said.clone(), SMALL, SECONDARY)).pad(8.0);
        }
        Row::Again(again) => {
            let again = small_button("Try Again", Tone::Quiet, offer(again));
            return row([again]).pads([0.0, 8.0, 0.0, 8.0]);
        }
        Row::Up(path, up) => {
            let path_said = words(span(path.clone(), BODY, SECONDARY)).cut_start();
            pill([
                boxed(icons::CHEVRON_LEFT, 14.0, SECONDARY),
                path_said.grow(),
            ])
            .name(format!("Back from {path}"))
            .help("Back")
            .press(offer(up))
        }
        Row::Browse { name, lit, does } => {
            let named = words(span(name.clone(), BODY, TEXT)).lines(1);
            let row = pill([boxed(icons::FOLDER, 14.0, SECONDARY), named.grow()]);
            lighted(row.name(name.clone()), *lit).press(offer(does))
        }
        Row::Folder {
            row,
            on,
            placed,
            everywhere,
        } => folder(row, on.as_ref(), *placed, *everywhere),
    };
    column([row]).pads([0.0, 0.0, 1.0, 0.0])
}

fn pill(kids: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    row(kids)
        .gap(8.0)
        .height(ROW_TALL)
        .pads([0.0, 4.0, 0.0, 8.0])
        .round(CONTROL)
        .hover(HOVER)
        .held(PRESSED)
}

fn lighted(row: El<Do>, lit: bool) -> El<Do> {
    if lit { row.fill(HOVER) } else { row }
}

/// A press takes a repository or a folder used before, and looks in any
/// other. An arrow at its end looks in the first kind too.
/// A row under a heading that names its device does not show it, but says it.
fn folder(
    row_of: &PlaceRow,
    on: Option<&(String, Drawing)>,
    placed: bool,
    everywhere: bool,
) -> El<Do> {
    let folder = &row_of.folder;
    let picture = match &folder.mark {
        Some(mark) => tile(Some(mark), false, 16.0),
        None => middle(mark(icons::FOLDER, 13.0, TERTIARY))
            .size(16.0, 16.0)
            .stiff(),
    };
    let named = rich(folder.name.iter().map(|run| match run.lit {
        true => span(run.text.clone(), BODY.weight(SEMIBOLD), ACCENT),
        false => span(run.text.clone(), BODY, TEXT),
    }));
    // It has the room the name leaves: the name is cut only once there is
    // none.
    let place = match placed {
        true => words(span(folder.shown.clone(), SMALL, TERTIARY))
            .cut_start()
            .grow(),
        false => space(),
    };
    let shown_on = maybe(on.filter(|_| everywhere), |(name, icon)| {
        row([
            mark(*icon, 13.0, SECONDARY).stiff(),
            words(span(name.clone(), SMALL, SECONDARY)).lines(1),
        ])
        .gap(5.0)
        .stiff()
    });
    let chosen = maybe(row_of.chosen.then_some(icons::CHECK), |check| {
        mark(check, 13.0, SECONDARY).stiff()
    });
    let press = offer(&row_of.press);
    let fade = if press.ready().is_some() { 1.0 } else { 0.5 };
    let name = plain(&folder.name);
    let name = match on {
        Some((device, _)) => format!("{name} on {device}"),
        None => name,
    };
    let kept = [
        (said::KEEP, &row_of.keep),
        (said::LET_GO, &row_of.let_go),
        (said::REMOVE, &row_of.remove),
    ];
    let menu = kept
        .into_iter()
        .filter(|(_, does)| **does != Offered::Hidden);
    let menu = menu.map(|(name, does)| Item::Do {
        name: name.to_owned(),
        offer: offer(does),
        ticked: false,
        shortcut: None,
    });
    let whole = pill([
        picture,
        named.cut_middle(),
        place,
        shown_on,
        chosen,
        // Room for the arrow over it.
        column([]).width(20.0).stiff(),
    ])
    .fade(fade)
    .name(name.clone())
    .help(folder.shown.clone())
    .role(Role::ListBoxOption)
    .on(row_of.chosen)
    .second_menu(menu.collect())
    .press(press);
    let arrow = mark(icons::CHEVRON_RIGHT, 12.0, TERTIARY);
    let arrow = match (folder.takes, offer(&row_of.look_in)) {
        (false, _) => middle(arrow)
            .size(24.0, ROW_TALL)
            .unfelt()
            .pads([0.0, 4.0, 0.0, 0.0]),
        (true, look_in @ Offer::Ready(_)) => {
            let look_in = middle(arrow)
                .size(BUTTON, BUTTON)
                .round(CONTROL)
                .hover(HOVER)
                .held(PRESSED)
                .name(format!("Look in {name}"))
                .help(format!("Look in {name}"))
                .press(look_in);
            if row_of.lit {
                look_in
            } else {
                look_in.on_hover()
            }
        }
        (true, _) => nothing(),
    };
    layers([
        lighted(whole, row_of.lit),
        arrow.side(Align::End).level(Align::Middle),
    ])
    .hover_group()
}

fn plain(name: &[ui_format::FoundRun]) -> String {
    name.iter().map(|run| run.text.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use app_core::FolderChoice;
    use ui_format::FoundRun;

    use super::*;
    use crate::told::told;

    #[test]
    fn a_folder_is_told_apart_from_one_of_the_same_name_on_another_device() {
        let drawn_on = |device: &str, everywhere| {
            let row = PlaceRow {
                device: ByteKey(device.as_bytes().to_vec()),
                folder: FolderChoice {
                    path: "/srv/amux".to_owned(),
                    shown: "~/amux".to_owned(),
                    name: vec![FoundRun {
                        text: "amux".to_owned(),
                        lit: false,
                    }],
                    takes: true,
                    in_repository: true,
                    mark: None,
                },
                lit: false,
                chosen: false,
                press: Offered::Ready(Act::NewAgent(
                    ByteKey(vec![1]),
                    NewAgentAct::Folders(FoldersAct::Close),
                )),
                look_in: Offered::Hidden,
                keep: Offered::Hidden,
                let_go: Offered::Hidden,
                remove: Offered::Hidden,
            };
            let row = Row::Folder {
                row: Box::new(row),
                on: Some((device.to_owned(), icons::FOLDER)),
                placed: true,
                everywhere,
            };
            told(move || drawn(&row))
        };
        for everywhere in [true, false] {
            for device in ["Studio", "Laptop"] {
                let said = drawn_on(device, everywhere);
                assert!(said.contains(&format!("\"amux on {device}\"")), "{said}");
            }
        }
    }
}
