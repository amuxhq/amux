//! What is said of secrets by any client, one that shows no page included:
//! `amux` run as a command.

use prost::Message as _;
use wire::{SavedSecret, SecretDevice, SubscribeSecretsResponse as Said};

/// What a secret says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub name: String,
    pub description: String,
    pub websites: Vec<String>,
}

/// One this version can't read says nothing, and can still be deleted.
pub fn about(saved: &SavedSecret) -> About {
    let secret = saved.secret.as_ref();
    let bound = secret.and_then(|it| wire::shared_secret::About::decode(&*it.about).ok());
    let (Some(secret), Some(bound)) = (secret, bound) else {
        return About::default();
    };
    About {
        name: bound.name,
        description: secret.description.clone(),
        websites: bound.websites,
    }
}

/// What tells one from another beside its name: what its key can do, and the
/// websites it is for.
pub fn beside_its_name(about: &About) -> String {
    let websites = about.websites.join(", ");
    match (about.description.is_empty(), about.websites.is_empty()) {
        (true, true) => "Used by commands".to_owned(),
        (true, false) => websites,
        (false, true) => format!("{} · used by commands", about.description),
        (false, false) => format!("{} · {websites}", about.description),
    }
}

/// Said where the person's list of them isn't.
pub const NOT_SHARED: &str = "Your list of secrets isn’t shared with this computer. Say that it’s \
     yours, in amux on another of your devices, to have it here.";

/// What a command in a terminal says while it waits to be given the secrets
/// `names`.
pub fn waits(said: &Said, names: &[&str]) -> String {
    let (which, then) = allowed_on(Some(said), names);
    let then = then.map(|then| format!(" {then}")).unwrap_or_default();
    format!("Waiting for you to allow this in the amux app on {which}.{then} ⌃C to cancel")
}

/// The same of a command that waits, in an app that opens no secret, a line
/// for each sentence.
pub(crate) fn allow_it(said: Option<&Said>, names: &[&str]) -> Vec<String> {
    let (which, then) = allowed_on(said, names);
    let allow = format!("Allow it in the amux app on {which}.");
    [allow].into_iter().chain(then).collect()
}

/// Which devices can allow a command the secrets `names`, where the list is
/// here to tell, and what more there is to do on them.
fn allowed_on(said: Option<&Said>, names: &[&str]) -> (String, Option<String>) {
    let one_of = |then| ("one of your devices".to_owned(), then);
    let Some(said) = said.filter(|it| !it.not_shared && it.listed.is_empty()) else {
        return one_of(None);
    };
    let called = |name: &str| {
        let mut secrets = said.secrets.iter();
        secrets.find(|saved| about(saved).name.eq_ignore_ascii_case(name))
    };
    let missing = names.iter().find(|name| called(name).is_none());
    if let Some(name) = missing {
        let then = format!("No secret is called {name}, so paste its key there.");
        return one_of(Some(then));
    }
    let opens = |device: &&SecretDevice| {
        let mut all = names.iter().filter_map(|name| called(name));
        all.all(|saved| opened_by(said, saved).any(|it| it.host_id == device.host_id))
    };
    let devices: Vec<_> = said
        .devices
        .iter()
        .filter(opens)
        .map(|it| &*it.name)
        .collect();
    if devices.is_empty() {
        let which = crate::devices::pairing::listed(
            &names.iter().map(|it| (*it).to_owned()).collect::<Vec<_>>(),
        );
        let key = if names.len() == 1 {
            "its key"
        } else {
            "the keys"
        };
        let then = format!("None of them can open {which}, so paste {key} there.");
        return one_of(Some(then));
    }
    // "Ada’s iPhone" says whose it is.
    let says_whose = devices
        .iter()
        .any(|name| name.contains("’s ") || name.contains("'s "));
    let your = if says_whose { "" } else { "your " };
    (format!("{your}{}", either(&devices)), None)
}

/// "iPhone", "iPhone or studio", "iPhone, nova or studio".
pub(crate) fn either(names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => format!("{} or {last}", first.join(", ")),
        all => all.concat(),
    }
}

/// The devices that can open it.
pub fn opened_by<'a>(
    said: &'a Said,
    saved: &'a SavedSecret,
) -> impl Iterator<Item = &'a SecretDevice> {
    let vault = saved.secret.as_ref().map(|it| &it.vault);
    said.devices
        .iter()
        .filter(move |device| vault.is_some_and(|vault| device.opens_vaults.contains(vault)))
}

/// What a person loses with the device `host`, asked before it is unpaired:
/// the secrets nothing else opens. None where another device opens them all.
pub fn only_it_opens(said: &Said, host: &[u8]) -> Option<String> {
    let device = said.devices.iter().find(|device| device.host_id == host)?;
    let only = said.secrets.iter().filter(|saved| {
        let mut opens = opened_by(said, saved);
        opens.next().is_some_and(|first| first.host_id == host) && opens.next().is_none()
    });
    let which = match (only.count(), said.secrets.len()) {
        (0, _) => return None,
        (1, 1) => "your secret".to_owned(),
        (only, all) if only == all => format!("your {all} secrets"),
        (1, _) => "one of your secrets".to_owned(),
        (only, _) => format!("{only} of your secrets"),
    };
    Some(format!("Only {} can open {which}.", device.name))
}

