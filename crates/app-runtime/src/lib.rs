//! The phone's chats and fleet over the local runtime.
//!
//! [`AppRuntime`] hosts the fleet driver, which holds one session per live
//! agent, and gathers what they change until the host runs next: a host is
//! woken once per turn with the chat or the fleet that moved, and takes
//! what moved as one delta, computed against what it was last handed. A
//! chat borrows the fleet's session for its agent; leaving the foreground
//! closes every session. Rows are handed over by key, so a host
//! reconfigures only the cells an update changed.
//!
//! Nothing here opens a store or knows the node: the runtime is reached
//! through a [`client::Client`] of the profile's node, in memory on
//! the phone and over the profile's socket on the Mac. Reads ask that
//! node; every act on an agent is addressed to the host that owns it.

mod chat;
mod coalesce;
mod delta;
mod files;
mod previews;
mod review;
#[cfg(test)]
mod schedules;
mod terminal;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

pub use app_driver::proxies::{previews_live, previews_resume, previews_suspend};
pub use app_values as values;
pub use chat::Chat;
use client::{Client, RpcError};
pub use coalesce::{Batch, Coalescer, WakeFn};
pub use files::FilesSession;
use prost::Message as _;
pub use review::ReviewSession;
pub use terminal::{TerminalSession, TerminalsFollow};
use tokio::task::JoinHandle;
pub use ui_runtime::files::Files;
pub use ui_runtime::{CHAT_CAP, OpenError};
use ui_runtime::{Fleet, Window};
use ui_state::AgentKey;
use ui_view::{DevicePlace, FamilyHeader, FleetCard, FleetView, Repository, SettleWarning};
use values::{AgentAct, Directories, Directory, HostProvider, NewAgent, StartOutcome};
pub use values::{FleetDelta, HostView};
use wire::{DumpRequest, Filing};

/// What moved: the fleet, or the chat or the look through files with this
/// id, which share their numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wake {
    Fleet,
    Chat(u64),
    Files(u64),
}

/// The host's wake. Called on a worker thread; it schedules the host's
/// read on its main thread and returns.
pub type HostWake = Arc<dyn Fn(Wake) + Send + Sync>;

/// The drivers of one profile's chats and fleet.
pub struct AppRuntime {
    client: Client,
    local_host: Vec<u8>,
    wake: HostWake,
    fleet: Arc<Fleet>,
    fleet_changes: Arc<Coalescer<AgentKey>>,
    fleet_watcher: JoinHandle<()>,
    next_chat: AtomicU64,
    /// What home's list is narrowed to.
    filter: Mutex<ui_view::FleetFilter>,
    /// The hosts the app is still dialling since it last came to the
    /// foreground, by host id, as it last said; the device lists read them
    /// as connecting.
    dialling: Mutex<HashSet<Vec<u8>>>,
    /// The view and hosts the host was last handed; None until it opens on
    /// the fleet, and no delta is computed before.
    fleet_sent: Mutex<Option<(FleetView, Vec<HostView>)>>,
    /// The starts under way, by the key each agent's chat opens on, with
    /// what each asked for: the answer to a refused one carries it back.
    starts: Mutex<HashMap<AgentKey, (ui_runtime::Start, NewAgent)>>,
    /// The previews open on this profile, each with its proxy.
    previews: previews::Previews,
}

impl AppRuntime {
    /// Opens the fleet on `client`, a client of the profile's node, and
    /// resolves once it has caught up with the local runtime. `local_host`
    /// is this device's host id.
    pub async fn open(
        client: Client,
        clock: Arc<dyn client::Clock>,
        local_host: Vec<u8>,
        wake: HostWake,
    ) -> Result<AppRuntime, RpcError> {
        let fleet = Arc::new(Fleet::connect(client.clone(), clock).await?);
        let fleet_wake = wake.clone();
        let fleet_changes = Arc::new(Coalescer::new(Arc::new(move || fleet_wake(Wake::Fleet))));
        let fleet_watcher =
            tokio::spawn(watch_fleet(Arc::downgrade(&fleet), fleet_changes.clone()));
        Ok(AppRuntime {
            client,
            local_host,
            wake,
            fleet,
            fleet_changes,
            fleet_watcher,
            next_chat: AtomicU64::new(1),
            filter: Mutex::new(ui_view::FleetFilter::default()),
            dialling: Mutex::new(HashSet::new()),
            fleet_sent: Mutex::new(None),
            starts: Mutex::default(),
            previews: previews::Previews::default(),
        })
    }

