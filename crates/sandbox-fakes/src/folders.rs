//! Pretend machines that are real daemons: each a folder with a home and a
//! config of its own, running the amux under test and whatever that starts.
//!
//! A machine's processes are those that have its folder in their environment
//! or their command, and their children. Asleep they are stopped where they are, and with their memory
//! gone they are killed, which is what a power cut is to them: what was not
//! written is lost.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef,
    ProviderError, RunOutput, SavedCopy, Size,
};
use sandbox_providers::SandboxProvider;

use crate::rules::{Answer, Call, Effect, Rules, Traits};

/// The command a machine puts itself to sleep with, and the one it keeps
/// itself up with. Each leaves a mark in the machine's folder, which its
/// keeper finds.
pub const SLEEP: &str = "touch \"$PRETEND_MACHINE/sleep\"";
pub const STAY_AWAKE: &str = "echo >> \"$PRETEND_MACHINE/stayed\"";
/// How often a keeper looks for what happens by itself.
const LOOK: Duration = Duration::from_millis(50);
/// How long a command run on a machine has.
const RUN_WITHIN: Duration = Duration::from_secs(100);

/// Where a machine finds the system's own programs.
const SYSTEM: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// What every machine is made with.
#[derive(Clone, Debug)]
pub struct Inside {
    /// The amux under test.
    pub amux: PathBuf,
    /// Put first on the machine's PATH: its agents' programs.
    pub programs: PathBuf,
    /// Set for everything the machine runs.
    pub environment: Vec<(String, String)>,
}

/// The pretend provider, keeping its machines under one folder. All of them
/// end with it.
pub struct Folders {
    shared: Arc<Shared>,
    watching: Mutex<Option<std::thread::JoinHandle<()>>>,
}

struct Shared {
    root: PathBuf,
    inside: Inside,
    from: Instant,
    rules: Mutex<Rules>,
    /// Which boot each machine is on.
    boots: Mutex<BTreeMap<MachineRef, u32>>,
    ended: std::sync::atomic::AtomicBool,
}

impl Folders {
    /// `root` is short: a socket's path has little room on a Mac.
    pub fn new(root: PathBuf, traits: Traits, inside: Inside) -> io::Result<Self> {
        std::fs::create_dir_all(&root)?;
        let shared = Arc::new(Shared {
            root: root.canonicalize()?,
            inside,
            from: Instant::now(),
            rules: Mutex::new(Rules::new(traits)),
            boots: Mutex::default(),
            ended: false.into(),
        });
        shared.write_tools()?;
        ends_with(std::process::id(), &shared.root)?;
        let watched = shared.clone();
        let watching = std::thread::spawn(move || {
            while !watched.ended.load(std::sync::atomic::Ordering::Relaxed) {
                watched.look();
                std::thread::sleep(LOOK);
            }
        });
        Ok(Self {
            shared,
            watching: Mutex::new(Some(watching)),
        })
    }

    /// The rules, to have something go wrong or to ask what was made.
    pub fn rules(&self) -> MutexGuard<'_, Rules> {
        self.shared.rules.lock().unwrap()
    }

    /// A machine's folder.
    pub fn folder(&self, id: &MachineRef) -> PathBuf {
        self.shared.folder(id)
    }

    /// Takes a machine away, as somebody in the provider's console does.
    pub fn vanish(&self, id: &MachineRef) {
        let mut rules = self.rules();
        let effects = rules.vanish(id);
        self.shared.carry_out(effects);
    }

    /// Kills every program on a machine, which runs on without them.
    pub fn kill_programs(&self, id: &MachineRef) {
        let _rules = self.rules();
        self.shared.signal(&self.shared.folder(id), "KILL");
    }

    /// Puts a sleeping machine's disk back to what it was when `copy` was
    /// taken of it with [`Folders::keep_disk`].
    pub fn put_back(&self, id: &MachineRef, disk: &Path) {
        let _rules = self.rules();
        let folder = self.shared.folder(id);
        self.shared.signal(&folder, "KILL");
        std::fs::remove_dir_all(&folder).expect("the machine's folder goes");
        copy(disk, &folder).expect("the disk is put back");
    }

    /// The machine's disk as it is, kept beside the machines.
    pub fn keep_disk(&self, id: &MachineRef) -> PathBuf {
        let kept = self.shared.root.join(format!("kept-{}", id.0));
        copy(&self.shared.folder(id), &kept).expect("the disk is kept");
        kept
    }
}

