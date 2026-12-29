//! Starting a task in a sandbox of its own.
//!
//! Everything is written down before anything is asked of a provider: the
//! sandbox in the shared list, its chat among this device's chats, and what
//! it is to be handed, in a private file here. So the chat opens at once,
//! and a device that restarts carries on.

use std::path::{Path, PathBuf};

use daemon_core::payload::ClientRequest;
use link_layer::identity::DeviceIdentity;
use link_layer::trust::{Role, Starter};
use prost::Message as _;
use sandbox_core::device::Held;
use wire::sandbox_config::Work;
use wire::{
    ErrorCode, Kind, SandboxConfig, SandboxPurpose, SandboxRepository, SandboxStarter, SharedChat,
    SharedDevice, SharedRepository, SharedSandbox, SharedSandboxSaid, StartTaskRequest,
    StartTaskResponse,
};

use super::by_agent::none_connected;
use super::chat::row_of;
use super::setup::sets_up_first;
use crate::api::Caller;
use crate::grpc::wire_error;
use crate::handle::Host as _;
use crate::runtime::ProfileRuntime;
use crate::shared::providers::connected;
use crate::shared::sandboxes::{REPOSITORY, SAID, SANDBOX, Sandbox, usual_provider};
use crate::{HostId, pairing};

/// The folder, in the profile's, of what sandboxes started here are still to
/// be handed.
const TASKS: &str = "sandbox-tasks";

pub(super) fn invalid(said: impl Into<String>) -> wire::Error {
    wire_error(ErrorCode::InvalidArgument, said)
}

/// The message `agent` is started with, drawn as its own chat will once there
/// is one. None where it has a picture or a file: those are the sandbox's to
/// show, and it has them only then.
fn first_message(
    agent: &wire::CreateAgentRequest,
    from_person: bool,
    at_ms: i64,
) -> Option<wire::Item> {
    let first = agent.initial_prompt.as_ref()?;
    let prompt = first.prompt.as_ref()?;
    if !prompt.attachments.is_empty() {
        return None;
    }
    let kind = wire::agents::kind_of(&agent.provider);
    let body = match kind {
        Kind::Claude => wire::ClaudeItem {
            kind: Some(wire::claude_item::Kind::Prompt(wire::Prompt::default())),
        }
        .encode_to_vec(),
        Kind::Codex => wire::CodexItem {
            kind: Some(wire::codex_item::Kind::Prompt(wire::Prompt::default())),
        }
        .encode_to_vec(),
        _ => wire::AcpItem {
            kind: Some(wire::acp_item::Kind::Prompt(wire::Prompt::default())),
        }
        .encode_to_vec(),
    };
    Some(wire::Item {
        key: "first".to_owned(),
        order: 1,
        revision: 1,
        input_id: first.input_id.clone(),
        text: prompt.text.clone(),
        kind: kind as i32,
        body,
        at_ms,
        from_person,
        ..wire::Item::default()
    })
}

impl ProfileRuntime {
    /// Offers the folder a person started a task from as it does one an agent
    /// was started in: its checkout has the files the task may want.
    async fn keep_checkout(&self, folder: String) {
        if folder.is_empty() {
            return;
        }
        let kept = os::task::aside(move || {
            let path = crate::plain_paths::canonical(Path::new(&folder)).ok()?;
            path.into_os_string().into_string().ok()
        });
        if let Ok(Some(path)) = kept.await {
            let _ = self.ask(ClientRequest::KeepFolder { path }).await;
        }
    }

