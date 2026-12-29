//! What the person tells every agent in a sandbox, and their skills: the page
//! about them, and a text that is kept for sandboxes, being changed.

use app_core::kit::{Edit, KeysTarget};
use app_core::sandboxes::{PersonalPage, PersonalRow, SandboxesAct, SheetText, SkillRow, keys};
use app_core::{Act, Button, ByteKey, FieldId};
use app_desk::DeskScreen;
use gui::el::{El, Item, column, layers, mark, maybe, nothing, row, space, words};
use gui::text::span;

use crate::controls::{Controls, Tone, field_frame, small_button, typed_in};
use crate::fields::{lines_field, refused};
use crate::forms::{group, heading, two_lines, wide_page};
use crate::sandboxes::{listed, more_for};
use crate::theme::*;
use crate::tile::device_tile;
use crate::words::offer;
use crate::{Do, icons};

const TILE: f32 = 28.0;
/// The widest a line of the instructions is read at.
const WIDEST: f32 = 680.0;
/// The fewest lines the instructions have room for, and the most they have
/// before they scroll.
const LINES: (usize, usize) = (3, 18);

/// The line that stands for all of it among what every sandbox has.
pub fn personal_row(it: &PersonalRow) -> El<Do> {
    let edit = small_button(&it.edit.label, Tone::Quiet, offer(&it.edit.act));
    listed(
        device_tile(icons::USER, TILE),
        two_lines(it.title.clone(), it.line.clone()),
        [edit.name(format!("{} {}", it.edit.label, it.title))],
    )
}

/// The head of a page over the one about sandboxes, with the way back.
pub fn page_over(back: &Button, title: &str, about: &str) -> El<Do> {
    let back = row([
        mark(icons::CHEVRON_LEFT, 12.0, SECONDARY).stiff(),
        words(span(back.label.clone(), BODY, SECONDARY)).lines(1),
    ])
    .gap(4.0)
    .pad_xy(6.0, 3.0)
    .round(CONTROL)
    .lights()
    .name(format!("Back to {}", back.label))
    .press(offer(&back.act));
    column([
        row([back]).pads([0.0, 0.0, 6.0, -6.0]),
        heading(title.to_owned()),
        words(span(about.to_owned(), BODY, SECONDARY)),
    ])
    .gap(4.0)
}

pub fn personal_page(desk: &DeskScreen, it: &PersonalPage) -> El<Do> {
    let head = page_over(&it.back, &it.title, &it.about);
    let import = maybe(it.import.as_ref(), |import| {
        small_button(&import.label, Tone::Quiet, offer(&import.act))
    });
    let title = row([
        words(span(
            it.instructions_title.clone(),
            SMALL.weight(MEDIUM),
            SECONDARY,
        ))
        .lines(1),
        space(),
        import,
    ])
    .pad_xy(2.0, 0.0);
    let told = maybe(it.instructions.as_ref(), |told| {
        let Some(agents) = &desk.pages.agents else {
            return nothing();
        };
        let profile = agents.profile.clone();
        let at = KeysTarget::Field(FieldId::SandboxInstructions(profile.clone()));
        let typed = move |edit: Edit| {
            Act::Sandboxes(profile.clone(), SandboxesAct::InstructionsTyped(edit))
        };
        let field = lines_field("instructions", told, CODE, typed)
            .placeholder(it.no_instructions.clone())
            .lines(LINES.0, LINES.1);
        let field = typed_in(field.el([]), at, desk.pages.keys.as_ref());
        let field = field.name(it.instructions_title.clone());
        layers([layers([field]).pad_xy(14.0, 12.0)])
            .fill(CARD)
            .border(1.0, LINE)
            .round(CARD_CORNER)
            .clip()
    });
    let changed = match &it.changed[..] {
        [] => nothing(),
        changed => {
            let tones = [Tone::Primary, Tone::Quiet];
            let changed = changed.iter().zip(tones);
            row(changed.map(|(it, tone)| small_button(&it.label, tone, offer(&it.act)))).gap(8.0)
        }
    };
    let skills = match it.skills.is_empty() {
        false => group(&it.skills_title, it.skills.iter().map(skill), &it.foot),
        true => column([group(
            &it.skills_title,
            [words(span(it.no_skills.clone(), BODY, TERTIARY)).pad_xy(14.0, 12.0)],
            &it.foot,
        )]),
    };
    let page = wide_page(
        "personal",
        WIDEST,
        [
            head,
            column([title, told, refused(it.problem.clone()), changed]).gap(8.0),
            skills,
        ],
    );
    column([page]).grow_down().grow()
}

fn skill(it: &SkillRow) -> El<Do> {
    let does = [&it.edit, &it.remove].map(|one| Item::new(one.label.clone(), offer(&one.act)));
    listed(
        device_tile(icons::FILE_TEXT, TILE),
        two_lines(it.name.clone(), it.line.clone()),
        [more_for(&it.name, does.into())],
    )
    .id(&it.name)
}

/// The text of a sheet. What it hides shows on the line the person is on.
pub fn text(desk: &DeskScreen, profile: &ByteKey, it: &SheetText) -> El<Do> {
    let to = profile.clone();
    let typed = move |edit: Edit| Act::Sandboxes(to.clone(), SandboxesAct::TextTyped(edit));
    let field = lines_field(
        ("sandbox text", it.given.field()),
        &it.given,
        SMALL_CODE,
        typed,
    );
    let field = field.lines(4, 18);
    let field = if it.hides_keys {
        field.hides(keys)
    } else {
        field
    };
    let at = KeysTarget::Field(FieldId::SandboxText(profile.clone()));
    let field = typed_in(field.el([]), at, desk.pages.keys.as_ref()).name(&*it.name);
    let note = maybe(it.note.as_ref(), |note| {
        words(span(note.clone(), SMALL, SECONDARY))
    });
    column([field_frame(layers([field]).pad_xy(12.0, 10.0)), note]).gap(8.0)
}
