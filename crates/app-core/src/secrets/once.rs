//! What is said of secrets by any client, one that shows no page included:
//! `amux` run as a command.

use prost::Message as _;
use wire::shared_secret::About;
use wire::{SavedSecret, SecretDevice, SubscribeSecretsResponse as Said};

/// What a secret says of itself. One this version can't read says nothing,
/// and can still be deleted.
pub fn about(saved: &SavedSecret) -> About {
    let about = saved.secret.as_ref().map(|it| it.about.as_slice());
    About::decode(about.unwrap_or_default()).unwrap_or_default()
}

/// What tells one from another beside its name: the websites it is for, and
/// what its key can do.
pub fn beside_its_name(about: &About) -> String {
    let websites = match about.websites.is_empty() {
        true => super::words::COMMANDS.to_owned(),
        false => about.websites.join(", "),
    };
    match about.description.is_empty() {
        true => websites,
        false => format!("{websites} · {}", about.description),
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
