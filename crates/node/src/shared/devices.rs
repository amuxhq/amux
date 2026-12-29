//! Which devices are the person's own, and so are given the list.
//!
//! Every device writes what it is under `device/<id>`; what the person said
//! of one is under `standing/<id>`. They are two names because two devices
//! write them, and the newest change to a name is the only one kept: a
//! phone that was removed and does not know it yet may still write what it
//! is, and must not undo its removal by it.

use std::collections::BTreeMap;

use prost::Message as _;
use sandbox_guest::files::FILE;
use shared_values::{List, Stamp};
use uuid::Uuid;
use wire::to_replace::What;
use wire::{
    DeviceStanding as Standing, RepositoryFile, SharedDevice, SharedSandboxProvider, SharedSecret,
    SharedStanding, ToReplace, shared_secret,
};

use super::providers::{PROVIDER, is_disconnected};
use crate::HostId;

/// Where each device says what it is.
pub const DEVICE: &str = "device/";
/// Where the person's word of each is.
pub const STANDING: &str = "standing/";
/// Where the secrets are that agents may ask to use, each by an id of its own.
pub const SECRET: &str = "secret/";
/// What may hold a secret a lost device had, each under its own name.
const SECRETS: [&str; 4] = ["sign-in/", PROVIDER, FILE, SECRET];

/// What the person said of `host`, when they have.
pub fn standing(list: &List, host: HostId) -> Option<Standing> {
    let said = SharedStanding::decode(list.get(&standing_name(host))?);
    Some(match said.map(|said| said.standing()) {
        // A newer amux said something this one doesn't know: it is given
        // nothing until somebody says so here.
        Err(_) | Ok(Standing::Unspecified) => Standing::NotYours,
        Ok(said) => said,
    })
}

pub(super) fn standing_value(standing: Standing) -> Vec<u8> {
    let standing = standing as i32;
    SharedStanding { standing }.encode_to_vec()
}

pub(super) fn standing_name(host: HostId) -> String {
    format!("{STANDING}{host}")
}

pub(super) fn device_name(host: HostId) -> String {
    format!("{DEVICE}{host}")
}

/// Whether a paired device is given the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sharing {
    Shared,
    NotShared,
    /// Nobody has said, and it could be somebody else's, or a server its
    /// person does not want their sign-ins on.
    Ask,
}

/// Whether a paired device is given the list, which it is where it is the
/// person's own ([`daemon_core::host_set::is_yours`]).
pub fn sharing(standing: Option<Standing>, on_account: bool, platform: wire::Platform) -> Sharing {
    let said = standing.map(|said| said == Standing::Yours);
    match daemon_core::host_set::is_yours(said, on_account, platform) {
        Some(true) => Sharing::Shared,
        Some(false) => Sharing::NotShared,
        None => Sharing::Ask,
    }
}

/// Everything the person said of whose their devices are.
pub(super) fn said_yours(list: &List) -> BTreeMap<daemon_core::ids::HostId, bool> {
    let said = list.under(STANDING).filter_map(|(id, ..)| {
        let host: HostId = id.parse().ok()?;
        let yours = standing(list, host)? == Standing::Yours;
        Some((daemon_core::ids::HostId(*host.as_bytes()), yours))
    });
    said.collect()
}

/// The person's devices, each as it last described itself, but for those
/// they removed: who controls their sandboxes.
pub fn devices(list: &List) -> Vec<(HostId, SharedDevice)> {
    list.under(DEVICE)
        .filter_map(|(id, _, value)| Some((id.parse().ok()?, SharedDevice::decode(value).ok()?)))
        .filter(|(host, _)| {
            !matches!(
                standing(list, *host),
                Some(Standing::Removed | Standing::NotYours)
            )
        })
        .collect()
}

/// When the key in a secret's record was typed in.
fn key_saved_at(value: &[u8]) -> Option<i64> {
    let secret = SharedSecret::decode(value).ok()?;
    let about = shared_secret::About::decode(&*secret.about).ok()?;
    Some(about.key_saved_at_ms)
}

/// What is kept on the list under `prefix` and `rest`.
fn what(prefix: &str, rest: &str) -> Option<What> {
    let id = || Some(rest.parse::<Uuid>().ok()?.as_bytes().to_vec());
    Some(match prefix {
        PROVIDER => What::SandboxProviderId(id()?),
        SECRET => What::SecretId(id()?),
        FILE => {
            let (repository, path) = rest.split_once("//")?;
            What::File(RepositoryFile {
                repository: repository.to_owned(),
                path: path.to_owned(),
            })
        }
        _ => What::SignIn(rest.to_owned()),
    })
}

