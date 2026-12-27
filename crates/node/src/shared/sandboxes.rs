//! What of the list a sandbox is given.

use prost::Message as _;
use sandbox_guest::files::file_name;
use sandbox_guest::scripts::hash;
use shared_values::{Entry, List};
use sign_ins::GITHUB;
use wire::{
    SetUpScript, SharedRepository, SharedSandbox, SharedSetUp, SharedSetUpAnswered,
    SharedSetUpProposal, SharedSetUpScript, SharedValue,
};

use super::devices::{DEVICE, STANDING};
use super::sign_ins::SIGN_IN;
use super::sync::shared_value;
use crate::HostId;

/// Where each sandbox is kept, by its host id.
pub const SANDBOX: &str = "sandbox/";
/// Where what is known of each repository is, by its address.
pub const REPOSITORY: &str = "repository/";

/// Where it is what each repository's new sandboxes start from, by its
/// address.
pub const SET_UP: &str = "set-up/";
/// Where the script is that a person said yes to, by its repository's address.
pub const SCRIPT: &str = "set-up-script/";
/// Where it is which scripts a person said no to, by their repository's
/// address, `//` and their hash.
pub const NO: &str = "set-up-no/";
/// Where the newest proposal of each sandbox is, and what came of its
/// proposals, by its host id.
pub const PROPOSAL: &str = "set-up-proposal/";
pub const ANSWERED: &str = "set-up-answered/";

/// Where it is kept that a sandbox was deleted, by its host id. It is only
/// ever set: a device that has not heard writes on in the sandbox's own entry,
/// and what is newest there would bring the sandbox back.
pub const DELETED: &str = "deleted/";

pub fn is_deleted(list: &List, id: HostId) -> bool {
    list.get(&format!("{DELETED}{id}")).is_some()
}

/// Every sandbox that was ever deleted.
pub fn deleted(list: &List) -> impl Iterator<Item = HostId> {
    list.under(DELETED).filter_map(|(id, ..)| id.parse().ok())
}

/// The person's sandboxes, from the moment each is asked for until its chat
/// is deleted.
pub fn sandboxes(list: &List) -> impl Iterator<Item = (HostId, SharedSandbox)> {
    entries(list).filter(|(id, _)| !is_deleted(list, *id))
}

/// Every sandbox there may be a machine of, deleted or not: a deleted one is
/// in the list until its machine is gone.
pub fn entries(list: &List) -> impl Iterator<Item = (HostId, SharedSandbox)> {
    list.under(SANDBOX)
        .filter_map(|(id, _, value)| Some((id.parse().ok()?, SharedSandbox::decode(value).ok()?)))
}

/// Every repository a sandbox was started for or a person decided something
/// about.
pub fn repositories(list: &List) -> impl Iterator<Item = (&str, SharedRepository)> {
    list.under(REPOSITORY)
        .filter_map(|(address, _, value)| Some((address, SharedRepository::decode(value).ok()?)))
}

pub fn repository(list: &List, address: &str) -> Option<SharedRepository> {
    SharedRepository::decode(list.get(&format!("{REPOSITORY}{address}"))?).ok()
}

/// How each repository that was ever set up, or is being, is.
pub fn set_ups(list: &List) -> impl Iterator<Item = (&str, SharedSetUp)> {
    list.under(SET_UP)
        .filter_map(|(address, _, value)| Some((address, SharedSetUp::decode(value).ok()?)))
}

pub fn set_up(list: &List, address: &str) -> Option<SharedSetUp> {
    SharedSetUp::decode(list.get(&format!("{SET_UP}{address}"))?).ok()
}

pub fn script(list: &List, address: &str) -> Option<SharedSetUpScript> {
    SharedSetUpScript::decode(list.get(&format!("{SCRIPT}{address}"))?).ok()
}

/// The name a no to the script with `hash` is kept under.
pub fn no_name(address: &str, hash: &str) -> String {
    format!("{NO}{address}//{hash}")
}

/// Whether a person said no to exactly `script`.
pub fn said_no(list: &List, address: &str, script: &SetUpScript) -> bool {
    list.get(&no_name(address, &hash(script))).is_some()
}

/// Whether a person said no to any script of the repository at `address`.
pub fn has_no(list: &List, address: &str) -> bool {
    list.under(&no_name(address, "")).next().is_some()
}

pub fn proposal(list: &List, id: HostId) -> Option<SharedSetUpProposal> {
    SharedSetUpProposal::decode(list.get(&format!("{PROPOSAL}{id}"))?).ok()
}