    /// The client of the profile's node the fleet and its chats run on.
    pub fn client(&self) -> &Client {
        &self.client
    }

    pub fn fleet(&self) -> &Fleet {
        &self.fleet
    }

    /// The phone leaving (false) or returning to (true) the foreground:
    /// every session's stream closes, or reopens with a tail.
    pub fn set_foreground(&self, foreground: bool) {
        self.fleet.set_foreground(foreground);
    }

    /// Which chat the person has in front of them, and none while they look
    /// at anything else: see [`Fleet::set_front`].
    pub fn set_front(&self, agent: Option<AgentKey>) {
        self.fleet.set_front(agent);
    }

    /// Opens a chat on a fleet agent: the fleet's session for it, widened
    /// to [`ui_runtime::OPEN_TAIL_ENTRIES`] outline entries, handing over
    /// the shared feed. Resolves as soon as the session is widened, with
    /// the rows this device already holds: the rest of the tail arrives as
    /// a page, and the draft this device kept for the agent in a later
    /// delta, so opening never waits on a round trip. Dropping the chat
    /// narrows the session again.
    pub async fn open_chat(&self, agent: &AgentKey) -> Result<Arc<Chat>, OpenError> {
        let window = Window {
            tail: ui_runtime::OPEN_TAIL_ENTRIES,
            cap: CHAT_CAP,
        };
        let session = self.fleet.open_at_once(agent, window).await?;
        let id = self.next_chat.fetch_add(1, Ordering::Relaxed);
        let wake = self.wake.clone();
        let chat = Chat::start(
            id,
            agent.clone(),
            session,
            Arc::downgrade(&self.fleet),
            Arc::new(move || wake(Wake::Chat(id))),
        );
        chat.read_kept_draft();
        Ok(chat)
    }

    /// Looks through the files of `agent`'s folder, or with no agent those
    /// of the device `host` from its home. Dropping it ends the look.
    pub fn open_files(&self, host: &[u8], agent: Option<&AgentKey>) -> Arc<FilesSession> {
        let id = self.next_chat.fetch_add(1, Ordering::Relaxed);
        let wake = self.wake.clone();
        FilesSession::start(id, self.fleet.files(host, agent), move || {
            wake(Wake::Files(id));
        })
    }

    /// Narrows home's list to what `filter` keeps.
    pub fn set_filter(&self, filter: ui_view::FleetFilter) {
        *self.filter.lock().unwrap() = filter;
    }

    /// The hosts the app is still dialling since it last came to the
    /// foreground, replacing what it said before.
    pub fn set_dialling(&self, hosts: Vec<Vec<u8>>) {
        *self.dialling.lock().unwrap() = hosts.into_iter().collect();
    }

    /// Home's sections: each family by its head, with its second line,
    /// listing the agents the filter keeps.
    pub fn fleet_view(&self) -> FleetView {
        let filter = self.filter.lock().unwrap().clone();
        // Each session is read on its own, before the fleet is.
        let lines = self
            .fleet
            .sessions()
            .into_iter()
            .map(|session| {
                let state = session.state();
                (
                    ui_state::agent_key(state.agent()),
                    ui_view::session_line(&state),
                )
            })
            .collect();
        let fleet = self.fleet.state();
        ui_view::fleet_view(&fleet, &self.local_host, &lines, &|agent| {
            filter.keeps(&fleet, &self.local_host, agent)
        })
    }

    pub fn fleet_card(&self, agent: &AgentKey) -> Option<FleetCard> {
        ui_view::fleet_card(&self.fleet.state(), &self.local_host, &agent.agent)
    }

    pub fn family_header(&self, agent: &AgentKey) -> Option<FamilyHeader> {
        ui_view::family_header(&self.fleet.state(), &self.local_host, &agent.agent)
    }

    pub fn settle_warning(&self, agent: &AgentKey) -> Option<SettleWarning> {
        ui_view::settle_warning(&self.fleet.state(), agent)
    }