    pub(crate) async fn start_task(
        &self,
        caller: &Caller,
        mut asked: StartTaskRequest,
    ) -> Result<StartTaskResponse, wire::Error> {
        let id = HostId::from_slice(&asked.sandbox_id)
            .map_err(|_| invalid("the sandbox's id is not sixteen bytes"))?;
        if self.sandboxed().is_some() {
            return Err(wire_error(
                ErrorCode::PermissionDenied,
                "you are in a sandbox, and a sandbox starts no others: start it here, with \
                 workspace here or new_worktree",
            ));
        }
        if let Some(sandbox) = self.shared_sandbox(id) {
            // Asked twice, and answered the same.
            return Ok(StartTaskResponse {
                agent: row_of(id, &sandbox, wire::Phase::Starting),
            });
        }
        if self.is_deleted(id) {
            return Ok(StartTaskResponse::default());
        }
        asked.repository = git_facts::remote_identity(&asked.repository);
        // Kept here and nowhere else: a sandbox could claim any agent as the
        // one it was started for.
        let starter = match caller {
            Caller::Agent { agent, .. } if agent.host == self.host() => Some(*agent),
            _ => None,
        };
        let (asked, _one) = match starter {
            Some(starter) => {
                let asked = self.settled(asked).await?;
                let one = self.sandboxes.one_at_a_time.lock().await;
                self.make_room(starter.agent, false).await?;
                (asked, Some(one))
            }
            None => {
                let agent = asked.agent.get_or_insert_default();
                self.keep_checkout(std::mem::take(&mut agent.folder)).await;
                (asked, None)
            }
        };
        let mut agent = asked.agent.ok_or_else(|| invalid("a task has an agent"))?;
        let agent_id = uuid::Uuid::from_slice(&agent.agent_id)
            .map_err(|_| invalid("the agent's id is not sixteen bytes"))?;
        let sandbox_provider_id =
            self.provider_for(asked.sandbox_provider_id, &asked.repository)?;
        let name = agent.name.clone().filter(|name| !name.is_empty());
        let name = name.unwrap_or_else(|| {
            daemon_core::names::assign_name(u128::from_be_bytes(*agent_id.as_bytes()), &|_| false)
        });
        crate::runtime::name_refusal(&name).map_err(|error| error.to_wire())?;
        if starter.is_some() {
            self.is_free(&name).await?;
        }
        agent.name = Some(name.clone());
        let chat = SharedChat {
            agent_id: agent.agent_id.clone(),
            provider: agent.provider.clone(),
            name,
            title: None,
            folder: match asked.repository.rsplit('/').next() {
                None | Some("") => "~".to_owned(),
                Some(repository) => format!("/work/{repository}"),
            },
            created_at_ms: self.clock_now(),
            filing: wire::Filing::Open as i32,
        };
        let by = starter.map(|starter| wire::AgentRef {
            host_id: starter.host.as_bytes().to_vec(),
            agent_id: starter.agent.as_bytes().to_vec(),
        });
        let (parent, started_by) = match agent.top_level {
            true => (None, by),
            false => (by, None),
        };
        let sandbox = SharedSandbox {
            purpose: SandboxPurpose::Chat as i32,
            parent,
            started_by,
            repository: asked.repository.clone(),
            sandbox_provider_id: sandbox_provider_id.clone(),
            start_from: asked.start_from.clone(),
            outside_author: asked.outside_author.clone(),
            ..SharedSandbox::default()
        };
        let settings = agent.settings.clone();
        let first = first_message(&agent, starter.is_none(), self.clock_now());
        let is_first = self
            .shared()
            .read(|list| sets_up_first(list, &sandbox.repository));
        let task = SandboxConfig {
            // Not a subagent: whoever started it waits for something else.
            sets_up_first: is_first && sandbox.parent.is_none(),
            starter: starter.map(|starter| SandboxStarter {
                host_id: starter.host.as_bytes().to_vec(),
                agent: caller.stated(),
            }),
            work: Some(Work::Task(agent)),
            ..SandboxConfig::default()
        };
        self.remember_provider(&asked.repository, sandbox_provider_id)?;
        let mut agent = self
            .make_sandbox(id, sandbox, Some(chat), task, first)
            .await?;
        if let Some(agent) = &mut agent {
            agent.status.get_or_insert_default().settings = settings;
        }
        Ok(StartTaskResponse { agent })
    }

    /// Writes down everything a new sandbox needs: `sandbox` for the list,
    /// but for its key, with `chat`, and what it is to be handed, `task`. Answers
    /// that chat as it is listed here from now on, opening with the message
    /// `first`.
    pub(super) async fn make_sandbox(
        &self,
        id: HostId,
        sandbox: SharedSandbox,
        chat: Option<SharedChat>,
        task: SandboxConfig,
        first: Option<wire::Item>,
    ) -> Result<Option<wire::Agent>, wire::Error> {
        let failed = |error: &dyn std::fmt::Display| {
            wire_error(ErrorCode::Internal, format!("starting a sandbox: {error}"))
        };
        let (identity, pubkey) = DeviceIdentity::new_key().map_err(|error| failed(&error))?;
        let sandbox = SharedSandbox {
            pubkey,
            started_by_host_id: self.host().as_bytes().to_vec(),
            ..sandbox
        };
        // A phone has no Git to ask.
        let (git_name, git_email) = match self.launch().runs_programs {
            true => git_person().await,
            false => Default::default(),
        };
        let repository = (!sandbox.repository.is_empty()).then(|| SandboxRepository {
            address: sandbox.repository.clone(),
            start_from: sandbox.start_from.clone(),
            git_name,
            git_email,
        });
        let task = SandboxConfig {
            identity,
            repository,
            ..task
        };
        // With the sandbox's key in it, so it does not outlive a start that
        // failed.
        let kept = self.keep_and_list(id, sandbox, chat, &task, first);
        let kept = kept.await;
        if kept.is_err() {
            self.has_its_task(id);
        }
        kept
    }

