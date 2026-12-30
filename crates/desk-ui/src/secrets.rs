//! The keys and passwords agents may ask for: their page, and the form one is
//! written in. The core says all of it, in its own words.

use app_core::FieldId;
use app_core::kit::{KeysTarget, KeysWanted};
use app_core::secrets::{OpensRow, SecretRow, SecretSheet, SecretsPage, SheetLine};
use app_desk::DeskScreen;
use gui::el::{El, Item, column, mark, maybe, nothing, rich, row, space, words};
use gui::text::span;
use gui::window::Key;

use crate::controls::{Tone, button, harmless, sheet, small_button, waiting};
use crate::fields::{boxed, line_field, refused};
use crate::forms::{aside, card, group, noted, page, two_lines};
use crate::sandboxes::{listed, more_for, notice_card};
use crate::theme::*;
use crate::tile::device_tile;
use crate::words::{devices as said, offer};
use crate::{Do, icons};

const TILE: f32 = 28.0;

pub fn secrets_middle(desk: &DeskScreen) -> El<Do> {
    let Some(it) = &desk.pages.secrets else {
        return nothing();
    };
    if it.loading {
        return waiting("Loading secrets").grow();
    }
    let about = it.about.as_ref();
    let about = about.map(|said| words(span(said.clone(), BODY, SECONDARY)).leading(3.0));
    let mut rows: Vec<_> = it.secrets.iter().map(secret).collect();
    if rows.is_empty() {
        rows.push(noted("None saved yet", "", []));
    }
    let title = words(span(
        it.saved_title.clone(),
        SMALL.weight(MEDIUM),
        SECONDARY,
    ));
    let add = small_button(&it.add.label, Tone::Quiet, offer(&it.add.act));
    let head = row([title.lines(1).grow(), add.stiff()]).pads([0.0, 0.0, 0.0, 2.0]);
    let under = [&it.cannot_add, &it.kept].into_iter().flatten();
    let under: Vec<_> = under.map(|said| aside(said)).collect();
    let under = maybe((!under.is_empty()).then_some(under), |under| {
        column(under).gap(4.0)
    });
    let saved = column([head, card(rows), under]).gap(8.0);
    let opens = maybe((!it.opens.is_empty()).then_some(&it.opens), |opens| {
        group(&it.opens_title, opens.iter().map(opener), &it.opens_about)
    });
    let lost = maybe((!it.lost.is_empty()).then_some(&it.lost), |lost| {
        group(&it.lost_title, lost.iter().map(secret), &it.lost_about)
    });
    let removed = maybe((!it.removed.is_empty()).then_some(&it.removed), |removed| {
        let said = removed.iter().map(|said| aside(said));
        column(said.collect::<Vec<_>>()).gap(4.0)
    });
    let trouble = it.trouble.as_ref().map(notice_card);
    let parts = trouble.into_iter().chain(about);
    let parts = parts.chain([saved, opens, lost, removed]);
    let parts = parts.filter(|part| !part.is_nothing());
    let page = page("secrets", parts);
    column([page]).grow_down().grow()
}

fn secret(it: &SecretRow) -> El<Do> {
    let does = it.does.iter();
    let does = does.map(|it| Item::new(it.label.clone(), offer(&it.act)));
    let said = match (it.line.is_empty(), it.websites.is_empty()) {
        (false, false) => format!("{} · ", it.line),
        _ => it.line.clone(),
    };
    let more = rich([
        span(said, SMALL, SECONDARY),
        span(it.websites.clone(), SMALL_CODE, SECONDARY),
    ]);
    listed(
        device_tile(icons::KEY, TILE),
        column([
            words(span(it.name.clone(), BODY.weight(MEDIUM), TEXT)).lines(1),
            more,
        ])
        .gap(2.0),
        [more_for(&it.name, does.collect())],
    )
    .id(&it.secret.0)
}

fn opener(it: &OpensRow) -> El<Do> {
    let end = match &it.let_in {
        Some(it) => small_button(&it.label, Tone::Quiet, offer(&it.act)),
        None if it.can => mark(icons::CHECK, 15.0, GOOD).name("Can open them"),
        None => nothing(),
    };
    listed(
        device_tile(said::icon(it.platform), TILE),
        two_lines(it.name.clone(), it.line.clone()),
        [end],
    )
    .id(&it.device.0)
}

/// What is asked over the page, with what putting it away does.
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
        column([
            words(span(it.title.clone(), READING.weight(SEMIBOLD), TEXT)),
            maybe(it.words.as_ref(), |said| {
                words(span(said.clone(), BODY, SECONDARY))
                    .leading(3.0)
                    .selects()
            }),
        ])
        .gap(8.0),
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