    /// Where the agent's pages are previewed, when they can be: its
    /// workspace has an id and its device answers tunnels.
    pub fn preview_target(&self, agent: &AgentKey) -> Option<ui_view::PreviewTarget> {
        let fleet = self.fleet.state();
        let row = fleet.agent(agent)?;
        ui_view::preview_target(&fleet, row)
    }

    /// Every workspace id a fleet row carries: web data kept under any
    /// other belongs to no workspace. Ask only once the fleet has loaded.
    pub fn preview_workspaces(&self) -> Vec<String> {
        ui_view::preview_workspaces(&self.fleet.state())
    }

    /// Opens a preview of pages on the device `host_id`: a proxy on this
    /// device's loopback that a web view sends names under `.localhost`
    /// through, at the port it answers.
    pub async fn open_preview(&self, host_id: &[u8]) -> Result<values::PreviewProxy, RpcError> {
        let device = self
            .fleet
            .state()
            .host(host_id)
            .map(|host| host.name().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "the device".to_owned());
        self.previews.open(&self.client, host_id, device).await
    }

    /// Closes a preview's proxy.
    pub fn close_preview(&self, preview: u64) {
        self.previews.close(preview);
    }

    /// Whether a suspension cut the preview's open connections since this
    /// was last asked: its page needs loading again.
    pub fn preview_cut(&self, preview: u64) -> bool {
        self.previews.cut(preview)
    }

    /// Why the preview's last connection failed, while no later one opened.
    pub fn preview_problem(&self, preview: u64) -> Option<values::PreviewProblem> {
        self.previews.problem(preview)
    }

    /// Every host, in the order every device list draws them.
    pub fn hosts(&self) -> Vec<HostView> {
        let fleet = self.fleet.state();
        let dialling = self.dialling.lock().unwrap();
        let devices = ui_view::devices(&fleet, &self.local_host, &dialling);
        devices
            .iter()
            .map(|device| {
                let host = device.entry;
                let trusted = host
                    .trusted()
                    .filter(|_| device.place == DevicePlace::Paired);
                HostView {
                    host_id: wire::ByteKey(host.host_id().to_vec()),
                    name: host.name().to_owned(),
                    place: device.place,
                    line: device.line.clone(),
                    fresh: host.fresh,
                    paired_at_ms: trusted
                        .map(|trusted| trusted.paired_at_ms)
                        .filter(|at| *at > 0),
                    last_seen_ms: trusted
                        .and_then(|trusted| trusted.last_seen_ms)
                        .filter(|at| *at > 0),
                    introduced_by: trusted
                        .map(|trusted| trusted.introduced_by.clone())
                        .filter(|name| !name.is_empty()),
                    unpair_others: trusted
                        .map(|_| ui_view::unpair_others(&devices, host))
                        .unwrap_or_default(),
                    reach: ui_view::reach(&fleet, &self.local_host, host.host_id()),
                    link: fleet.links(host.host_id()),
                    platform: Some(host.platform())
                        .filter(|platform| *platform != wire::Platform::Unspecified),
                    version: host.version().map(str::to_owned),
                    last_dial_error: host
                        .offline()
                        .and_then(|offline| offline.last_dial_error.clone()),
                    addrs: host
                        .candidate()
                        .map(|candidate| candidate.addrs.clone())
                        .unwrap_or_default(),
                    signed_in: host.account_signed_in(),
                    current: host.current(),
                    providers: host.providers.iter().map(HostProvider::from).collect(),
                }
            })
            .collect()
    }

    /// Home's view and every host, for the host opening on the fleet; every
    /// delta after it says what moved since. A delta asked for meanwhile,
    /// on the step's queue, waits for what this sends.
    pub fn fleet_opening(&self) -> FleetDelta {
        let mut sent = self.fleet_sent.lock().unwrap();
        self.fleet_changes.take();
        let (view, hosts) = (self.fleet_view(), self.hosts());
        *sent = Some((view.clone(), hosts.clone()));
        FleetDelta {
            view: Some(view),
            hosts: Some(hosts),
        }
    }

