//! What the sandbox stories' machines run on: the pretend provider's
//! folders, or, asked for by hand, a real provider's account.
//!
//! `AMUX_TEST_SANDBOXES` names a JSON file ([`Real`]) that has the stories
//! run on real machines, which cost their owner money. The machines reach
//! the account service and relay it names, so those are on the internet,
//! and take what they need to run from its `pack`: a gzipped tar with
//! `amux`, `fake-provider`, `relay-ca.pem`, `config.toml` and `origins/`.
//! Those of the computer the stories run on need neither: they link to it, and
//! find all of it in the image they start from.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use net_harness::PATIENCE;
use provider_fakes::dispatch::{Choice, Command, HostCommand, Plan, Runs};
use provider_fakes::script::Script;
use sandbox_core::device::APPLY;
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef,
    ProviderError, RunOutput, SavedCopy, Size,
};
use sandbox_core::setup::CLEAN;
use sandbox_fakes::folders::Folders;
use sandbox_fakes::own_computer;
use sandbox_fakes::pretend_computer::PretendComputer;
use sandbox_fakes::rules::{Fault, Verb};
use sandbox_providers::{Boat, E2b, SandboxProvider, Sprites};
use serde::Deserialize;

/// The file `AMUX_TEST_SANDBOXES` names.
#[derive(Clone, Deserialize)]
pub struct Real {
    /// None has the devices on no account, where a `device:` is here.
    #[serde(default)]
    pub cloud_url: Option<String>,
    /// A paid account's, there.
    #[serde(default)]
    pub session_token: String,
    /// The relay's certificate, for this process to trust.
    #[serde(default)]
    pub relay_ca: PathBuf,
    /// Where the machines fetch it, or a file here, which they are handed.
    pub pack: String,
    /// `boat`, `sprites`, `e2b` or `device`.
    pub provider: String,
    /// A file with a line `boat: <key>`, `fly:` for Sprites. A `device:` has
    /// where its service's socket is on this computer.
    pub keys: PathBuf,
    /// How long a story leaves a machine asleep before it wakes it, each time
    /// it does.
    #[serde(default)]
    pub asleep_secs: Vec<u64>,
    /// A file to add to how long a start and a wake took, and each call to
    /// the provider on the way.
    #[serde(default)]
    pub times: Option<PathBuf>,
    /// How long its longest turn takes, where that is what it is about.
    #[serde(default)]
    pub works_secs: u64,
    /// The machines have amux and nothing else of ours, and it installs the
    /// real Claude and Codex, for the stories about those.
    #[serde(default)]
    pub real_agents: bool,
    /// The devices run this computer's own Claude too, under its owner's login:
    /// for the story of a real agent that starts one in a sandbox.
    #[serde(default)]
    pub real_devices: bool,
    /// The repository a real agent sets up, `github.com/<owner>/<name>`.
    #[serde(default)]
    pub repository: String,
    /// What a person asks of it, each a task of its own.
    #[serde(default)]
    pub tasks: Vec<String>,
    /// A key that opens that one and nothing else, where it is private.
    #[serde(default)]
    pub repository_key: Option<PathBuf>,
    /// The folder the story of a person's day leaves its record in.
    #[serde(default)]
    pub record: Option<PathBuf>,
    /// The only steps of that day to do, where it is not all of them.
    #[serde(default)]
    pub only: Vec<u32>,
    /// How many machines the plan leaves that day awake at once, where its ten
    /// tasks are more; none for as many as they need.
    #[serde(default)]
    pub places: u32,
    /// How many more tasks its third step starts, where a plan's starts in a
    /// day are too few for ten; none for ten. One after the other then, and
    /// its agent starts no seven.
    #[serde(default)]
    pub more: Option<usize>,
    /// Its eighth step stops the machine itself, through the provider, rather
    /// than leave it to run until the provider's time limit.
    #[serde(default)]
    pub limit_now: bool,
    /// How often its eleventh step, which is done only where `only` names it,
    /// puts a sandbox to sleep and writes to it: first after the night, and
    /// then after two minutes each.
    #[serde(default)]
    pub wakes: u32,
    /// How long that story waits for the next day to come, and a file it
    /// waits for as well.
    #[serde(default)]
    pub next_day_secs: u64,
    #[serde(default)]
    pub next_day: Option<PathBuf>,
    /// Somebody uses that day's desk by hand, from its connecting to the file
    /// `next_day` names: its machines sleep when a person's would.
    #[serde(default)]
    pub by_hand: bool,
}

