//! The phone app's screens, each made by its core in front of devices that run
//! in memory, and named as the storybook names them (`tests/stories.json`):
//! written to files for a native side to draw and test with, or handed over
//! as each is made, with everything behind it there to go on with.

mod beside;
mod chat;
mod composing;
mod devices;
mod files;
mod fleet;
mod keys;
mod new_agent;
mod pocket;
mod review;
mod sandboxes;
mod secrets;
mod settings;
mod steps;
mod turns;
mod usage;

use std::panic::resume_unwind;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::Builder;

use app_phone::PhoneCore;
use app_test::TestApp;
use app_world::World;
use pocket::{Scene, Screens};

/// Each module by its name.
const PARTS: [(&str, &[Scene]); 14] = [
    ("fleet", fleet::SCENES),
    ("devices", devices::SCENES),
    ("usage", usage::SCENES),
    ("new_agent", new_agent::SCENES),
    ("chat", chat::SCENES),
    ("composing", composing::SCENES),
    ("turns", turns::SCENES),
    ("files", files::SCENES),
    ("beside", beside::SCENES),
    ("review", review::SCENES),
    ("settings", settings::SCENES),
    ("sandboxes", sandboxes::SCENES),
    ("secrets", secrets::SCENES),
    ("keys", keys::SCENES),
];

/// Writes the screens to files in `to`; only the part called `only`, if one
/// is.
///
/// Each file is named as its screen, with the bytes a [`PhoneChanges`]
/// crosses to Kotlin and Swift as: the first hand-over of an app that stands
/// there, which has the whole screen. `steps-android` and `steps-iphone` are
/// instead every hand-over of one long visit, one after another and counted
/// first, with the whole screen it ended at last.
///
/// [`PhoneChanges`]: app_phone::PhoneChanges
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
pub fn each(see: impl Fn(&str, &mut World, &mut TestApp<PhoneCore>) + Send + Sync + 'static) {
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
