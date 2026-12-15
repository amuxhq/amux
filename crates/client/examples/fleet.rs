//! A whole amux client in one file: it makes sure amux is running, opens
//! the installation's first profile and prints its agents, again each time
//! the fleet changes. docs/guide/build/build-a-client.md walks through it.
//!
//! cargo run -p client --example fleet

use std::collections::BTreeMap;
use std::path::PathBuf;

use client::{Installation, Surface};
use futures_util::StreamExt as _;
use wire::inventory_event::Of;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Find amux, and install or start it. An installation named by
    // AMUX_CONFIG is a development or test one: attach to it, never start it.
    let config = std::env::var_os("AMUX_CONFIG").map(PathBuf::from);
    let front_door = installer::front_door(config.as_deref())?;
    if config.is_none() {
        // Installs and starts amux; whether it also starts at login is the
        // person's `start_at_login` setting, asked once it answers.
        let options = installer::Options::default();
        installer::ensure(&options, |step| eprintln!("{step:?}")).await?;
    } else if !installer::answering(&front_door).await {
        return Err(format!("amux is not running at {}", front_door.display()).into());
    }

    // 2. Pick a profile and open its services.
    // Every call names the client making it; this one is a terminal's.
    let installation = Installation::connect(&front_door, Surface::Terminal).await?;
    let profiles = installation.list_profiles().await?;
    let profile = profiles.first().ok_or("the installation has no profiles")?;
    let client = installation.open_profile(profile).await?;

    // 3. Follow the fleet's inventory stream: every current host and agent
    // lands before CaughtUp, then each change as it happens.
    let mut stream = client.inventory().subscribe().await?;
    let mut hosts: BTreeMap<Vec<u8>, String> = BTreeMap::new();
    let mut agents: BTreeMap<(Vec<u8>, Vec<u8>), wire::Agent> = BTreeMap::new();
    let mut caught_up = false;
    while let Some(event) = stream.next().await {
        match event?.of {
            Some(Of::Host(host)) => {
                hosts.insert(host.host_id().to_vec(), host.name().to_owned());
            }
            Some(Of::HostRemoved(gone)) => {
                hosts.remove(&gone.host_id);
            }
            Some(Of::Agent(agent)) => {
                agents.insert((agent.host_id.clone(), agent.agent_id.clone()), agent);
            }
            Some(Of::AgentRemoved(gone)) => {
                agents.remove(&(gone.host_id, gone.agent_id));
            }
            Some(Of::CaughtUp(_)) => caught_up = true,
            Some(Of::Lagged(_)) => break,
            None => continue,
        }
        if caught_up {
            print(&hosts, &agents);
        }
    }
    Ok(())
}

fn print(hosts: &BTreeMap<Vec<u8>, String>, agents: &BTreeMap<(Vec<u8>, Vec<u8>), wire::Agent>) {
    println!("\n{} agent(s)", agents.len());
    for agent in agents.values() {
        let host = hosts
            .get(&agent.host_id)
            .map(String::as_str)
            .unwrap_or("unknown");
        println!("  {} on {} ({:?})", agent.name, host, agent.lifecycle());
    }
}
