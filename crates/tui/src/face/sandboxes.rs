//! Everything about sandboxes but choosing one for a new agent: their page,
//! what is asked about them over the window, and what is said with things
//! to press where the person is. The core says all of it, in its own words.

use app_core::devices::ReplaceView;
use app_core::sandboxes::{
    FileTick, RepositoryRow, SandboxSheet, SandboxesAct, SandboxesPage, SizeChoice,
};
use app_core::{Act, Button, ByteKey, FieldId, Notice, Offer};
use app_term::{Needs, TermIntent};
use ratatui::style::{Modifier, Style};

use super::doc::{Doc, MARGIN};
use super::personal;
use crate::text::{str_width, wrap};
use crate::theme::Theme;

/// Where what is under a line starts.
pub(super) const UNDER: usize = MARGIN + 2;

/// A button's words as a row's action, which the footer says in lower case.
pub(super) fn verb(button: &Button) -> String {
    button.label.to_lowercase()
}

/// The buttons of one thing, on as many lines as they need.
pub(super) fn buttons<'a>(doc: &mut Doc, all: impl IntoIterator<Item = &'a Button>) {
    let theme = doc.theme;
    let mut begun = false;
    for one in all {
        if one.act == Offer::Hidden {
            continue;
        }
        let words = format!("[{}]", one.label);
        let over = doc.at() + 2 + str_width(&words) + MARGIN > doc.width;
        match begun && !over {
            true => doc.put("  ", theme.muted()),
            false => doc.line().put("  ", theme.muted()),
        };
        begun = true;
        press(doc, &words, &one.act);
    }
}

fn press(doc: &mut Doc, words: &str, act: &Offer) {
    let theme = doc.theme;
    match act {
        Offer::Ready(act) => {
            doc.button(words, theme.text(), TermIntent::Act(act.clone()));
        }
        Offer::Disabled(_) | Offer::Hidden => {
            doc.put(words, theme.faint());
        }
    }
}

pub(super) fn notice(doc: &mut Doc, it: &Notice, indent: usize) {
    let theme = doc.theme;
    let ink = match it {
        Notice { waits: true, .. } => theme.muted(),
        Notice { asks: true, .. } => theme.text(),
        _ => theme.warning(),
    };
    let it = it.dated(crate::chat::feed::clock);
    doc.para(&it.title, indent, ink);
    if let Some(detail) = &it.detail {
        let room = doc.width.saturating_sub(2 * indent).max(1);
        for line in detail.lines().flat_map(|line| wrap(line, room)) {
            doc.line().put(" ".repeat(indent), theme.muted());
            coded(doc, &line);
        }
    }
    buttons(doc, &it.buttons);
}

/// Words with code between backticks.
pub(super) fn coded(doc: &mut Doc, words: &str) {
    let theme = doc.theme;
    for (at, part) in words.split('`').enumerate() {
        let ink = match at % 2 {
            1 => theme.code(),
            _ => theme.muted(),
        };
        doc.put(part, ink);
    }
}

fn tick(doc: &mut Doc, it: &FileTick) {
    let theme = doc.theme;
    doc.line().put("  ", theme.muted());
    press(doc, if it.on { "[x]" } else { "[ ]" }, &it.turn);
    doc.put(format!(" {}", it.path), theme.text());
    if let Some(said) = &it.said {
        let fits = doc.at() + 2 + str_width(said) + MARGIN <= doc.width;
        match fits {
            true => doc.put(format!("  {said}"), theme.muted()),
            false => doc.para(said, UNDER + "[x] ".len(), theme.muted()),
        };
    }
}

/// A name and what is said of it, wrapped under its own column, with what
/// `does` puts on the first line.
pub(super) fn named(
    doc: &mut Doc,
    name: (&str, Style),
    column: usize,
    said: (&str, Style),
    does: impl FnOnce(&mut Doc),
) {
    let room = doc.width.saturating_sub(column + MARGIN).max(12);
    let mut parts = wrap(said.0, room).into_iter();
    doc.line().put(name.0, name.1).pad_to(column);
    if let Some(first) = parts.next() {
        doc.put(first, said.1);
    }
    does(doc);
    for part in parts {
        doc.line().pad_to(column).put(part, said.1);
    }
}