impl Folders {
    /// Ends every machine and takes its folder away. For a story that holds
    /// the provider in more places than it can drop.
    pub fn end(&self) {
        let ended = &self.shared.ended;
        if ended.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if let Some(watching) = self.watching.lock().unwrap().take() {
            let _ = watching.join();
        }
        self.shared.signal(&self.shared.root, "KILL");
        if std::thread::panicking() {
            self.shared.say_logs();
        }
        let _ = std::fs::remove_dir_all(&self.shared.root);
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        self.end();
    }
}

impl Shared {
    fn folder(&self, id: &MachineRef) -> PathBuf {
        self.root.join(&id.0)
    }

    /// Prints the end of what each machine's daemon logged, for a story that
    /// failed.
    fn say_logs(&self) {
        const MOST: usize = 12_000;
        for id in self.boots.lock().unwrap().keys() {
            let log = self.folder(id).join("root/daemon.log");
            let log = std::fs::read_to_string(log).unwrap_or_default();
            let from = log.ceil_char_boundary(log.len().saturating_sub(MOST));
            eprintln!("---- {} ----\n{}", id.0, &log[from..]);
        }
    }

    /// Does what has fallen due, and puts to sleep what asked to be.
    fn look(&self) {
        let mut rules = self.rules.lock().unwrap();
        let now = self.from.elapsed();
        let passed = rules.pass(now);
        self.carry_out(passed);
        let ids: Vec<MachineRef> = self.boots.lock().unwrap().keys().cloned().collect();
        for id in ids {
            if std::fs::remove_file(self.folder(&id).join("sleep")).is_ok() {
                let (_, effects) = rules.ask(now, &Call::Stop { id });
                self.carry_out(effects);
            }
        }
    }

    /// Asks the rules, and does what they say before anything else is asked.
    fn ask(&self, call: &Call) -> Result<Answer, ProviderError> {
        let mut rules = self.rules.lock().unwrap();
        let (answer, effects) = rules.ask(self.from.elapsed(), call);
        self.carry_out(effects);
        answer
    }

    fn carry_out(&self, effects: Vec<Effect>) {
        for effect in effects {
            let done = match &effect {
                Effect::Make { id, from: None } => self.make(&self.folder(id)),
                Effect::Make {
                    id,
                    from: Some(from),
                } => copy(&self.root.join(&from.0), &self.folder(id)),
                Effect::Freeze { id } => {
                    self.signal(&self.folder(id), "STOP");
                    Ok(())
                }
                Effect::Thaw { id } => {
                    self.signal(&self.folder(id), "CONT");
                    Ok(())
                }
                Effect::Kill { id } => {
                    self.signal(&self.folder(id), "KILL");
                    Ok(())
                }
                Effect::Boot { id, boot } => {
                    self.boots.lock().unwrap().insert(id.clone(), *boot);
                    Ok(())
                }
                Effect::Stock { id } => {
                    let folder = self.folder(id);
                    std::fs::rename(&folder, self.aside(id)).and_then(|()| self.make(&folder))
                }
                Effect::Restore { id } => self.restore(id),
                Effect::Erase { id } => {
                    self.boots.lock().unwrap().remove(id);
                    let _ = std::fs::remove_dir_all(self.aside(id));
                    self.erase(&self.folder(id))
                }
                Effect::Copy { id, copy: to } => copy(&self.folder(id), &self.root.join(&to.0)),
                Effect::EraseCopy { copy } => std::fs::remove_dir_all(self.root.join(&copy.0)),
            };
            if let Err(error) = done {
                panic!("the pretend provider could not {effect:?}: {error}");
            }
        }
    }

    /// Where a machine's disk is while a stock machine stands in for it.
    fn aside(&self, id: &MachineRef) -> PathBuf {
        self.root.join(format!("aside-{}", id.0))
    }

    /// What ran on the stock machine is gone with it.
    fn restore(&self, id: &MachineRef) -> io::Result<()> {
        let folder = self.folder(id);
        self.erase(&folder)?;
        std::fs::rename(self.aside(id), &folder)
    }

