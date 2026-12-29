//! This machine as a place for its person's sandboxes: whether it can hold
//! any, what to offer them of it, and how those it has are doing. It says so
//! on its own entry, so every device of the person's shows the same.
//!
//! All of it is found out without root. What root does when somebody turns
//! sandboxes on is `crates/vmd`'s, and what it leaves for this to read is
//! [`vm_core::State`].

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use agent_dir::local_socket;
use tokio::process::Command;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tonic::Status;
use tonic::transport::{Channel, Endpoint};
use vm_core::{Root, Server, Stage, State};
use wire::sandbox_server::Standing;
use wire::{
    DescribeMachinesRequest, ListMachinesRequest, MachinePower, RootAccess, SandboxServer,
    SandboxesHeld, SandboxesOffered,
};

use crate::runtime::ProfileRuntime;

mod change;
mod hand_over;
#[cfg(all(unix, feature = "testing"))] // out of scope on Windows: holding sandboxes
pub mod pretend;
mod set_up;

pub use set_up::GRANTED;

const GIB: u64 = 1 << 30;
/// How often it looks while sandboxes are being set up or got ready, which
/// somebody may be watching.
const WHILE_UNDER_WAY: Duration = Duration::from_secs(1);
/// How long what the machine has free is taken to be so, while sandboxes stand
/// as they did: an offer that moved with every program that starts would be new
/// to every device each time.
const FACTS_FOR: Duration = Duration::from_secs(5 * 60);
const SUDO_PATIENCE: Duration = Duration::from_secs(10);

/// Where the parts of it are.
#[derive(Clone, Debug)]
pub struct Places {
    /// Where root keeps what sandboxes have, and says how they stand.
    pub root: PathBuf,
    /// What the root service answers on.
    pub socket: PathBuf,
    pub sudo: String,
    /// The channel this machine's amux follows, whose releases root's part
    /// takes too.
    pub channel: String,
    /// How often it looks when nothing is under way.
    pub look_every: Duration,
    /// Sandboxes here are this daemon's own to turn on.
    pub own: Option<Own>,
    /// A test's own server, in place of the machine it runs on.
    #[cfg(all(unix, feature = "testing"))] // out of scope on Windows: holding sandboxes
    pub pretend: Option<(std::sync::Arc<Mutex<Server>>, Account)>,
}

/// Sandboxes that no root is needed for, as on a Mac: whoever starts the
/// daemon holds them beside it, and turns them on when it is asked.
#[derive(Clone)]
pub struct Own {
    pub has_image: bool,
    #[allow(clippy::type_complexity)]
    pub turn_on: std::sync::Arc<dyn Fn(vm_core::Amounts) -> std::io::Result<()> + Send + Sync>,
}

impl std::fmt::Debug for Own {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("Own").field("has_image", &self.has_image)).finish_non_exhaustive()
    }
}

impl Places {
    /// This machine's, where it is a kind that can hold sandboxes at all.
    pub fn here(channel: &str) -> Option<Self> {
        cfg!(target_os = "linux").then(|| Places {
            root: vm_core::ROOT.into(),
            socket: vm_core::SOCKET.into(),
            sudo: "sudo".to_owned(),
            channel: channel.to_owned(),
            look_every: Duration::from_secs(15),
            own: None,
            #[cfg(all(unix, feature = "testing"))] // out of scope on Windows: holding sandboxes
            pretend: None,
        })
    }
}

impl Places {
    /// Those of sandboxes that this daemon holds itself.
    pub fn own(root: PathBuf, socket: PathBuf, own: Own) -> Self {
        Places {
            root,
            socket,
            sudo: String::new(),
            channel: String::new(),
            look_every: Duration::from_secs(15),
            own: Some(own),
            #[cfg(all(unix, feature = "testing"))] // out of scope on Windows: holding sandboxes
            pretend: None,
        }
    }
}

