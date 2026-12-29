//! The keys and passwords agents may ask for: their page, and the form one is
//! written in. The core says all of it, in its own words.

use app_core::FieldId;
use app_core::secrets::{SecretRow, SecretSheet, SecretsPage};
use app_term::TermIntent;

use super::doc::{Doc, MARGIN};
use super::sandboxes::{buttons, named, notice, verb};
use crate::text::str_width;

pub(super) fn page(doc: &mut Doc, page: &SecretsPage) {
    let theme = doc.theme;
    doc.blank().line().put("Secrets", theme.emphasis());
    if page.loading {
        doc.blank().para("Reading them…", MARGIN, theme.faint());
        return;
    }
    if let Some(it) = &page.trouble {
        doc.blank();
        notice(doc, it, MARGIN);
    }
    if let Some(about) = &page.about {
        doc.blank().para(about, MARGIN, theme.muted());
    }
    let rows = page.secrets.iter().chain(&page.lost).map(|it| &it.name);
    let names = rows.chain(page.opens.iter().map(|it| &it.name));
    let widest = names.map(|name| str_width(name)).max().unwrap_or(0);
    let column = MARGIN + widest.min(doc.width / 3) + 3;
    match page.secrets.is_empty() {
        true => doc.blank(),
        false => doc.heading("Saved"),
    };
    for one in &page.secrets {
        secret(doc, one, column);
    }
    if !page.secrets.is_empty() {
        doc.blank();
    }
    buttons(doc, [&page.add]);
    for said in page.cannot_add.iter().chain(&page.kept) {
        doc.para(said, MARGIN, theme.faint());
    }
    if !page.opens.is_empty() {
        doc.heading("Can open them");
        for one in &page.opens {
            let name = (one.name.as_str(), theme.text());
            // A terminal guards none, so it lets no other device in.
            named(doc, name, column, (&one.line, theme.muted()), |_| {});
        }
        doc.para(&page.opens_about, MARGIN, theme.faint());
    }
    if !page.lost.is_empty() {
        doc.heading("Can’t be opened");
        for one in &page.lost {
            secret(doc, one, column);
        }
        doc.para(&page.lost_about, MARGIN, theme.faint());
    }
    if !page.removed.is_empty() {
        doc.blank();
    }
    for said in &page.removed {
        doc.para(said, MARGIN, theme.faint());
    }
}

fn secret(doc: &mut Doc, it: &SecretRow, column: usize) {
    let theme = doc.theme;
    let name = (it.name.as_str(), theme.text());
    named(doc, name, column, (&it.said(), theme.muted()), |doc| {
        for one in &it.does {
            let words = verb(one);
            doc.offer(words.trim_end_matches('…'), &one.act);
        }
    });
}

/// What is asked over the page. The keys begin in its first line, or on the
/// way out where it loses something for good.
pub(super) fn sheet(
    doc: &mut Doc,
    page: &SecretsPage,
    it: &SecretSheet,
    fields: &super::Fields<'_>,
) {
    let theme = doc.theme;
    doc.blank().line().put(&it.title, theme.emphasis());
    if let Some(words) = &it.words {
        doc.blank().para(words, MARGIN, theme.text());
    }
    let enter = it.does.act.ready().cloned().map(TermIntent::Act);
    let labels = it.lines.iter().map(|it| str_width(&it.label));
    let column = MARGIN + labels.max().unwrap_or(0) + 2;
    if !it.lines.is_empty() {
        doc.asking = Some(doc.stops().len());
        doc.blank();
    }
    for one in &it.lines {
        doc.line().put(&one.label, theme.muted()).pad_to(column);
        let id = FieldId::Secret(page.profile.clone(), one.line);
        match one.hidden {
            true => fields.secret(doc, id, "", enter.clone()),
            false => fields.put(doc, id, &one.empty, enter.clone()),
        }
        if let Some(note) = &one.note {
            doc.para(note, column, theme.faint());
        }
    }
    if let Some(problem) = &it.problem {
        doc.blank().para(problem, MARGIN, theme.warning());
    }
    doc.blank();
    let first = doc.stops().len();
    buttons(doc, [&it.does, &it.put_away]);
    if doc.asking.is_none() {
        doc.asking = match it.loses {
            true => doc.stops().len().checked_sub(1),
            false => Some(first),
        };
    }
}
