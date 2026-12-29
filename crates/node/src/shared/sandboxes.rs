//! What of the list a sandbox is given.

use std::collections::{BTreeMap, BTreeSet};

use prost::Message as _;
use sandbox_guest::files::{INSTRUCTIONS, SKILL, file_name};
use sandbox_guest::scripts::hash;
use shared_values::{Entry, List};
use sign_ins::GITHUB;
use uuid::Uuid;
use wire::{
    ListedSecret, SandboxPurpose, SandboxSize, SetUpProposal, SetUpScript, SharedChat,
    SharedDevice, SharedRepository, SharedSandbox, SharedSandboxFiled, SharedSandboxMachine,
    SharedSandboxSaid, SharedSecret, SharedSetUp, SharedSetUpAnswered, SharedSetUpProposal,
    SharedSetUpReady, SharedSetUpScript, SharedValue, shared_secret,
};

use super::devices::{DEVICE, SECRET, STANDING};
use super::sign_ins::SIGN_IN;
use super::sync::shared_value;
use crate::HostId;

/// Where each sandbox is kept, by its host id: what it is, its machine, how its
/// person filed it and what it said ([`Sandbox`]).
pub const SANDBOX: &str = "sandbox/";
pub const MACHINE: &str = "sandbox-machine/";
pub const FILED: &str = "sandbox-filed/";
pub const SAID: &str = "sandbox-said/";
/// Where the provider each repository was last worked on at is, by its address,
/// and the size a person chose for its new sandboxes.
pub const REPOSITORY: &str = "repository/";
pub const SIZE: &str = "repository-size/";

/// Where it is what a repository's new sandboxes at one provider start from
/// ([`SetUpAt`]).
const SET_UP: &str = "set-up/";
/// Where the script is that a person said yes to, by its repository's address.
pub const SCRIPT: &str = "set-up-script/";
/// Where it is what a person said no to, by its repository's address, `//` and
/// a script's hash, or the path of a file, `//` and what an agent set in it.
pub const NO: &str = "set-up-no/";
/// Where the newest proposal of each sandbox is, which one its person answered
/// last, and when new sandboxes began to start ready because of one, by its host
/// id.
pub const PROPOSAL: &str = "set-up-proposal/";
pub const ANSWERED: &str = "set-up-answered/";
pub const READY: &str = "set-up-ready/";

/// Where a sandbox is told of each of the person's secrets, by its id. The
/// list itself has none of these.
pub const LISTED: &str = "listed-secret/";

/// Where it is kept that a sandbox was deleted, by its host id.
pub const DELETED: &str = "deleted/";

pub fn is_deleted(list: &List, id: HostId) -> bool {
    list.get(&format!("{DELETED}{id}")).is_some()
}

/// Every sandbox that was ever deleted.
pub fn deleted(list: &List) -> impl Iterator<Item = HostId> {
    list.under(DELETED).filter_map(|(id, ..)| id.parse().ok())
}

/// One sandbox, as the names that are about it have it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sandbox {
    pub started: SharedSandbox,
    pub machine: SharedSandboxMachine,
    pub filed: SharedSandboxFiled,
    pub said: SharedSandboxSaid,
}

impl Sandbox {
    /// Its person filed its chat, and it has yet to hear so.
    pub fn filing_is_unheard(&self) -> bool {
        self.filed.filed_at_ms > self.said.heard_filed_at_ms
    }

    /// It last said that it has work which is nowhere else.
    pub fn has_work(&self) -> bool {
        let said = self.said.unpushed.as_ref();
        said.is_some_and(|said| !said.folders.is_empty())
    }

    /// Its chat, filed as its person last did.
    pub fn chat(&self) -> Option<SharedChat> {
        let mut chat = self.said.chat.clone()?;
        if self.filing_is_unheard() {
            chat.filing = self.filed.filing;
        }
        Some(chat)
    }
}

