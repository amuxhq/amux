//! What a daemon does that no ordinary computer's does, when it is a
//! sandbox: a machine of its own for one piece of work.
//!
//! It is told how it should be by `amux internal sandbox apply`, at its
//! first start and after every wake ([`Sandboxed::apply`]): who controls it,
//! what it may sign in with, and what it is for ([`work`]). It puts itself to
//! sleep when it has nothing to do ([`sandbox_core::rest`]).
//!
//! What it was told is kept in a private file beside the profiles, whole:
//! a daemon that starts after its machine lost its memory reads there what
//! it was, and nothing of it is in the store or the core, which reports
//! carry copies of.

use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use daemon_core::payload::ClientRequest;
use link_layer::identity;
use link_layer::trust::Role;
use prost::Message as _;
use sandbox_core::news::{self, News, ROOM};
use sandbox_core::rest::{Act, GoingToSleep, Rest, Ways, Work};
use sandbox_guest::sign_ins::{self, Places};
use sandbox_guest::{clock, programs, scripts};
use shared_values::List;
use store::AgentKey;
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};
use wire::{
    ErrorCode, ErrorReason, ListedSecret, SandboxConfig, SandboxState, SandboxStep, SetUpKept,
};

use crate::runtime::ProfileRuntime;
use crate::shared::devices::devices;
use crate::shared::sandboxes::LISTED;
use crate::shared::sync::{read_entry, shared_value};
use crate::{HostId, pairing};

pub mod clean;
mod connections;
mod instructions;
pub(crate) mod links;
pub mod memory;
mod setup;
mod sign_in;
mod work;

/// The file, in the installation's root.
const SANDBOX: &str = "sandbox";
/// How often it looks at what goes on in it.
const LOOK: Duration = Duration::from_secs(1);
/// Longer than this from one look to the next, in milliseconds, and the
/// machine stood still between them.
const STOOD_STILL: u64 = 5_000;
/// How long the command that stops the machine has. A provider may take a
/// minute to stop one.
const STOP_WITHIN: Duration = Duration::from_secs(150);
const STAY_WITHIN: Duration = Duration::from_secs(60);

/// Whether `root` is on the disk `config` is for: one that may take the
/// sandbox's key, or that has it. Without it, setting up here would put an
/// empty sandbox in the place of one with a chat in it.
pub fn is_here(root: &Path, config: &SandboxConfig) -> std::io::Result<bool> {
    let Ok(id) = HostId::from_slice(&config.sandbox_id) else {
        return Ok(false);
    };
    if clean::is_cleaning(root) {
        return Ok(false);
    }
    if !config.identity.is_empty() {
        return Ok(true);
    }
    let dir = crate::profiles::profile_dir(root, id);
    if !identity::device_key_path(&dir).try_exists()? {
        return Ok(false);
    }
    let own =
        identity::load_or_create_device_identity_in(&dir, id).map_err(std::io::Error::other)?;
    Ok(own.public_key() == config.pubkey)
}

/// Makes `root` the sandbox `id`'s, for a daemon about to start there. One
/// made already is left as it is: its daemon is told what is new.
pub fn make(root: &Path, id: HostId, config: &SandboxConfig) -> std::io::Result<()> {
    // Left empty on a disk that was copied. systemd writes one where it is,
    // which only root may.
    if std::fs::read("/etc/machine-id").is_ok_and(|held| held.is_empty()) {
        let _ = std::process::Command::new("systemd-machine-id-setup").output();
    }
    if let Err(error) = clock::set_zone(&disk(), &config.time_zone) {
        tracing::warn!(%error, zone = config.time_zone, "the time zone is not the person's");
    }
    let mut profiles = crate::profiles::list(root)?.into_iter();
    if !profiles.any(|profile| profile.id == id) {
        crate::profiles::create_profile_as(root, id)?;
    }
    if !config.identity.is_empty() {
        let dir = crate::profiles::profile_dir(root, id);
        identity::install_device_key(&dir, &config.identity).map_err(std::io::Error::other)?;
    }
    clean::is_used(root)?;
    links::for_amux(root, id)?;
    match kept(root)? {
        Some(_) => Ok(()),
        None => keep(root, config),
    }
}

/// Two machines with one id are taken for one by what runs on them. The next
/// that starts with this disk gets its own ([`make`]).
fn blank_machine_id() -> std::io::Result<()> {
    std::fs::write(disk().join("etc/machine-id"), "")
}

/// Where this machine's whole disk is.
fn disk() -> PathBuf {
    // A pretend machine is a folder of somebody's computer, whose own disk
    // is nothing to write to.
    #[cfg(any(test, feature = "testing"))]
    let disk = std::env::var_os("AMUX_TEST_DISK").expect("AMUX_TEST_DISK names the disk");
    #[cfg(not(any(test, feature = "testing")))]
    let disk = "/";
    PathBuf::from(disk)
}

/// Clears `root` of everything not in `keep`.
fn forget_but(root: &Path, keep: &[&str]) -> std::io::Result<()> {
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if keep.iter().any(|kept| entry.file_name() == *kept) {
            continue;
        }
        match entry.file_type()?.is_dir() {
            true => std::fs::remove_dir_all(entry.path())?,
            false => std::fs::remove_file(entry.path())?,
        }
    }
    Ok(())
}

