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
use desk::{Scene, Screens};

/// Each module by its name.
const PARTS: [(&str, &[Scene]); 11] = [
    ("onboarding", onboarding::SCENES),
    ("fleet", fleet::SCENES),
    ("devices", devices::SCENES),
    ("usage", usage::SCENES),
    ("settings", settings::SCENES),
    ("chat", chat::SCENES),
    ("cards", cards::SCENES),
    ("composer", composer::SCENES),
    ("review", review::SCENES),
    ("files", files::SCENES),
    ("tools", tools::SCENES),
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
    if only.is_none_or(|only| only == "steps") {
        std::fs::create_dir_all(&to).expect("the folder is made");
        steps::write(&to);
    }
    make(only, &Screens::to(to));
}

/// Makes every screen and hands each to `see`, with its name, the app that
/// shows it and the world around the app. A scene goes on from what `see`
/// leaves behind.
pub fn each(see: impl Fn(&str, &mut World, &mut TestApp<DeskCore>) + Send + Sync + 'static) {
    make(None, &Screens::Each(Arc::new(see)));
}

/// Makes the scenes all at once: much of a scene is waiting for git.
fn make(only: Option<&str>, screens: &Screens) {
    let parts = PARTS.iter();
    let parts = parts.filter(|(name, _)| only.is_none_or(|only| only == *name));
    let scenes = parts.flat_map(|(name, scenes)| scenes.iter().map(move |scene| (name, *scene)));
    let scenes: Vec<_> = scenes
        .map(|(name, scene)| {
            let screens = screens.clone();
            let thread = Builder::new().name((*name).to_owned());
            thread.spawn(move || scene(&screens)).expect("a thread")
        })
        .collect();
    for scene in scenes {
        if let Err(panicked) = scene.join() {
            resume_unwind(panicked);
        }
    }
}
