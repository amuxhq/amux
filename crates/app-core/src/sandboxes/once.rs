//! What is said about sandboxes by a client that reads the daemon's answer
//! once and shows no page: `amux` run as a command.

use ui_state::FleetState;
use wire::{SandboxPower, SandboxTrouble};

use super::{Known, ProviderKind, Said, words};

/// `github.com/acme/shop` as a person says it.
pub fn repository_name(address: &str) -> &str {
    words::repository(address)
}

/// Asked before the code of pull request `number` runs in a sandbox, where
/// it was written by someone who cannot push to its repository, or where
/// that is not known.
pub fn from_outside(number: u32, known: bool) -> String {
    match known {
        true => words::from_outside(number),
        false => words::from_nobody_known(number),
    }
}

/// Why a provider would not take a key, in its words.
pub fn key_refused(said: &str) -> String {
    words::key_refused(said)
}

/// What each provider is called, in the order the daemon gives them.
pub fn provider_names(said: &Said, fleet: Option<&FleetState>) -> Vec<String> {
    let known = Known { said, fleet };
    let providers = said.providers.iter();
    providers
        .map(|at| known.provider_name(&at.provider_id))
        .collect()
}

/// Why `program` cannot be started in a sandbox on `provider_id`, or on any
/// where it is not known which, until the person does something. What passes
/// by itself is no reason: the chat says it waits.
pub fn held_up(
    said: &Said,
    fleet: Option<&FleetState>,
    provider_id: Option<&[u8]>,
    program: &str,
) -> Option<String> {
    let known = Known { said, fleet };
    if let Some(provider) = provider_id.and_then(|id| known.provider(id)) {
        let name = known.provider_name(&provider.provider_id);
        match provider.trouble() {
            SandboxTrouble::SignIn => return Some(words::key_ended(&name)),
            SandboxTrouble::Plan => return Some(words::plan_refuses(&name)),
            SandboxTrouble::NeedsPro => return Some(words::needs_pro(&name)),
            _ => {}
        }
    }
    match said.sign_ins.iter().find(|at| at.program == program) {
        Some(at) if at.works => None,
        Some(_) => Some(words::signed_out(program)),
        None => Some(words::not_signed_in(program)),
    }
}

/// A repository's sandboxes on one provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted {
    pub repository: String,
    pub awake: usize,
    pub asleep: usize,
    pub on: String,
}

/// How many sandboxes each repository has, and where. One whose machine is
/// gone is not counted, and one that is starting is awake.
pub fn counted(said: &Said, fleet: Option<&FleetState>) -> Vec<Counted> {
    let known = Known { said, fleet };
    let mut rows: Vec<((&str, &[u8]), Counted)> = Vec::new();
    for sandbox in &said.sandboxes {
        let (awake, asleep) = match sandbox.power() {
            SandboxPower::Starting | SandboxPower::Awake => (1, 0),
            SandboxPower::Asleep => (0, 1),
            SandboxPower::Gone | SandboxPower::Unspecified => continue,
        };
        let of = (sandbox.repository.as_str(), &sandbox.provider_id[..]);
        match rows.iter_mut().find(|(at, _)| *at == of) {
            Some((_, row)) => {
                row.awake += awake;
                row.asleep += asleep;
            }
            None => rows.push((
                of,
                Counted {
                    repository: sandbox.repository.clone(),
                    awake,
                    asleep,
                    on: known.provider_name(&sandbox.provider_id),
                },
            )),
        }
    }
    let mut rows: Vec<Counted> = rows.into_iter().map(|(_, row)| row).collect();
    let name = |row: &Counted| words::repository(&row.repository).to_lowercase();
    rows.sort_by_key(|row| (name(row), row.repository.clone(), row.on.clone()));
    rows
}

impl ProviderKind {
    /// The company a person names in a command; a server goes by its own
    /// name.
    pub fn typed(word: &str) -> Option<Self> {
        match word.to_ascii_lowercase().as_str() {
            "boat" => Some(Self::Boat),
            "sprites" => Some(Self::Sprites),
            "e2b" => Some(Self::E2b),
            _ => None,
        }
    }
}