/// The newest proposal of each sandbox that made one and is still there.
pub fn proposals(list: &List) -> impl Iterator<Item = (HostId, SharedSetUpProposal)> {
    list.under(PROPOSAL)
        .filter_map(|(id, _, value)| {
            Some((id.parse().ok()?, SharedSetUpProposal::decode(value).ok()?))
        })
        .filter(|(id, _)| !is_deleted(list, *id))
}

pub fn answered(list: &List, id: HostId) -> SharedSetUpAnswered {
    let held = list.get(&format!("{ANSWERED}{id}"));
    held.and_then(|held| SharedSetUpAnswered::decode(held).ok())
        .unwrap_or_default()
}

/// What of the list a sandbox for the repository at `repository` may have:
/// which devices control it, the sign-ins it works with, and that
/// repository's `.env` files and how it is set up. Each comes with its stamp, and deleted ones as
/// deleted, so one a sandbox already has is taken away.
///
/// Never what opens an account at a provider: an agent reads all its sandbox
/// holds, and could make machines on its person's bill. A clean machine
/// (`for_copy`) runs no agent, so it gets GitHub's sign-in and no other, and is
/// told what to run.
pub fn sandbox_values(list: &List, repository: &str, for_copy: bool) -> Vec<SharedValue> {
    let files = file_name(repository, "");
    let (script, no) = (format!("{SCRIPT}{repository}"), no_name(repository, ""));
    let given = |name: &str| match name.strip_prefix(SIGN_IN) {
        Some(program) => !for_copy || program == GITHUB,
        None => {
            [DEVICE, STANDING, &files]
                .iter()
                .any(|of| name.starts_with(of))
                || !for_copy && (name == script || name.starts_with(&no))
        }
    };
    list.entries()
        .filter(|(name, _)| given(name))
        .map(|(name, entry): (&str, &Entry)| shared_value(name.to_owned(), entry.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sandbox_gets_its_own_repositorys_files_and_no_provider_key_or_secret() {
        let mut list = List::default();
        for (name, value) in [
            ("device/a", Some("mac")),
            ("standing/b", Some("removed")),
            ("sandbox-provider/x", Some("KEY")),
            ("sign-in/claude", Some("token")),
            ("sign-in/codex", None),
            ("sign-in/github", Some("token")),
            ("file/github.com/acme/shop//.env", Some("A=1")),
            ("file/github.com/acme/shop-two//.env", Some("B=1")),
            // A repository may be inside another's address.
            ("file/github.com/acme/shop/web//.env", Some("C=1")),
            ("repository/github.com/acme/shop", Some("size")),
            ("set-up/github.com/acme/shop", Some("copies")),
            ("set-up-script/github.com/acme/shop", Some("script")),
            ("set-up-script/github.com/acme/shop-two", Some("script")),
            ("set-up-no/github.com/acme/shop//5e1f", Some("no")),
            ("set-up-no/github.com/acme/shop-two//5e1f", Some("no")),
            ("set-up-no/github.com/acme/shop/web//5e1f", Some("no")),
            ("sandbox/s", Some("relay token")),
            ("secret/5e", Some("locked")),
        ] {
            let value = value.map(|value| value.as_bytes().to_vec());
            // Deleted before it was ever set is no change, so set it first.
            for value in [Some(b"first".to_vec()), value] {
                let entry = list.change(name, value, 1, [1; 16]).unwrap();
                list.take(name.to_owned(), entry.unwrap());
            }
        }
        let given = |for_copy| {
            sandbox_values(&list, "github.com/acme/shop", for_copy)
                .into_iter()
                .map(|value| (value.name, value.value.is_some()))
                .collect::<Vec<_>>()
        };
        let pairs = |all: &[(&str, bool)]| {
            all.iter()
                .map(|(name, held)| ((*name).to_owned(), *held))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            given(false),
            pairs(&[
                ("device/a", true),
                ("file/github.com/acme/shop//.env", true),
                ("set-up-no/github.com/acme/shop//5e1f", true),
                ("set-up-script/github.com/acme/shop", true),
                ("sign-in/claude", true),
                ("sign-in/codex", false),
                ("sign-in/github", true),
                ("standing/b", true),
            ])
        );
        assert_eq!(
            given(true),
            pairs(&[
                ("device/a", true),
                ("file/github.com/acme/shop//.env", true),
                ("sign-in/github", true),
                ("standing/b", true),
            ])
        );
    }
}