impl Real {
    /// The line `<named>: <key>` of the file of keys.
    pub fn key(&self, named: &str) -> String {
        let keys = std::fs::read_to_string(&self.keys).expect("the file of keys");
        let of = |line: &str| {
            let key = line.strip_prefix(named)?.strip_prefix(':')?;
            Some(key.trim().to_owned())
        };
        keys.lines().find_map(of).expect("a key of that name")
    }

    pub fn provider_key(&self) -> String {
        self.key(match &*self.provider {
            "sprites" => "fly",
            other => other,
        })
    }

    /// The provider's account that `key` opens.
    pub fn opened_with(&self, key: &str) -> Arc<dyn SandboxProvider> {
        match &*self.provider {
            "boat" => Arc::new(Boat::new(key)),
            "sprites" => Arc::new(Sprites::new(key)),
            "e2b" => Arc::new(E2b::new(key)),
            "device" => own_computer::at(key),
            other => panic!("no provider is called {other}"),
        }
    }

    /// What the stories of real agents run on, where they were asked for.
    pub fn with_real_agents() -> Option<Self> {
        Self::asked_for().filter(|real| real.real_agents)
    }

    pub fn asked_for() -> Option<Self> {
        let path = std::env::var_os("AMUX_TEST_SANDBOXES")?;
        let text = std::fs::read(path).expect("the file AMUX_TEST_SANDBOXES names");
        Some(serde_json::from_slice(&text).expect("what the real stories need"))
    }
}

#[derive(Clone)]
pub enum Ground {
    Pretend(Arc<Folders>),
    /// A computer of the person's own, which holds them itself.
    Computer(PretendComputer),
    Real(Arc<OnReal>),
}

impl Ground {
    pub fn provider(&self) -> Arc<dyn SandboxProvider> {
        match self {
            Ground::Pretend(folders) => folders.clone(),
            Ground::Computer(computer) => computer.machines(),
            Ground::Real(real) => real.clone(),
        }
    }

    pub fn is_real(&self) -> bool {
        matches!(self, Ground::Real(_))
    }

    /// How long a story waits for anything.
    pub fn patience(&self) -> Duration {
        match self {
            Ground::Pretend(_) | Ground::Computer(_) => PATIENCE,
            Ground::Real(_) => Duration::from_secs(240),
        }
    }

    /// How long a story leaves a machine asleep, each time before it wakes it.
    pub fn sleeps(&self) -> Vec<Duration> {
        match self {
            Ground::Real(real) if !real.asleep.is_empty() => real.asleep.clone(),
            _ => vec![Duration::ZERO],
        }
    }

    /// Notes how long it is since `from`, for the person who asked for a
    /// story on real machines.
    pub fn took(&self, what: &str, from: Instant) {
        if let Ground::Real(real) = self {
            real.took(what, from);
        }
    }

    /// The next machine asked for is made, and the answer lost.
    pub fn lose_next_create(&self) {
        match self {
            Ground::Pretend(folders) => {
                folders.rules().go_wrong(Verb::Create, Fault::AnswerLost);
            }
            Ground::Computer(_) => unimplemented!("a computer's answer is lost with its link"),
            Ground::Real(real) => real.loses_create.store(true, Relaxed),
        }
    }

    /// What the machines of the story's person are marked with.
    pub fn mark(&self) -> String {
        match self {
            Ground::Pretend(_) => "abc123".to_owned(),
            Ground::Computer(_) => unimplemented!("a computer picks its own"),
            Ground::Real(real) => real.mark.clone(),
        }
    }

    /// Takes a machine away as a person does in the provider's console.
    pub async fn vanish(&self, id: &MachineRef) {
        match self {
            Ground::Pretend(folders) => folders.vanish(id),
            Ground::Computer(computer) => {
                let gone = computer.machines().delete(id).await;
                gone.expect("the machine goes");
            }
            Ground::Real(real) => real.at.delete(id).await.expect("the machine goes"),
        }
    }

