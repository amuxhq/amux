//! A served net in a process of its own (`testnet serve`), so the client
//! measured here shares its process with nothing but itself, and the door
//! the benchmarks drive it through.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use anyhow::{Context as _, Result, bail};
use net_harness::door::{Control, Readiness, ReadyHost, Reply};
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
    child: Child,
    pub ready: Readiness,
    door: (BufReader<TcpStream>, TcpStream),
    /// Where the chats and scripts were written.
    dir: tempfile::TempDir,
}

impl Served {
    /// Serves `hosts` (linked as `links` says) with `agents`, each on the
    /// fake headless Claude playing its parts.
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
            let mut decl = AgentDecl::new(&agent.name, &agent.host).kind(FakeKind::ClaudeSdk);
            decl.script_file = Some(script);
            topology = topology.agent(decl);
        }
        let file = dir.path().join("topology.json");
        std::fs::write(&file, serde_json::to_vec_pretty(&topology)?)?;
        let mut child = Command::new(testnet())
            .arg("serve")
            .arg(&file)
            .env("TESTNET_BINARIES", binaries())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .with_context(|| format!("starting {}", testnet().display()))?;
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("piped"))
            .read_line(&mut line)
            .context("reading the served net's readiness")?;
        if line.trim().is_empty() {
            let _ = child.kill();
            bail!("the served net exited before it was ready");
        }
        let ready: Readiness = serde_json::from_str(line.trim())?;
        let stream = TcpStream::connect(ready.control)?;
        let door = (BufReader::new(stream.try_clone()?), stream);
        Ok(Served {
            child,
            ready,
            door,
            dir,
        })
    }

    /// Sends one verb and returns what it answered.
    pub fn call(&mut self, control: Control) -> Result<Value> {
        let (reader, writer) = &mut self.door;
        writeln!(writer, "{}", serde_json::to_string(&control)?)?;
        writer.flush()?;
        let mut line = String::new();
        reader.read_line(&mut line)?;
        match serde_json::from_str::<Reply>(line.trim())? {
            Reply::Ok(value) => Ok(value),
            Reply::Error { kind, message } => bail!("{control:?}: {kind:?}: {message}"),
        }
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
        let (_, writer) = &mut self.door;
        let _ = writeln!(writer, "{}", serde_json::to_string(&Control::Shutdown)?);
        let _ = writer.flush();
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        while Instant::now() < deadline {
            if self.child.try_wait()?.is_some() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        Ok(())
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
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
