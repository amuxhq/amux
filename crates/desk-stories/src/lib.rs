//! The desktop app's screens, each made by its core in front of devices that
//! run in memory, named as the storybook names them (`tests/stories.json`)
//! and handed over as it is made, with everything behind it there to go on
//! with.

mod cards;
mod chat;
mod composer;
mod desk;
mod devices;
mod files;
mod fleet;
mod keys;
mod onboarding;
mod review;
mod sandboxes;
mod secrets;
mod settings;
mod tools;
mod usage;

use std::panic::resume_unwind;
use std::thread::Builder;

use app_desk::DeskCore;
use app_test::TestApp;
use app_world::World;
use desk::{Scene, Screens};

/// Each module's name, for the threads its scenes are made on, and scenes.
const PARTS: [(&str, &[Scene]); 14] = [
    ("onboarding", onboarding::SCENES),
    ("fleet", fleet::SCENES),
    ("devices", devices::SCENES),
    ("usage", usage::SCENES),
    ("sandboxes", sandboxes::SCENES),
    ("secrets", secrets::SCENES),
    ("keys", keys::SCENES),
    ("settings", settings::SCENES),
    ("chat", chat::SCENES),
    ("cards", cards::SCENES),
    ("composer", composer::SCENES),
    ("review", review::SCENES),
    ("files", files::SCENES),
    ("tools", tools::SCENES),
];

/// Makes every screen and hands each to `see`, with its name, the app that
/// shows it and the world around the app. A scene goes on from what `see`
/// leaves behind. The scenes are made all at once: much of one is waiting
/// for git.
pub fn each(see: impl Fn(&str, &mut World, &mut TestApp<DeskCore>) + Send + Sync + 'static) {
    let screens = Screens::to(see);
    let parts = PARTS.iter();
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