    /// Keeps `task` until the sandbox has it, and has the sandbox looked after.
    async fn keep_and_list(
        &self,
        id: HostId,
        sandbox: SharedSandbox,
        chat: Option<SharedChat>,
        task: &SandboxConfig,
        first: Option<wire::Item>,
    ) -> Result<Option<wire::Agent>, wire::Error> {
        let failed = |error: &dyn std::fmt::Display| {
            wire_error(ErrorCode::Internal, format!("starting a sandbox: {error}"))
        };
        // The run of the agent that waits for it.
        let waits = task
            .starter
            .as_ref()
            .and_then(|starter| starter.agent.as_ref());
        let waits = waits.map(|agent| agent.incarnation);
        let pubkey = sandbox.pubkey.clone();
        let path = self.task_path(id);
        let bytes = task.encode_to_vec();
        os::task::aside(move || {
            let folder = path.parent().expect("a task is in a folder");
            os::fs::create_private_dir(folder)?;
            os::fs::write_durably(&path, &bytes)
        })
        .await
        .flatten()
        .map_err(|error| failed(&error))?;

        let edge = self
            .edge()
            .ok_or_else(|| failed(&"amux is only just starting"))?;
        let device = SharedDevice {
            platform: wire::Platform::Linux as i32,
            name: self.runs_on(&sandbox.sandbox_provider_id),
            pubkey,
            ..SharedDevice::default()
        };
        let started_for = starter_of(&sandbox);
        edge.assign(id, device, Role::Sandbox { started_for })
            .await
            .map_err(|error| failed(&error))?;
        let whole = Sandbox {
            started: sandbox,
            said: SharedSandboxSaid {
                chat,
                ..SharedSandboxSaid::default()
            },
            ..Sandbox::default()
        };
        let chat = row_of(id, &whole, wire::Phase::Starting).map(|chat| wire::Agent {
            parent_incarnation: waits
                .filter(|_| whole.started.parent.is_some())
                .unwrap_or_default(),
            ..chat
        });
        if let Some(chat) = chat.clone() {
            pairing::ask(
                &*edge,
                ClientRequest::AwaitChat {
                    chat: Box::new(chat),
                    first: first.map(Box::new),
                    filed: false,
                },
            )
            .await?;
        }
        // Last: once it is in the list, it is looked after.
        let (said, started) = (whole.said.encode_to_vec(), whole.started.encode_to_vec());
        let kept = [
            (format!("{SAID}{id}"), Some(said)),
            (format!("{SANDBOX}{id}"), Some(started)),
        ];
        self.shared()
            .change_all(|_| kept.into())
            .map_err(|error| error.to_wire())?;
        Ok(chat)
    }

    /// Refuses an agent a name another in some sandbox has. Each is a host of
    /// its own, and those on one provider go by one name, so nothing else
    /// would tell the two apart.
    async fn is_free(&self, name: &str) -> Result<(), wire::Error> {
        let named = name.to_owned();
        let rows = self.read_store(move |store| {
            let mut rows = store.agents().unwrap_or_default();
            rows.retain(|row| row.name == named && row.native.is_none());
            rows
        });
        let rows = rows.await.unwrap_or_default();
        let in_sandbox = |row: &store::AgentRow| {
            HostId::from_slice(&row.agent.host).is_ok_and(|host| self.sandboxes.get(host).is_some())
        };
        match rows.iter().any(in_sandbox) {
            true => Err(crate::runtime::RegistryError::NameTaken(name.to_owned()).to_wire()),
            false => Ok(()),
        }
    }

