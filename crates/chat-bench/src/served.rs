//! A served net in a process of its own (`testnet serve`), so the client
//! measured here shares its process with nothing but itself, and the door
//! the benchmarks drive it through.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context as _, Result, anyhow};
use net_harness::door::{Control, Readiness, ReadyHost};
use net_harness::served::{ServeOptions, ServedProcess};
use net_harness::{AgentDecl, FakeKind, Topology};
use serde_json::Value;
use test_chats::Chat;

/// The benchmark chats an agent's script holds, in order, and what it
/// plays them from.
pub struct Agent {
    pub name: String,
    pub host: String,
    pub parts: Vec<Chat>,
}

impl Agent {
    pub fn new(name: &str, host: &str, parts: Vec<Chat>) -> Agent {
        Agent {
            name: name.to_owned(),
            host: host.to_owned(),
            parts,
        }
    }
}

pub struct Served {
    process: ServedProcess,
    pub ready: Readiness,
    /// Where the chats and scripts were written.
    dir: tempfile::TempDir,
}

impl Served {
    /// Serves `hosts` (linked as `links` says) with `agents`, each on the
    /// fake Claude playing its parts.
    pub fn start(hosts: &[&str], links: &[(&str, &str)], agents: &[Agent]) -> Result<Served> {
        let dir = tempfile::Builder::new().prefix("chat-bench").tempdir()?;
        let mut topology = Topology::new();
        for host in hosts {
            topology = topology.host(host);
        }
        for (a, b) in links {
            topology = topology.link(a, b);
        }
        for agent in agents {
            let script = dir.path().join(format!("{}.script.json", agent.name));
            std::fs::write(
                &script,
                serde_json::to_vec(&test_chats::script(&agent.name, &agent.parts))?,
            )?;
            let mut decl = AgentDecl::new(&agent.name, &agent.host).kind(FakeKind::Claude);
            decl.script_file = Some(script);
            topology = topology.agent(decl);
        }
        let file = dir.path().join("topology.json");
        std::fs::write(&file, serde_json::to_vec_pretty(&topology)?)?;
        let process = ServedProcess::spawn(ServeOptions::new(testnet(), file, binaries()))
            .map_err(|error| anyhow!("{error}"))?;
        let ready = process.ready.clone();
        Ok(Served {
            process,
            ready,
            dir,
        })
    }

    /// Sends one verb and returns what it answered.
    pub fn call(&mut self, control: Control) -> Result<Value> {
        self.process
            .call(control)
            .map_err(|error| anyhow!("{error}"))
    }

    /// Plays `chat` into `agent`, its first turn numbered `first` in the
    /// agent's script; answers how long it took.
    pub fn play(&mut self, agent: &str, chat: &Chat, first: usize) -> Result<f64> {
        let file = self.dir.path().join(format!("{agent}-{first}.chat.json"));
        std::fs::write(&file, serde_json::to_vec(chat)?)?;
        let began = Instant::now();
        self.call(Control::PlayChat {
            agent: agent.to_owned(),
            chat: file,
            first,
        })?;
        Ok(began.elapsed().as_secs_f64())
    }

    pub fn host(&self, name: &str) -> Result<&ReadyHost> {
        self.ready
            .hosts
            .iter()
            .find(|host| host.name == name)
            .with_context(|| format!("no host {name}"))
    }

    pub fn agent_id(&self, name: &str) -> Result<Vec<u8>> {
        Ok(self
            .ready
            .agents
            .iter()
            .find(|agent| agent.name == name)
            .with_context(|| format!("no agent {name}"))?
            .id
            .as_bytes()
            .to_vec())
    }

    /// The bytes the link between `a` and `b` has carried since it came up.
    pub fn link_carried(&mut self, a: &str, b: &str) -> Result<u64> {
        let value = self.call(Control::LinkCarried {
            a: a.to_owned(),
            b: b.to_owned(),
        })?;
        value["bytes"].as_u64().context("a byte count")
    }

    /// The socket `host`'s profile serves its clients on, as the terminal
    /// client finds it through the front door.
    pub async fn profile_socket(&self, host: &str) -> Result<PathBuf> {
        let door = &self.host(host)?.front_door;
        let channel = client::local_channel(door).await?;
        let profile = wire::installation_service_client::InstallationServiceClient::new(channel)
            .list_profiles(wire::ListProfilesRequest {})
            .await?
            .into_inner()
            .profiles
            .into_iter()
            .next()
            .context("the host has no profile")?;
        Ok(PathBuf::from(profile.socket_path))
    }

    pub fn shutdown(mut self) -> Result<()> {
        self.process.shutdown();
        Ok(())
    }
}

/// Where the built binaries are: what `TESTNET_BINARIES` names, else this
/// binary's own folder, where the recipe built them beside it.
pub fn binaries() -> PathBuf {
    std::env::var_os("TESTNET_BINARIES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_owned))
                .unwrap_or_default()
        })
}

/// The `testnet` binary: what `CHAT_BENCH_TESTNET` names (the recipe's
/// Buck2 build, which keeps it apart from the binaries the net starts),
/// else the one beside those binaries.
fn testnet() -> PathBuf {
    std::env::var_os("CHAT_BENCH_TESTNET")
        .map(PathBuf::from)
        .unwrap_or_else(|| binaries().join(format!("testnet{}", std::env::consts::EXE_SUFFIX)))
}
