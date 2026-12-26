//! What the sandbox stories' machines run on: the pretend provider's
//! folders, or, asked for by hand, a real provider's account.
//!
//! `AMUX_TEST_SANDBOXES` names a JSON file ([`Real`]) that has the stories
//! run on real machines, which cost their owner money. The machines reach
//! the account service and relay it names, so those are on the internet,
//! and take what they need to run from its `pack`: a gzipped tar with
//! `amux`, `fake-provider`, `relay-ca.pem`, `config.toml` and `origins/`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use net_harness::PATIENCE;
use provider_fakes::dispatch::{Choice, Command, HostCommand, Plan, Runs};
use provider_fakes::script::Script;
use sandbox_core::device::APPLY;
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef,
    ProviderError, RunOutput, SavedCopy, Size,
};
use sandbox_fakes::folders::Folders;
use sandbox_fakes::rules::{Fault, Verb};
use sandbox_providers::{Boat, SandboxProvider};
use serde::Deserialize;

/// The file `AMUX_TEST_SANDBOXES` names.
#[derive(Clone, Deserialize)]
pub struct Real {
    pub cloud_url: String,
    /// A paid account's, there.
    pub session_token: String,
    /// The relay's certificate, for this process to trust.
    pub relay_ca: PathBuf,
    pub pack: String,
    /// A file with a line `boat: <key>`.
    pub keys: PathBuf,
}

impl Real {
    pub fn asked_for() -> Option<Self> {
        let path = std::env::var_os("AMUX_TEST_SANDBOXES")?;
        let text = std::fs::read(path).expect("the file AMUX_TEST_SANDBOXES names");
        Some(serde_json::from_slice(&text).expect("what the real stories need"))
    }
}

#[derive(Clone)]
pub enum Ground {
    Pretend(Arc<Folders>),
    Boat(Arc<OnBoat>),
}

impl Ground {
    pub fn provider(&self) -> Arc<dyn SandboxProvider> {
        match self {
            Ground::Pretend(folders) => folders.clone(),
            Ground::Boat(boat) => boat.clone(),
        }
    }

    pub fn is_real(&self) -> bool {
        matches!(self, Ground::Boat(_))
    }

    /// How long a story waits for anything.
    pub fn patience(&self) -> Duration {
        match self {
            Ground::Pretend(_) => PATIENCE,
            Ground::Boat(_) => Duration::from_secs(120),
        }
    }

    /// The next machine asked for is made, and the answer lost.
    pub fn lose_next_create(&self) {
        match self {
            Ground::Pretend(folders) => {
                folders.rules().go_wrong(Verb::Create, Fault::AnswerLost);
            }
            Ground::Boat(boat) => boat.loses_create.store(true, Relaxed),
        }
    }

    /// Takes a machine away as a person does in the provider's console.
    pub async fn vanish(&self, id: &MachineRef) {
        match self {
            Ground::Pretend(folders) => folders.vanish(id),
            Ground::Boat(boat) => boat.boat.delete(id).await.expect("the machine goes"),
        }
    }

    /// Ends every machine of the story.
    pub fn end(&self) {
        match self {
            Ground::Pretend(folders) => folders.end(),
            Ground::Boat(boat) => boat.end(),
        }
    }
}

/// Machines at boat that find amux and the pretend agents on them.
pub struct OnBoat {
    boat: Boat,
    pack: String,
    /// What the pretend agents play.
    script: Script,
    idle: Duration,
    /// Every sleep costs a machine its memory, as one of over ten minutes
    /// does.
    forgets: bool,
    /// What the story's machines are marked with.
    pub mark: String,
    ready: Mutex<BTreeSet<MachineRef>>,
    loses_create: AtomicBool,
    starts: Mutex<u32>,
}

/// Puts in place what the machine takes from the pack, once. The pretend
/// agent's plan is on standard input.
const STOCK: &str = r#"set -e
cd /opt
if ! test -e amux-test/ready; then
  mkdir -p amux-test
  curl -fsS --retry 3 "$PACK" | tar -xz --no-same-owner -C amux-test
  cat > /usr/local/bin/amux <<'AMUX'