/// What stands over the box being written in, or over the list: the stops
/// are [`Needs::presses`], in their order.
pub(super) fn needs(it: &Needs, width: usize, theme: Theme) -> Doc {
    let mut doc = Doc::new(width, theme);
    if let Some(asks) = &it.asks {
        doc.para(asks, MARGIN, theme.text());
        let names = it.offers.iter().map(|one| str_width(&one.name));
        let labels = it.offers.iter().filter_map(|one| one.connect.as_ref());
        let labels = labels.map(|one| str_width(&one.label) + "[]".len());
        let names_at = UNDER + labels.max().unwrap_or(0) + 2;
        let column = names_at + names.max().unwrap_or(0) + 2;
        for one in &it.offers {
            let Some(connect) = &one.connect else {
                continue;
            };
            doc.line().put("  ", theme.muted());
            press(&mut doc, &format!("[{}]", connect.label), &connect.act);
            doc.pad_to(names_at)
                .put(&one.name, theme.text())
                .pad_to(column)
                .put(&one.about, theme.muted());
        }
    }
    if let Some(first) = &it.first {
        let said = format!("{} {}", first.title, first.words);
        doc.para(&said, MARGIN, theme.muted());
        if !first.files.is_empty()
            && let (Some(title), Some(over)) = (&first.files_title, &first.files_words)
        {
            doc.para(&format!("{title}. {over}"), MARGIN, theme.muted());
        }
        for one in &first.files {
            tick(&mut doc, one);
        }
        if let Some(problem) = &first.problem {
            doc.para(problem, MARGIN, theme.warning());
        }
    }
    if let Some(it) = &it.notice {
        notice(&mut doc, it, MARGIN);
    }
    doc.mark(it.on);
    doc
}

pub(super) fn page(doc: &mut Doc, page: &SandboxesPage) {
    if let Some(page) = &page.personal_page {
        return personal::page(doc, page);
    }
    let theme = doc.theme;
    doc.blank().line().put("Sandboxes", theme.emphasis());
    if page.loading {
        doc.blank()
            .para("Reading what they run on…", MARGIN, theme.faint());
        return;
    }
    if let Some(about) = &page.about {
        doc.blank().para(about, MARGIN, theme.muted());
    }
    for one in &page.yours {
        doc.blank();
        notice(doc, one, MARGIN);
    }
    let names = page.providers.iter().map(|one| &one.name);
    let names = names
        .chain(page.repositories.iter().map(|one| &one.name))
        .chain(page.sign_ins.iter().map(|one| &one.name))
        .chain(page.unknown.iter().map(|one| &one.name));
    let offered = page.offers.iter().map(|one| 2 + str_width(&one.name));
    let widest = names.map(|name| str_width(name)).chain(offered).max();
    let widest = widest.unwrap_or(0);
    let column = MARGIN + widest.min(doc.width / 3) + 3;
    doc.heading("Where they run");
    for one in &page.providers {
        let ink = match one.failed {
            true => theme.warning(),
            false => theme.muted(),
        };
        let name = (one.name.as_str(), theme.text());
        named(doc, name, column, (&one.account, ink), |doc| {
            match (&one.button, one.failed) {
                (Some(again), true) => doc.offer(&verb(again), &again.act),
                (Some(disconnect), false) => doc.careful(&verb(disconnect), &disconnect.act),
                (None, _) => doc,
            };
            for does in &one.menu {
                let words = verb(does);
                let words = words.trim_end_matches('…');
                match does.act.ready() {
                    Some(Act::Sandboxes(_, SandboxesAct::TurnOffOnDevice(_))) => {
                        doc.careful(words, &does.act)
                    }
                    _ => doc.offer(words, &does.act),
                };
            }
        });
        if let Some(note) = &one.note {
            doc.para(note, UNDER, theme.faint());
        }
        if let Some(it) = &one.notice {
            notice(doc, it, UNDER);
        }
    }
    for one in &page.offers {
        let (sign, ink) = match one.connect {
            Some(_) => ("+", theme.muted()),
            None => (" ", theme.faint()),
        };
        let name = format!("{sign} {}", one.name);
        named(
            doc,
            (&name, ink),
            column,
            (&one.about, theme.faint()),
            |doc| {
                if let Some(connect) = &one.connect {
                    doc.offer(&verb(connect), &connect.act);
                }
            },
        );
    }
    if !page.repositories.is_empty() {
        doc.heading("Repositories");
        for one in &page.repositories {
            repository(doc, one, column);
        }
    }
    doc.heading("Signed in to");
    for one in &page.sign_ins {
        let ink = match one.stopped {
            true => theme.warning(),
            false => theme.muted(),
        };
        doc.line()
            .put(&one.name, theme.text())
            .pad_to(column)
            .put(&one.line, ink)
            .offer(&verb(&one.sign_in), &one.sign_in.act);
        if let Some(key) = &one.use_key {
            doc.offer(&verb(key), &key.act);
        }
    }
    personal::row(doc, &page.personal, column);
    doc.para(&page.reads_everything, MARGIN, theme.faint());
    if let Some(title) = &page.unknown_title {
        doc.blank().para(title, MARGIN, theme.muted());
        for one in &page.unknown {
            doc.line()
                .put(&one.name, theme.text())
                .pad_to(column)
                .put(&one.provider, theme.muted())
                .offer(&verb(&one.recover), &one.recover.act)
                .careful(&verb(&one.delete), &one.delete.act);
        }
    }
}