/// What is known of this machine as a place for sandboxes, while it is
/// followed as one.
#[derive(Default)]
pub(crate) struct OwnServer {
    said: Mutex<Option<SandboxServer>>,
    /// The account, and how it gets root, once both were found out.
    may: Mutex<Option<(Account, Root)>>,
    /// Has it looked at again now.
    ring: Notify,
    /// One is set up at a time.
    setting_up: tokio::sync::Mutex<()>,
}

impl Places {
    fn look(&self) -> Server {
        #[cfg(all(unix, feature = "testing"))] // out of scope on Windows: holding sandboxes
        if let Some((server, _)) = &self.pretend {
            return server.lock().unwrap().clone();
        }
        match &self.own {
            Some(own) => Server {
                has_image: own.has_image,
                ..facts()
            },
            None => facts(),
        }
    }

    async fn account(&self) -> std::io::Result<Account> {
        #[cfg(all(unix, feature = "testing"))] // out of scope on Windows: holding sandboxes
        if let Some((_, account)) = &self.pretend {
            return Ok(account.clone());
        }
        Account::this().await
    }
}

/// The account amux runs as.
#[derive(Clone, Debug)]
pub struct Account {
    pub uid: u32,
    pub name: String,
    pub groups: Vec<String>,
}

impl Account {
    pub async fn this() -> std::io::Result<Self> {
        let id = async |asked: &str| {
            let told = Command::new("id").arg(asked).output().await?;
            std::io::Result::Ok(String::from_utf8_lossy(&told.stdout).trim().to_owned())
        };
        Ok(Account {
            uid: id("-u").await?.parse().map_err(std::io::Error::other)?,
            name: id("-un").await?,
            groups: id("-nG")
                .await?
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        })
    }

