//! Writes the phone app's screens for its native side to draw and test with,
//! each made by its core in front of devices that run in memory.
//!
//! `phone-stories DIR` writes one file a screen, named as the storybook names
//! the story (`tests/stories.json`), with the bytes a [`PhoneChanges`] crosses
//! to Kotlin and Swift as: the first hand-over of an app that stands there,
//! which has the whole screen. `steps-android` and `steps-iphone` are instead
//! every hand-over of one long visit, one after another and counted first,
//! with the whole screen it ended at last. `phone-stories DIR PART` writes
//! only one part's, as its module is named.
//!
//! [`PhoneChanges`]: app_phone::PhoneChanges

mod chat;
mod devices;
mod fleet;
mod new_agent;
mod pocket;
mod review;
mod settings;
mod steps;
mod usage;

use std::path::PathBuf;

use pocket::Screens;

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    let to = arguments.next().map(PathBuf::from);
    let screens = Screens::at(to.expect("where to write the screens"));
    let only = arguments
        .next()
        .map(|part| part.to_string_lossy().into_owned());
    type Part = (&'static str, fn(&Screens));
    let parts: [Part; 8] = [
        ("fleet", fleet::write),
        ("devices", devices::write),
        ("usage", usage::write),
        ("new_agent", new_agent::write),
        ("chat", chat::write),
        ("review", review::write),
        ("settings", settings::write),
        ("steps", |screens| steps::write(screens.to())),
    ];
    for (name, write) in parts {
        if only.as_deref().is_none_or(|only| only == name) {
            write(&screens);
        }
    }
}