    /// Kills amux and its agents on a machine at once, as a machine out of
    /// memory may.
    pub async fn kill_amux(&self, id: &MachineRef) {
        match self {
            // Its programs are this computer's, so never by their names.
            Ground::Pretend(folders) => folders.kill_programs(id),
            Ground::Computer(computer) => computer.host().kill_programs(&id.0),
            Ground::Real(real) => {
                let kills = "for try in 1 2 3; do pkill -9 -x amux; sleep 1; done; true";
                let killed = real.at.run(id, kills, b"").await;
                killed.expect("amux is killed");
            }
        }
    }

    /// Ends every machine of the story.
    pub fn end(&self) {
        match self {
            Ground::Pretend(folders) => folders.end(),
            Ground::Computer(computer) => computer.end(),
            Ground::Real(real) => real.end(),
        }
    }
}

/// Machines at a real provider that find amux and the pretend agents on them.
pub struct OnReal {
    at: Arc<dyn SandboxProvider>,
    pack: String,
    real_agents: bool,
    /// They are this computer's, and a larger one costs nobody more.
    are_here: bool,
    /// The machines made while this is set play it all the same, and what
    /// each of those plays.
    pretends: Mutex<Option<Script>>,
    pretending: Mutex<BTreeMap<MachineRef, Script>>,
    /// What each machine made from now on runs once it has the pack.
    then_runs: Mutex<String>,
    /// How many machines are fetching the pack now, which no person's does.
    stocking: AtomicUsize,
    /// The repository its machines have a key to, and that key.
    repository: Option<(String, String)>,
    /// What the pretend agents play.
    script: Script,
    idle: Duration,
    /// Every sleep costs a machine its memory, as one of over ten minutes
    /// does at boat.
    forgets: bool,
    /// How a machine is put to sleep without its memory, where there is such
    /// a command. Elsewhere another size does that.
    sleeps_cold: Option<String>,
    asleep: Vec<Duration>,
    times: Option<PathBuf>,
    /// What the story's machines are marked with.
    pub mark: String,
    ready: Mutex<BTreeSet<MachineRef>>,
    loses_create: AtomicBool,
    starts: Mutex<u32>,
    made: Instant,
    /// The provider's words for its machines, as last listed.
    said: Mutex<Vec<String>>,
}

/// Puts in place what the machine takes from the pack, once, and what it
/// runs: with `REAL`, amux where a person's machine has it, which installs
/// the rest; else that amux wrapped, and the pretend agent for Claude. A
/// machine made from a copy of the other kind becomes this one. On standard
/// input are the pretend agent's plan and the repository's key.
const STOCK: &str = r#"set -e
cd /opt
if ! test -e amux-test/whole; then
  # A break keeps what has come and asks for the rest, where the computer can.
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    ended=0
    test -n "$PACK" || break
    curl -fsS -C - -o amux-test.tgz "$PACK" || ended=$?
    test $ended != 33 || rm -f amux-test.tgz
    test $ended != 0 || break
    sleep 1
  done
  test $ended = 0
  mkdir -p amux-test
  tar -xzf amux-test.tgz --no-same-owner -C amux-test
  rm amux-test.tgz
  touch amux-test/whole
fi
umask 077
cat > amux-test/given.json
python3 -c 'import json; given = json.load(open("/opt/amux-test/given.json"))
open("/opt/amux-test/repository-key", "w").write(given["key"])
import os; os.makedirs("/opt/amux-test/bin", 0o755, True)
json.dump(given["script"], open("/opt/amux-test/script.json", "w"))
json.dump(given["plan"], open("/opt/amux-test/bin/claude.plan.json", "w"))'
rm amux-test/given.json
umask 022
if test -n "$REPOSITORY"; then
  git config --system core.sshCommand "ssh -i /opt/amux-test/repository-key \
-o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new"
  git config --system url."git@github.com:$REPOSITORY".insteadOf "https://github.com/$REPOSITORY"
fi
# Where a computer's machines have it, it is a link to a disk of many's.
rm -f /usr/local/bin/amux
if test -n "$REAL"; then
  ! grep -qs amux-test "$HOME/.local/bin/claude" || rm "$HOME/.local/bin/claude"
  install -m 755 amux-test/amux /usr/local/bin/amux
  exit 0