#!/bin/sh
export AMUX_CONFIG=/opt/amux-test/config.toml AMUX_CLOUD_TLS_CA=/opt/amux-test/relay-ca.pem
export AMUX_TEST_DISCOVERY_MODE=disabled AMUX_TEST_INTERFACES=
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=url.file:///opt/amux-test/origins/.insteadOf
export GIT_CONFIG_VALUE_0=https://example.com/ PATH=/opt/amux-test/bin:$PATH
exec /opt/amux-test/amux "$@"
AMUX
  chmod 755 /usr/local/bin/amux
  # Not beside the real one, which boat puts back on every new machine.
  mkdir -p amux-test/bin
  cp amux-test/fake-provider amux-test/bin/claude
  touch amux-test/ready
fi
cat > amux-test/both.json
python3 -c 'import json; both = json.load(open("/opt/amux-test/both.json"))
json.dump(both["script"], open("/opt/amux-test/script.json", "w"))
json.dump(both["plan"], open("/opt/amux-test/bin/claude.plan.json", "w"))'"#;

impl OnBoat {
    pub fn new(real: &Real, script: Script, idle: Duration, forgets: bool) -> Self {
        let keys = std::fs::read_to_string(&real.keys).expect("the file of keys");
        let key = keys.lines().find_map(|line| line.strip_prefix("boat:"));
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        OnBoat {
            boat: Boat::new(key.expect("a key for boat").trim()),
            pack: real.pack.clone(),
            script,
            idle,
            forgets,
            mark: format!("test-{:x}", now.as_millis()),
            ready: Mutex::default(),
            loses_create: AtomicBool::new(false),
            starts: Mutex::new(0),
        }
    }

    async fn stock(&self, id: &MachineRef) -> Result<(), ProviderError> {
        if self.ready.lock().unwrap().contains(id) {
            return Ok(());
        }
        let plan = Plan::Host(Box::new(HostCommand {
            command: Command::Claude,
            host: "sandbox".into(),
            default: Choice {
                provider: Runs::Fake,
                kind: None,
                script: Some("/opt/amux-test/script.json".into()),
                input: Some("/opt/amux-test/script.input".into()),
            },
            choices: "/opt/amux-test/choices".into(),
            fake_env: [("CLAUDE_CONFIG_DIR".to_owned(), "/root/.claude".to_owned())].into(),
            agent_script_env: None,
            real: None,
        }));
        let both = serde_json::json!({"plan": plan, "script": self.script});
        let script = format!("PACK='{}'\n{STOCK}", self.pack);
        let ran = self
            .boat
            .run(id, &script, both.to_string().as_bytes())
            .await?;
        if ran.exit_code != 0 {
            let said = String::from_utf8_lossy(&ran.stderr).into_owned();
            eprintln!("the machine was not stocked: {said}");
            return Err(ProviderError::Busy {
                retry_after: None,
                said,
            });
        }
        self.ready.lock().unwrap().insert(id.clone());
        Ok(())
    }