/// Notes in `filed` whether all the sandbox's chats are settled, as of `now`.
pub fn note_settled(filed: &mut SharedSandboxFiled, all: bool, now: i64) {
    filed.settled_at_ms = all.then(|| filed.settled_at_ms.unwrap_or(now));
}

fn read<M: prost::Message + Default>(list: &List, name: &str) -> Option<M> {
    M::decode(list.get(name)?).ok()
}

/// The sandbox `id`, deleted or not.
pub fn sandbox(list: &List, id: HostId) -> Option<Sandbox> {
    Some(with_the_rest(
        list,
        id,
        read(list, &format!("{SANDBOX}{id}"))?,
    ))
}

fn with_the_rest(list: &List, id: HostId, started: SharedSandbox) -> Sandbox {
    Sandbox {
        started,
        machine: read(list, &format!("{MACHINE}{id}")).unwrap_or_default(),
        filed: read(list, &format!("{FILED}{id}")).unwrap_or_default(),
        said: read(list, &format!("{SAID}{id}")).unwrap_or_default(),
    }
}

/// The person's sandboxes, from the moment each is asked for until its chat
/// is deleted.
pub fn sandboxes(list: &List) -> impl Iterator<Item = (HostId, Sandbox)> {
    entries(list).filter(|(id, _)| !is_deleted(list, *id))
}

/// Those that are no chat's: a clean machine, gone in minutes, and one that
/// is there for a sign-in.
pub fn passing(list: &List) -> BTreeSet<HostId> {
    let passing = sandboxes(list).filter(|(_, one)| is_passing(one));
    passing.map(|(id, _)| id).collect()
}

/// The others: each has a chat, or is about to, and what its agent is called.
pub fn with_a_chat(list: &List) -> BTreeMap<HostId, Option<String>> {
    let chats = sandboxes(list).filter(|(_, one)| !is_passing(one));
    chats
        .map(|(id, one)| (id, one.said.chat.map(|chat| chat.name)))
        .collect()
}

fn is_passing(sandbox: &Sandbox) -> bool {
    // One for something this amux doesn't know of has no chat either.
    sandbox.started.purpose() != SandboxPurpose::Chat
}

/// Every sandbox there may be a machine of, deleted or not: a deleted one is
/// in the list until its machine is gone.
pub fn entries(list: &List) -> impl Iterator<Item = (HostId, Sandbox)> {
    list.under(SANDBOX).filter_map(|(id, _, value)| {
        let id = id.parse().ok()?;
        let started = SharedSandbox::decode(value).ok()?;
        Some((id, with_the_rest(list, id, started)))
    })
}

/// Every repository a sandbox was started for or a person chose a size for.
pub fn repositories(list: &List) -> BTreeSet<&str> {
    let names = [REPOSITORY, SIZE].into_iter();
    names
        .flat_map(|of| list.under(of).map(|(address, ..)| address))
        .collect()
}

/// The provider the repository at `address` was last worked on at.
pub fn last_provider(list: &List, address: &str) -> Option<Vec<u8>> {
    let held: SharedRepository = read(list, &format!("{REPOSITORY}{address}"))?;
    Some(held.sandbox_provider_id)
}

/// The size a person chose for new sandboxes of the repository at `address`.
pub fn size_of(list: &List, address: &str) -> Option<SandboxSize> {
    read(list, &format!("{SIZE}{address}"))
}

/// The provider a sandbox runs on where the person named none: the one the
/// repository's last ran on, else the one last used at all, else the only one
/// there is. A repository that was never used has no `address` to go by.
pub fn usual_provider(list: &List, address: Option<&str>) -> Option<Vec<u8>> {
    let known: Vec<Vec<u8>> = super::providers::connected(list)
        .map(|(id, _)| id.as_bytes().to_vec())
        .collect();
    let started = |sandbox: &Sandbox| {
        let chat = sandbox.said.chat.as_ref();
        chat.map(|chat| chat.created_at_ms)
    };
    let last = address.and_then(|address| last_provider(list, address));
    let newest = sandboxes(list).max_by_key(|(_, sandbox)| started(sandbox));
    let newest = newest.map(|(_, sandbox)| sandbox.started.sandbox_provider_id);
    (last.into_iter().chain(newest))
        .find(|id| known.contains(id))
        .or_else(|| known.first().filter(|_| known.len() == 1).cloned())
}

