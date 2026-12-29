//! What the person tells every agent in a sandbox, and their skills: the page
//! about them, and a text that is kept for sandboxes, being changed.

use app_core::sandboxes::{PersonalPage, PersonalRow, SheetText};
use app_core::{ByteKey, FieldId};

use super::doc::{Doc, MARGIN};
use super::sandboxes::{UNDER, buttons, named};
use crate::text::str_width;

/// The line that stands for all of it among what every sandbox has.
pub(super) fn row(doc: &mut Doc, it: &PersonalRow, column: usize) {
    let theme = doc.theme;
    // Longer than any other name there.
    doc.line().put(&it.title, theme.text());
    if doc.at() + 2 < column {
        doc.pad_to(column);
    } else {
        doc.put("   ", theme.muted());
    }
    doc.put(&it.line, theme.muted())
        .offer(&it.edit.label.to_lowercase(), &it.edit.act);
}

pub(super) fn page(doc: &mut Doc, it: &PersonalPage) {
    let theme = doc.theme;
    doc.blank().line().put(&it.title, theme.emphasis());
    doc.para(&it.about, MARGIN, theme.muted());
    doc.heading(&it.instructions_title);
    if let Some(told) = &it.instructions {
        match told.words.text.trim_end() {
            "" => {
                doc.para(&it.no_instructions, MARGIN, theme.faint());
            }
            told => {
                for line in told.lines() {
                    doc.para(line, MARGIN, theme.code());
                }
            }
        }
    }
    if let Some(problem) = &it.problem {
        doc.para(problem, MARGIN, theme.warning());
    }
    doc.blank();
    buttons(doc, [&it.edit].into_iter().chain(&it.import));
    doc.heading(&it.skills_title);
    if it.skills.is_empty() {
        doc.para(&it.no_skills, MARGIN, theme.faint());
    }
    let names = it.skills.iter().map(|skill| str_width(&skill.name));
    let column = MARGIN + names.max().unwrap_or(0).min(doc.width / 3) + 3;
    for skill in &it.skills {
        let name = (skill.name.as_str(), theme.text());
        named(doc, name, column, (&skill.line, theme.muted()), |doc| {
            doc.offer("edit", &skill.edit.act)
                .careful("remove", &skill.remove.act);
        });
    }
    doc.para(&it.foot, MARGIN, theme.faint());
}

/// The text of a sheet, which the keys begin in.
pub(super) fn text(doc: &mut Doc, profile: &ByteKey, it: &SheetText, fields: &super::Fields<'_>) {
    let theme = doc.theme;
    doc.asking = Some(doc.stops().len());
    doc.blank();
    fields.text(doc, FieldId::SandboxText(profile.clone()), it.hides_keys);
    if let Some(note) = &it.note {
        doc.blank().para(note, UNDER, theme.faint());
    }
}