    /// A program that was killed may still finish what it was writing, or have
    /// started another meanwhile.
    fn erase(&self, folder: &Path) -> io::Result<()> {
        const TRIES: usize = 50;
        for _ in 1..TRIES {
            self.signal(folder, "KILL");
            match std::fs::remove_dir_all(folder) {
                Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {
                    std::thread::sleep(LOOK);
                }
                done => return done,
            }
        }
        std::fs::remove_dir_all(folder)
    }

    fn make(&self, folder: &Path) -> io::Result<()> {
        std::fs::create_dir_all(folder.join("home"))?;
        std::fs::create_dir_all(folder.join("etc"))
    }

    fn tools(&self) -> PathBuf {
        self.root.join("bin")
    }

    /// What a machine finds before the system's own programs. amux installs
    /// the agents' programs under `timeout`: a machine has the test's, and
    /// what an installer writes would be on this computer.
    fn write_tools(&self) -> io::Result<()> {
        let timeout = self.tools().join("timeout");
        std::fs::create_dir_all(self.tools())?;
        std::fs::write(&timeout, "#!/bin/sh\nexit 0\n")?;
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        std::fs::set_permissions(
            &timeout,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )?;
        Ok(())
    }

    /// The machine's own config: written again before anything is run, for
    /// a disk copied from another machine's.
    fn write_config(&self, folder: &Path) -> io::Result<()> {
        let root = folder.join("root");
        let config = format!(
            "root = {:?}\nlocks = {:?}\nhost_name = \"sandbox\"\nsupervisor = false\nupdates = \"manual\"\n\
             keep_awake = false\ntelemetry = false\n[agent]\ngrace_secs = 20\ndrain_secs = 5\n",
            root.display().to_string(),
            folder.join("run/amux").display().to_string(),
        );
        std::fs::write(folder.join("config.toml"), config)
    }

    /// Sends every process of the machines in `folder` a signal.
    fn signal(&self, folder: &Path, signal: &str) {
        let pids = processes(folder);
        if pids.is_empty() {
            return;
        }
        let _ = Command::new("kill")
            .arg(format!("-{signal}"))
            .args(pids.iter().map(u32::to_string))
            .stderr(Stdio::null())
            .status();
    }