fn repository(doc: &mut Doc, it: &RepositoryRow, column: usize) {
    let theme = doc.theme;
    let said = match (&it.trouble, &it.changed, &it.count) {
        (Some(trouble), ..) => format!("{trouble} {}", it.line),
        (None, Some(changed), _) => {
            format!("{} · {} {}", it.line, changed.words, changed.chat.label)
        }
        (None, None, Some(count)) => format!("{} · {count}", it.line),
        (None, None, None) => it.line.clone(),
    };
    let ink = match it.trouble {
        Some(_) => theme.warning(),
        None => theme.muted(),
    };
    let name = (it.name.as_str(), theme.text());
    named(doc, name, column, (&said, ink), |doc| {
        for one in it.why.iter().chain(&it.buttons) {
            doc.offer(&verb(one), &one.act);
        }
    });
    if !it.sizes.is_empty() {
        doc.line().put("  New sandboxes get", theme.faint());
        sizes(doc, &it.sizes);
    }
    for file in &it.files {
        doc.line()
            .put("  All get  ", theme.faint())
            .put(&file.path, theme.muted())
            .put("  ", theme.faint())
            .put(&file.changed, theme.faint())
            .offer(&verb(&file.edit), &file.edit.act);
        if let Some(said) = &file.said {
            doc.para(said, MARGIN + "  All get  ".len(), theme.faint());
        }
    }
}

/// Each to press, with the one that is chosen underlined.
fn sizes(doc: &mut Doc, all: &[SizeChoice]) {
    let theme = doc.theme;
    let (from, mut chosen) = (doc.stops().len(), None);
    for size in all {
        match doc.at() + 2 + str_width(&size.name) + MARGIN > doc.width {
            true => doc.line().pad_to(UNDER),
            false => doc.put("  ", theme.muted()),
        };
        if size.chosen {
            chosen = Some(doc.stops().len());
        }
        let underlined = theme.text().add_modifier(Modifier::UNDERLINED);
        match (&size.pick, size.chosen) {
            (Offer::Ready(act), chosen) => {
                let ink = if chosen { underlined } else { theme.muted() };
                doc.button(&size.name, ink, TermIntent::Act(act.clone()));
            }
            (_, true) => {
                doc.put(&size.name, underlined);
            }
            _ => {
                doc.put(&size.name, theme.faint());
            }
        }
    }
    if let Some(chosen) = chosen {
        doc.choice(from, chosen);
    }
}

