//! What the person tells every agent in a sandbox, and their skills: the page
//! about them, over the one about sandboxes.

use app_core::sandboxes::{PersonalPage, PersonalRow, SandboxSheet, SheetText, SkillRow};
use app_core::{ByteKey, FieldId};
use gui::code::code;
use gui::el::{Align, El, Item, column, hosted, mark, maybe, row, space, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::icons;
use ui_parts::look::SEMIBOLD;
use ui_parts::said::offer;

use crate::FromApp;
use crate::does::Do;
use crate::fields::{Written, number};
use crate::look::*;
use crate::rows::*;
use crate::sandboxes::{boxed, two};

/// The line that stands for all of it among what every sandbox has. All of
/// it opens the page.
pub fn personal_row(look: &Look, it: &PersonalRow) -> El<Do> {
    line(
        look,
        mark(icons::USER, look.grown(LEAD).min(32.0), MUTED),
        column(two(look, &it.title, &it.line, MUTED)).gap(2.0),
        chevron(look),
    )
    .held(HELD)
    .name(format!("{}, {}", it.title, it.line))
    .press(offer(&it.edit.act))
}

pub fn personal(it: &PersonalPage, app: &FromApp) -> El<Do> {
    let look = app.look;
    let quiet = |said: &str| words(span(said.to_owned(), look.detail, MUTED));
    let edit = words(span(
        it.edit.label.clone(),
        look.detail.weight(SEMIBOLD),
        INK,
    ))
    .lines(1)
    .pad_xy(8.0, 6.0)
    .round(CONTROL)
    .held(HELD)
    .name(format!("{} {}", it.edit.label, it.instructions_title))
    .press(offer(&it.edit.act));
    let told = maybe(it.instructions.as_ref(), |told| {
        let said = match told.words.text.trim_end() {
            "" => quiet(&it.no_instructions),
            told => (code(told.to_owned(), look.small_mono, INK).leading(4.0))
                .wraps()
                .el("told"),
        };
        let said = column([said])
            .pad_xy(PAD, 14.0)
            .held(HELD)
            .role(Role::Button)
            .name(&*it.instructions_title)
            .press(offer(&it.edit.act));
        group(look, 0.0, vec![said])
    });
    let head = row([section(look, &it.instructions_title, None), space(), edit])
        .cross(Align::Middle)
        .pads([0.0, FLOATS_IN, 0.0, 0.0]);
    let problem = maybe(it.problem.as_ref(), |said| {
        margin([words(span(said.clone(), look.detail, REMOVED)).selects()])
    });
    let rows = match it.skills.is_empty() {
        true => vec![column([quiet(&it.no_skills)]).pad_xy(PAD, 14.0)],
        false => it.skills.iter().map(|it| skill(look, it)).collect(),
    };
    let skills = column([
        section(look, &it.skills_title, None),
        group(look, AFTER_LEAD, rows),
        margin([quiet(&it.foot)]),
    ]);
    page(
        app,
        "personal",
        [
            margin([quiet(&it.about)]),
            column([head, told, problem]).gap(8.0),
            skills.gap(8.0),
        ],
    )
}

/// The whole row opens the menu of what there is to do with it.
fn skill(look: &Look, it: &SkillRow) -> El<Do> {
    let does = [&it.edit, &it.remove].map(|one| Item::new(one.label.clone(), offer(&one.act)));
    line(
        look,
        mark(icons::FILE_TEXT, look.grown(LEAD).min(32.0), MUTED),
        column(two(look, &it.name, &it.line, MUTED)).gap(2.0),
        mark(icons::ELLIPSIS, look.grown(20.0).min(30.0), MUTED),
    )
    .held(HELD)
    .name(format!("{}, {}", it.name, it.line))
    .menu(does.into())
    .id(&it.name)
}

fn field_of(profile: &ByteKey) -> FieldId {
    FieldId::SandboxText(profile.clone())
}

/// The field of a sheet with a text.
pub fn written(profile: &ByteKey, sheet: &SandboxSheet) -> Option<Written> {
    let text = sheet.text.as_ref()?;
    let written = Written::new(field_of(profile), text.given.clone(), "");
    Some(Written {
        hides_keys: text.hides_keys,
        ..written.called(&text.name)
    })
}

/// The place of that field: as tall as there is room for over the keyboard,
/// where it scrolls by itself.
pub fn text(profile: &ByteKey, it: &SheetText, look: &Look) -> El<Do> {
    let place = hosted(number(&field_of(profile))).least(0.0, look.grown(110.0));
    let note = maybe(it.note.as_ref(), |note| {
        words(span(note.clone(), look.detail, MUTED))
    });
    column([boxed(place), note]).gap(8.0)
}
