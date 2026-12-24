//! An open file: its lines numbered and coloured, its prose as it reads, or
//! the picture it is.

use std::rc::Rc;
use std::sync::Arc;

use app_core::files::{FileAct, FileFind, FileShows, FileView, FilesAct, FilesOf, FilesPane};
use app_core::{ByteKey, FieldId};
use app_phone::PhoneScreen;
use gui::el::{El, Offer, by_hand, column, maybe, nothing, picture, row, scroll, words};
use gui::geom::rect;
use gui::paint::Pixels;
use gui::text::span;
use ui_parts::contents::Shown;
use ui_parts::file::{Block, Open};
use ui_parts::prose::Leads;
use ui_parts::said::offer;
use ui_parts::{files as say, icons};

use super::{act, note, on, problem, searches, strips, trail};
use crate::FromApp;
use crate::controls::{icon_button, segmented};
use crate::does::Do;
use crate::fields::Written;
use crate::foot::{bar, over_foot, shuts};
use crate::look::*;

fn view<'a>(
    screen: &'a PhoneScreen,
    of: &FilesOf,
    id: u64,
) -> Option<(&'a FilesPane, &'a FileView)> {
    let pane = screen.files.get(of)?;
    Some((pane, pane.open.iter().find(|file| file.id == id)?))
}

pub fn file(screen: &PhoneScreen, of: &FilesOf, id: u64, app: &FromApp) -> El<Do> {
    let look = app.look;
    let Some((pane, file)) = view(screen, of, id) else {
        return note(look, say::LOADING).pads(app.around.clear());
    };
    let device = on(screen, of);
    let open = Open {
        of,
        file,
        contents: &app.drawn.files,
    };
    let foot = match (&file.search, file.picked) {
        (Some(_), _) => Some(find(look, &open)),
        (None, Some(lines)) if matches!(file.shows, FileShows::Lines(_)) => {
            let said = words(span(say::picked(lines), look.body, MUTED)).lines(1);
            let away = shuts(look, "Unselect", offer(&file.let_go));
            // Without an agent there is no message to add them to.
            let (name, does) = match offer(&file.refer) {
                Offer::Hidden => ("Copy", offer(&file.copy)),
                does => ("Add to Message", does),
            };
            Some(bar(look, [away, said], name, does))
        }
        _ => None,
    };
    over_foot(app, [foot], file.search.is_some(), |clear| {
        let [top, right, bottom, left] = clear;
        let not_again = file.not_again.as_ref();
        let not_again = not_again.map(|why| say::not_again(why, device, false));
        let cut = file.cut && !matches!(file.shows, FileShows::Nothing);
        let above = [
            trail(look, of, &file.crumbs),
            strips(look, pane, not_again, device),
            maybe(cut.then_some(file.size), |size| {
                let said = words(span(say::cut(size), look.detail, MUTED));
                column([said]).pad_xy(MARGIN, 8.0).fill(SUNKEN)
            }),
            turns(look, file),
        ];
        column([
            column(above).pads([top, right, 0.0, left]),
            body(
                &open,
                device,
                screen,
                app,
                [app.around.kept(), right, bottom, left],
            )
            .grow_down(),
        ])
    })
}

/// The field its text is searched with.
pub fn written(screen: &PhoneScreen, of: &FilesOf, id: u64) -> Vec<Written> {
    let search = view(screen, of, id).and_then(|(_, file)| file.search.as_ref());
    let written = search.map(|search| {
        let field = FieldId::FileSearch(of.clone(), id);
        Written::new(field, search.words.clone(), say::FIND)
    });
    written.into_iter().collect()
}

/// Between prose as it reads and its source.
fn turns(look: &Look, file: &FileView) -> El<Do> {
    let turn = offer(&file.turn);
    if turn == Offer::Hidden {
        return nothing();
    }
    let reads = matches!(file.shows, FileShows::Prose(_));
    let to = |on: bool| match on {
        // Where it is already there is nothing to turn.
        true => Offer::Off(String::new()),
        false => turn.clone(),
    };
    let choices = [
        ("Preview", reads, to(reads)),
        ("Source", !reads, to(!reads)),
    ];
    column([segmented(look, "Shown", choices)]).pads([4.0, MARGIN, 8.0, MARGIN])
}

