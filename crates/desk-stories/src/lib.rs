//! The desktop app's screens, each made by its core in front of devices that
//! run in memory, and named as the storybook names them
//! (`tests/stories.json`): written to files for a native side to draw and
//! test with, or caught as one is made, with everything behind it there to
//! go on with.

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

use app_desk::DeskCore;
use app_test::TestApp;
use app_world::World;
use desk::Screens;

/// A module's screens: its name, what makes them, and its source, which has
/// their names in it.
type Part = (&'static str, fn(&Screens), &'static str);

const PARTS: [Part; 11] = [
    (
        "onboarding",
        onboarding::write,
        include_str!("onboarding.rs"),
    ),
    ("fleet", fleet::write, include_str!("fleet.rs")),
    ("devices", devices::write, include_str!("devices.rs")),
    ("usage", usage::write, include_str!("usage.rs")),
    ("settings", settings::write, include_str!("settings.rs")),
    ("chat", chat::write, include_str!("chat.rs")),
    ("cards", cards::write, include_str!("cards.rs")),
    ("composer", composer::write, include_str!("composer.rs")),
    ("review", review::write, include_str!("review.rs")),
    ("files", files::write, include_str!("files.rs")),
    ("tools", tools::write, include_str!("tools.rs")),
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
    for (name, write, _) in PARTS {
        if wanted(name) {
            write(&screens);
        }
    }
}

/// Makes the screen called `name` and hands `then` the app that shows it and
/// the world around the app. Whether there is such a screen.
pub fn catch(name: &str, then: impl FnOnce(&mut World, &mut TestApp<DeskCore>) + 'static) -> bool {
    let screens = Screens::catch(name, Box::new(then));
    let quoted = format!("\"{name}\"");
    let parts = PARTS
        .iter()
        .filter(|(_, _, source)| source.contains(&quoted));
    for (_, write, _) in parts {
        write(&screens);
    }
    screens.caught()
}
