//! A computer of a person's that holds sandboxes, with nothing of root's: its
//! `sudo` and what is found on it are made up, and what holds its machines is
//! the service every such computer runs, on a [`PretendHost`].

use std::convert::Infallible;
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
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tonic::Status;
use tonic::body::Body;
use tonic::codegen::http;
use tonic::service::Routes;
use tonic::transport::Server;
use vm_core::{Amounts, Computer};
use vmd::{Config, Service};

use crate::own_computer::Socket;
use crate::pretend_host::{Has, PretendHost};
use crate::programs::lock;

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
            all_memory_mib: 62 << 10,
            free_disk: FREE_DISK_GB * GIB,
        };
        let has = Has {
            all_memory_mib: facts.all_memory_mib,
            memory_mib: 58 << 10,
            pressure: vm_core::Pressure::None,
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

    /// Whether somebody looks at a machine there, from here on. The service
    /// tells nobody, so what is asked of it passes by here.
    pub fn is_looked_at(&self) -> watch::Receiver<bool> {
        let (socket, service) = (self.socket(), self.0.dir.path().join("service"));
        fs::rename(&socket, &service).unwrap();
        let (tell, is_looked_at) = watch::channel(false);
        let tell = Arc::new(tell);
        let passes = tower::service_fn(move |request: http::Request<Body>| {
            let (service, tell) = (Socket(service.clone()), tell.clone());
            async move {
                let looks = request.uri().path().ends_with("/HoldMachine");
                let answer = service.send(request).await;
                if looks && answer.is_ok() {
                    tell.send_replace(true);
                }
                Ok::<_, Infallible>(answer.unwrap_or_else(Status::into_http))
            }
        });
        let _on = self.0.runtime.enter();
        let listener = vmd::listen_on(&socket, self.account().uid).unwrap();
        let incoming = futures_util::stream::unfold(listener, |listener| async move {
            Some((listener.accept().await.map(|(stream, _)| stream), listener))
        });
        let door = Server::builder()
            .layer(tower::layer::layer_fn(move |_| passes.clone()))
            .add_routes(Routes::default());
        self.0.runtime.spawn(door.serve_with_incoming(incoming));
        is_looked_at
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
        if let Some(serving) = lock(&self.serving).take() {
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

    /// amux was updated to one with a newer image, on a computer with no
    /// network. A machine that sleeps wakes, and a new one is made, with what
    /// is there.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_newer_image_that_does_not_come_keeps_nobody_waiting() {
        let computer = computer();
        computer.turn_on(AMOUNTS);
        let machines = computer.machines();
        let (name, id) = makes(&*machines, 1).await;
        machines.stop(&id).await.unwrap();
        comes_to(&*machines, &name, Power::Asleep).await;

        for problem in ["", "There is no network."] {
            computer.host().prepares(Some(wire::MachinesPreparing {
                downloaded_percent: None,
                problem: problem.to_owned(),
            }));
            computer.start();
            let (mut calls, _) = crate::own_computer::calls(computer.socket().to_str().unwrap());
            let ready = async {
                loop {
                    let told = calls.describe_machines(wire::DescribeMachinesRequest {});
                    if told.await.unwrap().into_inner().preparing.is_none() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            };
            let waited = tokio::time::timeout(Duration::from_secs(20), ready).await;
            waited.expect("it is ready with what it has");
            machines.start(&id, GB_8).await.unwrap();
            comes_to(&*machines, &name, Power::Running).await;
            machines.stop(&id).await.unwrap();
            comes_to(&*machines, &name, Power::Asleep).await;
        }
        makes(&*machines, 2).await;
    }

    fn gb(memory_gb: u32, disk_gb: u32) -> Amounts {
        Amounts { memory_gb, disk_gb }
    }

    const GIB_IN_MIB: u64 = 1024;

    /// What one has now decides, and not the size it may grow to.
    #[tokio::test(flavor = "multi_thread")]
    async fn as_many_are_awake_as_fit_by_what_they_have() {
        let computer = computer();
        computer.turn_on(gb(16, 300));
        let machines = computer.machines();
        for number in 1..=5 {
            makes(&*machines, number).await;
        }
        let one_more = |number: u8| {
            let name = MachineName::new("test-0", &[number; 16], u32::from(number));
            let machines = machines.clone();
            async move { machines.create(&name, &From::Base, GB_8, "").await }
        };
        let Err(ProviderError::TooManyAwake { said }) = one_more(6).await else {
            panic!("five that may each need two and one that grows to eight are all that fit");
        };
        assert!(said.contains("16 GB"), "{said}");
        // They have been awake for a while, and use half of that.
        computer.start();
        let (sixth, _) = makes(&*machines, 6).await;
        computer.host().has_memory(&sixth.0, 7 * GIB_IN_MIB, 0);
        let refused = one_more(7).await;
        assert!(matches!(refused, Err(ProviderError::TooManyAwake { .. })));
    }

    /// A machine is made well before it starts.
    #[tokio::test(flavor = "multi_thread")]
    async fn what_a_machine_is_said_to_have_holds_from_before_it_starts() {
        let computer = computer();
        computer.turn_on(AMOUNTS);
        let name = MachineName::new("test-0", &[1; 16], 1);
        computer.host().has_memory(&name.0, 3 * GIB_IN_MIB, 0);
        computer.host().has_disk(&name.0, 23 * GIB);
        makes(&*computer.machines(), 1).await;
        let (mut calls, _) = crate::own_computer::calls(computer.socket().to_str().unwrap());
        let is_so = async {
            loop {
                let told = calls.list_machines(wire::ListMachinesRequest {});
                let told = told.await.unwrap().into_inner();
                let held = &told.machines[0];
                if (held.held_memory_mib, held.held_disk_bytes) == (3 * GIB_IN_MIB, 23 * GIB) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let waited = tokio::time::timeout(Duration::from_secs(20), is_so).await;
        waited.expect("it has what was said");
    }

    /// Has two machines that have been awake for a while, with `gb` for both.
    async fn two(computer: &PretendComputer, memory_gb: u32) -> [(MachineName, MachineRef); 2] {
        computer.turn_on(gb(memory_gb, 300));
        let machines = computer.machines();
        let two = [makes(&*machines, 1).await, makes(&*machines, 2).await];
        computer.start();
        for (name, _) in &two {
            comes_to(&*machines, name, Power::Running).await;
        }
        two
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_that_grows_has_an_idle_one_sleep_early() {
        let computer = computer();
        // As the amux in a machine does once nothing goes on there.
        let amux = computer.0.dir.path().join("m/bin/amux");
        let sleeps = "#!/bin/sh\necho sleep | socat - VSOCK-CONNECT:2:1025\n";
        fs::write(&amux, sleeps).unwrap();
        fs::set_permissions(&amux, fs::Permissions::from_mode(0o755)).unwrap();
        let [(grows, _), (idles, _)] = two(&computer, 10).await;
        let machines = computer.machines();
        computer.host().has_memory(&grows.0, 3 * GIB_IN_MIB, 100);
        comes_to(&*machines, &idles, Power::Asleep).await;
        comes_to(&*machines, &grows, Power::Running).await;
    }

    /// Both are at work, and grow past what there is. The faster one is stopped
    /// where it is, unless somebody looks at it, and goes on there once the
    /// other sleeps.
    #[tokio::test(flavor = "multi_thread")]
    async fn one_stopped_for_want_of_memory_goes_on_by_itself() {
        for is_watched in [false, true] {
            let computer = computer();
            let [slow, fast] = two(&computer, 15).await;
            let machines = computer.machines();
            let (stops, stays) = match is_watched {
                false => (&fast, &slow),
                true => (&slow, &fast),
            };
            let watching = is_watched.then(|| {
                let (machines, name) = (machines.clone(), fast.0.clone());
                tokio::spawn(async move { machines.watch(&name).await })
            });
            let left = "nohup sleep 900 >/dev/null 2>&1 & echo $!";
            let pid = says(&*machines, &stops.1, left).await;
            if is_watched {
                // Until it is heard that somebody looks.
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            computer.host().has_memory(&slow.0.0, 7 * GIB_IN_MIB, 50);
            computer
                .host()
                .has_memory(&fast.0.0, 7 * GIB_IN_MIB + 100, 100);
            comes_to(&*machines, &stops.0, Power::Paused).await;
            comes_to(&*machines, &stays.0, Power::Running).await;

            machines.stop(&stays.1).await.unwrap();
            comes_to(&*machines, &stays.0, Power::Asleep).await;
            let all = machines.list().await.unwrap();
            let still = all.machine(&stops.0).unwrap().power;
            assert_eq!(still, Power::Paused, "it would come and go");
            // A minute later.
            let paused = computer.root().join("store/machines").join(&stops.0.0);
            let paused = fs::File::options().write(true).open(paused.join("paused"));
            let before = std::time::SystemTime::now() - Duration::from_secs(61);
            paused.unwrap().set_modified(before).unwrap();
            comes_to(&*machines, &stops.0, Power::Running).await;
            let look = format!("kill -0 {pid} && echo runs");
            assert_eq!(says(&*machines, &stops.1, &look).await, "runs");
            if let Some(watching) = watching {
                watching.abort();
            }
        }
    }

    /// Only what sandboxes have counts, and never what else is on the disk.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_disk_they_may_use_goes_both_ways() {
        let computer = computer();
        computer.turn_on(gb(8, 100));
        let machines = computer.machines();
        let (name, _) = makes(&*machines, 1).await;
        computer.host().has_disk(&name.0, 30 * GIB);
        computer.has_free(200);
        let (mut calls, mut root) = crate::own_computer::calls(computer.socket().to_str().unwrap());
        // It looks at the disk of one that is awake each second.
        let told = loop {
            let told = calls.describe_machines(wire::DescribeMachinesRequest {});
            let told = told.await.unwrap().into_inner();
            if told.used_disk_bytes >= 30 * GIB {
                break told;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        assert_eq!(told.used_disk_bytes >> 30, 30);
        assert_eq!((told.short_disk_bytes, told.wanted_free_bytes), (0, 0));
        let mut give = async |disk_gb: u64| {
            let limits = Some(wire::MachineLimits {
                memory_mib: 8 << 10,
                disk_bytes: disk_gb * GIB,
            });
            let given = root.set_machine_limits(wire::SetMachineLimitsRequest { limits });
            given
                .await
                .map(drop)
                .map_err(|why| why.message().to_owned())
        };
        assert!(give(25).await.unwrap_err().contains("30 GB"));
        give(60).await.unwrap();
        // Somebody's own films.
        computer.has_free(40);
        let told = calls.describe_machines(wire::DescribeMachinesRequest {});
        let told = told.await.unwrap().into_inner();
        assert_eq!(told.used_disk_bytes >> 30, 30);
        assert!(told.short_disk_bytes > 0 && told.wanted_free_bytes > 10 * GIB);
        comes_to(&*machines, &name, Power::Asleep).await;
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