fn keep(root: &Path, config: &SandboxConfig) -> std::io::Result<()> {
    // Its key has a file of its own.
    let kept = SandboxConfig {
        identity: Vec::new(),
        ..config.clone()
    };
    os::fs::write_durably(&root.join(SANDBOX), &kept.encode_to_vec())
}

/// Installs the programs that a sandbox told `config` lacks here, before its
/// daemon starts: until that links, every device shows the chat as starting.
/// Answers what could not be.
pub fn install_programs(config: &SandboxConfig) -> Vec<String> {
    programs::install_wanted(config)
}

/// A config as a device sends it.
pub fn read(bytes: &[u8]) -> std::io::Result<SandboxConfig> {
    SandboxConfig::decode(bytes).map_err(std::io::Error::other)
}

/// What the sandbox at `root` was told last; none where there is none.
pub fn kept(root: &Path) -> std::io::Result<Option<SandboxConfig>> {
    match std::fs::read(root.join(SANDBOX)) {
        Ok(bytes) => read(&bytes).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// What the shared list would hold of the sandbox at `root`, as text, which
/// every provider passes on whole; none where there is none. None of it is a
/// secret. [`of_whom`] reads it.
pub fn whose(root: &Path) -> std::io::Result<Option<String>> {
    let Some(held) = kept(root)? else {
        return Ok(None);
    };
    let repository = held.repository.unwrap_or_default();
    let sandbox = wire::SharedSandbox {
        purpose: wire::SandboxPurpose::Chat as i32,
        repository: repository.address,
        start_from: repository.start_from,
        pubkey: held.pubkey,
        ..wire::SharedSandbox::default()
    };
    Ok(Some(STANDARD.encode(sandbox.encode_to_vec())))
}

/// The sandbox [`whose`] told of; none for anything else.
pub(crate) fn of_whom(said: &[u8]) -> Option<wire::SharedSandbox> {
    let bytes = STANDARD.decode(said.trim_ascii()).ok()?;
    let sandbox = wire::SharedSandbox::decode(&*bytes).ok()?;
    (!sandbox.pubkey.is_empty()).then_some(sandbox)
}

/// Where this machine's programs find their sign-ins.
pub fn places(root: &Path) -> Places {
    let home = std::env::home_dir().unwrap_or_else(|| root.to_owned());
    Places {
        git_settings: disk().join("etc/gitconfig"),
        private: root.join("sign-ins"),
        home,
    }
}

/// How long a report keeps the sandbox up while the device it is for can be
/// reached, in milliseconds.
const OWED: u64 = 2 * 60_000;

fn is_online(runtime: &ProfileRuntime, host: &[u8]) -> bool {
    HostId::from_slice(host)
        .ok()
        .and_then(|host| runtime.host_entry_of(host))
        .is_some_and(|entry| matches!(entry.reach(), Some(wire::trusted::Reach::Online(_))))
}

/// In the root, where on the machine there may be work.
const TREES: &str = "trees";
/// In the root, from just before the sandbox's last chat is deleted. With a
/// chat there it says nothing: that deletion was cut off, or failed.
const IS_OVER: &str = "over";

/// In the root, from when the computer this machine is on asks for its memory
/// until the daemon next looks.
const SLEEP_EARLY: &str = "sleep-early";

/// Has the sandbox at `root` sleep now if nothing goes on in it.
pub fn sleep_early(root: &Path) -> std::io::Result<()> {
    std::fs::write(root.join(SLEEP_EARLY), "")
}

/// The chats of `own` among `rows`, each an agent and its parent. One started
/// by another agent here is that chat's, not a chat.
fn chats<'a>(
    rows: impl Iterator<Item = (&'a AgentKey, Option<&'a AgentKey>)>,
    own: &[u8],
) -> impl Iterator<Item = &'a [u8]> {
    rows.filter(move |(row, parent)| row.host == own && parent.is_none_or(|of| of.host != own))
        .map(|(row, _)| row.agent.as_slice())
}

/// Whether `agent` is the only chat of `own` among `rows`.
fn is_last<'a>(
    rows: impl Iterator<Item = (&'a AgentKey, Option<&'a AgentKey>)>,
    own: &[u8],
    agent: &[u8],
) -> bool {
    chats(rows, own).eq([agent])
}

/// `news` as the agents here read it.
fn in_a_message(news: &News) -> String {
    match news {
        News::SetUpFailed(said) => format!(
            "This sandbox's setup failed, and you are working without it:\n\n{said}\n\nCarry on. \
             Set up what your work needs yourself, and if `{}` is what is wrong, put that right: \
             this machine is {}, and it may have been written on another kind.",
            scripts::SET_UP,
            instructions::processor()
        ),
        News::NearlyFull => "This sandbox's disk is nearly full: less than 1 GB is left. Delete \
             what you don't need, such as build output, caches and unused Docker images, before \
             you write more."
            .to_owned(),
    }
}