/// What is asked over the window. The keys begin in its field, else on what
/// it is for, or on the way out where that loses something for good.
pub(super) fn sheet(
    doc: &mut Doc,
    profile: &ByteKey,
    it: &SandboxSheet,
    fields: &super::Fields<'_>,
) {
    let theme = doc.theme;
    doc.blank().line().put(&it.title, theme.emphasis());
    for words in &it.words {
        doc.blank().para(words, MARGIN, theme.text());
    }
    if let Some(code) = &it.code {
        doc.blank()
            .line()
            .put("  ", theme.muted())
            .put(code, theme.emphasis());
    }
    for one in &it.amounts {
        doc.blank().line().put(&one.name, theme.text());
        sizes(doc, &one.choices);
        doc.para(&one.said, UNDER, theme.muted());
    }
    if let Some(words) = &it.command_words {
        doc.blank().para(words, MARGIN, theme.text());
    }
    if let Some(command) = &it.command {
        doc.blank().para(command, UNDER, theme.code());
    }
    for (path, text) in &it.files {
        doc.blank()
            .line()
            .put("  ", theme.muted())
            .put(path, theme.muted());
        for line in text.lines() {
            doc.para(line, UNDER, theme.code());
        }
    }
    if let Some(title) = &it.ticks_title {
        doc.blank().line().put(title, theme.muted());
    }
    for one in &it.ticks {
        tick(doc, one);
    }
    if it.adds.is_some() {
        doc.blank()
            .line()
            .put("Add a file, by its path in the checkout", theme.muted())
            .put("  ", theme.muted());
        let add = Act::Sandboxes(profile.clone(), SandboxesAct::AddTyped);
        let field = FieldId::SandboxFile(profile.clone());
        fields.put(doc, field, "", Some(TermIntent::Act(add)));
    }
    if let Some(text) = &it.text {
        personal::text(doc, profile, text, fields);
    }
    if let Some(field) = &it.field {
        doc.asking = Some(doc.stops().len());
        doc.blank()
            .line()
            .put(&field.label, theme.muted())
            .put("  ", theme.muted());
        let does = it.buttons.first().and_then(|one| one.act.ready());
        let enter = does.cloned().map(TermIntent::Act);
        match field.secret {
            true => fields.secret(doc, FieldId::SandboxKey(profile.clone()), enter),
            false => fields.put(doc, FieldId::SandboxCode(profile.clone()), "", enter),
        }
        if let Some(note) = &field.note {
            doc.para(note, MARGIN, theme.faint());
        }
    }
    if let Some(problem) = &it.problem {
        doc.blank().para(problem, MARGIN, theme.warning());
    }
    if let Some(working) = &it.working {
        doc.blank().para(working, MARGIN, theme.muted());
    }
    // What is chosen or ticked already is right more often than not.
    let goes = it
        .buttons
        .first()
        .is_some_and(|it| it.act.ready().is_some());
    let first = match goes && !(it.amounts.is_empty() && it.ticks.is_empty()) {
        true => doc.stops().len(),
        false => 0,
    };
    doc.blank();
    buttons(
        doc,
        it.buttons.iter().chain([&it.put_away]).chain(&it.aside),
    );
    if doc.asking.is_none() {
        doc.asking = match it.loses {
            true => doc.stops().len().checked_sub(1),
            false => Some(first),
        };
    }
}

/// What a lost device held, each with the way to the page it is replaced on.
pub(super) fn replaces(doc: &mut Doc, it: &ReplaceView) {
    let theme = doc.theme;
    doc.heading(&it.title);
    doc.para(&it.detail, MARGIN, theme.muted());
    let names = it.things.iter().map(|one| str_width(&one.name));
    let column = MARGIN + names.max().unwrap_or(0).min(doc.width / 3) + 3;
    for one in &it.things {
        let name = (one.name.as_str(), theme.text());
        named(doc, name, column, (&one.detail, theme.muted()), |doc| {
            doc.offer("open page", &one.open).asks();
        });
    }
    doc.line().offer("done", &it.done);
}