/// The host names in what a person wrote or pasted, where addresses of pages
/// stand for the sites they are on; or the one that is neither.
pub fn websites(text: &str) -> Result<Vec<String>, String> {
    let mut websites = Vec::new();
    for one in text.split(|letter: char| letter.is_whitespace() || letter == ',') {
        if one.is_empty() {
            continue;
        }
        let rest = one.split_once("://").map_or(one, |(_, rest)| rest);
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        let part = |part: &str| {
            let fits = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
            !part.is_empty() && part.len() <= 63 && part.chars().all(fits)
        };
        if !host.contains('.') || !host.split('.').all(part) {
            return Err(one.to_owned());
        }
        if !websites.contains(&host) {
            websites.push(host);
        }
    }
    Ok(websites)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_waits_names_the_devices_that_can_allow_it() {
        let saved = |name: &str, vault: u8| {
            let mut saved = locked_to(&[vault]).remove(0);
            let about = wire::shared_secret::About {
                name: name.to_owned(),
                ..Default::default()
            };
            saved.secret.as_mut().unwrap().about = about.encode_to_vec();
            saved
        };
        let mut said = Said {
            secrets: vec![saved("Fly", 1), saved("Sentry", 2), saved("Old", 3)],
            devices: vec![device(1, "MacBook Pro", &[1, 2]), device(2, "iPhone", &[1])],
            ..Said::default()
        };
        let on = |said: &Said, names: &[&str]| {
            let waits = waits(said, names);
            let on = waits.strip_prefix("Waiting for you to allow this in the amux app on ");
            let on = on.unwrap().strip_suffix(" ⌃C to cancel").unwrap();
            on.to_owned()
        };
        assert_eq!(on(&said, &["fly"]), "your MacBook Pro or iPhone.");
        assert_eq!(on(&said, &["Fly", "Sentry"]), "your MacBook Pro.");
        assert_eq!(
            on(&said, &["Old"]),
            "one of your devices. None of them can open Old, so paste its key there."
        );
        assert_eq!(
            on(&said, &["Fly", "Flyy"]),
            "one of your devices. No secret is called Flyy, so paste its key there."
        );
        said.devices[1].name = "Ada’s iPhone".to_owned();
        said.devices.remove(0);
        assert_eq!(on(&said, &["Fly"]), "Ada’s iPhone.");
        assert_eq!(
            allow_it(Some(&said), &["Fly"]),
            ["Allow it in the amux app on Ada’s iPhone."]
        );
        said.not_shared = true;
        assert_eq!(on(&said, &["Flyy"]), "one of your devices.");
    }

    fn device(id: u8, name: &str, opens: &[u8]) -> SecretDevice {
        SecretDevice {
            host_id: vec![id; 16],
            name: name.to_owned(),
            opens_vaults: opens.iter().map(|vault| vec![*vault; 32]).collect(),
            ..SecretDevice::default()
        }
    }

    fn locked_to(vaults: &[u8]) -> Vec<SavedSecret> {
        let saved = |vault: &u8| SavedSecret {
            id: vec![0; 16],
            secret: Some(wire::SharedSecret {
                vault: vec![*vault; 32],
                ..wire::SharedSecret::default()
            }),
        };
        vaults.iter().map(saved).collect()
    }

    #[test]
    fn a_device_is_said_to_open_what_no_other_does_and_nothing_else() {
        let said = |vaults: &[u8], phone: &[u8]| {
            let said = Said {
                secrets: locked_to(vaults),
                devices: vec![
                    device(1, "studio", &[1]),
                    device(2, "iPhone", phone),
                    device(3, "nova", &[]),
                ],
                ..Said::default()
            };
            only_it_opens(&said, &[1; 16])
        };
        assert_eq!(said(&[], &[]), None);
        assert_eq!(said(&[1, 1], &[1]), None);
        assert_eq!(said(&[2, 2], &[]), None, "nothing opens those");
        let only = |vaults: &[u8], phone: &[u8]| said(vaults, phone).unwrap();
        assert_eq!(only(&[1], &[]), "Only studio can open your secret.");
        assert_eq!(only(&[1; 4], &[]), "Only studio can open your 4 secrets.");
        assert_eq!(
            only(&[1, 2], &[2]),
            "Only studio can open one of your secrets."
        );
        assert_eq!(
            only(&[1, 1, 2], &[2]),
            "Only studio can open 2 of your secrets."
        );
    }

    #[test]
    fn a_page_s_address_stands_for_its_site() {
        for (text, sites) in [
            ("", &[][..]),
            ("api.hetzner.cloud", &["api.hetzner.cloud"]),
            (
                "https://Api.Hetzner.cloud/v1/servers?page=2, sentry.io.\nsentry.io",
                &["api.hetzner.cloud", "sentry.io"],
            ),
        ] {
            assert_eq!(websites(text).unwrap(), sites, "{text}");
        }
        for text in [
            "hetzner",
            "user@sentry.io",
            "sentry.io:8443",
            "a..b",
            "*.sentry.io",
        ] {
            assert_eq!(websites(text).unwrap_err(), text);
        }
    }
}
