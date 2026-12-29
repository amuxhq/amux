//! What new work starts from: a branch or a pull request; and how such a list
//! is drawn, with the field that searches it and takes one that is not listed.

use app_core::new_agent::{StartFromView, StartRow};
use app_core::{ByteKey, FieldId};
use gui::el::{El, Offer, column, mark, maybe, nothing, scroll, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::icons;
use ui_parts::said::offer;

use crate::FromApp;
use crate::controls::search_field;
use crate::does::Do;
use crate::look::*;
use crate::rows::{BETWEEN_PARTS, PLAIN, group, line, section};

pub fn start_from(profile: &ByteKey, view: &StartFromView, app: &FromApp) -> El<Do> {
    let look = app.look;
    let rows = |rows: &[StartRow]| group(look, PLAIN, rows.iter().map(|it| one(look, it)));
    let mut parts = vec![rows(&view.branches)];
    if !view.pull_requests.is_empty() {
        let title = section(look, "Carry on with a pull request", None);
        parts.push(column([title, rows(&view.pull_requests)]).gap(4.0));
    }
    parts.push(rows(view.typed.as_slice()));
    parts.extend(view.looking.as_deref().map(|said| quiet(look, said)));
    parts.extend(view.said.as_deref().map(|said| quiet(look, said)));
    searched(
        "start from",
        &FieldId::StartFrom(profile.clone()),
        parts,
        app,
    )
}

fn one(look: &Look, it: &StartRow) -> El<Do> {
    found(look, nothing(), &it.name, it.detail.as_ref(), it.chosen).press(offer(&it.pick))
}

/// One of a list there is a search of.
pub fn found(
    look: &Look,
    lead: El<Do>,
    name: &str,
    detail: Option<&String>,
    chosen: bool,
) -> El<Do> {
    let said = column([
        words(span(name.to_owned(), look.body, INK)),
        maybe(detail, |detail| {
            words(span(detail.clone(), look.detail, MUTED))
        }),
    ]);
    let ticked = maybe(chosen.then_some(icons::CHECK), |check| {
        mark(check, look.grown(18.0), ACCENT)
    });
    line(look, lead, said.gap(2.0), ticked)
        .held(HELD)
        .name(name)
        .help(detail.cloned().unwrap_or_default())
        .role(Role::ListBoxOption)
        .on(chosen)
}

pub fn quiet(look: &Look, said: &str) -> El<Do> {
    words(span(said.to_owned(), look.detail, MUTED)).pad_xy(MARGIN + PLAIN, 0.0)
}

/// Such a list, over the field that searches it at the foot where a thumb is.
pub fn searched(key: &str, field: &FieldId, parts: Vec<El<Do>>, app: &FromApp) -> El<Do> {
    let look = app.look;
    let [top, right, bottom, left] = app.around.clear();
    let parts = parts.into_iter().filter(|part| !part.is_nothing());
    let parts =
        column(parts.collect::<Vec<_>>())
            .gap(BETWEEN_PARTS)
            .pads([top + 4.0, right, 16.0, left]);
    let search = search_field(look, field, false, Offer::Hidden, Offer::Hidden);
    let foot = column([search]).pads([8.0, right + MARGIN, bottom + 10.0, left + MARGIN]);
    column([scroll(key, parts).fades(GROUND).grow_down(), foot]).grow_down()
}