    /// How it gets root. `sudo` is asked only where it may know the account:
    /// it writes to the administrator about one it doesn't.
    pub async fn root(&self, sudo: &str) -> Root {
        if self.uid == 0 {
            return Root::Free;
        }
        if !vm_core::may_sudo(self.groups.iter().map(String::as_str)) {
            return Root::Somebody;
        }
        let asked = Command::new(sudo)
            // Not whether it remembers a password somebody just typed.
            .args(["-k", "-n", "true"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status();
        match tokio::time::timeout(SUDO_PATIENCE, asked).await {
            Ok(Ok(status)) if status.success() => Root::Free,
            Ok(Err(_)) => Root::Somebody,
            _ => Root::Password,
        }
    }
}

/// What this Mac has.
#[cfg(target_os = "macos")]
pub fn facts() -> Server {
    let number = |name: &str| -> u64 {
        let told = std::process::Command::new("sysctl")
            .args(["-n", name])
            .output();
        let told = told.map(|told| String::from_utf8_lossy(&told.stdout).trim().parse());
        told.ok().and_then(Result::ok).unwrap_or(0)
    };
    let all_memory_mib = os::system::total_memory_bytes().unwrap_or(0) >> 20;
    let version = os::system::version().unwrap_or_default();
    let major = version
        .split('.')
        .next()
        .and_then(|major| major.parse().ok());
    Server {
        mac: Some(vm_core::Mac {
            is_apple_silicon: cfg!(target_arch = "aarch64"),
            is_new_enough: major.unwrap_or(0) >= 15,
        }),
        is_x86_64: false,
        is_container: false,
        has_systemd: false,
        has_cgroup_2: false,
        runs_machines: number("kern.hv_support") == 1,
        is_a_machine: false,
        // What macOS itself goes by when it asks programs for memory back.
        free_memory_mib: all_memory_mib * number("kern.memorystatus_level") / 100,
        all_memory_mib,
        free_disk: os::fs::free_space(Path::new("/System/Volumes/Data")).unwrap_or(0),
        has_image: false,
    }
}

/// What this machine has, by what anybody on it may read.
#[cfg(not(target_os = "macos"))]
pub fn facts() -> Server {
    let read = |path| fs::read_to_string(path).unwrap_or_default();
    let is = |path| Path::new(path).exists();
    Server {
        mac: None,
        is_x86_64: cfg!(target_arch = "x86_64"),
        is_container: is("/run/systemd/container") || is("/.dockerenv"),
        has_systemd: is("/run/systemd/system"),
        has_cgroup_2: is("/sys/fs/cgroup/cgroup.controllers"),
        runs_machines: false,
        is_a_machine: false,
        free_memory_mib: 0,
        all_memory_mib: 0,
        free_disk: os::fs::free_space(Path::new("/var/lib")).unwrap_or(0),
        has_image: vm_core::image().is_some(),
    }
    .reading(&read("/proc/cpuinfo"), &read("/proc/meminfo"))
}

/// Whether somebody is setting sandboxes up in `root` now.
pub fn at_work(root: &Path) -> bool {
    fs::File::open(root.join(vm_core::AT_WORK))
        .is_ok_and(|lock| matches!(lock.try_lock_shared(), Err(fs::TryLockError::WouldBlock)))
}

/// What root wrote down of the sandboxes here, if anything. An error is that
/// it can't be told, which is not that there are none.
pub fn state(root: &Path) -> std::io::Result<Option<State>> {
    // Looked at first: a setup that ends in between has written how it ended.
    let at_work = at_work(root);
    let state = match fs::read(root.join(vm_core::STATE)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        state => state?,
    };
    let state: State = serde_json::from_slice(&state)?;
    Ok(Some(state.seen(at_work)))
}

/// A connection to the root service.
pub(crate) async fn service(socket: &Path) -> Result<Channel, Status> {
    if !socket.exists() {
        return Err(Status::failed_precondition(
            "Sandboxes aren't turned on for this server.",
        ));
    }
    let socket = socket.to_owned();
    Endpoint::from_static("http://amux-vmd")
        .connect_with_connector(tower::service_fn(move |_| {
            let socket = socket.clone();
            async move {
                let connected = local_socket::connect(&socket).await;
                connected.map(hyper_util::rt::TokioIo::new)
            }
        }))
        .await
        .map_err(|_| Status::unavailable("The server's sandboxes are starting."))
}

/// What new machines here begin as.
fn base() -> &'static str {
    let image = match cfg!(target_os = "macos") {
        true => vm_core::mac_image(),
        false => vm_core::image(),
    };
    image.unwrap_or_default()
}

/// What the root service says of itself, once it answers.
#[derive(Clone, Debug, Default)]
struct Doing {
    used_disk_gb: u32,
    awake: u32,
    preparing: Option<wire::MachinesPreparing>,
    version: String,
}

async fn doing(socket: &Path) -> Result<Doing, Status> {
    let mut calls = wire::machine_service_client(service(socket).await?);
    let told = calls.describe_machines(DescribeMachinesRequest {}).await?;
    let all = calls.list_machines(ListMachinesRequest {}).await?;
    let (told, all) = (told.into_inner(), all.into_inner());
    let awake = all.machines.iter().filter(|machine| {
        !matches!(
            machine.power(),
            MachinePower::Asleep | MachinePower::Broken | MachinePower::Unspecified
        )
    });
    Ok(Doing {
        used_disk_gb: told.used_disk_bytes.div_ceil(GIB) as u32,
        awake: awake.count() as u32,
        preparing: told.preparing,
        version: told.version,
    })
}

/// What there is of sandboxes on a server.
struct Found {
    state: Option<State>,
    /// None while its service doesn't answer.
    doing: Option<Doing>,
}

async fn found(places: &Places, account: &Account, state: Option<State>) -> Found {
    let is_on =
        matches!(&state, Some(state) if state.owner == account.uid && state.stage == Stage::On);
    let doing = match is_on {
        true => doing(&places.socket).await.ok(),
        false => None,
    };
    Found { state, doing }
}

/// How a server stands, from what was found on it.
fn standing(account: &Account, root: Root, server: &Server, found: Found) -> SandboxServer {
    let Found { state, doing } = found;
    let offered = |failed: String| match server.obstacle() {
        Some(why) => Standing::Cannot(why),
        None => {
            let amounts = server.suggest();
            Standing::Offered(SandboxesOffered {
                root: match root {
                    Root::Free => RootAccess::Free,
                    Root::Password => RootAccess::Password,
                    Root::Somebody => RootAccess::Administrator,
                } as i32,
                memory_gb: amounts.memory_gb,
                disk_gb: amounts.disk_gb,
                failed,
            })
        }
    };
    let standing = match state {
        None => offered(String::new()),
        Some(state) if state.owner != account.uid => match state.stage {
            Stage::Failed(_) => offered(String::new()),
            Stage::SettingUp | Stage::On => Standing::HeldFor(state.account),
        },
        Some(state) => {
            let held = |doing: Option<Doing>| {
                let is_ready = doing
                    .as_ref()
                    .is_some_and(|doing| doing.preparing.is_none());
                let doing = doing.unwrap_or_default();
                let preparing = doing.preparing.unwrap_or_default();
                Standing::Held(SandboxesHeld {
                    memory_gb: state.amounts.memory_gb,
                    disk_gb: state.amounts.disk_gb,
                    by_administrator: state.by_administrator,
                    getting_ready: !is_ready,
                    downloaded_percent: preparing.downloaded_percent,
                    problem: preparing.problem,
                    used_disk_gb: doing.used_disk_gb,
                    awake: doing.awake,
                    base: base().to_owned(),
                    ..SandboxesHeld::default()
                })
            };
            match state.stage {
                Stage::SettingUp => held(None),
                Stage::On => held(doing),
                Stage::Failed(why) => offered(why),
            }
        }
    };
    SandboxServer {
        account: account.name.clone(),
        standing: Some(standing),
        most_memory_gb: (server.all_memory_mib / 1024) as u32,
        free_disk_gb: (server.free_disk / GIB / 10 * 10) as u32,
    }
}

impl ProfileRuntime {
    /// Follows this machine as a place for sandboxes until the task is
    /// aborted; none on one that can't be.
    pub(crate) fn start_own_server(&self) -> Option<JoinHandle<()>> {
        let places = self.launch().own_server?;
        let (runtime, own) = (self.me(), self.own_server.clone());
        Some(tokio::spawn(async move {
            let account = match places.account().await {
                Ok(account) => account,
                Err(error) => {
                    tracing::warn!(%error, "the account amux runs as is not known");
                    return;
                }
            };
            let root = match places.own {
                Some(_) => Root::Free,
                None => account.root(&places.sudo).await,
            };
            *own.may.lock().unwrap() = Some((account.clone(), root));
            let (mut server, mut looked) = (places.look(), Instant::now());
            let mut handed_over: Option<Instant> = None;
            let mut stood = None;
            loop {
                let at_work = at_work(&places.root);
                let under_way = match state(&places.root) {
                    // Root is still clearing up after them, or has only just
                    // begun: what this server can do is told once it is done.
                    Ok(None) if at_work => true,
                    Ok(state) => {
                        // Sandboxes take their disk as they are turned on, and
                        // the system may be a while giving it back once they
                        // are off. Meanwhile there is too little for any.
                        let stands = Some((state.clone(), at_work));
                        let moved = stood != stands || server.obstacle().is_some();
                        if moved || looked.elapsed() > FACTS_FOR {
                            (server, looked) = (places.look(), Instant::now());
                            stood = stands;
                        }
                        let found = found(&places, &account, state).await;
                        let version = found.doing.as_ref().map(|doing| doing.version.clone());
                        let Some(me) = runtime.upgrade() else { return };
                        let under_way = me.server_is(&account, &server, found);
                        let amux = me.launch().install_path;
                        drop(me);
                        if let Some(there) = version
                            && handed_over.is_none_or(|at| at.elapsed() > hand_over::TRY_AGAIN)
                        {
                            match hand_over::hand_over(&places, &amux, &there).await {
                                Ok(true) => handed_over = Some(Instant::now()),
                                Ok(false) => {}
                                Err(error) => {
                                    handed_over = Some(Instant::now());
                                    tracing::info!("root's part stays amux {there}: {error:#}");
                                }
                            }
                        }
                        under_way
                    }
                    Err(error) => {
                        tracing::warn!(%error, "what sandboxes there are here can't be told");
                        false
                    }
                };
                let wait = match under_way {
                    true => WHILE_UNDER_WAY,
                    false => places.look_every,
                };
                tokio::select! {
                    () = own.ring.notified() => {}
                    () = tokio::time::sleep(wait) => {}
                }
            }
        }))
    }

