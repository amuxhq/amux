//! A computer of a person's that holds sandboxes, with nothing of root's: its
//! `sudo` and what is found on it are made up, and what holds its machines is
//! the service every such computer runs, on a [`PretendHost`].

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, Weak};

use sandbox_providers::SandboxProvider;
use semver::Version;
use tempfile::TempDir;
use tokio::net::UnixListener;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use vm_core::{Amounts, Computer};
use vmd::{Config, Service};

use crate::pretend_host::{Has, PretendHost};

const GIB: u64 = 1 << 30;

/// What it has while no test says otherwise.
const FREE_DISK_GB: u64 = 310;

#[derive(Clone)]
pub struct PretendComputer(Arc<Shared>);

struct Shared {
    dir: TempDir,
    account: Account,
    facts: Mutex<Computer>,
    host: PretendHost,
    runtime: Handle,
    by_administrator: Mutex<bool>,
    version: Mutex<Version>,
    serving: Mutex<Option<JoinHandle<()>>>,
}

/// The account amux runs as there.
#[derive(Clone, Debug)]
pub struct Account {
    pub uid: u32,
    pub name: String,
    pub groups: Vec<String>,
}

/// How a computer's `sudo` takes being asked.
#[derive(Clone, Copy, Debug)]
pub enum Sudo {
    Missing,
    /// It asks for nothing.
    Free,
    /// It asks for this password.
    Asks(&'static str),
    /// It lets this account do nothing.
    DoesNotKnow,
}

impl Default for PretendComputer {
    fn default() -> Self {
        Self::new()
    }
}

impl PretendComputer {
    /// One with room for five sandboxes, whose account `ada` gets root by
    /// `sudo`, for `open sesame`.
    pub fn new() -> Self {
        let files = tempfile::tempdir().unwrap();
        let dir = files.path().to_owned();
        fs::create_dir_all(dir.join("root")).unwrap();
        for pipe in ["asks", "answers"] {
            let made = Command::new("mkfifo").arg(dir.join(pipe)).status();
            assert!(made.unwrap().success());
        }
        let facts = Computer {
            mac: None,
            is_x86_64: true,
            is_container: false,
            has_systemd: true,
            has_cgroup_2: true,
            runs_machines: true,
            is_a_machine: false,
            free_memory_mib: 58 << 10,
            all_memory_mib: 62 << 10,
            free_disk: FREE_DISK_GB * GIB,
            has_image: true,
        };
        let has = Has {
            memory_mib: facts.free_memory_mib,
            free_disk: facts.free_disk,
        };
        let computer = PretendComputer(Arc::new(Shared {
            account: Account {
                // Its service gives its socket to the account it is for.
                uid: fs::metadata(&dir).unwrap().uid(),
                name: "ada".to_owned(),
                groups: vec!["sudo".to_owned()],
            },
            facts: Mutex::new(facts),
            host: PretendHost::new(dir.join("m"), has),
            runtime: Handle::current(),
            by_administrator: Mutex::new(false),
            version: Mutex::new(Version::new(0, 0, 0)),
            serving: Mutex::default(),
            dir: files,
        }));
        computer.sudo(Sudo::Asks("open sesame"));
        let shared = Arc::downgrade(&computer.0);
        std::thread::spawn(move || is_asked(&shared, &dir));
        computer
    }

    pub fn account(&self) -> &Account {
        &self.0.account
    }

    pub fn host(&self) -> &PretendHost {
        &self.0.host
    }

    /// Where root keeps what it has.
    pub fn root(&self) -> PathBuf {
        self.0.dir.path().join("root")
    }

    /// What its service answers on.
    pub fn socket(&self) -> PathBuf {
        self.0.dir.path().join("vmd")
    }

    pub fn sudo_program(&self) -> PathBuf {
        self.0.dir.path().join("sudo")
    }

    /// Its machines, asked for on the service's own socket.
    pub fn machines(&self) -> Arc<dyn SandboxProvider> {
        crate::own_computer::at(self.socket().to_str().unwrap())
    }

