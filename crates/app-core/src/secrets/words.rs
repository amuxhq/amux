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

/// None where nothing of what it could open is left.
pub(super) fn could_open(device: &str, mut names: Vec<String>) -> Option<String> {
    for name in &mut names {
        if name.is_empty() {
            "a secret from a newer amux".clone_into(name);
        }
    }
    let names = crate::devices::pairing::listed(&names);
    (!names.is_empty()).then(|| format!("You removed {device}, which could open {names}."))
}

/// Said after what `devices` that were removed could open. A key is still
/// locked there, so a device that was only replaced gives nothing away.
pub(super) fn if_lost(devices: usize) -> String {
    let device = if devices == 1 { "it" } else { "one of them" };
    format!(
        "The keys are still locked there. If somebody else may have {device} and know its \
         passcode, make new keys where these came from, and replace them here."
    )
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
