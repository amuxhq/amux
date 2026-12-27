//! Every sentence about using a key.

use wire::{UseWebsite, key_called as key};

use super::asked::{Site, path};
use crate::devices::pairing::listed;
use crate::feed::rows::KeyAnswered;

pub(super) const NEEDS_UPDATE: &str = "Wants to use a key";
pub(super) const CANNOT_SHOW: &str =
    "This version of amux can’t show what for. Update it, or allow this on another device.";
pub(super) const UNTIL_DONE: &str = "Read, until it’s done";
pub(super) const QUERIES_UNTIL_DONE: &str = "Run queries at this address, until it’s done";
pub(super) const READS_AFTER: &str = "It can read there, until it’s done";
pub(super) const SAVE: &str = "Save in Secrets";
pub(super) const SAVE_SITE: &str = "Save this site too";
pub(super) const PASTE: &str = "Paste the key here";
pub(super) const UNSURE: &str =
    "Your answer may not have arrived. If this is still here in a moment, answer again.";

fn a_key(name: &str) -> String {
    let vowel = name.starts_with(['a', 'e', 'i', 'o', 'A', 'E', 'I', 'O']);
    let a = if vowel { "an" } else { "a" };
    format!("{a} {}", key(name))
}

/// `site` tells several, each of which its field names.
pub(super) fn needs(names: &[String], site: &str) -> String {
    match names {
        [one] => format!("Needs {}", a_key(one)),
        all => format!("Needs {} keys for {site}", all.len()),
    }
}

/// Of the ones that are to be used, by their own names.
pub(super) fn uses(names: &[String]) -> String {
    match names {
        [one] => format!("Use your {}?", key(one)),
        all => format!("Use your keys for {}?", listed(all)),
    }
}

/// Of one still to be chosen, by what whoever asks calls it.
pub(super) fn uses_one_of(name: &str) -> String {
    format!("Use {}?", a_key(name))
}

pub(super) fn changes(names: &[String]) -> String {
    format!("Change something at {}?", listed(names))
}

pub(super) fn sends(names: &[String]) -> String {
    match names {
        [one] => format!("Send your {} to a new site?", key(one)),
        all => format!("Send your keys for {} to a new site?", listed(all)),
    }
}

pub(super) fn chose_this_site(names: &[String]) -> String {
    let (key, belongs) = match names {
        [one] => ("key", one.clone()),
        all => ("keys", listed(all)),
    };
    format!(
        "The agent chose this site. Only send your {key} if you know that it belongs to {belongs}."
    )
}

/// Where one that fits is opened, in an app that doesn't. The device may be
/// this one: a terminal opens none, and the app beside it may.
pub(super) fn opens_elsewhere(secret: &str, devices: &[String]) -> String {
    let which = match devices {
        [] => "another device".to_owned(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} or {last}", first.join(", ")),
    };
    format!(
        "{secret} can’t be opened here. Allow it in the amux app on {which}, or paste the key for \
         this once."
    )
}

/// What it asks for, as whoever knows such a site reads it.
pub(super) fn request(website: &UseWebsite) -> String {
    format!("{} {}", website.method, path(&website.url))
}

/// The same with where it goes.
pub(super) fn whole_request(website: &UseWebsite) -> String {
    let to = Site::of(website).shown;
    format!("{} {to}{}", website.method, path(&website.url))
}

/// The description of a secret saved from a card, which tells it from one saved for
/// other work.
pub(super) fn saved_for(project: &str) -> String {
    match project {
        "" => String::new(),
        project => format!("Project {project}"),
    }
}

/// What the person allows as this device asks who they are. Its system says
/// it after the app's name, or by itself.
pub(super) fn allows(names: &[String], site: &str) -> String {
    format!("use {} at {site}", listed(names))
}

pub(super) fn can_read(sites: &[String]) -> String {
    format!("Can read {} until it’s done", listed(sites))
}

/// What a chat keeps of the person's answer about these keys.
pub(crate) fn answered(answered: KeyAnswered, names: &[String]) -> String {
    let keys = listed(names);
    match answered {
        KeyAnswered::Open => format!("You allowed {keys} until it’s done"),
        KeyAnswered::WasOpen | KeyAnswered::Once => format!("You allowed {keys}"),
        KeyAnswered::Refused => format!("You didn’t allow {keys}"),
        KeyAnswered::Stopped => format!("You stopped it before it asked {keys}"),
        KeyAnswered::CutOff => format!("Cut off while asking {keys}. It may have been done"),
    }
}

pub(crate) fn locked_again(names: &[String]) -> String {
    let are = if names.len() > 1 { "are" } else { "is" };
    format!("{} {are} locked again", listed(names))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_says_what_it_is_is_not_said_twice() {
        let needs = |name: &str| needs(&[name.to_owned()], "");
        assert_eq!(needs("Hetzner"), "Needs a Hetzner key");
        assert_eq!(needs("OpenAI API key"), "Needs an OpenAI API key");
        assert_eq!(needs("Sentry token"), "Needs a Sentry token");
    }
}