    /// The account a task runs on: the one named and no other, else the usual
    /// one.
    pub(super) fn provider_for(
        &self,
        named: Vec<u8>,
        address: &str,
    ) -> Result<Vec<u8>, wire::Error> {
        let (known, usual) = self.shared().read(|list| {
            let known: Vec<Vec<u8>> = connected(list)
                .map(|(id, _)| id.as_bytes().to_vec())
                .collect();
            (known, usual_provider(list, Some(address)))
        });
        let is_on = |id: Vec<u8>| {
            let held = self.connected_as(&id);
            match held.and_then(|(id, account)| self.held(id, &account)) {
                Some(Held::Offline) => Err(wire_error(
                    ErrorCode::Unavailable,
                    format!("{} is offline", self.runs_on(&id)),
                )),
                _ => Ok(id),
            }
        };
        if !named.is_empty() {
            return match known.contains(&named) {
                true => is_on(named),
                false => Err(wire_error(
                    ErrorCode::FailedPrecondition,
                    "where this sandbox was to run is no longer connected",
                )),
            };
        }
        let usual = usual.ok_or_else(|| match known.is_empty() {
            true => none_connected(),
            false => {
                let names: Vec<String> = known.iter().map(|id| self.runs_on(id)).collect();
                wire_error(
                    ErrorCode::FailedPrecondition,
                    format!(
                        "say which provider the sandbox is to run on: {}",
                        names.join(" or ")
                    ),
                )
            }
        })?;
        is_on(usual)
    }

    fn remember_provider(
        &self,
        address: &str,
        sandbox_provider_id: Vec<u8>,
    ) -> Result<(), wire::Error> {
        if address.is_empty() {
            return Ok(());
        }
        let used = SharedRepository {
            sandbox_provider_id,
        };
        self.shared()
            .set(&format!("{REPOSITORY}{address}"), used.encode_to_vec())
            .map(drop)
            .map_err(|error| error.to_wire())
    }

    fn task_path(&self, id: HostId) -> PathBuf {
        self.dir().join(TASKS).join(id.to_string())
    }

    pub(super) fn has_task_for(&self, id: HostId) -> bool {
        self.task_path(id).exists()
    }

    /// Whether a sandbox started here has yet to be handed its work, which
    /// no other device can do.
    pub fn starts_a_sandbox(&self) -> bool {
        let tasks = std::fs::read_dir(self.dir().join(TASKS));
        tasks.is_ok_and(|mut tasks| tasks.next().is_some())
    }

    /// Drops what is still to be handed to no sandbox in the list, as amux that
    /// ended in the middle of a start leaves. Before any other start.
    pub(super) fn drop_left_tasks(&self) {
        let Ok(tasks) = std::fs::read_dir(self.dir().join(TASKS)) else {
            return;
        };
        for task in tasks.flatten() {
            let id = task.file_name().to_str().and_then(|id| id.parse().ok());
            if id.is_none_or(|id| self.shared_sandbox(id).is_none()) {
                let _ = std::fs::remove_file(task.path());
            }
        }
    }

    /// What the sandbox `id`, started here, is still to be handed.
    pub(super) fn task_for(&self, id: HostId) -> Option<SandboxConfig> {
        SandboxConfig::decode(&*std::fs::read(self.task_path(id)).ok()?).ok()
    }

    /// Has the commits made in a sandbox be by its person's GitHub account
    /// where the device that started it could not say who they are by. Asked
    /// as the task is handed over, so that the chat opens without waiting for
    /// GitHub; without an answer Git makes a name up from the machine's.
    pub(super) async fn say_who_commits(&self, repository: &mut SandboxRepository) {
        if !repository.git_name.is_empty() && !repository.git_email.is_empty() {
            return;
        }
        let Some((name, email)) = self.github_committer().await else {
            return;
        };
        for (known, github) in [
            (&mut repository.git_name, name),
            (&mut repository.git_email, email),
        ] {
            if known.is_empty() {
                *known = github;
            }
        }
    }

    /// The sandbox `id` has its task, or never will.
    pub(super) fn has_its_task(&self, id: HostId) {
        let _ = std::fs::remove_file(self.task_path(id));
    }
}

/// The agent the sandbox was started for, as its entry in the list says: the
/// device that agent is on writes it there.
pub(super) fn starter_of(sandbox: &SharedSandbox) -> Option<Starter> {
    let agent = sandbox.parent.as_ref().or(sandbox.started_by.as_ref())?;
    let host = HostId::from_slice(&agent.host_id).ok()?;
    Some(Starter::new(
        host,
        HostId::from_slice(&agent.agent_id).ok()?,
    ))
}

/// Who this device's Git says makes its commits; nothing where it has no Git
/// or was never told.
async fn git_person() -> (String, String) {
    os::task::aside(|| {
        let of = |key: &str| {
            let home = std::env::home_dir().unwrap_or_default();
            git_facts::configured::git(&home, &["config", "--get", key]).unwrap_or_default()
        };
        (of("user.name"), of("user.email"))
    })
    .await
    .unwrap_or_default()
}