    /// Has its `sudo` be this one from now on. What it lets through has root's
    /// side turn sandboxes on.
    pub fn sudo(&self, sudo: Sudo) {
        let (dir, account) = (self.0.dir.path().display(), self.account());
        let check = match sudo {
            Sudo::Missing => return drop(fs::remove_file(self.sudo_program())),
            Sudo::Free => String::new(),
            Sudo::Asks(password) => format!(
                "[ \"$2\" = -S ] || {{ echo 'sudo: a password is required' >&2; exit 1; }}\n\
                 printf '[sudo] password for {}: ' >&2\n\
                 read -r typed\n\
                 [ \"$typed\" = '{password}' ] || {{\n\
                 echo 'Sorry, try again.' >&2; echo 'sudo: no password was provided' >&2; exit 1; }}\n",
                account.name
            ),
            Sudo::DoesNotKnow => format!(
                "echo '{} is not in the sudoers file.' >&2; exit 1\n",
                account.name
            ),
        };
        let script = format!(
            "#!/bin/sh\n\
             printf '%s\\n' \"$*\" >> '{dir}/asked'\n\
             {check}\
             [ \"$3\" = true ] && exit 0\n\
             while [ $# -gt 1 ]; do\n\
             case \"$1\" in --memory) memory=$2 ;; --disk) disk=$2 ;; esac\n\
             shift\n\
             done\n\
             echo granted\n\
             echo \"$memory $disk\" > '{dir}/asks'\n\
             read -r _ < '{dir}/answers'\n",
        );
        let (to, new) = (self.sudo_program(), self.0.dir.path().join("sudo.new"));
        fs::write(&new, script).unwrap();
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(new, to).unwrap();
    }

    /// What is found on it, now.
    pub fn facts(&self) -> Computer {
        self.0.facts.lock().unwrap().clone()
    }

    /// How much of its disk is free from now on.
    pub fn has_free(&self, disk_gb: u64) {
        self.0.facts.lock().unwrap().free_disk = disk_gb * GIB;
        self.host().has().free_disk = disk_gb * GIB;
    }

    /// Everything its `sudo` was run with, a line for each time.
    pub fn asked(&self) -> String {
        fs::read_to_string(self.0.dir.path().join("asked")).unwrap_or_default()
    }

    /// Turns sandboxes on with `amounts`, as root does once somebody asked.
    pub fn turn_on(&self, amounts: Amounts) {
        let disk_bytes = u64::from(amounts.disk_gb) << 30;
        let config = Config {
            memory_mib: u64::from(amounts.memory_gb) << 10,
            disk_bytes,
            leave_free: self.facts().free_disk.saturating_sub(disk_bytes),
            network: [10, 213],
            image: "pretend".to_owned(),
            owner: self.account().uid,
            account: self.account().name.clone(),
            by_administrator: *self.0.by_administrator.lock().unwrap(),
            channel: "stable".to_owned(),
        };
        config.write(&self.root()).unwrap();
        self.start();
    }

    /// Whether an administrator set them up, or will, as its service finds it
    /// when it next starts, which is now where they are on.
    pub fn is_by_administrator(&self, by_administrator: bool) {
        *self.0.by_administrator.lock().unwrap() = by_administrator;
        if let Ok(config) = Config::read(&self.root()) {
            let config = Config {
                by_administrator,
                ..config
            };
            config.write(&self.root()).unwrap();
            self.start();
        }
    }

    /// Which amux root's part is, once it next starts.
    pub fn runs(&self, version: &str) {
        *self.0.version.lock().unwrap() = version.parse().unwrap();
    }

    /// Starts the service, in place of one that runs. The machines there are
    /// go on, as they do when it is killed.
    pub fn start(&self) {
        let (host, version) = (self.host().clone(), self.0.version.lock().unwrap().clone());
        let (root, socket) = (self.root(), self.socket());
        let mut serving = self.0.serving.lock().unwrap();
        if let Some(before) = serving.take() {
            before.abort();
        }
        let _on = self.0.runtime.enter();
        let listener = vmd::listen_on(&socket, self.account().uid).unwrap();
        *serving = Some(self.0.runtime.spawn(async move {
            if let Err(error) = serve(host, root, socket, listener, version).await {
                eprintln!("the pretend computer's service ended: {error:#}");
            }
        }));
    }

    /// Has somebody be at work on its sandboxes until what this answers goes.
    pub fn at_work(&self) -> fs::File {
        let lock = fs::File::create(self.root().join(vm_core::AT_WORK)).unwrap();
        lock.lock().unwrap();
        lock
    }

    /// Everything root had there goes, by an administrator's hand.
    pub fn turn_off(&self) {
        let (root, account) = (self.root(), &self.account().name);
        vmd::Host::begin_turning_off(self.host(), &root, account).unwrap();
    }

    /// Whether sandboxes are on, or not yet all gone.
    pub fn holds_any(&self) -> bool {
        self.socket().exists()
    }

