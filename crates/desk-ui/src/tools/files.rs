//! Looking through the files on a device: an agent's folders with the file
//! opened beside them, a file in a tab of its own, or a device's own folders
//! over the Devices part.

use app_core::files::{FileShows, FileView, FilesAct, FilesOf, FilesPane};
use app_core::{Act, FileCrumb, FilesProblem};
use app_desk::{DeskIntent, DeskScreen, Shows, ToolsAct};
use gui::color::Shade;
use gui::el::{Align, El, Offer, by_hand_wide, column, mark, maybe, nothing, row, space, words};
use gui::geom::{Size, rect};
use gui::layout::Placing;
use gui::text::span;

use super::file::body;
use super::folders::{folders, tall};
use super::{Of, bar, centre, counts, list_button};
use crate::controls::{
    Controls, Tone, icon_button, line_across, refresh_button, small_button, spinner, waiting,
};
use crate::drawn::Drawn;
use crate::theme::*;
use crate::words::{files as say, offer};
use crate::{Do, icons, middle};

/// As wide as this, the folders stand beside the file.
const ROOMY: f32 = 760.0;
const LIST: f32 = 262.0;

/// The bar over a file, and what is between it and what opens from it.
const BAR: f32 = 44.0;

/// One look through files, and where it stands.
pub(super) struct Look<'a> {
    pub desk: &'a DeskScreen,
    pub drawn: &'a Drawn,
    pub of: &'a FilesOf,
    /// None until the core has something of it.
    pub pane: Option<&'a FilesPane>,
    pub file: Option<&'a FileView>,
    /// The device they are on.
    pub device: &'a str,
    /// Opens the search of the folders.
    pub find: Offer<Do>,
    pub mac: bool,
    width: f32,
    /// From under the title row to the window's end.
    tall: f32,
    /// The file has a tab of its own, with no folders.
    alone: bool,
    /// Whether the folders stand beside a file, and were brought up over it.
    list: [bool; 2],
    /// Stands them beside it, or brings them up over it.
    lists: Box<dyn Fn(bool, bool) -> Do + 'a>,
    /// Back to the device's page.
    back: Offer<Do>,
}

/// The file a tab shows, alone or beside the folders.
pub(super) fn file_of<'a>(
    desk: &'a DeskScreen,
    of: &FilesOf,
    shows: &Shows,
) -> Option<&'a FileView> {
    let mut open = desk.files.get(of)?.open.iter();
    match shows {
        Shows::File(id) => open.find(|file| file.id == *id),
        _ => open.next(),
    }
}

/// An agent's files, in the tab in front.
pub(super) fn beside_chat(tool: &Of<'_>, shows: &Shows) -> El<Do> {
    let of = FilesOf::Agent(tool.id.clone());
    let pane = tool.desk.files.get(&of);
    let alone = matches!(shows, Shows::File(_));
    let file = file_of(tool.desk, &of, shows);
    if alone && file.is_none() {
        return waiting(say::LOADING);
    }
    files(&Look {
        desk: tool.desk,
        drawn: tool.drawn,
        of: &of,
        pane,
        file,
        device: &tool.tools.device,
        find: offer(&tool.desk.frame.menu.find),
        mac: tool.mac,
        width: tool.width,
        tall: tool.tall,
        alone,
        list: [tool.tools.list_beside, tool.tools.list_over],
        lists: Box::new(|roomy, on| {
            tool.tools_do(match roomy {
                true => ToolsAct::Beside(on),
                false => ToolsAct::Over(on),
            })
        }),
        back: Offer::Hidden,
    })
}

/// A device's own files, over the rest of the Devices part; nothing while
/// they are not looked through.
pub fn of_device(desk: &DeskScreen, drawn: &Drawn, room: Size, mac: bool) -> Option<El<Do>> {
    let device = desk.frame.device.as_ref()?;
    let pane = desk.files.get(&device.of);
    Some(files(&Look {
        desk,
        drawn,
        of: &device.of,
        pane,
        file: file_of(desk, &device.of, &Shows::Files),
        device: &device.device,
        find: offer(&device.find),
        mac,
        width: room.width,
        tall: room.height,
        alone: false,
        list: [device.list_beside, device.list_over],
        lists: Box::new(|roomy, on| {
            Do::Core(match roomy {
                true => DeskIntent::DeviceBeside(on),
                false => DeskIntent::DeviceOver(on),
            })
        }),
        back: offer(&device.close),
    }))
}

