//! Every sentence about using a key.

use wire::{
    GiveSecret, RunCommand, UseWebsite, WantedSecret, command_line, command_word, key_called as key,
};

use super::asked::{Site, To, path};
use crate::devices::pairing::listed;
use crate::feed::rows::KeyAnswered;
use crate::secrets::once::either;

pub(super) const NEEDS_UPDATE: &str = "Wants to use a key";
pub(super) const CANNOT_SHOW: &str =
    "This version of amux can’t show what for. Update it, or allow this on another device.";
pub(super) const UNTIL_DONE: &str = "Read, until it’s done";
pub(super) const QUERIES_UNTIL_DONE: &str = "Run queries at this address, until it’s done";
pub(super) const READS_AFTER: &str = "It can read there, until it’s done";
pub(super) const SAVE: &str = "Save in Secrets";
pub(super) const SAVE_SITE: &str = "Save this site too";
pub(super) const ALLOW: &str = "Allow";
pub(super) const PASTE: &str = "Paste the key here";
pub(super) const NOT_SAVED: &str = "It isn’t saved, so you’re asked for it again next time.";
pub(super) const CHOOSE_SAVED: &str = "Choose a Saved One…";
pub(super) const CHOOSE_ANOTHER: &str = "Choose Another…";
pub(super) const ADD_NEW: &str = "Add a New One…";
pub(super) const PASTE_IT: &str = "Paste the Key…";
pub(super) const IF_YOU_RAN_IT: &str = "Allow it if you just ran this.";
pub(super) const NOT_THE_USUAL: &str = "Your own terminal would run a different program";
/// Of the project's file that a command names, with what there is to look at.
pub(super) const CHANGED: (&str, &str) = ("This script was changed on this branch.", "See Changes");
pub(super) const NOT_IN_GIT: (&str, &str) = ("This script isn’t in Git.", READ_IT);
pub(super) const NOT_COMPARED: (&str, &str) =
    ("This script couldn’t be compared with GitHub.", READ_IT);
pub(super) const IN_A_SANDBOX: (&str, &str) = (
    "Agents can change any file in a sandbox, so read this script before you allow it.",
    READ_IT,
);
pub(super) const READ_IT: &str = "Read It";
pub(super) const UNSURE: &str =
    "Your answer may not have arrived. If this is still here in a moment, answer again.";

fn a_key(name: &str) -> String {
    wire::one_key(&key(name))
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

/// `names` of the keys that are to be used.
pub(super) fn runs(names: &[String]) -> String {
    match names {
        [one] => format!("Run a command with your {}?", key(one)),
        all => format!("Run a command with your keys for {}?", listed(all)),
    }
}

/// Of one typed in a terminal, which says who asks: nothing proves that it was
/// the person.
pub(super) fn typed_on(device: &str) -> String {
    format!("A command on {device}")
}

/// The same with the keys it waits for, where the person sees nothing of amux.
pub(super) fn typed_needs(device: &str, names: &[String]) -> String {
    let typed = typed_on(device);
    match names {
        [one] => format!("{typed} needs your {}", key(one)),
        all => format!("{typed} needs your keys for {}", listed(all)),
    }
}

/// With one still to be chosen.
pub(super) fn runs_with_one_of(name: &str) -> String {
    format!("Run a command with {}?", a_key(name))
}

/// How the program takes the key called `name`.
pub(super) fn given(name: &str, wanted: &WantedSecret) -> String {
    let at = &wanted.placeholder;
    match wanted.give() {
        GiveSecret::Unspecified | GiveSecret::Variable => format!("{name}, as {at}"),
        GiveSecret::File => format!("{name}, in a file whose path is in {at}"),
        GiveSecret::Input => format!("{name}, typed to it"),
    }
}

/// What it runs, as whoever knows the program reads it.
pub(super) fn command(run: &RunCommand) -> String {
    command_line(&run.command)
}

/// What else is set for it, each in a line.
pub(super) fn set(run: &RunCommand) -> impl Iterator<Item = String> {
    let env = run.env.iter();
    env.map(|(name, value)| format!("{name}={}", command_word(value)))
}

/// The program by its own name.
pub(super) fn program(run: &RunCommand) -> String {
    let first = run.command.first().map_or("", |first| first.as_str());
    let name = first.rsplit(['/', '\\']).next().unwrap_or(first);
    command_word(name)
}

/// The whole of a command, with the names of its keys where they go.
pub(super) fn whole_command(run: &RunCommand, secrets: &[WantedSecret]) -> String {
    let mut lines = vec![command(run)];
    if !run.folder.is_empty() {
        lines.push(format!("In {}", command_word(&run.folder)));
    }
    lines.extend(set(run));
    lines.extend(secrets.iter().map(|one| given(&key(&one.name), one)));
    lines.join("\n")
}

pub(super) fn changes(site: &str) -> String {
    format!("Change something at {site}?")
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
        all => either(&all.iter().map(String::as_str).collect::<Vec<_>>()),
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

/// What the person allows as this device asks who they are. Its system says
/// it after the app's name, or by itself.
pub(super) fn allows(names: &[String], to: &To<'_>) -> String {
    let names = listed(names);
    match to {
        To::Site(site) => format!("use {names} at {}", site.shown),
        To::Command(run) => format!("use {names} to run {}", program(run)),
    }
}

pub(super) fn can_read(sites: &[String]) -> String {
    format!("Can read {} until it’s done", listed(sites))
}

/// What a chat keeps of the person's answer about these keys, for a command
/// where it `runs` one.
pub(crate) fn answered(answered: KeyAnswered, names: &[String], runs: bool) -> String {
    let keys = listed(names);
    match answered {
        KeyAnswered::Open => format!("You allowed {keys} until it’s done"),
        KeyAnswered::WasOpen | KeyAnswered::Once => format!("You allowed {keys}"),
        KeyAnswered::Refused => format!("You didn’t allow {keys}"),
        KeyAnswered::Stopped if runs => format!("You stopped it before it used {keys}"),
        KeyAnswered::CutOff if runs => format!("Cut off while using {keys}. It may have been done"),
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
