//! The keys and passwords agents may ask for, a part of the settings, and
//! the form one is written in. The core says all of it, in its own words.

use app_core::FieldId;
use app_core::kit::{KeysTarget, KeysWanted};
use app_core::secrets::{OpensRow, SecretRow, SecretSheet, SecretsPage, SheetLine};
use gui::el::{El, Item, column, maybe, nothing, row, space, words};
use gui::text::span;
use gui::window::Key;

use crate::controls::{Tone, button, harmless, sheet, small_button};
use crate::fields::{boxed, line_field, refused};
use crate::forms::{aside, group, noted, two_lines};
use crate::sandboxes::{listed, more_for, notice_card};
use crate::theme::*;
use crate::tile::device_tile;
use crate::words::{devices as said, offer};
use crate::{Do, icons};

const TILE: f32 = 28.0;

pub fn secrets(it: &SecretsPage) -> El<Do> {
    if it.loading {
        return nothing();
    }
    let add = small_button(&it.add.label, Tone::Quiet, offer(&it.add.act));
    let under = [&it.about, &it.cannot_add, &it.kept];
    let under = under.into_iter().flatten().map(|said| aside(said));
    let under = row([
        column(under.collect::<Vec<_>>()).gap(4.0).grow(),
        add.stiff(),
    ])
    .gap(12.0);
    let mut rows: Vec<_> = it.secrets.iter().map(secret).collect();
    if rows.is_empty() {
        rows.push(noted("None saved yet", "", []));
    }
    let kept = column([group("Secrets", rows, ""), under]).gap(8.0);
    let lost = maybe((!it.lost.is_empty()).then_some(&it.lost), |lost| {
        group(&it.lost_title, lost.iter().map(secret), &it.lost_about)
    });
    let opens = maybe((!it.opens.is_empty()).then_some(&it.opens), |opens| {
        group("Can Open Secrets", opens.iter().map(opener), "")
    });
    let removed = maybe((!it.removed.is_empty()).then_some(&it.removed), |removed| {
        let said = removed.iter().map(|said| aside(said));
        column(said.collect::<Vec<_>>()).gap(4.0)
    });
    let trouble = maybe(it.trouble.as_ref(), notice_card);
    column([trouble, kept, opens, lost, removed]).gap(20.0)
}

fn secret(it: &SecretRow) -> El<Do> {
    let does = it.does.iter();
    let does = does.map(|it| Item::new(it.label.clone(), offer(&it.act)));
    listed(
        device_tile(icons::LOCK, TILE),
        column([
            words(span(it.name.clone(), ROW.weight(MEDIUM), TEXT)).lines(1),
            words(span(it.line.clone(), SMALL, SECONDARY)),
        ])
        .gap(2.0),
        [more_for(&it.name, does.collect())],
    )
    .id(&it.secret.0)
}

fn opener(it: &OpensRow) -> El<Do> {
    listed(
        device_tile(said::icon(it.platform), TILE),
        two_lines(it.name.clone(), it.line.clone()),
        [maybe(it.let_in.as_ref(), |it| {
            small_button(&it.label, Tone::Quiet, offer(&it.act))
        })],
    )
    .id(&it.device.0)
}

/// What is asked over the settings, with what putting it away does.
pub fn asks(page: &SecretsPage, it: &SecretSheet, keys: Option<&KeysWanted>) -> El<Do> {
    let enter = offer(&it.does.act).ready().cloned();
    let lines = it.lines.iter().map(|it| written(page, it, &enter, keys));
    let lines: Vec<_> = lines.collect();
    let lines = maybe((!lines.is_empty()).then_some(()), |()| {
        column(lines).gap(14.0)
    });
    let tone = if it.loses {
        Tone::Destroys
    } else {
        Tone::Primary
    };
    let shown = column([
        words(span(it.title.clone(), READING.weight(SEMIBOLD), TEXT)),
        maybe(it.words.as_ref(), |said| {
            words(span(said.clone(), BODY, SECONDARY)).selects()
        }),
        lines,
        refused(it.problem.clone()),
        row([
            space(),
            harmless(&it.put_away.label, offer(&it.put_away.act)),
            button(&it.does.label, tone, offer(&it.does.act)),
        ])
        .gap(8.0),
    ])
    .gap(16.0)
    .width(SHEET)
    .pad(20.0);
    sheet(&it.title, shown)
}

fn written(
    page: &SecretsPage,
    it: &SheetLine,
    enter: &Option<Do>,
    keys: Option<&KeysWanted>,
) -> El<Do> {
    let id = FieldId::Secret(page.profile.clone(), it.line);
    let to = id.clone();
    let line = line_field(("secret", it.line), &it.given, BODY, move |edit| {
        to.typed(edit)
    })
    .placeholder(&it.empty)
    .on(Key::Enter, enter.clone());
    // Whoever looks over a shoulder is not to read it.
    let line = if it.hidden { line.secret() } else { line };
    column([
        words(span(it.label.clone(), SMALL.weight(MEDIUM), TEXT)).unsaid(),
        boxed(line, &it.label, KeysTarget::Field(id), keys),
        maybe(it.note.as_ref(), |note| {
            words(span(note.clone(), SMALL, SECONDARY))
        }),
    ])
    .gap(6.0)
}