/// One repository, by its address, at one provider.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SetUpAt {
    pub address: String,
    pub sandbox_provider_id: Vec<u8>,
}

impl SetUpAt {
    pub fn of(sandbox: &SharedSandbox) -> Self {
        Self {
            address: sandbox.repository.clone(),
            sandbox_provider_id: sandbox.sandbox_provider_id.clone(),
        }
    }

    /// The name of its entry.
    pub fn name(&self) -> String {
        let provider = Uuid::from_slice(&self.sandbox_provider_id).unwrap_or_default();
        format!("{SET_UP}{}//{provider}", self.address)
    }

    fn read(name: &str) -> Option<Self> {
        let (address, provider) = name.rsplit_once("//")?;
        Some(Self {
            address: address.to_owned(),
            sandbox_provider_id: Uuid::parse_str(provider).ok()?.into_bytes().to_vec(),
        })
    }
}

/// How each repository is at each provider it was ever set up at, or is being.
pub fn set_ups(list: &List) -> impl Iterator<Item = (SetUpAt, SharedSetUp)> {
    list.under(SET_UP)
        .filter_map(|(at, _, value)| Some((SetUpAt::read(at)?, SharedSetUp::decode(value).ok()?)))
}

/// The same of the repository at `address`.
pub fn set_ups_of(list: &List, address: &str) -> impl Iterator<Item = (SetUpAt, SharedSetUp)> {
    set_ups(list).filter(move |(at, _)| at.address == address)
}

pub fn set_up(list: &List, at: &SetUpAt) -> Option<SharedSetUp> {
    SharedSetUp::decode(list.get(&at.name())?).ok()
}

/// When something that is on every machine of the repository at `address` was
/// last taken away from sandboxes: a shared file, or GitHub's sign-in.
pub fn taken_away_at(list: &List, address: &str) -> Option<i64> {
    let (files, github) = (file_name(address, ""), format!("{SIGN_IN}{GITHUB}"));
    list.entries()
        .filter(|(name, entry)| {
            entry.value.is_none() && (name.starts_with(&files) || **name == *github)
        })
        .map(|(_, entry)| entry.stamp.at_ms)
        .max()
}

pub fn script(list: &List, address: &str) -> Option<SharedSetUpScript> {
    SharedSetUpScript::decode(list.get(&format!("{SCRIPT}{address}"))?).ok()
}

/// The name a no to the script with `hash` is kept under.
pub fn no_name(address: &str, hash: &str) -> String {
    format!("{NO}{address}//{hash}")
}

/// The name a no to having `setting` in the file at `path` is kept under.
pub fn no_to_name(address: &str, path: &str, setting: &str) -> String {
    no_name(address, &format!("{path}//{setting}"))
}

/// Whether a person said no to exactly `script`.
pub fn said_no(list: &List, address: &str, script: &SetUpScript) -> bool {
    list.get(&no_name(address, &hash(script))).is_some()
}

/// Whether a person said no to any script of the repository at `address`.
pub fn has_no(list: &List, address: &str) -> bool {
    let nos = no_name(address, "");
    list.under(&nos).any(|(of, ..)| !of.contains("//"))
}

/// The most a proposal may be, its scripts and what its agent says of them
/// together. All of the person's devices keep it, and a person has to read it.
const MOST_PROPOSED: usize = 16 * 1024;

pub fn is_too_long(proposal: &SetUpProposal) -> bool {
    proposal.encoded_len() > MOST_PROPOSED
}

pub fn proposal(list: &List, id: HostId) -> Option<SharedSetUpProposal> {
    SharedSetUpProposal::decode(list.get(&format!("{PROPOSAL}{id}"))?).ok()
}

