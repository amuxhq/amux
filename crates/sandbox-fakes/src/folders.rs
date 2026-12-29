//! The pretend provider's machines, which are real daemons ([`crate::programs`]).
//! Asleep they are stopped where they are, and with their memory gone they are
//! killed, which is what a power cut is to them: what was not written is lost.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef,
    ProviderError, RunOutput, SavedCopy, Size,
};
use sandbox_providers::SandboxProvider;

pub use crate::programs::Inside;
use crate::programs::{Programs, copy, lock};
use crate::rules::{Answer, Call, Effect, Rules, Traits};

/// The command a machine puts itself to sleep with, and the one it keeps
/// itself up with. Each leaves a mark in the machine's folder, which its
/// keeper finds.
pub const SLEEP: &str = "touch \"$PRETEND_MACHINE/sleep\"";
pub const STAY_AWAKE: &str = "echo >> \"$PRETEND_MACHINE/stayed\"";
/// How often a keeper looks for what happens by itself.
const LOOK: Duration = Duration::from_millis(50);

/// The pretend provider, keeping its machines under one folder. All of them
/// end with it.
pub struct Folders {
    shared: Arc<Shared>,
    watching: Mutex<Option<std::thread::JoinHandle<()>>>,
}

struct Shared {
    programs: Programs,
    from: Instant,
    rules: Mutex<Rules>,
    /// Which boot each machine is on.
    boots: Mutex<BTreeMap<MachineRef, u32>>,
    ended: std::sync::atomic::AtomicBool,
}

impl Folders {
    /// `root` is short: a socket's path has little room on a Mac.
    pub fn new(root: PathBuf, traits: Traits, inside: Inside) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            programs: Programs::new(&root, inside)?,
            from: Instant::now(),
            rules: Mutex::new(Rules::new(traits)),
            boots: Mutex::default(),
            ended: false.into(),
        });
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
        self.shared.programs.signal(&self.shared.folder(id), "KILL");
    }

    /// Puts a sleeping machine's disk back to what it was when `copy` was
    /// taken of it with [`Folders::keep_disk`].
    pub fn put_back(&self, id: &MachineRef, disk: &Path) {
        let _rules = self.rules();
        let folder = self.shared.folder(id);
        self.shared.programs.signal(&folder, "KILL");
        std::fs::remove_dir_all(&folder).expect("the machine's folder goes");
        copy(disk, &folder).expect("the disk is put back");
    }

    /// The machine's disk as it is, kept beside the machines.
    pub fn keep_disk(&self, id: &MachineRef) -> PathBuf {
        let kept = self.shared.programs.root().join(format!("kept-{}", id.0));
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
        if let Some(watching) = lock(&self.watching).take() {
            let _ = watching.join();
        }
        let boots = lock(&self.shared.boots);
        let machines = boots.keys().map(|id| self.shared.folder(id));
        self.shared.programs.end(machines);
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        self.end();
    }
}

impl Shared {
    fn folder(&self, id: &MachineRef) -> PathBuf {
        self.programs.root().join(&id.0)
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
                Effect::Make { id, from: None } => self.programs.make(&self.folder(id)),
                Effect::Make {
                    id,
                    from: Some(from),
                } => copy(&self.programs.root().join(&from.0), &self.folder(id)),
                Effect::Freeze { id } => {
                    self.programs.signal(&self.folder(id), "STOP");
                    Ok(())
                }
                Effect::Thaw { id } => {
                    self.programs.signal(&self.folder(id), "CONT");
                    Ok(())
                }
                Effect::Kill { id } => {
                    self.programs.signal(&self.folder(id), "KILL");
                    Ok(())
                }
                Effect::Boot { id, boot } => {
                    self.boots.lock().unwrap().insert(id.clone(), *boot);
                    Ok(())
                }
                Effect::Stock { id } => {
                    let folder = self.folder(id);
                    std::fs::rename(&folder, self.aside(id))
                        .and_then(|()| self.programs.make(&folder))
                }
                Effect::Restore { id } => self.restore(id),
                Effect::Erase { id } => {
                    self.boots.lock().unwrap().remove(id);
                    let _ = std::fs::remove_dir_all(self.aside(id));
                    self.programs.erase(&self.folder(id))
                }
                Effect::Copy { id, copy: to } => {
                    copy(&self.folder(id), &self.programs.root().join(&to.0))
                }
                Effect::EraseCopy { copy } => {
                    std::fs::remove_dir_all(self.programs.root().join(&copy.0))
                }
            };
            if let Err(error) = done {
                panic!("the pretend provider could not {effect:?}: {error}");
            }
        }
    }

    /// Where a machine's disk is while a stock machine stands in for it.
    fn aside(&self, id: &MachineRef) -> PathBuf {
        self.programs.root().join(format!("aside-{}", id.0))
    }

    /// What ran on the stock machine is gone with it.
    fn restore(&self, id: &MachineRef) -> io::Result<()> {
        let folder = self.folder(id);
        self.programs.erase(&folder)?;
        std::fs::rename(self.aside(id), &folder)
    }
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
        repository: &str,
    ) -> Result<Machine, ProviderError> {
        let call = Call::Create {
            name: name.clone(),
            from: from.clone(),
            size,
            repository: repository.to_owned(),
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
            let boot = shared.boots.lock().unwrap().get(&id).copied();
            let boot = format!("{}-{}", id.0, boot.unwrap_or(1));
            let folder = shared.folder(&id);
            let ran = shared
                .programs
                .run(&folder, &boot, &script, &input, || false);
            let _ = done.send(ran);
        });
        let answer = answer.await;
        // A story may change how long that is while it goes by.
        let ran = Instant::now();
        while ran.elapsed() < self.rules().traits().answering {
            tokio::time::sleep(LOOK).await;
        }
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
    use std::process::Command;

    use super::*;
    use crate::programs::ends_with;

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
        let made = machines.create(&name, &From::Base, size, "").await.unwrap();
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
        ends_with(story.id(), machines.shared.programs.root()).unwrap();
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