    /// Says how this server stands, wherever that moved, and answers whether
    /// it is being got ready.
    fn server_is(&self, account: &Account, server: &Server, found: Found) -> bool {
        // An attempt may have found that it was wrong about root.
        let may = self.own_server.may.lock().unwrap().clone();
        let root = may.map_or(Root::Somebody, |(_, root)| root);
        let stage = found
            .state
            .as_ref()
            .filter(|state| state.owner == account.uid)
            .map(|state| &state.stage);
        // One that failed may be tried again, for whoever waits.
        let is_provider = match stage {
            Some(Stage::SettingUp | Stage::On) => Some(true),
            Some(Stage::Failed(_)) => None,
            None => Some(false),
        };
        let now = standing(account, root, server, found);
        let under_way = matches!(&now.standing, Some(Standing::Held(held)) if held.getting_ready);
        let before = self.own_server.said.lock().unwrap().replace(now.clone());
        if before.as_ref() != Some(&now) {
            self.tell_own_host();
        }
        if let Some(on) = is_provider {
            if !on {
                self.forget_sandboxes_here();
            }
            self.is_provider(on);
        }
        under_way
    }

    /// What this server says of itself on its own entry.
    pub(crate) fn server_said(&self) -> Option<SandboxServer> {
        self.own_server.said.lock().unwrap().clone()
    }
}

#[cfg(test)]
mod tests {
    use vm_core::Amounts;

