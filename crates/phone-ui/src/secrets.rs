//! The keys and passwords agents may ask for: their page, and the form one is
//! written in. The core says all of it, in its own words.

use app_core::secrets::{OpensRow, SecretRow, SecretSheet, SecretsPage};
use app_core::{FieldId, Offer};
use gui::el::{El, Item, column, hosted, mark, nothing, words};
use gui::text::span;
use ui_parts::icons;
use ui_parts::said::offer;

use crate::FromApp;
use crate::controls::{Tone, answers, button};
use crate::devices::glyph;
use crate::does::Do;
use crate::fields::{Written, number};
use crate::look::*;
use crate::rows::*;
use crate::sandboxes::{notice_panel, title, two};

pub fn secrets(it: &SecretsPage, app: &FromApp) -> El<Do> {
    let look = app.look;
    if it.loading {
        return page(app, "secrets", [waiting(look, "Loading secrets…")]);
    }
    let quiet = |said: &String| margin([words(span(said.clone(), look.detail, MUTED))]);
    let mut parts = Vec::new();
    parts.extend(
        it.trouble
            .as_ref()
            .map(|it| column([notice_panel(look, it)]).pad_xy(FLOATS_IN, 0.0)),
    );
    parts.extend(it.about.as_ref().map(quiet));
    let mut rows: Vec<_> = it.secrets.iter().map(|it| secret(look, it)).collect();
    let ink = match it.add.act {
        Offer::Ready(_) => ACCENT,
        _ => FAINT,
    };
    let add = action(look, Some(icons::PLUS), &it.add.label, ink);
    rows.push(
        add.held(HELD)
            .name(it.add.label.clone())
            .press(offer(&it.add.act)),
    );
    let mut kept = vec![
        section(look, &it.saved_title, None),
        group(look, AFTER_LEAD, rows),
    ];
    kept.extend(it.cannot_add.iter().chain(&it.kept).map(quiet));
    parts.push(column(kept).gap(8.0));
    if !it.opens.is_empty() {
        let rows = it.opens.iter().map(|it| opener(look, it));
        parts.push(
            column([
                section(look, &it.opens_title, None),
                group(look, AFTER_LEAD, rows),
                quiet(&it.opens_about),
            ])
            .gap(8.0),
        );
    }
    if !it.lost.is_empty() {
        let rows = it.lost.iter().map(|it| secret(look, it));
        parts.push(
            column([
                section(look, &it.lost_title, None),
                group(look, AFTER_LEAD, rows),
                quiet(&it.lost_about),
            ])
            .gap(8.0),
        );
    }
    if !it.removed.is_empty() {
        let said = it.removed.iter().map(quiet);
        parts.push(column(said.collect::<Vec<_>>()).gap(8.0));
    }
    page(app, "secrets", parts)
}

fn lead(look: &Look, of: gui::brush::Drawing) -> El<Do> {
    mark(of, look.grown(LEAD).min(32.0), MUTED)
}

/// The whole row opens the menu of what there is to do with it.
fn secret(look: &Look, it: &SecretRow) -> El<Do> {
    let does = it.does.iter();
    let does = does.map(|it| Item::new(it.label.clone(), offer(&it.act)));
    line(
        look,
        lead(look, icons::KEY),
        column(two(look, &it.name, &it.said(), MUTED)).gap(2.0),
        mark(icons::ELLIPSIS, look.grown(20.0).min(30.0), MUTED),
    )
    .held(HELD)
    .name(format!("{}, {}", it.name, it.said()))
    .menu(does.collect())
    .id(&it.secret.0)
}

/// The whole row asks whether it may be let in, where it may.
fn opener(look: &Look, it: &OpensRow) -> El<Do> {
    let does = match &it.let_in {
        Some(does) => words(span(does.label.clone(), look.detail, ACCENT)).unsaid(),
        None if it.can => mark(icons::CHECK, look.grown(20.0).min(30.0), MUTED),
        None => nothing(),
    };
    let row = line(
        look,
        lead(look, glyph(it.platform)),
        column(two(look, &it.name, &it.line, MUTED)).gap(2.0),
        does,
    )
    .id(&it.device.0);
    match &it.let_in {
        Some(does) => {
            let said = format!("{}, {}. {}", it.name, it.line, does.label);
            row.held(HELD).name(said).press(offer(&does.act))
        }
        None => row,
    }
}

/// The lines of the form that is up.
pub fn written(page: &SecretsPage, sheet: &SecretSheet) -> Vec<Written> {
    let lines = sheet.lines.iter().map(|it| {
        let id = FieldId::Secret(page.profile.clone(), it.line);
        let mut line = Written::new(id, it.given.clone(), &it.label);
        line.secret = it.hidden;
        line.hint = it.empty.clone();
        line
    });
    lines.collect()
}

pub fn asks(page: &SecretsPage, it: &SecretSheet, app: &FromApp) -> El<Do> {
    let look = app.look;
    let mut content = vec![title(look, &it.title)];
    content.extend(
        it.words
            .as_ref()
            .map(|said| words(span(said.clone(), look.body, MUTED)).selects()),
    );
    content.extend(it.lines.iter().map(|it| {
        let id = FieldId::Secret(page.profile.clone(), it.line);
        let place = hosted(number(&id))
            .least(0.0, look.grown(30.0))
            .most_height(look.grown(44.0));
        let place = column([place])
            .pad_xy(12.0, 8.0)
            .border(1.0, LINE)
            .round(CONTROL);
        let label = words(span(it.label.clone(), look.detail, INK)).unsaid();
        let note = it.note.as_ref();
        let note = note.map(|note| words(span(note.clone(), look.detail, MUTED)));
        column([label, place].into_iter().chain(note).collect::<Vec<_>>()).gap(6.0)
    }));
    let problem = it.problem.as_ref();
    let problem = problem.map(|said| words(span(said.clone(), look.detail, REMOVED)).selects());
    let away = button(
        look,
        &it.put_away.label,
        Tone::Beside,
        offer(&it.put_away.act),
    );
    let tone = if it.loses {
        Tone::Destroys
    } else {
        Tone::First
    };
    let does = button(look, &it.does.label, tone, offer(&it.does.act));
    // Over the keyboard there is no room for one above the other.
    let mut foot: Vec<_> = problem.into_iter().collect();
    match it.lines.is_empty() {
        true => foot.extend([does, away]),
        false => foot.push(answers(look, vec![away, does])),
    }
    asking(app, "a secret", content, foot)
}