    /// What moved in the fleet since the host last heard, or None when
    /// nothing did or it has not opened on the fleet; either way the
    /// changes are taken, so the next one wakes the host again.
    pub fn fleet_delta(&self) -> Option<FleetDelta> {
        let mut sent = self.fleet_sent.lock().unwrap();
        let hosts_moved = self.fleet_changes.take().other;
        let (view, hosts) = sent.as_mut()?;
        let delta = FleetDelta {
            view: Some(self.fleet_view()).filter(|now| now != view),
            hosts: Some(self.hosts()).filter(|now| hosts_moved || now != hosts),
        };
        if let Some(now) = &delta.view {
            *view = now.clone();
        }
        if let Some(now) = &delta.hosts {
            *hosts = now.clone();
        }
        (delta.view.is_some() || delta.hosts.is_some()).then_some(delta)
    }

    /// Starts an agent on a host: an agent of the program the person
    /// picked, which the host starts as it starts that program. What is not
    /// picked is the host's remembered pick, else the program's own
    /// default. Its first message goes with it (see
    /// [`ui_runtime::Fleet::start`]).
    ///
    /// Answers at once with the key the agent is made under: its chat opens
    /// on it with [`AppRuntime::open_chat`] like any other, the first
    /// message drawn as sent, before the host has made the agent. What the
    /// host answered comes from [`AppRuntime::start_answer`].
    pub fn start_agent(&self, agent: NewAgent) -> AgentKey {
        let chosen = ui_view::NewAgentChoices {
            model: agent.model.clone(),
            effort: agent.effort.clone(),
            permission: agent.permission.clone(),
            mode: agent.mode.clone(),
        };
        let request = wire::CreateAgentRequest {
            agent_id: ui_runtime::inputs::input_id(),
            name: Some(agent.name.clone()).filter(|name| !name.is_empty()),
            folder: agent.folder.clone(),
            new_workspace: agent.new_worktree,
            // A value is present here only because the person picked it.
            remember_model: agent.model.is_some(),
            remember_effort: agent.effort.is_some(),
            ..ui_view::create_request(&agent.provider, &chosen)
        };
        let start = self
            .fleet
            .start(&agent.host_id, request, first_message(&agent));
        let key = start.key.clone();
        self.starts
            .lock()
            .unwrap()
            .insert(key.clone(), (start, agent));
        key
    }

    /// What the host answered the start of `agent`, once it has: made, as
    /// one whose answer was lost may have been, or refused with what was asked for, for the new-agent screen to bring
    /// back, its message followed by everything written in the agent's chat
    /// meanwhile, sent or not. None for a key no start answers.
    pub async fn start_answer(&self, agent: &AgentKey) -> Option<StartOutcome> {
        let (start, asked) = self.starts.lock().unwrap().remove(agent)?;
        Some(match start.answered().await {
            Ok(_) => StartOutcome::Started {
                agent: agent.clone(),
            },
            Err(why) => StartOutcome::Refused {
                agent: agent.clone(),
                reason: why.error.to_string(),
                asked: followed_by(asked, why.sent.into_iter().chain(why.unsent), why.files),
            },
        })
    }

    /// What a provider offers on a host with no agent running: the models,
    /// efforts, permissions and modes a new agent there picks from. Whether
    /// the provider is signed in there is on the host's [`HostView`].
    pub async fn host_catalogue(
        &self,
        host_id: &[u8],
        provider: &str,
    ) -> Result<wire::Catalogue, RpcError> {
        let blob = self.client.host(host_id).catalogue(provider).await?;
        wire::Catalogue::decode(blob.bytes.as_slice()).map_err(|error| {
            RpcError::Refused(wire::Error {
                code: wire::ErrorCode::Internal as i32,
                message: format!("the host's catalogue does not decode: {error}"),
                details: Vec::new(),
            })
        })
    }

    /// Where a host offers to start an agent, as its own entry in the
    /// inventory says, filtered by `query` (by name or path, ignoring case)
    /// and at most `limit` in all, in the host's order: its repositories,
    /// where its agents started lately, then where the person's chats
    /// outside amux ran. A host this device has no entry for offers nothing.
    pub async fn directories(
        &self,
        host_id: &[u8],
        query: &str,
        limit: u32,
    ) -> Result<Directories, RpcError> {
        let query = query.to_lowercase();
        let folders: Vec<wire::Folder> = self
            .fleet
            .state()
            .host(host_id)
            .map(|entry| entry.folders.clone())
            .unwrap_or_default();
        let mut directories = Directories::default();
        let matching = folders.into_iter().filter(|folder| {
            folder.name.to_lowercase().contains(&query)
                || folder.path.to_lowercase().contains(&query)
        });
        for folder in matching.take(limit as usize) {
            let kind = folder.kind();
            let directory = Directory {
                repository: Repository::of_checkout(folder.checkout.as_ref(), &folder.path),
                path: folder.path,
                name: folder.name,
                last_used_ms: folder.last_used_ms,
            };
            match kind {
                wire::FolderKind::Pinned => directories.repositories.push(directory),
                wire::FolderKind::History => directories.history.push(directory),
                wire::FolderKind::Recent | wire::FolderKind::Unspecified => {
                    directories.recent.push(directory)
                }
            }
        }
        Ok(directories)
    }