impl Look<'_> {
    pub fn act(&self, act: FilesAct) -> Do {
        Act::Files(self.of.clone(), act).into()
    }

    fn roomy(&self) -> bool {
        self.width >= ROOMY
    }
}

fn files(look: &Look<'_>) -> El<Do> {
    let shown = match look.file {
        None => folders(look),
        Some(file) => {
            let [beside, over] = look.list;
            let list = match !look.alone && look.roomy() && (beside || over) {
                true => row([column([]).width(1.0).fill(LINE), folders(look).grow()])
                    .cross(Align::Stretch)
                    .width(LIST)
                    .stiff(),
                false => nothing(),
            };
            row([column([body(look, file)]).grow(), list])
                .cross(Align::Stretch)
                .grow_down()
        }
    };
    column([top(look), strips(look), shown]).grow_down()
}

// --- the bar -------------------------------------------------------------

fn top(look: &Look<'_>) -> El<Do> {
    let back = icon_button(
        icons::ARROW_LEFT,
        &format!("Back to {}", look.device),
        "",
        look.back.clone(),
    );
    let refresh = maybe(look.pane, |pane| {
        let does = match pane.refresh.going {
            true => Offer::Off("Refreshing".to_owned()),
            false => offer(&pane.refresh.press),
        };
        refresh_button("Refresh", does)
    });
    let Some(file) = look.file else {
        let folder = look.pane.and_then(|pane| pane.folders.first());
        return bar([
            back,
            maybe(folder, |folder| {
                words(span(folder.name.clone(), BODY.weight(MEDIUM), TEXT))
                    .lines(1)
                    .pads([0.0, 0.0, 0.0, 6.0])
                    .help(folder.shown.clone())
            }),
            space(),
            maybe(folder, |folder| {
                small_button(say::NEW_AGENT, Tone::Quiet, offer(&folder.new_agent))
            }),
            refresh,
        ]);
    };
    let source = matches!(file.shows, FileShows::Lines(_));
    let turn = match source {
        true => icon_button(icons::CODE, "Show formatted", "", offer(&file.turn)).fill(CHIP),
        false => icon_button(icons::CODE, "Show source", "", offer(&file.turn)),
    };
    // It opens where it can be written in, or else is shown where it lies.
    let reveal = match look.mac {
        true => "Show in Finder",
        false => "Show in Explorer",
    };
    let outside = match offer(&file.edit) {
        Offer::Hidden => icon_button(icons::FOLDER, reveal, "", offer(&file.reveal)),
        edit => icon_button(icons::EXTERNAL_LINK, "Open in editor", "", edit),
    };
    let button = |icon, name: &str, it| icon_button(icon, name, "", offer(it));
    bar([
        back,
        path(look, file),
        changed(file),
        space(),
        maybe(file.reading.then_some("Reading"), spinner),
        turn,
        button(icons::SEARCH, say::FIND, &file.find),
        refresh,
        outside,
        button(icons::ARROW_DOWN_TO_LINE, "Save a copy…", &file.save),
        button(icons::SHARE, "Share…", &file.share),
        list(look),
    ])
}

fn changed(file: &FileView) -> El<Do> {
    // A binary file has changed with no lines to count.
    let lines = file.changed.filter(|it| it.added + it.removed > 0);
    maybe(lines, |it| {
        row([counts(it.added, it.removed, SMALL)])
            .height(24.0)
            .stiff()
            .pad_xy(6.0, 0.0)
            .round(TAG)
            .name("Show in Review")
            .help("Show in Review")
            .pressable(offer(&file.show_change))
    })
}