    /// Ends all of it, for a story that holds it in more places than it can
    /// drop.
    pub fn end(&self) {
        self.0.end();
    }
}

impl Shared {
    fn end(&self) {
        if let Some(serving) = self.serving.lock().unwrap().take() {
            serving.abort();
        }
        self.host.end();
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        self.end();
    }
}

/// Turns sandboxes on each time `sudo` let somebody ask for them. It waits for
/// the next until the story's process ends.
fn is_asked(computer: &Weak<Shared>, dir: &Path) {
    while let Ok(asked) = fs::read_to_string(dir.join("asks")) {
        let mut gb = asked.split_whitespace().map(|gb| gb.parse().unwrap());
        let (Some(memory_gb), Some(disk_gb), Some(computer)) =
            (gb.next(), gb.next(), computer.upgrade())
        else {
            return;
        };
        PretendComputer(computer).turn_on(Amounts { memory_gb, disk_gb });
        fs::write(dir.join("answers"), "\n").unwrap();
    }
}

/// Holds the machines in `root` until they are turned off, and clears them up
/// then.
async fn serve(
    host: PretendHost,
    root: PathBuf,
    socket: PathBuf,
    listener: UnixListener,
    version: Version,
) -> anyhow::Result<()> {
    let (at, on) = (root.clone(), Arc::new(host.clone()));
    let open = move || Service::open(&at, "pretend".to_owned(), |_, _| Ok(on));
    let service = tokio::task::spawn_blocking(open).await??;
    tokio::select! {
        answered = vmd::answer_on(listener, service.clone(), version) => answered?,
        () = host.over() => {}
    }
    let clear_up = move || {
        for name in service.names() {
            let deleted = service.delete(&name);
            deleted.map_err(|error| anyhow::anyhow!("{name}: {error:?}"))?;
        }
        fs::remove_dir_all(root.join("store"))?;
        fs::remove_file(root.join("config.json"))?;
        Ok(fs::remove_file(&socket)?)
    };
    tokio::task::spawn_blocking(clear_up).await?
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use provider_fakes::dispatch::{Plan, install, program};
    use sandbox_core::provider::{From, MachineName, MachineRef, Power, ProviderError, Size};

    use super::*;
    use crate::checks::{Bench, check};

    const AMOUNTS: Amounts = Amounts {
        memory_gb: 40,
        disk_gb: 300,
    };

    fn computer() -> PretendComputer {
        let computer = PretendComputer::new();
        let fake = provider_fakes::binaries::path("fake-provider");
        let socat = program(&computer.0.dir.path().join("m/bin"), "socat");
        install(&fake, &socat, &Plan::Socat).unwrap();
        computer
    }

    const GB_8: Size = Size {
        cpus: 2,
        memory_gb: 8,
    };

    /// Waits until the machine called `name` is `wanted`.
    async fn comes_to(machines: &dyn SandboxProvider, name: &MachineName, wanted: Power) {
        let mut last = None;
        for _ in 0..200 {
            let all = machines.list().await.unwrap();
            last = all.machine(name).map(|machine| machine.power);
            if last == Some(wanted) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("it was {last:?}, never {wanted:?}");
    }

    /// Makes the machine numbered `number`, and waits until it runs.
    async fn makes(machines: &dyn SandboxProvider, number: u8) -> (MachineName, MachineRef) {
        let name = MachineName::new("test-0", &[number; 16], u32::from(number));
        let made = loop {
            match machines.create(&name, &From::Base, GB_8, "").await {
                // Its image is only just there.
                Err(ProviderError::Busy { .. }) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                made => break made.unwrap(),
            }
        };
        comes_to(machines, &name, Power::Running).await;
        (name, made.id)
    }

    async fn says(machines: &dyn SandboxProvider, id: &MachineRef, script: &str) -> String {
        let ran = machines.run(id, script, b"").await.unwrap();
        String::from_utf8(ran.stdout).unwrap().trim().to_owned()
    }

    /// Its service is killed and started as often as it is updated. Its
    /// machines never notice, awake or asleep.
    #[tokio::test(flavor = "multi_thread")]
    async fn machines_go_on_while_the_service_starts_again() {
        let computer = computer();
        computer.turn_on(AMOUNTS);
        let machines = computer.machines();
        let (awake, runs) = makes(&*machines, 1).await;
        let (asleep, sleeps) = makes(&*machines, 2).await;
        let left = "nohup sleep 900 >/dev/null 2>&1 & echo $!";
        let running = says(&*machines, &runs, left).await;
        let still = says(&*machines, &sleeps, left).await;
        machines.stop(&sleeps).await.unwrap();
        comes_to(&*machines, &asleep, Power::Asleep).await;

        computer.start();
        comes_to(&*machines, &awake, Power::Running).await;
        comes_to(&*machines, &asleep, Power::Asleep).await;
        let look = |pid: &str| format!("kill -0 {pid} && echo runs");
        assert_eq!(says(&*machines, &runs, &look(&running)).await, "runs");
        machines.start(&sleeps, GB_8).await.unwrap();
        comes_to(&*machines, &asleep, Power::Running).await;
        assert_eq!(says(&*machines, &sleeps, &look(&still)).await, "runs");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_real_service_does_what_a_provider_must() {
        let computer = computer();
        computer.turn_on(AMOUNTS);
        let bench = Bench {
            mark: "test-0".into(),
            patience: Duration::from_secs(20),
            look: Duration::from_millis(50),
            real: false,
        };
        let found = check(&*computer.machines(), &bench).await;
        assert_eq!(found.wrong(), 0, "{found}");
    }
}
