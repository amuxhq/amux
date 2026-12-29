//! Every sentence about secrets.

use wire::{PersonShows, Platform, SecretDevice};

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

/// Of one that is gone while its form is up. Its key went with it.
pub(super) fn deleted(name: &str) -> String {
    format!("{name} was deleted meanwhile. Paste its key to save it again.")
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
    let (name, asks) = (&device.name, asks_for(device));
    format!("All of them, and any you save later. {name} asks for {asks} each time.")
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

/// Whether there are devices of the kind that can lock a secret.
pub(super) fn can_lock(platform: Platform) -> bool {
    unlocking(platform).is_some()
}

/// What the person unlocks such a device with where nothing else is set up.
fn unlocking(platform: Platform) -> Option<&'static str> {
    match platform {
        Platform::Ios => Some("your passcode"),
        Platform::Macos => Some("your password"),
        Platform::Android => Some("your screen lock"),
        _ => None,
    }
}

/// What a device asks its person for before it opens a secret.
fn asks_for(device: &SecretDevice) -> String {
    let unlocking = unlocking(device.platform()).unwrap_or("who you are");
    let asks = match device.person_shows() {
        PersonShows::TouchId => return format!("Touch ID or {unlocking}"),
        PersonShows::FaceId => return format!("Face ID or {unlocking}"),
        PersonShows::Fingerprint => "your fingerprint",
        PersonShows::Face => "your face",
        PersonShows::FingerprintOrFace => "your fingerprint or face",
        PersonShows::Unspecified | PersonShows::Unlocking => unlocking,
    };
    asks.to_owned()
}

/// The same by itself.
pub(super) fn opens_with(device: &SecretDevice) -> String {
    let mut asks = asks_for(device);
    asks[..1].make_ascii_uppercase();
    asks
}

/// The button to allow what this device, `own`, asks its person for.
pub(super) fn allow(own: Option<&SecretDevice>) -> String {
    let platform = own.map(SecretDevice::platform);
    let shows = match own.map(SecretDevice::person_shows).unwrap_or_default() {
        PersonShows::TouchId => "Touch ID",
        PersonShows::FaceId => "Face ID",
        PersonShows::Fingerprint => "Fingerprint",
        PersonShows::Face => "Face",
        PersonShows::FingerprintOrFace => "Fingerprint or Face",
        PersonShows::Unlocking => match platform {
            Some(Platform::Ios) => "Your Passcode",
            Some(Platform::Macos) => "Your Password",
            _ => "Your Screen Lock",
        },
        PersonShows::Unspecified => return "Allow".to_owned(),
    };
    format!("Allow with {shows}")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_is_said_to_ask_for_what_is_set_up_there() {
        use PersonShows as Shows;
        for (platform, shows, asks, button) in [
            (
                Platform::Macos,
                Shows::TouchId,
                "Touch ID or your password",
                "Allow with Touch ID",
            ),
            (
                Platform::Macos,
                Shows::Unlocking,
                "your password",
                "Allow with Your Password",
            ),
            (
                Platform::Ios,
                Shows::FaceId,
                "Face ID or your passcode",
                "Allow with Face ID",
            ),
            (
                Platform::Android,
                Shows::Fingerprint,
                "your fingerprint",
                "Allow with Fingerprint",
            ),
            (
                Platform::Android,
                Shows::Unlocking,
                "your screen lock",
                "Allow with Your Screen Lock",
            ),
        ] {
            let device = SecretDevice {
                platform: platform.into(),
                person_shows: shows.into(),
                ..SecretDevice::default()
            };
            assert_eq!(asks_for(&device), asks);
            assert_eq!(allow(Some(&device)), button);
        }
    }
}