/// The secrets the removed device `host` had that have not been replaced
/// since: what the person is to replace where each came from.
pub fn still_to_replace(list: &List, host: HostId) -> Vec<ToReplace> {
    let removed = match (standing(list, host), list.entry(&standing_name(host))) {
        (Some(Standing::Removed), Some(entry)) => entry.stamp,
        _ => return Vec::new(),
    };
    SECRETS
        .into_iter()
        .flat_map(|prefix| {
            list.under(prefix)
                .filter(
                    move |(_, stamp, value): &(&str, Stamp, &[u8])| match prefix {
                        // Another note makes another record of the same key.
                        SECRET => key_saved_at(value).is_none_or(|saved| saved < removed.at_ms),
                        _ => *stamp < removed,
                    },
                )
                .filter(move |(.., value)| {
                    let account = SharedSandboxProvider::decode(*value);
                    prefix != PROVIDER || !account.is_ok_and(|held| is_disconnected(&held))
                })
                .filter_map(move |(rest, ..)| {
                    Some(ToReplace {
                        what: Some(what(prefix, rest)?),
                    })
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: HostId = HostId::from_u128(1);
    const PHONE: HostId = HostId::from_u128(2);

    fn set(list: &mut List, name: &str, value: Option<&[u8]>, now_ms: i64) {
        let value = value.map(<[u8]>::to_vec);
        if let Some(entry) = list.change(name, value, now_ms, *MAC.as_bytes()).unwrap() {
            list.take(name.to_owned(), entry);
        }
    }

    /// A lost phone that writes what it is once more, not knowing it was
    /// removed, controls nothing by it, and what it had is listed until
    /// each secret is replaced.
    #[test]
    fn a_removed_device_stays_removed_and_what_it_had_is_listed() {
        let mut list = List::default();
        let phone = SharedDevice {
            name: "phone".to_owned(),
            ..SharedDevice::default()
        };
        set(
            &mut list,
            &device_name(PHONE),
            Some(&phone.encode_to_vec()),
            1,
        );
        set(&mut list, "sign-in/claude", Some(b"token"), 2);
        set(&mut list, "file/shop//.env", Some(b"A=1"), 2);
        set(&mut list, "sign-in/github", Some(b"token"), 2);
        set(&mut list, "sign-in/github", None, 3);
        set(&mut list, "repository/shop", Some(b"size"), 3);
        assert_eq!(devices(&list).len(), 1);
        assert!(still_to_replace(&list, PHONE).is_empty());

        // As a newer amux may write it.
        let unknown = SharedStanding { standing: 99 }.encode_to_vec();
        set(&mut list, &standing_name(PHONE), Some(&unknown), 5);
        assert!(devices(&list).is_empty());
        assert_eq!(
            sharing(standing(&list, PHONE), true, wire::Platform::Ios),
            Sharing::NotShared
        );
        assert!(still_to_replace(&list, PHONE).is_empty());

        let removed = standing_value(Standing::Removed);
        set(&mut list, &standing_name(PHONE), Some(&removed), 10);
        let renamed = SharedDevice {
            name: "renamed".to_owned(),
            ..phone
        };
        let renamed = renamed.encode_to_vec();
        set(&mut list, &device_name(PHONE), Some(&renamed), 20);
        assert!(devices(&list).is_empty());
        let env = What::File(RepositoryFile {
            repository: "shop".to_owned(),
            path: ".env".to_owned(),
        });
        let had = |list: &List| -> Vec<What> {
            let had = still_to_replace(list, PHONE).into_iter();
            had.filter_map(|it| it.what).collect()
        };
        assert_eq!(had(&list), [What::SignIn("claude".into()), env.clone()]);
        // Disconnected before then, and with no key to replace.
        let account = SharedSandboxProvider {
            kind: wire::SandboxProviderKind::Boat as i32,
            ..SharedSandboxProvider::default()
        };
        let account = account.encode_to_vec();
        let name = format!("{PROVIDER}{}", Uuid::from_u128(3));
        set(&mut list, &name, Some(&account), 5);
        assert_eq!(had(&list).len(), 2);
        set(&mut list, "sign-in/claude", Some(b"another"), 30);
        assert_eq!(had(&list), std::slice::from_ref(&env));

        // A new note after it was lost makes a new record of a key it had.
        let [noted, new] = [4, 5].map(Uuid::from_u128);
        for (id, key_saved_at_ms) in [(noted, 9), (new, 40)] {
            let about = shared_secret::About {
                key_saved_at_ms,
                ..Default::default()
            };
            let secret = SharedSecret {
                about: about.encode_to_vec(),
                ..SharedSecret::default()
            };
            let name = format!("{SECRET}{id}");
            set(&mut list, &name, Some(&secret.encode_to_vec()), 40);
        }
        assert_eq!(had(&list), [env, What::SecretId(noted.as_bytes().to_vec())]);
    }
}