/// `unpushed` as a person reads it.
fn in_words(unpushed: &[wire::UnpushedWork]) -> String {
    let of = |n: u32, one: &str, several: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {several}")),
    };
    let each = unpushed.iter().map(|work| {
        let commits = work.branches.iter().map(|branch| branch.commits).sum();
        let parts: Vec<String> = [
            of(work.changed_files, "changed file", "changed files"),
            of(commits, "commit", "commits"),
            of(work.stashes, "stash", "stashes"),
        ]
        .into_iter()
        .flatten()
        .chain((!work.unknown.is_empty()).then(|| "what Git could not read".to_owned()))
        .collect();
        format!("{} in {}", parts.join(", "), work.folder)
    });
    each.collect::<Vec<_>>().join("; ")
}

/// What goes on in it that the store does not say.
#[derive(Default)]
struct Now {
    rest: Rest,
    /// Calls being answered, and holds.
    using: usize,
    used_at: Option<u64>,
    looked_at: Option<u64>,
    /// What the agents at work here were told of it.
    told: news::Told,
}

pub(crate) struct Sandboxed {
    root: PathBuf,
    clock: Arc<dyn crate::Clock>,
    config: Mutex<SandboxConfig>,
    now: Mutex<Now>,
    /// Its part in setting its repository up, as it is on the disk.
    part: Mutex<SetUpKept>,
    /// The repository is being set up here, on a clean machine.
    trying: AtomicBool,
    trees: Arc<Mutex<BTreeSet<PathBuf>>>,
    state: watch::Sender<SandboxState>,
    /// One telling at a time.
    applying: tokio::sync::Mutex<()>,
    /// Held shared to start an agent, and alone to delete one.
    chats: Arc<tokio::sync::RwLock<()>>,
    /// One start of its agent at a time.
    starting: tokio::sync::Mutex<()>,
    signing: Mutex<Option<sign_in::Signing>>,
}

/// Something that keeps the sandbox up while it is held.
pub(crate) struct InUse(Arc<Sandboxed>);

impl Drop for InUse {
    fn drop(&mut self) {
        let mut now = self.0.now.lock().unwrap();
        now.using -= 1;
        now.used_at = Some(self.0.now_ms());
    }
}

pub(crate) fn asleep() -> wire::Error {
    wire::Error::because(
        ErrorReason::Asleep,
        "the sandbox is going to sleep; ask again once it is awake",
    )
}

impl Sandboxed {
    pub(crate) fn open(
        root: &Path,
        clock: Arc<dyn crate::Clock>,
    ) -> std::io::Result<Option<Arc<Self>>> {
        let part = setup::kept(root)?;
        let mut state = SandboxState::default();
        setup::says(&part, &mut state);
        let trees = match std::fs::read(root.join(TREES)) {
            Ok(trees) => serde_json::from_slice(&trees)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
            Err(error) => return Err(error),
        };
        Ok(kept(root)?.map(|config| {
            Arc::new(Self {
                root: root.to_owned(),
                clock,
                config: Mutex::new(config),
                now: Mutex::default(),
                part: Mutex::new(part),
                trying: AtomicBool::new(false),
                trees: Arc::new(Mutex::new(trees)),
                state: watch::Sender::new(state),
                applying: tokio::sync::Mutex::new(()),
                chats: Arc::default(),
                starting: tokio::sync::Mutex::new(()),
                signing: Mutex::default(),
            })
        }))
    }

    /// The host this machine answers as.
    pub(crate) fn id(&self) -> Option<HostId> {
        HostId::from_slice(&self.config.lock().unwrap().sandbox_id).ok()
    }

    fn now_ms(&self) -> u64 {
        self.clock.now_ms().max(0) as u64
    }

    pub(crate) fn state(&self) -> watch::Receiver<SandboxState> {
        self.state.subscribe()
    }

    /// Keeps the sandbox up until what this answers is dropped, or refuses
    /// because it is going to sleep. The two are one decision: nothing is
    /// begun that the sleep then cuts off.
    pub(crate) fn enter(self: &Arc<Self>) -> Result<InUse, wire::Error> {
        let mut now = self.now.lock().unwrap();
        if now.rest.resting() {
            return Err(asleep());
        }
        now.using += 1;
        Ok(InUse(self.clone()))
    }

    /// The person says to sleep, whatever an agent left behind here.
    pub(crate) async fn sleep_now(&self, runtime: &ProfileRuntime) -> Result<(), wire::Error> {
        let at_work = self.going_on(runtime).await.is_none_or(|work| work.at_work);
        let mut now = self.now.lock().unwrap();
        if at_work || now.using > 0 {
            let message = "something is at work in it";
            return Err(wire::Error::new(ErrorCode::FailedPrecondition, message));
        }
        now.rest.sleep_now();
        Ok(())
    }

    /// Starts an agent here by `create`, unless the last chat was deleted and
    /// the machine is about to go. None is deleted meanwhile.
    pub(crate) async fn begin<T>(
        &self,
        create: impl Future<Output = Result<T, wire::Error>>,
    ) -> Result<T, wire::Error> {
        let _begins = self.chats.read().await;
        if self.state.borrow().over {
            let message = "the sandbox's last chat was deleted, and the sandbox goes with it";
            return Err(wire::Error::new(ErrorCode::FailedPrecondition, message));
        }
        create.await
    }