/// Stands the folders beside the file, or brings them up over it.
fn list(look: &Look<'_>) -> El<Do> {
    if look.alone {
        return nothing();
    }
    let roomy = look.roomy();
    let on = look.list[1] || roomy && look.list[0];
    let name = if on {
        "Hide the folders"
    } else {
        "Show the folders"
    };
    let over = match on && !roomy {
        true => {
            // It stands under the bar its button is in. With no room there it
            // would be moved up, over the title row and the window's buttons.
            let most = (look.tall - BAR).min(560.0);
            folders(look).height(tall(look).min(most)).name("Folders")
        }
        false => nothing(),
    };
    let does = (look.lists)(roomy, !on);
    list_button(name, on, does, (look.lists)(false, false), over)
}

/// Between the parts of a path.
const APART: f32 = 5.0;

/// Where a file is, each folder a way to what else is there, and the
/// function being read. Where that is too long the folders furthest from the
/// file go first.
fn path(look: &Look<'_>, file: &FileView) -> El<Do> {
    let whole = [FileCrumb {
        name: file.name.clone(),
        path: file.path.clone(),
    }];
    let crumbs = match &file.crumbs[..] {
        [] => &whole,
        crumbs => crumbs,
    };
    let (name, above) = crumbs.split_last().expect("at least its own name");
    let word = |said: &str, ink: Shade| words(span(said.to_owned(), BODY, ink)).lines(1);
    let folder = |crumb: &FileCrumb| {
        let open = look.act(FilesAct::Folder(crumb.path.clone()));
        row([
            word(&crumb.name, SECONDARY)
                .hover_ink(TEXT)
                .name(crumb.name.clone())
                .press(Offer::Ready(open)),
            word("/", QUATERNARY).stiff(),
        ])
        .gap(APART)
    };
    let scope = match super::file::scope(look, file) {
        [] => String::new(),
        scope => format!("› {}", scope.join(" › ")),
    };
    let reads = !scope.is_empty();
    let kids = [word("…", TERTIARY)]
        .into_iter()
        .chain(above.iter().map(folder))
        .chain([
            words(span(name.name.clone(), BODY.weight(MEDIUM), TEXT)).lines(1),
            word(&scope, SECONDARY),
        ]);
    let folders = above.len();
    let naturals = move |room: &mut Placing<'_>| -> Vec<f32> {
        (0..folders + 3).map(|kid| room.natural(kid)).collect()
    };
    let wide = move |room: &mut Placing<'_>| {
        let shown = naturals(room);
        let last = if reads { folders + 3 } else { folders + 2 };
        let whole = shown[1..last].iter().map(|it| it + APART).sum::<f32>();
        (48.0, whole - APART)
    };
    by_hand_wide(kids, wide, move |room| {
        let naturals = naturals(room);
        let fit = fit(
            &naturals[..=folders + 1],
            reads.then_some(naturals[folders + 2]),
            room.width,
        );
        let mut x = 0.0;
        for (kid, width) in fit {
            let tall = room.height_at(kid, width);
            room.put(kid, rect(x, (BUTTON - tall) / 2.0, width, tall));
            x += width + APART;
        }
        BUTTON
    })
    .height(BUTTON)
    .pads([0.0, 0.0, 0.0, 6.0])
    .help(file.path.clone())
}

/// Which parts of a path show, and how wide. `path` is the sign for folders
/// left out, the folders and the name; the function comes after.
fn fit(path: &[f32], scope: Option<f32>, room: f32) -> Vec<(usize, f32)> {
    let (name, folders) = (path.len() - 1, path.len() - 2);
    let scope = scope.map_or(0.0, |scope| scope + APART);
    let mut long: f32 = path[1..].iter().map(|it| it + APART).sum::<f32>() - APART;
    let mut dropped = 0;
    let sign = |dropped| if dropped > 0 { path[0] + APART } else { 0.0 };
    while dropped < folders && long + sign(dropped) + scope > room {
        dropped += 1;
        long -= path[dropped] + APART;
    }
    let left = room - long - sign(dropped);
    let mut shown = Vec::new();
    if dropped > 0 {
        shown.push((0, path[0]));
    }
    shown.extend((dropped + 1..name).map(|at| (at, path[at])));
    shown.push((name, path[name].min(path[name] + left).max(0.0)));
    // A few letters of a function say nothing.
    let whole = scope - APART;
    let scope = whole.min(left - APART);
    if scope > 0.0 && (scope == whole || scope > 48.0) {
        shown.push((name + 1, scope));
    }
    shown
}

