//! What is said about sandboxes by a client that reads the daemon's answer
//! once and shows no page: `amux` run as a command.

use ui_state::FleetState;
use wire::{SandboxPower, SandboxTrouble};

use super::{Known, ProviderKind, Said, words};

/// `github.com/acme/shop` as a person says it.
pub fn repository_name(address: &str) -> &str {
    words::repository(address)
}

/// Asked before the code of pull request `number` runs, where it was
/// written by someone who cannot push to its repository, or where that is
/// not known.
pub fn from_outside(number: u32, known: bool, sandbox: bool) -> String {
    words::from_outside(number, known, sandbox)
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
        .map(|at| known.computer(&at.sandbox_provider_id, false))
        .collect()
}

/// Why `program` cannot be started in a sandbox on `sandbox_provider_id`, or on any
/// where it is not known which, until the person does something. What passes
/// by itself is no reason: the chat says it waits.
pub fn held_up(
    said: &Said,
    fleet: Option<&FleetState>,
    sandbox_provider_id: Option<&[u8]>,
    program: &str,
) -> Option<String> {
    let known = Known { said, fleet };
    if let Some(provider) = sandbox_provider_id.and_then(|id| known.provider(id)) {
        let name = known.computer(&provider.sandbox_provider_id, true);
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
        None if words::works_signed_out(program) => None,
        None => Some(words::not_signed_in(program)),
    }
}

/// What goes with the sandboxes on this computer, `on_mac` or not, as amux is
/// uninstalled: how many they are, and which hold work nobody else has.
/// Nothing where there are none. Their chats are among `agents`.
pub fn go_with_amux(
    on_mac: bool,
    going: &[(wire::SandboxStatus, wire::PreviewDeleteSandboxResponse)],
    agents: &[wire::Agent],
) -> Vec<String> {
    let of = |which: fn(&wire::PreviewDeleteSandboxResponse) -> bool| -> Vec<&str> {
        let those = going.iter().filter(|(_, found)| which(found));
        those
            .map(|(sandbox, _)| chat_name(sandbox, agents))
            .collect()
    };
    words::go_with_amux(
        on_mac,
        going.len(),
        &of(|found| !found.unpushed.is_empty()),
        &of(|found| found.unreachable.is_some()),
    )
}

/// What the chat in `sandbox` is called, which is what a person knows it by.
fn chat_name<'a>(sandbox: &'a wire::SandboxStatus, agents: &'a [wire::Agent]) -> &'a str {
    let mut its = (agents.iter()).filter(|agent| agent.host_id == sandbox.sandbox_id);
    let chat = its.find(|agent| agent.parent.is_none());
    chat.map_or_else(
        || words::repository(&sandbox.repository),
        ui_state::shown_name,
    )
}

/// How a sandbox stands, as a list of them says it: "awake, needs you",
/// "asleep 3 weeks, 1 commit not pushed".
pub fn stands(said: &Said, fleet: Option<&FleetState>, sandbox: &wire::SandboxStatus) -> String {
    Known { said, fleet }.stands_in_words(sandbox, &jiff::Zoned::now())
}

/// A repository's sandboxes on one provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted {
    pub repository: String,
    pub awake: usize,
    pub asleep: usize,
    pub on: String,
}

/// Whether it is up or on its way up. One that waits for its provider to take
/// it is neither: it may have no machine yet, and wait for hours.
pub(super) fn is_awake(sandbox: &wire::SandboxStatus) -> bool {
    match sandbox.power() {
        SandboxPower::Awake => true,
        SandboxPower::Starting => sandbox.starting_since_ms.is_some(),
        _ => false,
    }
}

/// How many sandboxes each repository has, and where. One whose machine is
/// gone is not counted.
pub fn counted(said: &Said, fleet: Option<&FleetState>) -> Vec<Counted> {
    let known = Known { said, fleet };
    let mut rows: Vec<((&str, &[u8]), Counted)> = Vec::new();
    for sandbox in &said.sandboxes {
        let power = sandbox.power();
        if matches!(power, SandboxPower::Gone | SandboxPower::Unspecified) {
            continue;
        }
        let awake = usize::from(is_awake(sandbox));
        let asleep = usize::from(power == SandboxPower::Asleep);
        let of = (
            sandbox.repository.as_str(),
            &sandbox.sandbox_provider_id[..],
        );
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
                    on: known.computer(&sandbox.sandbox_provider_id, false),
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
    /// The company a person names in a command; a computer goes by its own
    /// name.
    pub fn typed(word: &str) -> Option<Self> {
        Self::of(wire::clouds::typed(word)?.kind)
    }
}
