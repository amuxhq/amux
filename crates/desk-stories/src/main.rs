//! Writes the desktop app's screens for its native side to draw and test
//! with, each made by its core in front of devices that run in memory.
//!
//! `desk-stories DIR` writes one file a screen, named as the storybook
//! names the story (`tests/stories.json`), with the bytes a [`DeskChanges`]
//! crosses to Swift and Kotlin as: the first hand-over of an app that
//! stands there, which has the whole screen. `steps` is instead every
//! hand-over of one long visit, one after another and counted first, with
//! the whole screen it ended at last.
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

use std::path::PathBuf;

use desk::Screens;

fn main() {
    let to = std::env::args_os().nth(1).map(PathBuf::from);
    let screens = Screens::at(to.expect("where to write the screens"));
    onboarding::write(&screens);
    fleet::write(&screens);
    devices::write(&screens);
    settings::write(&screens);
    chat::write(&screens);
    cards::write(&screens);
    composer::write(&screens);
    review::write(&screens);
    files::write(&screens);
    tools::write(&screens);
    steps::write(screens.to());
}