fi
cat > /usr/local/bin/amux <<'AMUX'
#!/bin/sh
export AMUX_CONFIG=/opt/amux-test/config.toml AMUX_CLOUD_TLS_CA=/opt/amux-test/relay-ca.pem
export AMUX_TEST_DISCOVERY_MODE=disabled AMUX_TEST_INTERFACES= AMUX_TEST_DISK=/
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=url.file:///opt/amux-test/origins/.insteadOf
export GIT_CONFIG_VALUE_0=https://example.com/ PATH=/opt/amux-test/bin:$PATH
exec /opt/amux-test/amux "$@"
AMUX
chmod 755 /usr/local/bin/amux
# Not beside the real one, which boat puts back on every new machine, and before
# it where a login shell has another PATH, as in the home folder.
cp amux-test/fake-provider amux-test/bin/claude
mkdir -p "$HOME/.local/bin"
printf '#!/bin/sh\nexec /opt/amux-test/bin/claude "$@"\n' > "$HOME/.local/bin/claude"
chmod 755 "$HOME/.local/bin/claude""#;

/// Installs Claude as `amux internal sandbox apply` would, which then finds
/// it there, so that how long it takes is known by itself.
const INSTALL_CLAUDE: &str = "set -e
command -v claude >/dev/null && exit 0
curl -fsSL https://claude.ai/install.sh | bash >&2
ln -sf \"$HOME/.local/bin/claude\" /usr/local/bin/claude";

/// What that amux is run with, for this story's relay.
const AMUX_ALONE_WITH: &str = "export AMUX_CONFIG=/opt/amux-test/config.toml \
    AMUX_CLOUD_TLS_CA=/opt/amux-test/relay-ca.pem \
    AMUX_TEST_DISCOVERY_MODE=disabled AMUX_TEST_INTERFACES= AMUX_TEST_DISK=/";

impl OnReal {
    pub fn new(real: &Real, script: Script, idle: Duration, forgets: bool) -> Self {
        let at = real.opened_with(&real.provider_key());
        assert!(
            !forgets || at.facts().resizes,
            "its machines never lose their memory asleep"
        );
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let idle = match real.by_hand {
            true => at.facts().idle,
            false => idle,
        };
        OnReal {
            at,
            pack: real.pack.clone(),
            real_agents: real.real_agents,
            are_here: real.cloud_url.is_none(),
            pretends: Mutex::default(),
            pretending: Mutex::default(),
            then_runs: Mutex::default(),
            stocking: AtomicUsize::new(0),
            repository: real.repository_key.as_ref().map(|key| {
                let name = real.repository.strip_prefix("github.com/");
                let name = name.expect("a repository on GitHub").to_owned();
                let key = std::fs::read_to_string(key).expect("the repository's key");
                (name, key)
            }),
            script,
            idle,
            forgets,
            sleeps_cold: (forgets && real.provider == "sprites")
                .then(|| "/.sprite/bin/sprite-env stop --cold".to_owned()),
            asleep: (real.asleep_secs.iter().copied())
                .map(Duration::from_secs)
                .collect(),
            times: real.times.clone(),
            // Two runs may start in one millisecond. Cut short, for Sprites
            // takes 64 characters of a machine's name, and 128 of the label
            // of a disk it keeps, which has the mark twice.
            mark: format!("test-{:06x}", now.as_micros() % (1 << 24)),
            ready: Mutex::default(),
            loses_create: AtomicBool::new(false),
            starts: Mutex::new(0),
            made: Instant::now(),
            said: Mutex::default(),
        }
    }

    /// What the agents of the machines made from now on play, where those of
    /// the others are real.
    pub fn pretends(&self, script: Script) {
        *self.pretends.lock().unwrap() = Some(script);
    }

    /// Has every machine from now on run `script` before amux is on it, as
    /// if what is in its pack had changed.
    pub fn then_runs(&self, script: &str) {
        script.clone_into(&mut self.then_runs.lock().unwrap());
    }

    /// Whether some machine is busy with what only a story has it do.
    pub fn is_stocking(&self) -> bool {
        self.stocking.load(Relaxed) > 0
    }

    fn is_real(&self, id: &MachineRef) -> bool {
        self.real_agents && !self.pretending.lock().unwrap().contains_key(id)
    }

    /// Adds a line to what the person who asked for the story reads.
    pub fn note(&self, line: &str) {
        let Some(times) = &self.times else { return };
        let mut file = std::fs::File::options()
            .create(true)
            .append(true)
            .open(times)
            .unwrap();
        let now = self.made.elapsed().as_secs_f32();
        writeln!(file, "{now:>7.1} {line}").unwrap();
    }