    /// Pins a folder among a host's repositories, or unpins it. The host's
    /// entry says the change once it has made it.
    pub async fn pin_folder(
        &self,
        host_id: &[u8],
        path: &str,
        pinned: bool,
    ) -> Result<(), RpcError> {
        self.client.host(host_id).pin_folder(path, pinned).await
    }

    /// Every provider account the fleet knows with what is left of it, and
    /// the one nearest its limit, as they stand now: see [`Fleet::usage`].
    pub fn usage(&self) -> ui_view::UsageView {
        self.fleet.usage(&self.local_host)
    }

    /// What the agents used over `range`, by the hours and days of the zone
    /// with this IANA name.
    pub async fn activity(
        &self,
        range: ui_view::ActivityRange,
        zone: &str,
    ) -> Result<ui_view::ActivityView, String> {
        let zone = jiff::tz::TimeZone::get(zone).map_err(|error| error.to_string())?;
        Ok(self.fleet.activity(&self.local_host, range, &zone).await)
    }

    /// Has every device in reach read its accounts' limits again.
    pub async fn refresh_limits(&self) {
        self.fleet.refresh_limits(&self.local_host).await;
    }

    /// Redeems a reset of an account, on a device signed in to it, which
    /// cannot be undone.
    pub async fn redeem_reset(
        &self,
        account: &[u8],
        credit: &str,
    ) -> Result<ui_view::ResetRedeemed, RpcError> {
        self.fleet
            .redeem_reset(&self.local_host, account, credit)
            .await
    }

    /// Takes a folder off the recent ones a host offers, until an agent
    /// starts there again. The host's entry says the change.
    pub async fn remove_folder(&self, host_id: &[u8], path: &str) -> Result<(), RpcError> {
        self.client.host(host_id).remove_folder(path).await
    }

    /// What a delete's confirmation says of the workspace that goes with
    /// the agent, as the agent's host previews it: none when the workspace
    /// stays, `Unknown` when the host could not be asked. The confirmation
    /// says it is checking until this answers, and its consent is the
    /// [`ui_state::DeleteWarning::discards`] of what it drew.
    pub async fn delete_warning(&self, agent: &AgentKey) -> Option<ui_state::DeleteWarning> {
        let preview = self.client.agent(&address(agent)).preview_delete().await;
        ui_state::DeleteWarning::previewed(preview.as_ref().map(Option::as_ref))
    }

    /// Renames, files or deletes an agent.
    pub async fn agent_act(&self, agent: &AgentKey, act: &AgentAct) -> Result<(), RpcError> {
        match act {
            AgentAct::Rename(name) => self
                .client
                .agent(&address(agent))
                .rename(name)
                .await
                .map(drop),
            AgentAct::Close => self.fleet.close_agent(agent).await.map(drop),
            AgentAct::CancelClose => {
                self.fleet.cancel_close(agent);
                Ok(())
            }
            AgentAct::Pin => self.fleet.file(agent, Filing::Pinned).await.map(drop),
            AgentAct::Unfile => self.fleet.file(agent, Filing::Open).await.map(drop),
            AgentAct::Delete | AgentAct::DeleteDiscardingChanges => {
                self.client
                    .agent(&address(agent))
                    .delete(*act == AgentAct::DeleteDiscardingChanges)
                    .await
            }
        }
    }