/// Whether the sandbox `id` proposed its setup before the one in use was
/// saved. Its agent did not know of that one, and using its own would undo
/// what a person has since said yes to. Lines for a file are added to it as
/// it is by then.
pub fn is_older(list: &List, id: HostId) -> bool {
    let proposed = list.entry(&format!("{PROPOSAL}{id}"));
    let held = proposal(list, id);
    let held = held.filter(|held| {
        let proposal = held.proposal.as_ref();
        proposal.is_none_or(|proposal| proposal.script.is_some())
    });
    let saved = held.and_then(|held| script(list, &held.repository));
    proposed
        .zip(saved)
        .is_some_and(|(proposed, saved)| proposed.stamp.at_ms < saved.saved_at_ms)
}

/// The newest proposal of each sandbox that made one and is still there.
pub fn proposals(list: &List) -> impl Iterator<Item = (HostId, SharedSetUpProposal)> {
    list.under(PROPOSAL)
        .filter_map(|(id, _, value)| {
            Some((id.parse().ok()?, SharedSetUpProposal::decode(value).ok()?))
        })
        .filter(|(id, _)| !is_deleted(list, *id))
}

/// The number of the newest proposal of the sandbox `id` a person answered.
pub fn answered(list: &List, id: HostId) -> u32 {
    let held: Option<SharedSetUpAnswered> = read(list, &format!("{ANSWERED}{id}"));
    held.unwrap_or_default().number
}

/// Since when new sandboxes start ready because of what the sandbox `id`
/// proposed.
pub fn ready_since(list: &List, id: HostId) -> Option<i64> {
    let held: SharedSetUpReady = read(list, &format!("{READY}{id}"))?;
    Some(held.at_ms)
}

/// What agents may know of the secret written as `value`. None for one that a
/// newer amux wrote.
pub fn listed(value: &[u8]) -> Option<ListedSecret> {
    let secret = SharedSecret::decode(value).ok()?;
    let about = shared_secret::About::decode(&*secret.about).ok()?;
    (!about.name.is_empty()).then_some(ListedSecret {
        name: about.name,
        description: secret.description,
        websites: about.websites,
    })
}