    fn took(&self, what: &str, from: Instant) {
        self.note(&format!("{what}: {:.2}s", from.elapsed().as_secs_f32()));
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
        let (repository, key) = match &self.repository {
            Some((name, key)) => (&**name, &**key),
            None => ("", ""),
        };
        let plays = self.pretending.lock().unwrap().get(id).cloned();
        let plays = plays.unwrap_or_else(|| self.script.clone());
        let given = serde_json::json!({"plan": plan, "script": plays, "key": key});
        let real = if self.is_real(id) { "yes" } else { "" };
        let then = self.then_runs.lock().unwrap().clone();
        let from = Instant::now();
        let pack = match self.pack.starts_with("https://") {
            true => &*self.pack,
            false => {
                self.hand_pack(id).await?;
                ""
            }
        };
        let script =
            format!("PACK='{pack}' REPOSITORY='{repository}' REAL='{real}'\n{STOCK}\n{then}");
        self.stocking.fetch_add(1, Relaxed);
        let ran = self.at.run(id, &script, given.to_string().as_bytes()).await;
        self.stocking.fetch_sub(1, Relaxed);
        self.took("  stock, which only a story does", from);
        let ran = ran?;
        if ran.exit_code != 0 {
            let said = String::from_utf8_lossy(&ran.stderr).into_owned();
            eprintln!("the machine was not stocked: {said}");
            return Err(ProviderError::busy(said));
        }
        self.ready.lock().unwrap().insert(id.clone());
        Ok(())
    }

    /// Puts the pack on a machine that has none, in parts that each fit one
    /// call.
    async fn hand_pack(&self, id: &MachineRef) -> Result<(), ProviderError> {
        const PART: usize = 3 << 20;
        let looked = self.at.run(id, "test -e /opt/amux-test/whole", b"").await?;
        if looked.exit_code == 0 {
            return Ok(());
        }
        let pack = std::fs::read(&self.pack).expect("the pack");
        self.at.run(id, "rm -f /opt/amux-test.tgz", b"").await?;
        for part in pack.chunks(PART) {
            let added = self.at.run(id, "cat >> /opt/amux-test.tgz", part).await?;
            assert_eq!(added.exit_code, 0, "{added:?}");
        }
        Ok(())
    }