// --- what is said over the files -----------------------------------------

fn strips(look: &Look<'_>) -> El<Do> {
    let Some(pane) = look.pane else {
        return nothing();
    };
    let mut all = Vec::new();
    match look.file {
        Some(file) => {
            if file.cut && matches!(file.shows, FileShows::Lines(_)) {
                all.push(strip(say::cut(file.size), SECONDARY, Offer::Hidden));
            }
            let why = file.not_again.as_ref();
            all.extend(why.map(|why| {
                let said = say::not_again(why, look.device, false);
                strip(said, FAILURE, Offer::Hidden)
            }));
        }
        None => {
            let folder = pane.folders.first();
            let why = folder.and_then(|folder| folder.not_again.as_ref());
            all.extend(why.map(|why| {
                let said = say::not_again(why, look.device, true);
                strip(said, FAILURE, Offer::Hidden)
            }));
        }
    }
    all.extend(pane.failed.iter().map(|failed| {
        let why = say::problem(&failed.why, look.device, false);
        let said = format!("{}: {why}", failed.name);
        strip(said, FAILURE, offer(&failed.put_away))
    }));
    column(all)
}

fn strip(said: String, ink: Shade, away: Offer<Do>) -> El<Do> {
    let away = middle(mark(icons::X, 12.0, SECONDARY))
        .size(18.0, 18.0)
        .stiff()
        .round(TAG)
        .name("Dismiss")
        .help("Dismiss")
        .pressable(away);
    column([
        row([words(span(said, SMALL, ink)).grow(), away])
            .cross(Align::Start)
            .gap(6.0)
            .pad_xy(12.0, 8.0),
        line_across(),
    ])
}

/// Why there is nothing to show, where it would have been. A device that is
/// away is asked again by itself once it is back.
pub(super) fn problem_note(
    why: &FilesProblem,
    device: &str,
    folder: bool,
    again: Offer<Do>,
) -> El<Do> {
    let icon = match why {
        FilesProblem::Offline => icons::OFFLINE,
        FilesProblem::NotAllowed => icons::LOCK,
        FilesProblem::Ask => icons::SHIELD_ALERT,
        FilesProblem::Failed { .. } => icons::CIRCLE_ALERT,
        FilesProblem::Gone | FilesProblem::NotAFile | FilesProblem::NotAFolder => {
            if folder {
                icons::FOLDER
            } else {
                icons::FILE_QUESTION
            }
        }
    };
    let says = |said: String, set, ink| {
        let said = words(span(said, set, ink)).lines_stand(Align::Middle);
        said.most_width(320.0).side(Align::Middle)
    };
    centre([column([
        mark(icon, 22.0, TERTIARY).side(Align::Middle),
        says(say::problem(why, device, folder), BODY, SECONDARY),
        maybe(say::detail(why), |detail| {
            says(detail.to_owned(), SMALL, TERTIARY)
        }),
        match why {
            FilesProblem::Offline => nothing(),
            _ => column([small_button("Try Again", Tone::Quiet, again).side(Align::Middle)])
                .pads([4.0, 0.0, 0.0, 0.0]),
        },
    ])
    .gap(8.0)])
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn a_long_path_loses_its_first_folders_then_the_function_and_last_of_all_its_name() {
        // The sign for what is left out, three folders and the name.
        let path = [10.0, 50.0, 50.0, 50.0, 60.0];
        let shown = |room| fit(&path, Some(100.0), room);
        let parts = |room| shown(room).iter().map(|it| it.0).collect::<Vec<_>>();
        assert_eq!(parts(400.0), [1, 2, 3, 4, 5]);
        assert_eq!(parts(300.0), [0, 2, 3, 4, 5]);
        assert_eq!(parts(250.0), [0, 3, 4, 5]);
        assert_eq!(parts(180.0), [0, 4, 5]);
        assert_eq!(shown(150.0), [(0, 10.0), (4, 60.0), (5, 70.0)]);
        assert_eq!(parts(100.0), [0, 4]);
        assert_eq!(shown(55.0), [(0, 10.0), (4, 40.0)]);
    }
}
