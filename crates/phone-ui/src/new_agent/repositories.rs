//! Which repository a sandbox is of: one the person's devices know, one of
//! theirs on GitHub, or any other that is typed.

use app_core::new_agent::{RepositoriesView, RepositoryChoice};
use app_core::{ByteKey, FieldId};
use gui::el::{El, column, row};
use ui_parts::said::offer;
use ui_parts::tile::tile;

use super::start_from::{found, quiet, searched};
use crate::FromApp;
use crate::does::Do;
use crate::look::*;
use crate::rows::{AFTER_LEAD, LEAD, group, section};
use crate::sandboxes::small;

pub fn repositories(profile: &ByteKey, view: &RepositoriesView, app: &FromApp) -> El<Do> {
    let look = app.look;
    let one = |it: &RepositoryChoice| {
        let side = look.grown(LEAD).min(32.0);
        let lead = tile(&look.parts, it.mark.as_ref(), false, side);
        found(look, lead, &it.name, it.detail.as_ref(), it.chosen).press(offer(&it.pick))
    };
    let rows = |rows: &[RepositoryChoice]| group(look, AFTER_LEAD, rows.iter().map(one));
    let mut parts = vec![rows(&view.yours)];
    if !view.on_github.is_empty() {
        let title = section(look, "On GitHub", None);
        parts.push(column([title, rows(&view.on_github)]).gap(4.0));
    }
    parts.push(rows(view.typed.as_slice()));
    parts.extend(view.looking.as_deref().map(|said| quiet(look, said)));
    parts.extend(view.said.as_deref().map(|said| quiet(look, said)));
    parts.extend(
        view.sign_in
            .as_ref()
            .map(|button| row([small(look, button, "GitHub", INK)]).pad_xy(MARGIN, 0.0)),
    );
    let field = FieldId::FindRepository(profile.clone());
    searched("repositories", &field, parts, app)
}
