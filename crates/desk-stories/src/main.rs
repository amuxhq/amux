//! Writes the desktop app's screens for its native side to draw and test
//! with, each made by its core in front of devices that run in memory.
//!
//! `desk-stories DIR` writes one file a screen, named as the storybook
//! names the story (`tests/stories.json`), with the bytes a [`DeskChanges`]
//! crosses to Swift and Kotlin as: the first hand-over of an app that
//! stands there, which has the whole screen. `steps` is instead every
//! hand-over of one long visit, one after another and counted first, with
//! the whole screen it ended at last. `desk-stories DIR PART` writes only
//! one part's, as its module is named.
//!
//! [`DeskChanges`]: app_desk::DeskChanges

mod cards;
mod chat;
mod composer;
mod desk;
mod devices;
mod files;
mod fleet;
mod onboarding;
mod review;
mod settings;
mod steps;
mod tools;
mod usage;

use std::path::PathBuf;

use desk::Screens;

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    let to = arguments.next().map(PathBuf::from);
    let screens = Screens::at(to.expect("where to write the screens"));
    let only = arguments
        .next()
        .map(|part| part.to_string_lossy().into_owned());
    type Part = (&'static str, fn(&Screens));
    let parts: [Part; 12] = [
        ("onboarding", onboarding::write),
        ("fleet", fleet::write),
        ("devices", devices::write),
        ("usage", usage::write),
        ("settings", settings::write),
        ("chat", chat::write),
        ("cards", cards::write),
        ("composer", composer::write),
        ("review", review::write),
        ("files", files::write),
        ("tools", tools::write),
        ("steps", |screens| steps::write(screens.to())),
    ];
    for (name, write) in parts {
        if only.as_deref().is_none_or(|only| only == name) {
            write(&screens);
        }
    }
}