    use super::*;

    fn account(uid: u32, groups: &[&str]) -> Account {
        Account {
            uid,
            name: "ada".to_owned(),
            groups: groups.iter().map(|&group| group.to_owned()).collect(),
        }
    }

    fn server() -> Server {
        Server {
            mac: None,
            is_x86_64: true,
            is_container: false,
            has_systemd: true,
            has_cgroup_2: true,
            runs_machines: true,
            is_a_machine: false,
            free_memory_mib: 58 << 10,
            all_memory_mib: 62 << 10,
            free_disk: 314 * GIB,
            has_image: true,
        }
    }

    fn written(owner: u32, stage: Stage) -> State {
        State {
            owner,
            account: "grace".to_owned(),
            by_administrator: false,
            amounts: Amounts {
                memory_gb: 40,
                disk_gb: 150,
            },
            stage,
        }
    }

    fn stands(state: Option<State>, doing: Option<Doing>) -> Standing {
        let ada = account(1000, &[]);
        let told = standing(&ada, Root::Password, &server(), Found { state, doing });
        assert_eq!((told.most_memory_gb, told.free_disk_gb), (62, 310));
        told.standing.unwrap()
    }

    #[test]
    fn a_server_stands_as_root_wrote_it() {
        let offered = |failed: &str| {
            Standing::Offered(SandboxesOffered {
                root: RootAccess::Password as i32,
                memory_gb: 40,
                disk_gb: 150,
                failed: failed.to_owned(),
            })
        };
        assert_eq!(stands(None, None), offered(""));
        let failed = || Stage::Failed("no room".to_owned());
        assert_eq!(
            stands(Some(written(1000, failed())), None),
            offered("no room")
        );
        // What another account's try came to is not this one's to hear.
        assert_eq!(stands(Some(written(1001, failed())), None), offered(""));
        assert_eq!(
            stands(Some(written(1001, Stage::On)), None),
            Standing::HeldFor("grace".to_owned())
        );

        let held = |state, doing| match stands(Some(written(1000, state)), doing) {
            Standing::Held(held) => held,
            other => panic!("{other:?}"),
        };
        assert!(held(Stage::SettingUp, None).getting_ready);
        assert!(held(Stage::On, None).getting_ready, "it doesn't answer yet");
        let downloading = Doing {
            preparing: Some(wire::MachinesPreparing {
                downloaded_percent: Some(40),
                problem: String::new(),
            }),
            ..Doing::default()
        };
        let told = held(Stage::On, Some(downloading));
        assert_eq!(
            (told.getting_ready, told.downloaded_percent),
            (true, Some(40))
        );
        // Before the first of it has come there is nothing to say of how much.
        let starting = Doing {
            preparing: Some(wire::MachinesPreparing::default()),
            ..Doing::default()
        };
        assert!(held(Stage::On, Some(starting)).getting_ready);
        let ready = Doing {
            used_disk_gb: 23,
            awake: 2,
            preparing: None,
            version: String::new(),
        };
        let told = held(Stage::On, Some(ready));
        assert_eq!(
            (told.getting_ready, told.used_disk_gb, told.awake),
            (false, 23, 2)
        );
    }

