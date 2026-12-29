//! Every sentence about secrets.

use wire::{Platform, SecretDevice};

pub(super) const ABOUT: &str = "Save a key or a password here, and an agent can ask to use it. You allow it each time, and \
     the agent never sees it.";
pub(super) const SAVED: &str = "Saved";
pub(super) const KEPT: &str = "Agents see these names and ask each time. They never see a key. \
                               Sandboxes have your sign-ins and shared files without asking.";
pub(super) const CAN_OPEN: &str = "Can Open Them";
pub(super) const OTHERS_ASK: &str = "Windows PCs and Linux can ask, and one of these allows it.";
pub(super) const NO_VAULT: &str = "This device can’t lock a secret by itself. Add the first one on a Mac, an iPhone or an Android phone.";
pub(super) const LOST_TITLE: &str = "Can’t Be Opened";
pub(super) const LOST: &str = "No device of yours can open these any more. Delete them, and make new keys where each came \
     from.";
pub(crate) const DESCRIPTION: &str =
    "What the key is and can do. Agents can see this, the name and the websites.";
pub(super) const WEBSITES: &str = "Leave it empty for a key that only commands use.";
/// Under the key's field on a device that can't lock the one it has again.
pub(super) const NEEDS_ITS_KEY: &str =
    "The description can be changed without it. The name and the websites are locked with the key.";
pub(super) const DELETES: &str = "No agent can use it any more. The key itself still works until you delete it where you made it.";
pub(crate) const COMMANDS: &str = "Only for commands";
pub(super) const LETTING_IN: &str = "Letting it in…";
/// One written by a version of amux newer than this.
pub(super) const UNREADABLE: &str = "A secret from a newer amux";

pub(crate) fn taken(name: &str) -> String {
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

/// Of a device that could open the person's secrets. `some` is whether it
/// opens any, and `away` whether amux isn't open there.
pub(super) fn opens_not(some: bool, away: bool) -> String {
    let all = if some { "all of them" } else { "them" };
    let first = if away {
        ". Open amux there to let it in."
    } else {
        ""
    };
    format!("Can’t open {all} yet{first}")
}

pub(super) fn may_it(device: &str) -> String {
    format!("Let {device} use your secrets?")
}

pub(super) fn all_of_them(device: &SecretDevice) -> String {
    let asks = match device.platform() {
        Platform::Ios => "Face ID, Touch ID or your passcode",
        Platform::Macos => "Touch ID or your password",
        Platform::Android => "your fingerprint, face or screen lock",
        _ => "who you are",
    };
    format!(
        "All of them, and any you save later. {} asks for {asks} each time.",
        device.name
    )
}

/// What the person allows as this device asks who they are. Its system says
/// it after the app's name, or by itself.
pub(super) fn lets_in(device: &str) -> String {
    format!("let {device} use your secrets")
}

pub(super) fn changes(secret: &str) -> String {
    format!("change {secret}")
}

pub(super) fn not_let_in(device: &str) -> String {
    match device {
        "" => "The device wasn’t let in.".to_owned(),
        name => format!("{name} wasn’t let in."),
    }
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
        Platform::Ios => "Face ID or your passcode",
        Platform::Macos => "Touch ID or your password",
        Platform::Android => "Your fingerprint, face or screen lock",
        _ => "",
    }
}

/// The device the person is at.
pub(super) fn this(platform: Platform) -> &'static str {
    match platform {
        Platform::Ios => "This iPhone",
        Platform::Macos => "This Mac",
        Platform::Android => "This phone",
        Platform::Windows => "This PC",
        _ => "This device",
    }
}
