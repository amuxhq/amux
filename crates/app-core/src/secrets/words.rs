//! Every sentence about secrets.

use wire::Platform;

pub(super) const ABOUT: &str = "Save a key or a password here, and an agent can ask to use it. You allow it each time, and \
     the agent never sees it.";
pub(super) const KEPT: &str =
    "Agents ask you first and never see the key. All your devices have these, locked.";
pub(super) const NO_VAULT: &str = "This device can’t lock a secret by itself. Add the first one on a Mac, an iPhone or an Android phone.";
pub(super) const LOST_TITLE: &str = "Can’t Be Opened";
pub(super) const LOST: &str = "No device of yours can open these any more. Delete them, and make new keys where each came \
     from.";
pub(super) const NOTE: &str = "Agents see this once you allow the key.";
pub(super) const WEBSITES: &str = "Leave it empty for a key that only commands use.";
pub(super) const DELETES: &str = "No agent can use it any more. The key itself still works until you delete it where you made it.";
pub(super) const COMMANDS: &str = "Only for commands";
/// One written by a version of amux newer than this.
pub(super) const UNREADABLE: &str = "A secret from a newer amux";

pub(super) fn taken(name: &str) -> String {
    format!("You already have a secret called {name}.")
}

pub(super) fn no_website(wrong: &str) -> String {
    format!("“{wrong}” isn’t the name of a website. One looks like api.example.com.")
}

pub(super) fn not_deleted(name: &str) -> String {
    match name {
        "" => "The secret wasn’t deleted.".to_owned(),
        name => format!("{name} wasn’t deleted."),
    }
}

/// How a device asks its person who they are.
pub(super) fn opens_with(platform: Platform) -> &'static str {
    match platform {
        Platform::Ios => "Face ID, Touch ID or passcode",
        Platform::Macos => "Touch ID or password",
        Platform::Android => "Fingerprint, face or screen lock",
        _ => "",
    }
}