    /// Writes a dump with the fleet's part and the record of every chat
    /// on screen, and returns the bundle's directory: the same bundle
    /// whether it is then saved or sent.
    pub async fn dump(&self, reason: &str) -> Result<PathBuf, RpcError> {
        let response = self
            .client
            .admin()
            .dump(DumpRequest {
                reason: reason.to_owned(),
                sessions: self.fleet.on_screen_records(),
                ..DumpRequest::default()
            })
            .await?;
        let bundle = PathBuf::from(response.report_path);
        ui_runtime::write_part(&bundle, &self.fleet.dump_part())
            .map_err(|error| RpcError::Transport(format!("writing the dump: {error}")))?;
        Ok(bundle)
    }

    /// Writes a person's report around the dump `dump_path` names (or the
    /// report a failed send left there, to send it again), with its header
    /// and frozen frame, and sends it.
    pub async fn submit_report(
        &self,
        dump_path: String,
        header: Vec<u8>,
        frame_png: Vec<u8>,
    ) -> Result<values::ReportSent, RpcError> {
        let file = |name: &str, contents: Vec<u8>| wire::DumpFile {
            name: name.to_owned(),
            contents,
        };
        let mut files = vec![file("report.json", header)];
        if !frame_png.is_empty() {
            files.push(file("frame.png", frame_png));
        }
        let sent = self
            .client
            .admin()
            .submit_report(wire::SubmitReportRequest { dump_path, files })
            .await?;
        Ok(values::ReportSent {
            report_path: sent.report_path,
            id: sent.id,
            received_at_ms: sent.received_at_ms,
            not_sent: sent.not_sent,
        })
    }

    /// Hands over what the system told the app of its own last crash, as
    /// MetricKit writes it, and says where it is kept and whether to ask
    /// the person to send it.
    pub async fn report_crash(&self, diagnostic: Vec<u8>) -> Result<values::CrashKept, RpcError> {
        let kept = self.client.admin().report_crash(diagnostic).await?;
        Ok(values::CrashKept {
            report_path: kept.report_path,
            ask: kept.ask,
        })
    }

    /// Sends a crash [`AppRuntime::report_crash`] kept.
    pub async fn send_crash(&self, report_path: String) -> Result<values::ReportSent, RpcError> {
        let sent = self.client.admin().send_crash(report_path.clone()).await?;
        Ok(values::ReportSent {
            report_path,
            id: sent.id,
            received_at_ms: sent.received_at_ms,
            not_sent: sent.not_sent,
        })
    }
}

/// An agent's key as the address of its host's services: the host that
/// owns it and its id there, so an act goes to that host.
fn address(agent: &AgentKey) -> wire::AgentRef {
    wire::AgentRef {
        host_id: agent.host.clone(),
        agent_id: agent.agent.clone(),
    }
}

impl Drop for AppRuntime {
    fn drop(&mut self) {
        self.fleet_watcher.abort();
    }
}

/// The least time between two of the fleet's wakes for its agents alone. A
/// working agent's step moves its line on home many times a second while
/// it streams, and each delta lays out the whole home on the host's main
/// thread; agents' changes soon after a wake wait out the rest of this and
/// one delta takes them all. A host moving wakes the host at once, since
/// that is what a reconnecting fleet is waiting on.
const FLEET_SPACING: std::time::Duration = std::time::Duration::from_millis(250);

/// Gathers the fleet's changes for the host. The fleet keeps its sessions'
/// entries and hosts current itself.
async fn watch_fleet(fleet: Weak<Fleet>, changes: Arc<Coalescer<AgentKey>>) {
    let Some(mut changed) = fleet.upgrade().map(|fleet| fleet.changed()) else {
        return;
    };
    let mut woke: Option<tokio::time::Instant> = None;
    let mut hosts_owed = false;
    loop {
        let Some(held) = fleet.upgrade() else {
            return;
        };
        let agents = held.take_changed();
        let hosts = std::mem::take(&mut hosts_owed) | held.take_hosts_changed();
        if !agents.is_empty() || hosts {
            changes.push(agents, false, hosts);
            woke = Some(tokio::time::Instant::now());
        }
        drop(held);
        if changed.changed().await.is_err() {
            return;
        }
        let Some(woke) = woke else { continue };
        let spaced = tokio::time::sleep_until(woke + FLEET_SPACING);
        tokio::pin!(spaced);
        loop {
            tokio::select! {
                () = &mut spaced => break,
                moved = changed.changed() => {
                    if moved.is_err() {
                        return;
                    }
                    let Some(held) = fleet.upgrade() else {
                        return;
                    };
                    if held.take_hosts_changed() {
                        hosts_owed = true;
                        break;
                    }
                }
            }
        }
    }
}