    fn run(&self, id: &MachineRef, script: &str, input: &[u8]) -> io::Result<RunOutput> {
        let folder = self.folder(id);
        self.write_config(&folder)?;
        let boot = self.boots.lock().unwrap().get(id).copied().unwrap_or(1);
        // Nothing of the developer's own: an agent found there would be started
        // as the machine's.
        let path = std::env::join_paths(
            [self.inside.programs.clone()]
                .into_iter()
                .chain(self.inside.amux.parent().map(Path::to_owned))
                .chain([self.tools()])
                .chain(SYSTEM.map(PathBuf::from)),
        )
        .map_err(io::Error::other)?;
        let mut child = Command::new("sh")
            // Named, so the shell is one of the machine's processes.
            .args(["-c", script])
            .arg(&folder)
            .current_dir(folder.join("home"))
            .env("HOME", folder.join("home"))
            .env("PATH", path)
            .env("AMUX_CONFIG", folder.join("config.toml"))
            // Its own disk's, where a wrapper of the test's would have the
            // agents in it keep their chats in a folder of the test's.
            .env("CLAUDE_CONFIG_DIR", folder.join("home/.claude"))
            .env("AMUX_TEST_BOOT_ID", format!("{}-{boot}", id.0))
            .env("PRETEND_MACHINE", &folder)
            // Its own disk's: what amux keeps outside the home, and what
            // cleaning searches the whole of.
            .env("AMUX_TEST_DISK", &folder)
            .env("GIT_CONFIG_SYSTEM", folder.join("etc/gitconfig"))
            .env_remove("AMUX_LOG")
            .env_remove("RUST_LOG")
            .envs(self.inside.environment.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("a pipe");
        // A script that reads nothing is no error of the caller's.
        let _ = stdin.write_all(input);
        drop(stdin);
        let until = Instant::now() + RUN_WITHIN;
        while child.try_wait()?.is_none() {
            if Instant::now() > until {
                let _ = child.kill();
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let ran = child.wait_with_output()?;
        Ok(RunOutput {
            exit_code: ran.status.code().unwrap_or(-1),
            stdout: ran.stdout,
            stderr: ran.stderr,
        })
    }
}

/// Prints the machines' processes under the folder whose name is `$1$2`:
/// those that have it in their environment or their command, and all their
/// children. macOS shows no environment of its own programs, a `sleep` for
/// one, so those are found by the other two. The name comes in two parts, or
/// this search would find itself.
const FIND: &str = r#"
find_programs() {
    case $(uname) in Darwin) every=-axwwE ;; *) every=axwwe ;; esac
    ps "$every" -o pid=,ppid=,command= | LC_ALL=C awk -v head="$1" -v tail="$2" '
        BEGIN { folder = head tail }
        {
            parent[$1] = $2
            rest = $0
            while (at = index(rest, folder)) {
                rest = substr(rest, at + length(folder))
                # Whole, or a machine called m1 would take those of m10.
                if (rest !~ /^[[:alnum:]-]/) { found[$1]; break }
            }
        }
        END {
            # Each round finds the children of those found before, and no tree
            # is deeper than there are processes.
            for (round = 0; round < NR; round++) {
                more = 0
                for (pid in parent)
                    if (!(pid in found) && (parent[pid] in found)) { found[pid]; more = 1 }
                if (!more) break
            }
            for (pid in found) print pid
        }'
}
"#;

/// `folder` as the search takes it.
fn halves(folder: &Path) -> [String; 2] {
    let mut head = folder.display().to_string();
    let tail = head.pop().map(String::from).unwrap_or_default();
    [head, tail]
}

/// Has every machine under `root` killed once the process `story` is gone: a
/// story stopped from outside ends nothing itself.
fn ends_with(story: u32, root: &Path) -> io::Result<()> {
    // All at once, as a program that is frozen stays so when only its parent
    // is killed. What was running may have started more meanwhile.
    const WATCH: &str = r#"
while kill -0 "$3" 2>/dev/null; do sleep 1; done
for _ in 1 2 3 4 5 6 7 8 9 10; do
    pids=$(find_programs "$1" "$2")
    [ -n "$pids" ] || break
    kill -KILL $pids 2>/dev/null
    sleep 0.1
done"#;
    let mut watcher = Command::new("sh");
    // Out of reach of what ends the story with all its processes.
    #[cfg(unix)] // out of scope on Windows: holding sandboxes
    std::os::unix::process::CommandExt::process_group(&mut watcher, 0);
    watcher
        .args(["-c", &format!("{FIND}{WATCH}"), "ends-with"])
        .args(halves(root))
        .arg(story.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

/// The processes of the machines in `folder`.
fn processes(folder: &Path) -> BTreeSet<u32> {
    let script = format!("{FIND}find_programs \"$1\" \"$2\"");
    let found = Command::new("sh")
        .args(["-c", &script, "find"])
        .args(halves(folder))
        .output()
        .map(|found| String::from_utf8_lossy(&found.stdout).into_owned())
        .unwrap_or_default();
    found
        .lines()
        .filter_map(|pid| pid.parse().ok())
        .filter(|pid| *pid != std::process::id())
        .collect()
}

/// Copies a machine's folder whole. The sockets in it are left behind, as
/// what answers on them is.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (kind, into) = (entry.file_type()?, to.join(entry.file_name()));
        if kind.is_dir() {
            copy(&entry.path(), &into)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &into)?;
        } else if kind.is_symlink() {
            #[cfg(unix)] // out of scope on Windows: holding sandboxes
            std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, &into)?;
        }
    }
    Ok(())
}

fn not_what_was_asked(answer: &Answer) -> ! {
    unreachable!("the pretend provider answered {answer:?}")
}

#[async_trait]
impl SandboxProvider for Folders {
    fn facts(&self) -> Facts {
        self.rules().facts().clone()
    }

    async fn check(&self) -> Result<Account, ProviderError> {
        self.shared.ask(&Call::List)?;
        Ok(Account {
            label: "pretend".into(),
        })
    }

    async fn list(&self) -> Result<Listing, ProviderError> {
        match self.shared.ask(&Call::List)? {
            Answer::Listing(listing) => Ok(listing),
            other => not_what_was_asked(&other),
        }
    }