    /// Saves what a machine has once it was stocked, for machines on this
    /// computer to start from: the pretend agents play the same on all of
    /// them.
    pub async fn stocked(&self, copy: &str) {
        let name = MachineName::new(&self.mark, &[0; 16], 0);
        let size = self.facts().default_size;
        let made = self.at.create(&name, &From::Base, size, "").await.unwrap();
        self.stock(&made.id).await.unwrap();
        // The next machine makes an id of its own as it starts.
        let ran = self
            .at
            .run(&made.id, ": > /etc/machine-id; sync", b"")
            .await;
        assert_eq!(ran.unwrap().exit_code, 0);
        let copy = CopyName(copy.to_owned());
        self.at.save_copy(&made.id, &copy).await.unwrap();
        self.at.delete(&made.id).await.unwrap();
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
        println!("{} starts", self.starts.lock().unwrap());
        if !ended {
            eprintln!("machines marked {} may be left", self.mark);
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
                match self.at.run(&machine.id, LOOK, b"").await {
                    Ok(ran) => {
                        println!("{}", String::from_utf8_lossy(&ran.stdout));
                        break;
                    }
                    Err(_) => {
                        let _ = self.at.start(&machine.id, self.facts().default_size).await;
                    }
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }

    async fn erase(&self) -> Result<usize, ProviderError> {
        let listing = self.list().await?;
        for machine in &listing.machines {
            self.at.delete(&machine.id).await?;
        }
        for copy in &listing.copies {
            self.at.delete_copy(&copy.id).await?;
        }
        Ok(listing.machines.len() + listing.copies.len())
    }
}

#[async_trait]
impl SandboxProvider for OnReal {
    fn facts(&self) -> Facts {
        let real = self.at.facts();
        Facts {
            idle: self.idle,
            sleeps_itself: self.sleeps_cold.clone().or(real.sleeps_itself.clone()),
            // A story's sleeps are shorter than any loses memory for.
            memory: self.forgets.then_some(Duration::ZERO),
            // What a repository's own setup needs, a person's machine must do.
            default_size: match self.real_agents || self.are_here {
                true => real.default_size,
                false => real.sizes[0],
            },
            ..real
        }
    }

    async fn check(&self) -> Result<Account, ProviderError> {
        self.at.check().await
    }

    async fn list(&self) -> Result<Listing, ProviderError> {
        let from = Instant::now();
        let mut listing = self.at.list().await?;
        listing
            .machines
            .retain(|machine| machine.name.is_marked(&self.mark));
        listing
            .copies
            .retain(|copy| copy.name.sandbox(&self.mark).is_some());
        let now: Vec<_> = (listing.machines.iter())
            .map(|machine| machine.said.clone())
            .collect();
        let changed = std::mem::replace(&mut *self.said.lock().unwrap(), now.clone()) != now;
        if changed {
            self.took(&format!("  seen {now:?}"), from);
        }
        Ok(listing)
    }

    async fn create(
        &self,
        name: &MachineName,
        from: &From,
        size: Size,
        repository: &str,
    ) -> Result<Machine, ProviderError> {
        let asked = Instant::now();
        let made = self.at.create(name, from, size, repository).await?;
        self.took("  create", asked);
        if let Some(script) = self.pretends.lock().unwrap().clone() {
            let mut pretending = self.pretending.lock().unwrap();
            pretending.insert(made.id.clone(), script);
        }
        if self.loses_create.swap(false, Relaxed) {
            return Err(ProviderError::busy("no answer"));
        }
        *self.starts.lock().unwrap() += 1;
        Ok(made)
    }

    async fn start(&self, id: &MachineRef, size: Size) -> Result<(), ProviderError> {
        let mut size = size;
        if self.forgets && self.sleeps_cold.is_none() {
            // Another size is another machine, which has the disk alone.
            let sizes = self.at.facts().sizes;
            let started = *self.starts.lock().unwrap() as usize;
            size = sizes[started % 2];
        }
        let from = Instant::now();
        let started = self.at.start(id, size).await;
        self.took("  start", from);
        println!("started at {} GB: {started:?}", size.memory_gb);
        started?;
        *self.starts.lock().unwrap() += 1;
        Ok(())
    }

    async fn stop(&self, id: &MachineRef) -> Result<(), ProviderError> {
        self.at.stop(id).await
    }

    async fn delete(&self, id: &MachineRef) -> Result<(), ProviderError> {
        self.at.delete(id).await
    }

    async fn set_deadline(&self, id: &MachineRef, from_now: Duration) -> Result<(), ProviderError> {
        self.at.set_deadline(id, from_now).await
    }

    async fn run(
        &self,
        id: &MachineRef,
        script: &str,
        input: &[u8],
    ) -> Result<RunOutput, ProviderError> {
        let is_new = !self.ready.lock().unwrap().contains(id);
        if script == APPLY {
            self.stock(id).await?;
        }
        if script == APPLY && is_new && self.is_real(id) {
            let from = Instant::now();
            let ran = self.at.run(id, INSTALL_CLAUDE, b"").await?;
            self.took(&format!("  install Claude: {}", ran.exit_code), from);
        }
        let from = Instant::now();
        let ran = match self.is_real(id) && [APPLY, CLEAN].contains(&script) {
            true => {
                let script = format!("{AMUX_ALONE_WITH}\n{script}");
                self.at.run(id, &script, input).await?
            }
            false => self.at.run(id, script, input).await?,
        };
        if script == APPLY {
            self.took(&format!("  tell, answered {}", ran.exit_code), from);
        }
        if script == APPLY && ran.exit_code != 0 {
            eprintln!("apply: {}", String::from_utf8_lossy(&ran.stderr));
        }
        if script == CLEAN {
            let said = String::from_utf8_lossy(&ran.stderr);
            println!(
                "cleaned in {:.1?}: {} {said}",
                from.elapsed(),
                ran.exit_code
            );
        }
        Ok(ran)
    }

    async fn save_copy(
        &self,
        id: &MachineRef,
        name: &CopyName,
    ) -> Result<SavedCopy, ProviderError> {
        self.at.save_copy(id, name).await
    }

    async fn delete_copy(&self, copy: &CopyRef) -> Result<(), ProviderError> {
        self.at.delete_copy(copy).await
    }
}