    /// Deletes `agent` by `delete`, and ends the sandbox with its last chat.
    /// One at a time, and nothing is started meanwhile: what is counted and
    /// found here is still so when the chat is gone.
    pub(crate) async fn end<T>(
        &self,
        runtime: &ProfileRuntime,
        agent: &[u8],
        discard: bool,
        delete: impl Future<Output = Result<T, wire::Error>>,
    ) -> Result<T, wire::Error> {
        let _alone = self.chats.write().await;
        let last = self.goes_with(runtime, agent, discard).await?;
        if last && let Err(error) = os::fs::write_durably(&self.root.join(IS_OVER), &[]) {
            tracing::warn!(%error, "that the last chat goes is not kept");
        }
        let deleted = delete.await?;
        if last {
            self.state.send_modify(|state| state.over = true);
        }
        Ok(deleted)
    }

    /// Whether an earlier run deleted the last chat, and may have stopped
    /// before it could say so. Before anything else is started here.
    async fn hears_whether_it_is_over(&self, runtime: &ProfileRuntime) {
        let marked = self.root.join(IS_OVER);
        if !marked.exists() {
            return;
        }
        let own = runtime.host().as_bytes().to_vec();
        let rows = runtime.read_store(|store| store.agents()).await;
        let Ok(Ok(rows)) = rows else { return };
        let rows = rows.iter().map(|row| (&row.agent, row.parent.as_ref()));
        if chats(rows, &own).next().is_none() {
            self.state.send_modify(|state| state.over = true);
        } else if let Err(error) = std::fs::remove_file(&marked) {
            tracing::warn!(%error, "a deletion that was cut off stays noted");
        }
    }

    /// Whether the sandbox goes with `agent`, its last chat: a subagent of
    /// its own, or one chat of several, leaves it as it is. Refused while it
    /// has work that is nowhere else, unless that may be lost.
    async fn goes_with(
        &self,
        runtime: &ProfileRuntime,
        agent: &[u8],
        discard: bool,
    ) -> Result<bool, wire::Error> {
        let own = runtime.host().as_bytes().to_vec();
        let rows = runtime.read_store(|store| store.agents()).await;
        let rows = rows.map_err(failed("reading its chats"))?;
        let rows = rows.map_err(failed("reading its chats"))?;
        let rows = rows.iter().map(|row| (&row.agent, row.parent.as_ref()));
        if !is_last(rows, &own, agent) {
            // Before its row goes, and where it worked with that.
            let trees = self.trees(runtime).await;
            trees.map_err(failed("keeping where it worked"))?;
            return Ok(false);
        }
        self.find_unpushed(runtime).await;
        let unpushed = self.state.borrow().unpushed.clone();
        if unpushed.is_empty() || discard {
            return Ok(true);
        }
        Err(wire::Error::new(
            ErrorCode::FailedPrecondition,
            format!(
                "it is the sandbox's last chat, and the sandbox goes with it. What is nowhere else \
                 would be lost: {}. Push it first, or delete it with --discard-changes.",
                in_words(&unpushed)
            ),
        ))
    }

    /// Makes this sandbox what `given` says it should be now.
    pub(crate) async fn apply(
        self: &Arc<Self>,
        runtime: &Arc<ProfileRuntime>,
        given: SandboxConfig,
    ) -> Result<(), wire::Error> {
        let _one = self.applying.lock().await;
        if given.sandbox_id != runtime.host().as_bytes() {
            let message = "this machine is another sandbox";
            return Err(wire::Error::new(ErrorCode::FailedPrecondition, message));
        }
        self.dials_after_standing_still(runtime);
        let told = self.now.lock().unwrap().rest.told();
        let roused = told.map_err(|GoingToSleep| asleep())?;
        let config = merged(&self.config.lock().unwrap(), given);
        keep(&self.root, &config).map_err(failed("keeping what it was told"))?;
        *self.config.lock().unwrap() = config.clone();
        if roused.is_some() {
            self.rouse(runtime).await;
        }
        let undid_a_script = self.puts_in_place(runtime, &config).await?;
        // Answered once its chat is there, so a device that follows it finds
        // the chat it already shows.
        self.do_work(runtime).await.map_err(|why| {
            // There is no chat to say it in.
            self.at_step(SandboxStep::Failed, why.clone());
            failed("starting its agent")(why)
        })?;
        if undid_a_script {
            self.resumes();
        }
        Ok(())
    }

    /// The secrets its agent may ask to use, of which it is told no more.
    pub(crate) fn listed_secrets(&self) -> Vec<ListedSecret> {
        let list = list(&self.config.lock().unwrap());
        let told = list.under(LISTED);
        told.filter_map(|(.., value)| ListedSecret::decode(value).ok())
            .collect()
    }

    /// Trusts whom `config` names, and puts what an agent here may use where
    /// it looks for it. Answers as [`Self::put_files`] does.
    async fn puts_in_place(
        self: &Arc<Self>,
        runtime: &Arc<ProfileRuntime>,
        config: &SandboxConfig,
    ) -> Result<bool, wire::Error> {
        self.set_controllers(runtime, config).await?;
        if let Some(edge) = runtime.edge() {
            edge.line(config.device.as_ref());
        }
        // Its own device tells a sandbox nothing, and the agent here writes to
        // it by its name.
        if let Some(starter) = config.starter.as_ref().and_then(work::listed)
            && let Some(edge) = runtime.edge()
        {
            pairing::ask(
                &*edge,
                ClientRequest::AwaitChat {
                    chat: Box::new(starter),
                    first: None,
                    filed: false,
                },
            )
            .await?;
        }
        let (sandboxed, given) = (self.clone(), config.clone());
        let undid_a_script = blocking(move || {
            sign_ins::apply(&places(&sandboxed.root), &given.values)?;
            let undid_a_script = sandboxed.put_files(&given);
            let undid_a_script = undid_a_script.map_err(std::io::Error::other)?;
            sandboxed.instructs().map_err(std::io::Error::other)?;
            Ok(undid_a_script)
        })
        .await
        .map_err(failed("putting what it may use in place"))?;
        if let Some(edge) = runtime.edge()
            && let Some(cloud) = &config.cloud
        {
            edge.use_cloud_token(cloud)
                .await
                .map_err(failed("using its token"))?;
        }
        Ok(undid_a_script)
    }

