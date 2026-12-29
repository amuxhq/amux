//! Fields: a name, a search, a text.

use std::hash::Hash;

use app_core::kit::{self, KeysTarget, KeysWanted};
use app_desk::DeskIntent;
use gui::edit::{Given, Text};
use gui::el::{Align, El, Offer, layers, mark, nothing, row, words};
use gui::field::{Field, Look, field};
use gui::text::{Type, span};

use crate::composer::core_edit;
use crate::controls::{Controls, field_frame, typed_in};
use crate::theme::*;
use crate::{Do, icons, middle};

/// A field of one line for words the core holds.
pub fn line_field<I: Into<DeskIntent>>(
    key: impl Hash,
    given: &kit::Given,
    set: Type,
    typed: impl Fn(kit::Edit) -> I + 'static,
) -> Field<Do> {
    core_field(key, given, set, 0.0, typed)
}

/// A field of many lines for words the core holds.
pub fn lines_field<I: Into<DeskIntent>>(
    key: impl Hash,
    given: &kit::Given,
    set: Type,
    typed: impl Fn(kit::Edit) -> I + 'static,
) -> Field<Do> {
    core_field(key, given, set, 4.0, typed)
}

fn core_field<I: Into<DeskIntent>>(
    key: impl Hash,
    given: &kit::Given,
    set: Type,
    leading: f32,
    typed: impl Fn(kit::Edit) -> I + 'static,
) -> Field<Do> {
    let look = Look {
        set,
        leading,
        ink: TEXT,
        placeholder: SECONDARY,
        caret: TEXT,
    };
    let given = Given {
        rev: given.rev,
        text: Text::plain(given.words.text.clone()),
    };
    field(key, given, look, move |edit| {
        Do::Core(typed(core_edit(edit)).into())
    })
}

/// A search over what is beneath it, with a way to empty it. `hint` is the
/// keys that lead here, while nothing is written.
#[track_caller]
pub fn search(
    field: Field<Do>,
    name: &str,
    empty: bool,
    hint: &str,
    clear: Offer<Do>,
    at: KeysTarget,
    wanted: Option<&KeysWanted>,
) -> El<Do> {
    let field = field.placeholder(name).el([]).name(name).grow();
    let end = match empty {
        true => row([words(span(hint.to_owned(), CAPTION, TERTIARY)).lines(1)]),
        false => middle(mark(icons::X, 12.0, SECONDARY))
            .size(18.0, 18.0)
            .round(TAG)
            .name("Clear")
            .help("Clear")
            .pressable(clear),
    };
    search_box(typed_in(field, at, wanted), end.stiff())
}

/// The frame of a search, with what stands at its end.
#[track_caller]
pub fn search_box(field: El<Do>, end: El<Do>) -> El<Do> {
    row([mark(icons::SEARCH, 14.0, TERTIARY), field, end])
        .gap(8.0)
        .height(30.0)
        .pad_xy(9.0, 0.0)
        .fill(WELL)
        .round(CONTROL)
}

/// A field in a frame of its own, as in a sheet.
#[track_caller]
pub fn boxed(field: Field<Do>, name: &str, at: KeysTarget, wanted: Option<&KeysWanted>) -> El<Do> {
    let field = typed_in(field.el([]), at, wanted).name(name);
    field_frame(
        layers([field.level(Align::Middle)])
            .pad_xy(10.0, 0.0)
            .height(32.0),
    )
}

/// Words in red under a field, saying what is wrong with them.
#[track_caller]
pub fn refused(why: Option<String>) -> El<Do> {
    match why {
        Some(why) => words(span(why, BODY, FAILURE)),
        None => nothing(),
    }
}
