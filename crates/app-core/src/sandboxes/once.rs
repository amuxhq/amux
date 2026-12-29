//! What is said about sandboxes by a client that reads the daemon's answer
//! once and shows no page: `amux` run as a command.

use ui_state::{Attention, FleetState};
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
        .map(|at| known.provider_name(&at.sandbox_provider_id))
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
        let name = known.provider_name(&provider.sandbox_provider_id);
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

/// What a person is asked before `provider` is disconnected: what stays there.
pub fn stay_when_disconnected(said: &Said, fleet: Option<&FleetState>, provider: &[u8]) -> String {
    Known { said, fleet }.stay_when_disconnected(provider)
}

/// A sandbox, as a list of all of them has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// `github.com/acme/shop`; empty for one of none.
    pub repository: String,
    /// What its chat is called. Empty while that isn't known.
    pub chat: String,
    pub on: String,
    /// "awake, needs you", "asleep 3 weeks, 1 commit not pushed".
    pub state: String,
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

/// Every sandbox, by its repository: those that are up first, then by when
/// something was last done there. One whose machine is gone is not among them.
pub fn listed(said: &Said, fleet: &FleetState, now: &jiff::Zoned) -> Vec<Listed> {
    let known = Known {
        said,
        fleet: Some(fleet),
    };
    let stopped = known.stopped();
    let there = said.sandboxes.iter();
    let there = there.filter(|one| one.power() != SandboxPower::Gone);
    let mut rows: Vec<_> = there
        .map(|one| {
            let since = known.at_rest_since(&one.sandbox_id);
            let mut state = match stopped.get(&one.sandbox_id) {
                Some(stopped) => match stopped.starts_from_ms {
                    Some(from) => format!("{} {}", stopped.words, from_when(from, now)),
                    None => stopped.words.clone(),
                },
                None if one.power() == SandboxPower::Awake => "awake".to_owned(),
                None if one.power() == SandboxPower::Starting => "starting".to_owned(),
                None => match since.and_then(|since| words::slept(since, now)) {
                    Some(slept) => format!("asleep {slept}"),
                    None => "asleep".to_owned(),
                },
            };
            let mut chats = fleet.agents().filter(|at| at.host_id == one.sandbox_id);
            if chats.any(|at| ui_state::attention(at) == Attention::NeedsYou) {
                state.push_str(", needs you");
            }
            // What one that is up has not pushed yet is its work.
            if let Some(work) = words::unpushed_in_short(&one.unpushed)
                && one.power() != SandboxPower::Awake
            {
                state.push_str(&format!(", {work} not pushed"));
            }
            let row = Listed {
                repository: one.repository.clone(),
                chat: known.chat_name(&one.sandbox_id).unwrap_or_default(),
                on: known.computer(&one.sandbox_provider_id, false),
                state,
            };
            (!is_awake(one), std::cmp::Reverse(since), row)
        })
        .collect();
    rows.sort_by(|(asleep, since, row), (other_asleep, other_since, other)| {
        let name = |row: &Listed| words::repository(&row.repository).to_lowercase();
        (name(row), &row.repository, asleep, since, &row.chat).cmp(&(
            name(other),
            &other.repository,
            other_asleep,
            other_since,
            &other.chat,
        ))
    });
    rows.into_iter().map(|(.., row)| row).collect()
}

/// When a start is to be had: today's by its time alone.
fn from_when(at_ms: i64, now: &jiff::Zoned) -> String {
    let Ok(at) = jiff::Timestamp::from_millisecond(at_ms) else {
        return String::new();
    };
    let at = at.to_zoned(now.time_zone().clone());
    let day = match at.date() == now.date() {
        true => "",
        false => " on %A",
    };
    at.strftime(&format!("%H:%M{day}")).to_string()
}

impl ProviderKind {
    /// The company a person names in a command; a computer goes by its own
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

#[cfg(test)]
mod tests {
    use wire::inventory_event::Of;
    use wire::{Phase, SandboxProviderKind, SandboxStatus, UnpushedBranch, UnpushedWork};

    use super::*;

    const DAY: i64 = 24 * 60 * 60 * 1000;

    #[test]
    fn each_sandbox_is_listed_with_its_chat_and_only_what_is_known() {
        use SandboxPower::{Asleep, Awake, Gone, Starting};
        let now: jiff::Zoned = "2026-12-29T09:00[Europe/Berlin]".parse().unwrap();
        let at = now.timestamp().as_millisecond();
        let mut said = Said {
            providers: vec![wire::SandboxProviderStatus {
                sandbox_provider_id: b"fly".to_vec(),
                kind: SandboxProviderKind::Sprites as i32,
                ..Default::default()
            }],
            ..Said::default()
        };
        let mut fleet = FleetState::new();
        let mut add = |title: &str, power: SandboxPower, phase: Phase, rests: i64| {
            let id = title.as_bytes().to_vec();
            let agent = wire::Agent {
                agent_id: id.clone(),
                host_id: id.clone(),
                created_at_ms: at - 90 * DAY,
                lifecycle: wire::Lifecycle::Live as i32,
                status: Some(Box::new(wire::AgentStatus {
                    phase: phase as i32,
                    phase_since_ms: at - rests,
                    title: Some(title.to_owned()),
                    ..Default::default()
                })),
                ..Default::default()
            };
            fleet.update(ui_state::FleetMsg::Event(Box::new(wire::InventoryEvent {
                of: Some(Of::Agent(agent)),
            })));
            SandboxStatus {
                sandbox_id: id,
                sandbox_provider_id: b"fly".to_vec(),
                repository: "github.com/acme/shop".to_owned(),
                power: power as i32,
                unpushed: vec![UnpushedWork {
                    changed_files: 2,
                    branches: vec![UnpushedBranch {
                        name: String::new(),
                        commits: 1,
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }
        };
        said.sandboxes = vec![
            // As this device was told of it by another, when it was made.
            SandboxStatus {
                unpushed: Vec::new(),
                ..add("never heard from", Asleep, Phase::Idle, 90 * DAY)
            },
            add("three weeks", Asleep, Phase::Idle, 22 * DAY),
            add("gone", Gone, Phase::Idle, DAY),
            SandboxStatus {
                trouble: SandboxTrouble::StartsUsed as i32,
                starts_from_ms: Some(at + 5 * 60 * 60 * 1000),
                unpushed: Vec::new(),
                ..add("waits", Starting, Phase::Idle, 2 * DAY)
            },
            add("asks", Awake, Phase::NeedsYou, 60_000),
            add("works", Awake, Phase::Working, 1_000),
        ];
        let rows = listed(&said, &fleet, &now);
        let rows: Vec<_> = rows.iter().map(|row| (&*row.chat, &*row.state)).collect();
        assert_eq!(
            rows,
            [
                ("works", "awake"),
                ("asks", "awake, needs you"),
                ("waits", "Can start from 14:00"),
                (
                    "three weeks",
                    "asleep 3 weeks, 1 commit, 2 changed files not pushed"
                ),
                ("never heard from", "asleep"),
            ]
        );
    }
}