    /// Trusts the devices that control it, and no others.
    async fn set_controllers(
        &self,
        runtime: &Arc<ProfileRuntime>,
        config: &SandboxConfig,
    ) -> Result<(), wire::Error> {
        let Some(edge) = runtime.edge() else {
            let message = "the sandbox is only just starting";
            return Err(wire::Error::new(ErrorCode::Unavailable, message));
        };
        let devices = devices(&list(config));
        for (host, _, _) in edge.trusted() {
            if !devices.iter().any(|(device, _)| *device == host) {
                let gone = wire::UnpairRequest {
                    host_id: host.as_bytes().to_vec(),
                    others_too: false,
                };
                pairing::unpair(&*edge, gone).await?;
            }
        }
        for (host, device) in devices {
            edge.assign(host, device, Role::Controller)
                .await
                .map_err(failed("trusting a device that controls it"))?;
        }
        Ok(())
    }

    /// Looks after the sandbox until the task is aborted: does the work it
    /// was made for, and puts it to sleep.
    pub(crate) fn start(self: &Arc<Self>, runtime: &Arc<ProfileRuntime>) -> JoinHandle<()> {
        let sandboxed = self.clone();
        let (at_first, runtime) = (runtime.clone(), Arc::downgrade(runtime));
        // Nothing has been started or deleted yet.
        let alone = self.chats.clone().try_write_owned();
        tokio::spawn(async move {
            // Beside everything below, which may take longer than a machine
            // has to stand still for it to count.
            let mut watching = JoinSet::new();
            watching.spawn(sandboxed.clone().watches_the_clock(runtime.clone()));
            sandboxed.hears_whether_it_is_over(&at_first).await;
            drop(alone);
            // Before its agent starts, which may write to its person at once.
            let telling = sandboxed.applying.lock().await;
            let config = sandboxed.config.lock().unwrap().clone();
            if let Err(error) = sandboxed.puts_in_place(&at_first, &config).await {
                tracing::warn!(error = %error.message, "the sandbox lacks what it was given");
            }
            drop(telling);
            if let Err(why) = sandboxed.do_work(&at_first).await {
                tracing::warn!(why, "the sandbox's agent could not start");
            }
            drop(at_first);
            sandboxed.resumes();
            loop {
                tokio::time::sleep(LOOK).await;
                let Some(runtime) = runtime.upgrade() else {
                    return;
                };
                sandboxed.look(&runtime).await;
            }
        })
    }

    /// Asks every second whether the machine stood still.
    async fn watches_the_clock(self: Arc<Self>, runtime: Weak<ProfileRuntime>) {
        while let Some(runtime) = runtime.upgrade() {
            self.dials_after_standing_still(&runtime);
            drop(runtime);
            tokio::time::sleep(LOOK).await;
        }
    }

    /// Dials again where the machine stood still since this was last asked:
    /// its connections died meanwhile, whether or not it noticed. Not for
    /// anything less, as they are alive then. One that put itself to sleep
    /// closed them, and dials as its rest ends.
    fn dials_after_standing_still(&self, runtime: &ProfileRuntime) {
        let at = self.now_ms();
        let (last, settled) = {
            let mut now = self.now.lock().unwrap();
            (now.looked_at.replace(at), now.rest.resting())
        };
        if last.is_some_and(|last| at > last + STOOD_STILL) {
            let edge = runtime.edge();
            // Not waited for: a device is telling it what it should be.
            tokio::spawn(async move {
                // Its provider stopped it in the middle of something.
                if !settled {
                    connections::close().await;
                }
                if let Some(edge) = edge {
                    edge.redial().await;
                }
            });
        }
    }