fn body(
    open: &Open<'_>,
    device: &str,
    screen: &PhoneScreen,
    app: &FromApp,
    clear: [f32; 4],
) -> El<Do> {
    let (look, file) = (app.look, open.file);
    let shown = |key: &ByteKey| open.contents.shown(key);
    let says = |said: &str| scroll("file note", note(look, said).pads(clear));
    let [top, right, bottom, left] = clear;
    let parts = || Rc::new(look.parts.clone());
    match &file.shows {
        FileShows::Reading => says(say::LOADING),
        FileShows::Not(why) => {
            let why = problem(look, why, device, false, offer(&file.again));
            scroll("file problem", why.pads(clear))
        }
        FileShows::Empty => says(say::EMPTY),
        FileShows::Nothing => says(&say::no_preview(file.size)),
        FileShows::Lines(key) => match shown(key) {
            Some(Shown::Lines(lines)) => {
                let list = open.lines(parts(), look.code_size, key, lines, true);
                let list = list.el().pads([top + 8.0, right, bottom + 8.0, left]);
                list.selects().name(file.name.clone())
            }
            _ => says(say::LOADING),
        },
        FileShows::Prose(key) => match shown(key) {
            Some(Shown::Prose(prose)) => {
                let leads = leads(screen, open.of);
                let view = |block: &Block| column([block.el()]).pad_xy(MARGIN, 0.0);
                let list = open.prose(parts(), prose, leads, 1.0, view);
                let list = list.el().pads([top + 8.0, right, bottom + 8.0, left]);
                list.selects().name(file.name.clone())
            }
            _ => says(say::LOADING),
        },
        FileShows::Picture { content, .. } => match shown(content) {
            Some(Shown::Picture(pixels)) => drawing(open, pixels, clear),
            Some(Shown::Not) => says(&say::no_preview(file.size)),
            _ => says(say::LOADING),
        },
    }
}

fn leads(screen: &PhoneScreen, of: &FilesOf) -> Leads {
    let chat = match of {
        FilesOf::Agent(chat) => Some(chat),
        FilesOf::Device { .. } => None,
    };
    let preview = chat.and_then(|chat| {
        let previews = screen.chats.get(chat)?.previews.as_ref()?;
        previews.device.clone()
    });
    Leads {
        files: of.clone(),
        chat: chat.cloned(),
        preview,
    }
}

/// The search of its text: how many hold the words, and the way from one to
/// the next.
fn find(look: &Look, open: &Open<'_>) -> El<Do> {
    let file = open.file;
    let Some(search) = &file.search else {
        return nothing();
    };
    let key = match &file.shows {
        FileShows::Lines(key) => Some(key),
        _ => None,
    };
    let typed = &search.words.words.text;
    let found = key.and_then(|key| open.matches(key));
    let found = found.filter(|(found, _)| found.answers(typed));
    let count = found.as_ref().map(|(found, at)| {
        let said = say::matches(*at, found.count);
        words(span(said, look.caption, MUTED)).lines(1).stiff()
    });
    let any = matches!(found, Some((_, Some(_))));
    let step = |on| {
        let step = FilesAct::File(file.id, FileAct::Find(FileFind::Step(on)));
        match any {
            true => Offer::Ready(act(open.of, step)),
            false => Offer::Off(String::new()),
        }
    };
    let side = [36.0, 44.0];
    let steps = row([
        maybe(count, |count| count),
        icon_button(look, icons::CHEVRON_UP, "Previous Match", side, step(false)),
        icon_button(look, icons::CHEVRON_DOWN, "Next Match", side, step(true)),
    ]);
    let field = FieldId::FileSearch(open.of.clone(), file.id);
    searches(look, &field, None, steps.stiff(), offer(&search.close))
}

/// As large as it is or as there is room across. Two of its pixels make a
/// point, as on the screens most were taken from.
fn drawing(open: &Open<'_>, pixels: &Arc<Pixels>, clear: [f32; 4]) -> El<Do> {
    let (wide, tall) = (pixels.width as f32 / 2.0, pixels.height as f32 / 2.0);
    let named = picture(pixels.clone()).name(open.file.name.clone());
    let shown = by_hand([named], move |room| {
        let width = wide.min(room.width);
        let height = tall * width / wide;
        room.put(0, rect((room.width - width) / 2.0, 0.0, width, height));
        height
    });
    let [top, right, bottom, left] = clear;
    let shown =
        column([shown]).pads([top + MARGIN, right + MARGIN, bottom + MARGIN, left + MARGIN]);
    scroll("picture", shown)
}
