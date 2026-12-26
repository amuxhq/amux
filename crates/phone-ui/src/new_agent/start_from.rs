//! What new work starts from: a branch or a pull request. The field that
//! searches them, and takes one that is not listed, is at the foot where a
//! thumb is.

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
    let [top, right, bottom, left] = app.around.clear();
    let quiet =
        |said: &str| words(span(said.to_owned(), look.detail, MUTED)).pad_xy(MARGIN + PLAIN, 0.0);
    let rows = |rows: &[StartRow]| group(look, PLAIN, rows.iter().map(|it| one(look, it)));
    let mut parts = vec![rows(&view.branches)];
    if !view.pull_requests.is_empty() {
        let title = section(look, "Carry on with a pull request", None);
        parts.push(column([title, rows(&view.pull_requests)]).gap(4.0));
    }
    parts.extend(
        view.typed
            .as_ref()
            .map(|it| group(look, PLAIN, [one(look, it)])),
    );
    if view.looking {
        parts.push(quiet("Looking for branches…"));
    }
    parts.extend(view.said.as_deref().map(quiet));
    let parts = parts.into_iter().filter(|part| !part.is_nothing());
    let parts =
        column(parts.collect::<Vec<_>>())
            .gap(BETWEEN_PARTS)
            .pads([top + 4.0, right, 16.0, left]);
    let field = FieldId::StartFrom(profile.clone());
    let search = search_field(look, &field, false, Offer::Hidden, Offer::Hidden);
    let foot = column([search]).pads([8.0, right + MARGIN, bottom + 10.0, left + MARGIN]);
    column([scroll("start from", parts).fades(GROUND).grow_down(), foot]).grow_down()
}

fn one(look: &Look, it: &StartRow) -> El<Do> {
    let said = column([
        words(span(it.name.clone(), look.body, INK)),
        maybe(it.detail.as_ref(), |detail| {
            words(span(detail.clone(), look.detail, MUTED))
        }),
    ]);
    let chosen = maybe(it.chosen.then_some(icons::CHECK), |check| {
        mark(check, look.grown(18.0), ACCENT)
    });
    line(look, nothing(), said.gap(2.0), chosen)
        .held(HELD)
        .name(it.name.clone())
        .help(it.detail.clone().unwrap_or_default())
        .role(Role::ListBoxOption)
        .on(it.chosen)
        .press(offer(&it.pick))
}