    async fn look(self: &Arc<Self>, runtime: &Arc<ProfileRuntime>) {
        self.dials_after_standing_still(runtime);
        let Some(going_on) = self.going_on(runtime).await else {
            return;
        };
        let ways = self.ways();
        let disk = os::fs::disk_space(&self.root).ok();
        let free = disk.map(|disk| disk.free);
        let is_asked_early = std::fs::remove_file(self.root.join(SLEEP_EARLY)).is_ok();
        let mut act = {
            let mut now = self.now.lock().unwrap();
            if is_asked_early {
                now.rest.sleep_early();
            }
            // Counted again under the lock a call enters by.
            let going_on = Work {
                at_work: going_on.at_work || now.using > 0,
                used_at: now.used_at,
                ..going_on
            };
            let act = now.rest.next(&going_on, &ways, self.now_ms());
            let (busy, resting) = (going_on.at_work, now.rest.resting());
            self.state.send_if_modified(|state| {
                let was = state.clone();
                (state.busy, state.resting) = (busy, resting && act != Some(Act::Settle));
                state.out_of_memory = memory::ran_out();
                let full = disk.filter(|disk| disk.free < ROOM);
                state.nearly_full = full.map(|disk| wire::DiskUse {
                    used_gb: ((disk.total - disk.free) >> 30) as u32,
                    total_gb: (disk.total >> 30) as u32,
                });
                was != *state
            });
            act
        };
        self.tells_agents(runtime, free).await;
        // Settling leads to stopping, and each that fails to rousing.
        while let Some(doing) = act {
            act = match doing {
                Act::Settle => {
                    let settled = self.settle(runtime).await;
                    let next = self.now.lock().unwrap().rest.settled(settled, &ways);
                    self.state.send_if_modified(|state| {
                        state.resting = settled;
                        settled
                    });
                    next
                }
                Act::Stop => {
                    // Its links are closed first, so that every device knows,
                    // and none waits for an answer from a machine that stands
                    // still.
                    if let Some(edge) = runtime.edge() {
                        edge.suspend().await;
                    }
                    let command = self.config.lock().unwrap().sleep_with.clone();
                    let stopped = run(command, STOP_WITHIN).await;
                    self.now.lock().unwrap().rest.stopped(stopped)
                }
                Act::Rouse => {
                    self.rouse(runtime).await;
                    None
                }
                Act::StayAwake => {
                    let command = self.config.lock().unwrap().stay_awake_with.clone();
                    run(command, STAY_WITHIN).await;
                    None
                }
            };
        }
    }

    /// Whether what an agent here writes to `caller` gets there: it is here
    /// too, or this is the sandbox it started. A person reads every chat.
    pub(crate) fn reaches(&self, own: HostId, caller: &crate::api::Caller) -> bool {
        let crate::api::Caller::Agent { agent, .. } = caller else {
            return true;
        };
        let config = self.config.lock().unwrap();
        let starter = config.starter.as_ref().and_then(|starter| {
            let id = starter.agent.as_ref()?;
            Some((&*starter.host_id, &*id.agent_id))
        });
        agent.host == own || starter == Some((agent.host.as_bytes(), agent.agent.as_bytes()))
    }

    /// Tells the agents at work here what they can't see of the sandbox. What
    /// nobody is at work to hear waits for whoever is next.
    async fn tells_agents(self: &Arc<Self>, runtime: &Arc<ProfileRuntime>, free: Option<u64>) {
        let news = {
            let state = self.state.borrow();
            let failed = (state.step() == SandboxStep::Failed).then_some(&*state.said);
            self.now.lock().unwrap().told.next(failed, free)
        };
        let Some(news) = news else { return };
        let own = runtime.host();
        let rows = runtime.read_store(|store| store.agents()).await;
        let mut rows = rows.ok().and_then(Result::ok).unwrap_or_default();
        rows.retain(|row| {
            row.agent.host == own.as_bytes()
                && row.native.is_none()
                && row.lifecycle == wire::Lifecycle::Live as i32
                && row.status.phase() == wire::Phase::Working
        });
        if rows.is_empty() {
            return;
        }
        self.now.lock().unwrap().told.told(&news);
        for row in rows {
            let (Ok(awake), Ok(agent)) =
                (self.enter(), crate::changes::named_agent(&row.agent.agent))
            else {
                continue;
            };
            let body = wire::envelope::Body::Message(wire::MessageBody {
                text: in_a_message(&news),
                attachments: Vec::new(),
            });
            let runtime = runtime.clone();
            tokio::spawn(async move {
                let id = uuid::Uuid::new_v4().as_bytes().to_vec();
                if let Err(error) = runtime.tell_agent(agent, id, body).await {
                    tracing::warn!(%error, "an agent was not told of its sandbox");
                }
                drop(awake);
            });
        }
    }

    fn ways(&self) -> Ways {
        let config = self.config.lock().unwrap();
        Ways {
            idle: Duration::from_secs(u64::from(config.idle_seconds)),
            stops_itself: config.sleep_with.is_some(),
            stays_awake: config.stay_awake_with.is_some(),
            forgets: config.forgets,
        }
    }