    /// Deletes the story's machines, from wherever it ended.
    fn end(&self) {
        let failed = std::thread::panicking();
        let ended = std::thread::scope(|scope| {
            let ending = scope.spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                runtime.block_on(async {
                    if failed {
                        let within = Duration::from_secs(90);
                        let _ = tokio::time::timeout(within, self.say_logs()).await;
                    }
                    // A connection of the story's own would be on its runtime.
                    for _ in 0..20 {
                        match self.erase().await {
                            Ok(0) => return true,
                            Ok(_) => {}
                            Err(error) => eprintln!("deleting: {error}"),
                        }
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                    false
                })
            });
            ending.join().unwrap_or(false)
        });
        println!("{} starts at boat", self.starts.lock().unwrap());
        if !ended {
            eprintln!("machines marked {} may be left at boat", self.mark);
        }
    }

    /// Prints the end of what each machine's daemon logged, for a story that
    /// failed.
    async fn say_logs(&self) {
        const LOOK: &str = "find / -xdev -name '*.log' -path '*amux*' -size +0 | \
            while read -r log; do echo \"== $log\"; tail -n 50 \"$log\"; done; \
            tail -n 5 /opt/amux-test/script.input; systemctl --failed --no-legend";
        for machine in self.list().await.unwrap_or_default().machines {
            println!("---- {} ({}) ----", machine.name, machine.said);
            for _ in 0..30 {
                match self.boat.run(&machine.id, LOOK, b"").await {
                    Ok(ran) => {
                        println!("{}", String::from_utf8_lossy(&ran.stdout));
                        break;
                    }
                    Err(_) => {
                        let _ = self
                            .boat
                            .start(&machine.id, self.facts().default_size)
                            .await;
                    }
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }

    async fn erase(&self) -> Result<usize, ProviderError> {
        let machines = self.list().await?.machines;
        for machine in &machines {
            self.boat.delete(&machine.id).await?;
        }
        Ok(machines.len())
    }
}

#[async_trait]
impl SandboxProvider for OnBoat {
    fn facts(&self) -> Facts {
        let boat = self.boat.facts();
        Facts {
            idle: self.idle,
            // A story's sleeps are shorter than boat keeps memory for.
            memory: self.forgets.then_some(Duration::ZERO),
            default_size: boat.sizes[0],
            ..boat
        }
    }

    async fn check(&self) -> Result<Account, ProviderError> {
        self.boat.check().await
    }

    async fn list(&self) -> Result<Listing, ProviderError> {
        let mut listing = self.boat.list().await?;
        listing
            .machines
            .retain(|machine| machine.name.is_marked(&self.mark));
        Ok(listing)
    }

    async fn create(
        &self,
        name: &MachineName,
        from: &From,
        size: Size,
    ) -> Result<Machine, ProviderError> {
        let made = self.boat.create(name, from, size).await?;
        if self.loses_create.swap(false, Relaxed) {
            return Err(ProviderError::Busy {
                retry_after: None,
                said: "no answer".into(),
            });
        }
        *self.starts.lock().unwrap() += 1;
        Ok(made)
    }

    async fn start(&self, id: &MachineRef, size: Size) -> Result<(), ProviderError> {
        let mut size = size;
        if self.forgets {
            // Another size is another machine, which has the disk alone.
            let sizes = self.boat.facts().sizes;
            let started = *self.starts.lock().unwrap() as usize;
            size = sizes[started % 2];
        }
        let started = self.boat.start(id, size).await;
        println!("started at {} GB: {started:?}", size.memory_gb);
        started?;
        *self.starts.lock().unwrap() += 1;
        Ok(())
    }

    async fn stop(&self, id: &MachineRef) -> Result<(), ProviderError> {
        self.boat.stop(id).await
    }

    async fn delete(&self, id: &MachineRef) -> Result<(), ProviderError> {
        self.boat.delete(id).await
    }

    async fn set_deadline(&self, id: &MachineRef, from_now: Duration) -> Result<(), ProviderError> {
        self.boat.set_deadline(id, from_now).await
    }

    async fn run(
        &self,
        id: &MachineRef,
        script: &str,
        input: &[u8],
    ) -> Result<RunOutput, ProviderError> {
        if script == APPLY {
            self.stock(id).await?;
        }
        let ran = self.boat.run(id, script, input).await?;
        if script == APPLY && ran.exit_code != 0 {
            eprintln!("apply: {}", String::from_utf8_lossy(&ran.stderr));
        }
        Ok(ran)
    }

    async fn save_copy(
        &self,
        id: &MachineRef,
        name: &CopyName,
    ) -> Result<SavedCopy, ProviderError> {
        self.boat.save_copy(id, name).await
    }

    async fn delete_copy(&self, copy: &CopyRef) -> Result<(), ProviderError> {
        self.boat.delete_copy(copy).await
    }
}
