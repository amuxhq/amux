//! An open file: its lines numbered and coloured, its prose as it reads, or
//! the picture it is.

use std::rc::Rc;
use std::sync::Arc;

use app_core::files::{FileAct, FileFind, FileShows, FileView, FilesAct, FilesOf};
use app_core::kit::{ChatId, KeysTarget};
use app_core::{Act, ByteKey, FieldId};
use app_desk::CODE_USUAL;
use gui::el::{
    Align, El, Offer, by_hand, column, layers, maybe, nothing, picture, row, scroll, words,
};
use gui::geom::rect;
use gui::paint::Pixels;
use gui::text::span;
use gui::window::{Key, Modifiers};
use ui_parts::file::{Block, Open};

use super::files::{Look, problem_note};
use super::{centre, foot_bar};
use crate::contents::{Lines, Prose, Shown};
use crate::controls::{Tone, icon_button, line_across, small_button, typed_in, waiting};
use crate::fields::{line_field, search_box};
use crate::prose::Leads;
use crate::theme::*;
use crate::words::{files as say, offer};
use crate::{Do, icons};

/// Above a file's first line and below its last.
const MARGIN: f32 = 8.0;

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

fn code_lines(look: &Look<'_>, file: &FileView, key: &ByteKey, lines: &Arc<Lines>) -> El<Do> {
    let size = look.desk.frame.code_size as f32;
    let list = open(look, file).lines(Rc::new(LOOK.clone()), size, key, lines, false);
    list.el()
        .pad_xy(0.0, MARGIN)
        .selects()
        .name(file.name.clone())
}

fn open<'a>(look: &Look<'a>, file: &'a FileView) -> Open<'a> {
    Open {
        of: look.of,
        file,
        contents: &look.drawn.files,
    }
}

// --- finding in it -------------------------------------------------------

fn find(look: &Look<'_>, file: &FileView) -> El<Do> {
    let Some(search) = &file.search else {
        return nothing();
    };
    let key = match &file.shows {
        FileShows::Lines(key) => Some(key),
        _ => None,
    };
    let found = key.and_then(|key| open(look, file).matches(key));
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

fn reads(look: &Look<'_>, file: &FileView, prose: &Prose) -> El<Do> {
    let chat: Option<&ChatId> = match look.of {
        FilesOf::Agent(chat) => Some(chat),
        FilesOf::Device { .. } => None,
    };
    let leads = Leads {
        files: look.of.clone(),
        chat: chat.cloned(),
        preview: chat.and_then(|chat| {
            let previews = look.desk.chats.get(chat)?.previews.as_ref()?;
            previews.device.clone()
        }),
    };
    let scale = look.desk.frame.code_size as f32 / CODE_USUAL as f32;
    let view = |block: &Block| {
        column([column([block.el()])
            .pad_xy(BESIDE, 0.0)
            .grow()
            .most_width(READING_WIDTH + 2.0 * BESIDE)
            .side(Align::Middle)])
        .scaled(block.scale)
    };
    let list = open(look, file).prose(Rc::new(LOOK.clone()), prose, leads, scale, view);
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