    /// What its agents and terminals are doing; none once the profile has
    /// stopped.
    async fn going_on(&self, runtime: &ProfileRuntime) -> Option<Work> {
        let own = runtime.host().as_bytes().to_vec();
        let kept = runtime.read_store(|store| Ok((store.agents()?, store.deliveries()?)));
        let kept: Result<_, store::StoreError> = kept.await.ok()?;
        let (agents, owed) = kept.ok()?;
        // A device that is off collects a report when it is back. One that is
        // on has heard that the agent is done, so it would not come for one
        // that was lost on the way to it.
        let at = self.now_ms();
        let owes = agents.iter().any(|agent| {
            agent.agent.host == own
                && at < agent.status.phase_since_ms.max(0) as u64 + OWED
                && owed.iter().any(|report| {
                    report.child_id == agent.agent.agent && is_online(runtime, &report.parent.host)
                })
        });
        let mut going_on = Work {
            at_work: owes,
            ..Work::default()
        };
        let running = wire::Lifecycle::Live as i32;
        for agent in agents
            .iter()
            .filter(|agent| agent.agent.host == own && agent.lifecycle == running)
        {
            let since = agent.status.phase_since_ms.max(0) as u64;
            // One that its person allowed long after the turn that asked.
            let job_at = agent.status.newest_job_at_ms.max(0) as u64;
            going_on.at_work |= made_with_a_key(agent);
            match agent.status.phase() {
                wire::Phase::Idle if agent.status.background_jobs == 0 => {}
                wire::Phase::Idle => {
                    going_on.left_at = going_on.left_at.max(Some(since.max(job_at)));
                }
                wire::Phase::NeedsYou => going_on.asked_at = going_on.asked_at.max(Some(since)),
                _ => going_on.at_work = true,
            }
        }
        for terminal in runtime
            .terminals_started()
            .map(|terminals| terminals.summaries())
            .unwrap_or_default()
        {
            going_on.at_work |= terminal.state() == wire::TerminalState::Running;
            let used = terminal.used_at_ms.max(0) as u64;
            going_on.terminal_used_at = going_on.terminal_used_at.max(Some(used));
        }
        Some(going_on)
    }

    /// Stops writing, and records that this run ended cleanly: a machine
    /// that loses its memory asleep then starts as after a clean shutdown.
    async fn settle(self: &Arc<Self>, runtime: &Arc<ProfileRuntime>) -> bool {
        self.find_unpushed(runtime).await;
        let sandboxed = self.clone();
        let _ = tokio::task::spawn_blocking(move || sandboxed.looks_at_its_copy()).await;
        // Its provider saves the memory of a machine that sleeps. It is asked
        // again once no agent has a key any more.
        if runtime.drops_keys().await {
            return false;
        }
        let Some(edge) = runtime.edge() else {
            return false;
        };
        if pairing::ask(&*edge, ClientRequest::Rest).await.is_err() {
            return false;
        }
        let flushed = runtime.read_store(|store| store.flush_to_drive()).await;
        if !matches!(flushed, Ok(Ok(()))) {
            tracing::warn!("the store would not flush, so the sandbox stays up");
            return false;
        }
        match runtime.mark_clean(true).await {
            Ok(()) => {
                connections::close().await;
                true
            }
            Err(error) => {
                tracing::warn!(%error, "recording a clean end failed, so the sandbox stays up");
                false
            }
        }
    }

    /// Lets the store be written again, once the record on the drive no
    /// longer says that this run ended.
    async fn rouse(&self, runtime: &Arc<ProfileRuntime>) {
        while let Err(error) = runtime.mark_clean(false).await {
            // A full drive, where no write would do better.
            tracing::error!(%error, "clearing the record of a clean end; trying again");
            tokio::time::sleep(LOOK).await;
        }
        if let Some(edge) = runtime.edge()
            && let Err(error) = pairing::ask(&*edge, ClientRequest::Rouse).await
        {
            tracing::error!(?error, "the store could not be written again");
        }
        if let Some(edge) = runtime.edge() {
            edge.resume().await;
        }
        self.state
            .send_if_modified(|state| std::mem::take(&mut state.resting));
    }

    /// Looks for what would be lost with the machine, for whoever watches.
    pub(crate) async fn find_unpushed(&self, runtime: &ProfileRuntime) {
        let found = match self.trees(runtime).await {
            Ok(trees) => blocking(move || Ok(work::unpushed(&trees))).await,
            Err(error) => Err(error),
        };
        // Not known is not nothing.
        let found = found.unwrap_or_else(|error| {
            vec![wire::UnpushedWork {
                unknown: error.to_string(),
                ..wire::UnpushedWork::default()
            }]
        });
        self.state.send_if_modified(|state| {
            let changed = state.unpushed != found;
            state.unpushed = found;
            changed
        });
    }

    /// Where on the machine there may be work. A chat's folder is kept after
    /// the chat: deleting it leaves the folder as it is.
    async fn trees(&self, runtime: &ProfileRuntime) -> std::io::Result<BTreeSet<PathBuf>> {
        let own = runtime.host().as_bytes().to_vec();
        let agents = runtime.read_store(|store| store.agents()).await;
        let agents = agents.map_err(std::io::Error::other)?;
        let folders: Vec<PathBuf> = agents
            .map_err(std::io::Error::other)?
            .into_iter()
            .filter(|agent| agent.agent.host == own)
            .map(|agent| PathBuf::from(agent.folder))
            .collect();
        let (kept, file) = (self.trees.clone(), self.root.join(TREES));
        blocking(move || {
            let mut kept = kept.lock().unwrap();
            let trees = work::trees(&folders, &kept);
            if *kept != trees {
                os::fs::write_durably(&file, &serde_json::to_vec(&trees)?)?;
                kept.clone_from(&trees);
            }
            Ok(trees)
        })
        .await
    }

    fn at_step(&self, step: SandboxStep, said: String) {
        self.state.send_modify(|state| {
            state.step = step as i32;
            state.said = said;
        });
    }
}

