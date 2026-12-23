//! The desktop app's screens, each made by its core in front of devices that
//! run in memory, and named as the storybook names them
//! (`tests/stories.json`): written to files for a native side to draw and
//! test with, or handed over as each is made, with everything behind it there
//! to go on with.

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

use std::panic::resume_unwind;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::Builder;

use app_desk::DeskCore;
use app_test::TestApp;
use app_world::World;
use desk::{Screens, See};

/// A module's screens: its name, and what makes them.
type Part = (&'static str, fn(&Screens));

const PARTS: [Part; 11] = [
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
];

/// Writes the screens to files in `to`; only the part called `only`, if one
/// is.
///
/// Each file is named as its screen, with the bytes a [`DeskChanges`]
/// crosses to Swift and Kotlin as: the first hand-over of an app that stands
/// there, which has the whole screen. `steps` is instead every hand-over of
/// one long visit, one after another and counted first, with the whole
/// screen it ended at last.
///
/// [`DeskChanges`]: app_desk::DeskChanges
pub fn write(to: PathBuf, only: Option<&str>) {
    let wanted = |name| only.is_none_or(|only| only == name);
    if wanted("steps") {
        std::fs::create_dir_all(&to).expect("the folder is made");
        steps::write(&to);
    }
    let screens = Screens::to(to);
    for (name, write) in PARTS {
        if wanted(name) {
            write(&screens);
        }
    }
}

/// Makes every screen and hands each to `see`, with its name, the app that
/// shows it and the world around the app. The parts are made at once, each on
/// a thread of its own, and a part goes on from what `see` leaves behind.
pub fn each(see: impl Fn(&str, &mut World, &mut TestApp<DeskCore>) + Send + Sync + 'static) {
    let see: See = Arc::new(see);
    let parts = PARTS.map(|(name, write)| {
        let screens = Screens::Each(see.clone());
        let part = Builder::new().name(name.to_owned());
        part.spawn(move || write(&screens)).expect("a thread")
    });
    for part in parts {
        if let Err(panicked) = part.join() {
            resume_unwind(panicked);
        }
    }
}