/// What was asked for, its first message followed by what the person wrote
/// after it, with the files attached to either.
fn followed_by(
    mut asked: NewAgent,
    later: impl Iterator<Item = wire::Draft>,
    files: Vec<ui_runtime::HeldFile>,
) -> NewAgent {
    for file in files {
        if !asked.files.iter().any(|held| held.hash == file.blob.hash) {
            asked.files.push(values::HeldFile {
                hash: wire::ByteKey(file.blob.hash),
                bytes: file.bytes,
            });
        }
    }
    let mut later = later.peekable();
    if later.peek().is_some() {
        let first = asked.first.take().map(|first| {
            let (text, attachments) = first.to_prompt();
            wire::Draft { text, attachments }
        });
        let written = ui_runtime::joined(first.into_iter().chain(later));
        asked.first = Some(values::Draft::kept(&written));
    }
    asked
}

/// A new agent's first message as the shared start takes it: its words with
/// each attachment marked among them, and the bytes of each file it names.
/// A file the message no longer names is left behind.
fn first_message(agent: &NewAgent) -> ui_runtime::FirstMessage {
    let input_id = ui_runtime::inputs::input_id();
    let Some(first) = &agent.first else {
        return ui_runtime::FirstMessage {
            input_id,
            ..ui_runtime::FirstMessage::default()
        };
    };
    let (text, attachments) = first.to_prompt();
    let files = attachments
        .iter()
        .filter_map(|attachment| match &attachment.of {
            Some(wire::attachment::Of::Image(blob) | wire::attachment::Of::File(blob)) => {
                let held = agent.files.iter().find(|file| file.hash == blob.hash)?;
                Some(ui_runtime::HeldFile {
                    blob: blob.clone(),
                    bytes: held.bytes.clone(),
                })
            }
            _ => None,
        })
        .collect();
    ui_runtime::FirstMessage {
        input_id,
        text,
        attachments,
        files,
    }
}

#[cfg(test)]
mod tests {
    use values::{Draft, DraftAttachment, DraftPart};

    use super::*;

    /// What a refused start hands back holds everything the person wrote:
    /// the first message with its picture, then what they sent and left
    /// unsent after it, each on its own line, with the bytes of every file
    /// once.
    #[test]
    fn a_refused_start_hands_back_everything_written_in_order() {
        let held = |hash: u8| values::HeldFile {
            hash: vec![hash].into(),
            bytes: vec![hash],
        };
        let shot = DraftAttachment::Image(wire::BlobRef {
            hash: vec![1],
            name: "shot.png".into(),
            mime: "image/png".into(),
            size: 3,
        });
        let first = Draft {
            parts: vec![
                DraftPart::Text("look ".into()),
                DraftPart::Attachment(shot.clone()),
            ],
        };
        let asked = NewAgent {
            host_id: vec![1].into(),
            provider: "claude".into(),
            folder: "/src".into(),
            name: String::new(),
            model: None,
            effort: None,
            permission: None,
            mode: None,
            new_worktree: false,
            first: Some(first.clone()),
            files: vec![held(1)],
        };
        let later = ["and then", "and last"].map(|text| wire::Draft {
            text: text.into(),
            ..Default::default()
        });
        let files = [1, 2].map(|hash| ui_runtime::HeldFile {
            blob: wire::BlobRef {
                hash: vec![hash],
                ..Default::default()
            },
            bytes: vec![hash],
        });
        let back = followed_by(asked.clone(), later.clone().into_iter(), files.to_vec());
        assert_eq!(back.files, [held(1), held(2)]);
        assert_eq!(
            back.first.unwrap().parts,
            [
                DraftPart::Text("look ".into()),
                DraftPart::Attachment(shot),
                DraftPart::Text("\nand then\nand last".into()),
            ]
        );
        let back = followed_by(asked.clone(), std::iter::empty(), Vec::new());
        assert_eq!(back.first, Some(first), "as it was with nothing after it");
        let wordless = NewAgent {
            first: None,
            ..asked
        };
        let back = followed_by(wordless, later.into_iter(), Vec::new());
        assert_eq!(back.first, Some(Draft::words("and then\nand last")));
    }
}