    async fn create(
        &self,
        name: &MachineName,
        from: &From,
        size: Size,
    ) -> Result<Machine, ProviderError> {
        let call = Call::Create {
            name: name.clone(),
            from: from.clone(),
            size,
        };
        match self.shared.ask(&call)? {
            Answer::Machine(machine) => Ok(machine),
            other => not_what_was_asked(&other),
        }
    }

    async fn start(&self, id: &MachineRef, size: Size) -> Result<(), ProviderError> {
        let id = id.clone();
        self.shared.ask(&Call::Start { id, size }).map(drop)
    }

    async fn stop(&self, id: &MachineRef) -> Result<(), ProviderError> {
        self.shared.ask(&Call::Stop { id: id.clone() }).map(drop)
    }

    async fn delete(&self, id: &MachineRef) -> Result<(), ProviderError> {
        self.shared.ask(&Call::Delete { id: id.clone() }).map(drop)
    }

    async fn set_deadline(&self, id: &MachineRef, from_now: Duration) -> Result<(), ProviderError> {
        let id = id.clone();
        let call = Call::SetDeadline { id, from_now };
        self.shared.ask(&call).map(drop)
    }

    async fn run(
        &self,
        id: &MachineRef,
        script: &str,
        input: &[u8],
    ) -> Result<RunOutput, ProviderError> {
        self.shared.ask(&Call::Run { id: id.clone() })?;
        let (shared, id) = (self.shared.clone(), id.clone());
        let (script, input) = (script.to_owned(), input.to_owned());
        let (done, answer) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let _ = done.send(shared.run(&id, &script, &input));
        });
        let answer = answer.await;
        let answering = self.rules().traits().answering;
        tokio::time::sleep(answering).await;
        match answer {
            Ok(Ok(ran)) => Ok(ran),
            Ok(Err(error)) => Err(ProviderError::busy(error.to_string())),
            Err(_) => Err(ProviderError::Gone),
        }
    }

    async fn save_copy(
        &self,
        id: &MachineRef,
        name: &CopyName,
    ) -> Result<SavedCopy, ProviderError> {
        let (id, name) = (id.clone(), name.clone());
        match self.shared.ask(&Call::SaveCopy { id, name })? {
            Answer::Copy(copy) => Ok(copy),
            other => not_what_was_asked(&other),
        }
    }

    async fn delete_copy(&self, copy: &CopyRef) -> Result<(), ProviderError> {
        let id = copy.clone();
        self.shared.ask(&Call::DeleteCopy { id }).map(drop)
    }
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use super::*;

    fn is_alive(pid: u32) -> bool {
        let listed = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        // One that is dead may wait for its parent to ask after it.
        let state = String::from_utf8_lossy(&listed.stdout).trim().to_owned();
        !state.is_empty() && !state.starts_with('Z')
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_story_ended_from_outside_leaves_nothing_of_a_frozen_machine() {
        let dir = tempfile::tempdir().unwrap();
        let traits = Traits {
            stopping: Duration::ZERO,
            ..crate::like_e2b()
        };
        let machines = crate::stand_in::machines(dir.path(), traits);
        let size = machines.facts().default_size;
        let name = MachineName("amux-test".into());
        let made = machines.create(&name, &From::Base, size).await.unwrap();
        // Only the shell's command names the machine: the program it waits
        // for is the system's.
        let script = r#"sh -c 'sleep 300 & echo $! > inner; wait' "$PRETEND_MACHINE" >/dev/null 2>&1 &
echo $! > outer
while ! [ -s inner ]; do sleep 0.05; done"#;
        machines.run(&made.id, script, b"").await.unwrap();
        let home = machines.folder(&made.id).join("home");
        let started = ["outer", "inner"].map(|which| {
            let pid = std::fs::read_to_string(home.join(which)).unwrap();
            pid.trim().parse::<u32>().unwrap()
        });
        machines.stop(&made.id).await.unwrap();
        crate::stand_in::settled(&machines, &made.id.0).await;
        assert!(started.into_iter().all(is_alive), "it is only frozen");

        let mut story = Command::new("sleep").arg("300").spawn().unwrap();
        ends_with(story.id(), &machines.shared.root).unwrap();
        story.kill().unwrap();
        story.wait().unwrap();
        for _ in 0..200 {
            if !started.into_iter().any(is_alive) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let left = started.into_iter().filter(|pid| is_alive(*pid)).count();
        panic!("{left} of the machine's programs outlived the story");
    }
}