/// What of the list a sandbox for the repository at `repository` may have:
/// which devices control it, the sign-ins it works with, that repository's
/// `.env` files and how it is set up, what the person tells every agent and
/// their skills, and what its agent may ask to use a secret by. Each comes with its stamp, and deleted ones as
/// deleted, so one a sandbox already has is taken away.
///
/// Never a secret itself, locked or not, nor which vaults there are, and never what opens an account at a
/// provider: an agent reads all its sandbox
/// holds, and could make machines on its person's bill. A machine a copy is
/// made of (`for_copy`) runs no agent, so it gets GitHub's sign-in and no other, and is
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
                || !for_copy
                    && (name == script
                        || name.starts_with(&no)
                        || name == INSTRUCTIONS
                        || name.starts_with(SKILL))
        }
    };
    let as_it_is =
        (list.entries())
            .filter(|(name, _)| given(name))
            .map(|(name, entry): (&str, &Entry)| {
                let mut entry = entry.clone();
                if name.starts_with(DEVICE)
                    && let Some(value) = &mut entry.value
                    && let Ok(mut device) = SharedDevice::decode(&**value)
                {
                    device.guards = None;
                    *value = device.encode_to_vec();
                }
                shared_value(name.to_owned(), entry)
            });
    let secrets = list.entries().filter_map(|(name, entry)| {
        let id = name.strip_prefix(SECRET).filter(|_| !for_copy)?;
        let value = entry.value.as_deref().and_then(listed);
        let told = Entry {
            stamp: entry.stamp,
            value: value.map(|value| value.encode_to_vec()),
        };
        Some(shared_value(format!("{LISTED}{id}"), told))
    });
    as_it_is.chain(secrets).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sandbox_runs_where_its_repositorys_last_did_and_then_where_any_did() {
        const SHOP: &str = "github.com/acme/shop";
        let [mac, boat] = [HostId::from_u128(1), HostId::from_u128(2)];
        let mut list = List::default();
        let mut set = |name: String, value: Vec<u8>| {
            let entry = list.change(&name, Some(value), 1, [1; 16]).unwrap();
            list.take(name, entry.unwrap());
            [Some(SHOP), None].map(|address| usual_provider(&list, address))
        };
        let connect = |id: HostId, key: &str| {
            let held = wire::SharedSandboxProvider {
                key: key.to_owned(),
                ..Default::default()
            };
            (format!("sandbox-provider/{id}"), held.encode_to_vec())
        };
        let is = |id: HostId| Some(id.as_bytes().to_vec());
        let mut say = |(name, value)| set(name, value);

        assert_eq!(say(connect(mac, "K")), [is(mac), is(mac)]);
        assert_eq!(say(connect(boat, "K")), [None, None], "it is theirs to say");
        let sandbox = SharedSandbox {
            sandbox_provider_id: boat.as_bytes().to_vec(),
            ..Default::default()
        };
        let sandbox = (format!("{SANDBOX}{}", HostId::from_u128(9)), sandbox);
        let newest = say((sandbox.0, sandbox.1.encode_to_vec()));
        assert_eq!(newest, [is(boat), is(boat)]);
        let last = SharedRepository {
            sandbox_provider_id: mac.as_bytes().to_vec(),
        };
        let last = say((format!("{REPOSITORY}{SHOP}"), last.encode_to_vec()));
        assert_eq!(last, [is(mac), is(boat)]);
        assert_eq!(
            say(connect(mac, "")),
            [is(boat), is(boat)],
            "it is disconnected"
        );
    }

    #[test]
    fn a_sandbox_gets_its_own_repositorys_files_and_no_provider_key_or_secret() {
        let about = shared_secret::About {
            name: "Hetzner".to_owned(),
            websites: vec!["api.hetzner.cloud".to_owned()],
            key_saved_at_ms: 1,
        };
        let secret = SharedSecret {
            vault: b"VAULT".to_vec(),
            about: about.encode_to_vec(),
            locked: b"LOCKED".to_vec(),
            description: "Read-only".to_owned(),
        };
        let secret = String::from_utf8(secret.encode_to_vec()).unwrap();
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
            ("set-up/github.com/acme/shop//5e1f", Some("copies")),
            ("set-up-script/github.com/acme/shop", Some("script")),
            ("set-up-script/github.com/acme/shop-two", Some("script")),
            ("set-up-no/github.com/acme/shop//5e1f", Some("no")),
            ("set-up-no/github.com/acme/shop-two//5e1f", Some("no")),
            ("set-up-no/github.com/acme/shop/web//5e1f", Some("no")),
            ("sandbox/s", Some("relay token")),
            ("secret/5e", Some(&*secret)),
            ("secret/6f", None),
            ("instructions", Some("be brief")),
            ("skill/ship//SKILL.md", Some("---")),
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
                ("instructions", true),
                ("set-up-no/github.com/acme/shop//5e1f", true),
                ("set-up-script/github.com/acme/shop", true),
                ("sign-in/claude", true),
                ("sign-in/codex", false),
                ("sign-in/github", true),
                ("skill/ship//SKILL.md", true),
                ("standing/b", true),
                ("listed-secret/5e", true),
                ("listed-secret/6f", false),
            ])
        );
        let all = sandbox_values(&list, "github.com/acme/shop", false);
        let told = all.iter().find(|value| value.name == "listed-secret/5e");
        let told = ListedSecret::decode(told.unwrap().value.as_deref().unwrap()).unwrap();
        assert_eq!(
            told,
            ListedSecret {
                name: about.name,
                description: "Read-only".to_owned(),
                websites: about.websites,
            }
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