    #[test]
    fn a_server_that_cant_says_why() {
        let mut server = server();
        server.runs_machines = false;
        let nothing = Found {
            state: None,
            doing: None,
        };
        let told = standing(&account(1000, &[]), Root::Free, &server, nothing);
        assert!(matches!(told.standing, Some(Standing::Cannot(why)) if why.contains("processor")));
    }

    /// Whether somebody is at work is told by the lock they hold, so one
    /// that was cut off is known for it.
    #[test]
    fn a_setup_cut_off_is_told_from_one_under_way() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(state(dir.path()).unwrap(), None);
        let under_way = written(1000, Stage::SettingUp);
        let bytes = serde_json::to_vec(&under_way).unwrap();
        fs::write(dir.path().join(vm_core::STATE), bytes).unwrap();
        let at_work = fs::File::create(dir.path().join(vm_core::AT_WORK)).unwrap();
        at_work.lock().unwrap();
        assert_eq!(state(dir.path()).unwrap(), Some(under_way));
        drop(at_work);
        let told = state(dir.path()).unwrap().unwrap();
        assert!(matches!(told.stage, Stage::Failed(_)), "{told:?}");
        // What a later amux wrote is not that sandboxes are off.
        fs::write(dir.path().join(vm_core::STATE), "{}").unwrap();
        assert!(state(dir.path()).is_err());
    }

    /// `sudo` is never run by an account it wouldn't know.
    #[cfg(unix)] // out of scope on Windows: holding sandboxes
    #[tokio::test]
    async fn how_root_is_reached_is_found_by_asking_sudo_once() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().unwrap();
        let sudo = |name: &str, script: &str| {
            let path = dir.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path.to_str().unwrap().to_owned()
        };
        let free = sudo("free", r#"[ "$*" = "-k -n true" ]"#);
        let asks = sudo("asks", "exit 1");
        let asked = dir.path().join("asked");
        let tells = sudo("tells", &format!("touch '{}'", asked.display()));
        for (uid, groups, sudo, root) in [
            (0, &[][..], "/nowhere", Root::Free),
            (1000, &["wheel"], &free, Root::Free),
            (1000, &["ada", "sudo"], &asks, Root::Password),
            (1000, &["ada", "docker"], &tells, Root::Somebody),
            (1000, &["wheel"], "/nowhere/sudo", Root::Somebody),
        ] {
            let found = account(uid, groups).root(sudo).await;
            assert_eq!(found, root, "{uid} in {groups:?} with {sudo}");
        }
        assert!(!asked.exists());
    }
}
