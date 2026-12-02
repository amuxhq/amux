//! What an agent can do, as the session reads it: its snapshot's word, else
//! its host's for its provider, else nothing beyond what every agent can.

use ui_state::{Msg, SessionState};
use wire::{AgentCapabilities, Kind, Phase};

use super::harness::*;

fn host_offering(provider: &str, capabilities: AgentCapabilities) -> wire::HostEntry {
    let mut host = wire::HostEntry::trusted_host(
        b"host-a".to_vec(),
        "desk",
        wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
    );
    host.providers = vec![wire::ProviderOnHost {
        provider: provider.into(),
        capabilities: Some(capabilities),
        ..Default::default()
    }];
    host
}

fn host_saying(capabilities: AgentCapabilities) -> wire::HostEntry {
    host_offering("mine", capabilities)
}

/// The host says what a new agent of its provider can do: a Claude agent
/// with no snapshot yet reads it.
#[test]
fn the_hosts_word_stands_until_the_agent_says() {
    let mut headless = agent(Kind::ClaudeSdk);
    headless.provider = "claude".into();
    let mut state = SessionState::new(headless, CAP);
    assert_eq!(state.capabilities(), AgentCapabilities::default());
    state.update(Msg::Host(host_offering(
        "claude",
        AgentCapabilities::claude_sdk(),
    )));
    assert_eq!(state.capabilities(), AgentCapabilities::claude_sdk());
}

#[test]
fn the_snapshot_says_first_then_the_host() {
    // An ACP agent before any snapshot: its host's word for its provider.
    let mut acp = agent(Kind::Acp);
    acp.provider = "mine".into();
    let mut state = SessionState::new(acp, CAP);
    assert_eq!(state.capabilities(), AgentCapabilities::default());
    let listed = AgentCapabilities::acp(true, false, false);
    state.update(Msg::Host(host_saying(listed)));
    assert_eq!(state.capabilities(), listed);

    // Its own snapshot outranks the host's.
    let own = AgentCapabilities::acp(true, true, true);
    let mut said = snapshot(Kind::Acp, 1, Phase::Idle, &[], &[]);
    said.capabilities = Some(Box::new(own));
    apply_checked(&mut state, ev_snapshot(said));
    assert_eq!(state.capabilities(), own);

    // Neither has said: the kind alone says nothing.
    let mut codex = SessionState::new(agent(Kind::Codex), CAP);
    let mut silent = snapshot(Kind::Codex, 1, Phase::Idle, &[], &[]);
    silent.capabilities = None;
    apply_checked(&mut codex, ev_snapshot(silent));
    assert_eq!(codex.capabilities(), AgentCapabilities::default());
}