/// `held` as `given` changes it. The newest of each value stands, whoever
/// sent it, so a device that has not heard of a removal does not undo it;
/// of everything else the newest telling does. What it was made for is said
/// once, and kept.
fn merged(held: &SandboxConfig, given: SandboxConfig) -> SandboxConfig {
    let mut values = list(held);
    for value in given.values.iter().cloned() {
        if let Some((name, entry)) = read_entry(value) {
            values.take(name, entry);
        }
    }
    let mut config = match given.sent_at_ms >= held.sent_at_ms {
        true => given,
        false => held.clone(),
    };
    config.work = held.work.clone();
    config.repository = held.repository.clone();
    config.sets_up_first = held.sets_up_first;
    config.starter = held.starter.clone();
    config.values = values
        .entries()
        .map(|(name, entry)| shared_value(name.to_owned(), entry.clone()))
        .collect();
    config
}

fn list(config: &SandboxConfig) -> List {
    let mut list = List::default();
    for (name, entry) in config.values.iter().cloned().filter_map(read_entry) {
        list.take(name, entry);
    }
    list
}

fn failed<E: std::fmt::Display>(doing: &'static str) -> impl FnOnce(E) -> wire::Error {
    move |error| wire::Error::new(ErrorCode::Internal, format!("{doing}: {error}"))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> std::io::Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(std::io::Error::other)?
}

/// Runs one of the provider's commands; whether it worked.
async fn run(command: Option<String>, within: Duration) -> bool {
    let Some(command) = command else {
        return false;
    };
    let ran = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(&command)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(within, ran).await {
        Ok(Ok(ran)) if ran.status.success() => true,
        Ok(Ok(ran)) => {
            let said = String::from_utf8_lossy(&ran.stderr);
            tracing::warn!(status = %ran.status, said = said.trim(), "a provider's command failed");
            false
        }
        Ok(Err(error)) => {
            tracing::warn!(%error, "a provider's command would not start");
            false
        }
        Err(_) => {
            tracing::warn!(?within, "a provider's command did not finish");
            false
        }
    }
}

/// Whether a web request it was allowed is being made.
fn made_with_a_key(agent: &store::AgentRow) -> bool {
    let mut doing = agent.approvals.iter().flat_map(|asked| &asked.doing);
    doing.any(|one| matches!(one.wants, Some(wire::approval_request::Wants::Website(_))))
}

/// The PATH of a terminal here, and after it what else this daemon's has: a
/// login shell of an image may leave out what the image itself put there.
pub(crate) async fn path_of_a_terminal() -> Option<String> {
    let terminal = os::paths::path_in(&os::paths::interactive_shell()).await?;
    let own = std::env::var("PATH").unwrap_or_default();
    Some(one_after_the_other(&terminal, &own))
}

fn one_after_the_other(first: &str, then: &str) -> String {
    let mut all: Vec<&str> = Vec::new();
    for folder in first.split(':').chain(then.split(':')) {
        if !folder.is_empty() && !all.contains(&folder) {
            all.push(folder);
        }
    }
    all.join(":")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_folder_is_looked_in_once_and_where_a_terminal_would() {
        let path = super::one_after_the_other("/root/.bun/bin:/usr/bin:", "/usr/bin:/opt/tools");
        assert_eq!(path, "/root/.bun/bin:/usr/bin:/opt/tools");
    }

    use wire::{SharedValue, Stamp};

    use super::*;

    /// Deleting a subagent never ends the sandbox, nor does one keep it.
    #[test]
    fn a_chat_is_the_last_whatever_subagents_there_are() {
        let key = |host: u8, agent: u8| AgentKey::new([host], [agent]);
        let is_last = |rows: &[(AgentKey, Option<AgentKey>)], agent: u8| {
            let rows = rows.iter().map(|(row, parent)| (row, parent.as_ref()));
            super::is_last(rows, &[1], &[agent])
        };
        let chat = (key(1, 1), None);
        let subagent = (key(1, 2), Some(key(1, 1)));
        let from_a_device = (key(1, 3), Some(key(9, 9)));
        let family = [chat.clone(), subagent];
        assert!(is_last(&family, 1));
        assert!(!is_last(&family, 2));
        assert!(!is_last(&[chat, from_a_device.clone()], 1));
        assert!(is_last(&[from_a_device], 3));
        assert!(!is_last(&[], 1));
    }

    fn value(name: &str, at_ms: i64, value: Option<&str>) -> SharedValue {
        SharedValue {
            name: name.into(),
            stamp: Some(Stamp {
                at_ms,
                host_id: vec![1; 16],
            }),
            value: value.map(|value| value.as_bytes().to_vec()),
        }
    }

    /// A laptop that was shut for a week wakes the sandbox with a list from
    /// before the person removed their lost phone, and a newer sign-in.
    #[test]
    fn a_device_that_missed_a_removal_does_not_undo_it() {
        let held = SandboxConfig {
            sent_at_ms: 50,
            values: vec![
                value("standing/phone", 40, Some("removed")),
                value("sign-in/codex", 10, Some("old")),
            ],
            ..SandboxConfig::default()
        };
        let given = SandboxConfig {
            sent_at_ms: 60,
            values: vec![
                value("standing/phone", 5, Some("yours")),
                value("sign-in/codex", 55, Some("new")),
            ],
            ..SandboxConfig::default()
        };
        assert_eq!(
            merged(&held, given).values,
            vec![
                value("sign-in/codex", 55, Some("new")),
                value("standing/phone", 40, Some("removed")),
            ]
        );
    }
}
