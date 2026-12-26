//! Starting a task in a sandbox of its own.
//!
//! Everything is written down before anything is asked of a provider: the
//! sandbox in the shared list, its chat among this device's chats, and what
//! it is to be handed, in a private file here. So the chat opens at once,
//! and a device that restarts carries on.

use std::path::PathBuf;

use daemon_core::payload::ClientRequest;
use link_layer::identity::DeviceIdentity;
use link_layer::trust::Role;
use prost::Message as _;
use wire::sandbox_config::Work;
use wire::{
    ErrorCode, SandboxConfig, SandboxRepository, SharedDevice, SharedRepository, SharedSandbox,
    StartTaskRequest,
};

use crate::api::Caller;
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::shared::providers::connected;
use crate::shared::sandboxes::{REPOSITORY, repository};
use crate::{HostId, pairing};

/// The folder, in the profile's, of what sandboxes started here are still to
/// be handed.
const TASKS: &str = "sandbox-tasks";

fn invalid(said: impl Into<String>) -> wire::Error {
    wire_error(ErrorCode::InvalidArgument, said)
}

impl ProfileRuntime {
    pub(crate) async fn start_task(
        &self,
        caller: &Caller,
        asked: StartTaskRequest,
    ) -> Result<(), wire::Error> {
        let id = HostId::from_slice(&asked.sandbox_id)
            .map_err(|_| invalid("the sandbox's id is not sixteen bytes"))?;
        if self.sandboxed().is_some() {
            return Err(wire_error(
                ErrorCode::PermissionDenied,
                "a sandbox does not start others",
            ));
        }
        if self.shared_sandbox(id).is_some() || self.is_deleted(id) {
            // Asked twice, and answered the same.
            return Ok(());
        }
        let mut agent = asked.agent.ok_or_else(|| invalid("a task has an agent"))?;
        let agent_id = uuid::Uuid::from_slice(&agent.agent_id)
            .map_err(|_| invalid("the agent's id is not sixteen bytes"))?;
        let provider_id = self.provider_for(asked.provider_id, &asked.repository)?;
        let kind = wire::agents::own_provider(&agent.provider)
            .map_or(wire::Kind::Acp, |provider| provider.kind);
        let name = agent.name.clone().filter(|name| !name.is_empty());
        let name = name.unwrap_or_else(|| {
            daemon_core::names::assign_name(u128::from_be_bytes(*agent_id.as_bytes()), &|_| false)
        });
        crate::runtime::name_refusal(&name).map_err(|error| error.to_wire())?;
        agent.name = Some(name.clone());
        let failed = |error: &dyn std::fmt::Display| {
            wire_error(ErrorCode::Internal, format!("starting a sandbox: {error}"))
        };
        let (identity, pubkey) = DeviceIdentity::new_key().map_err(|error| failed(&error))?;
        let sandbox = SharedSandbox {
            repository: asked.repository.clone(),
            provider_id: provider_id.clone(),
            start_from: asked.start_from.clone(),
            pubkey: pubkey.clone(),
            ..SharedSandbox::default()
        };
        let (git_name, git_email) = git_person().await;
        let repository = (!asked.repository.is_empty()).then_some(SandboxRepository {
            address: asked.repository,
            start_from: asked.start_from,
            git_name,
            git_email,
        });
        let task = SandboxConfig {
            identity,
            work: Some(Work::Task(agent.clone())),
            repository,
            ..SandboxConfig::default()
        };
        let path = self.task_path(id);
        let bytes = task.encode_to_vec();
        os::task::aside(move || {
            let folder = path.parent().expect("a task is in a folder");
            os::fs::create_private_dir(folder)?;
            os::fs::write_durably(&path, &bytes)
        })
        .await
        .map_err(|error| failed(&error))?;

        let edge = self
            .edge()
            .ok_or_else(|| failed(&"amux is only just starting"))?;
        let device = SharedDevice {
            platform: wire::Platform::Linux as i32,
            name: self.runs_on(&provider_id),
            pubkey,
            ..SharedDevice::default()
        };
        // Kept here and nowhere else: a sandbox could claim any agent as the
        // one it was started for.
        let started_for = match caller {
            Caller::Agent { agent, .. } if agent.host == self.host() => {
                Some(*agent.agent.as_bytes())
            }
            _ => None,
        };
        edge.assign(id, device, Role::Sandbox { started_for })
            .await
            .map_err(|error| failed(&error))?;
        let chat = wire::Agent {
            agent_id: agent.agent_id.clone(),
            host_id: id.as_bytes().to_vec(),
            kind: kind as i32,
            provider: agent.provider.clone(),
            name,
            folder: match sandbox.repository.is_empty() {
                true => "~".to_owned(),
                false => format!(
                    "/work/{}",
                    sandbox.repository.rsplit('/').next().unwrap_or_default()
                ),
            },
            created_at_ms: self.clock_now(),
            lifecycle: wire::Lifecycle::Live as i32,
            incarnation: 1,
            status: Some(Box::new(wire::AgentStatus {
                phase: wire::Phase::Starting as i32,
                phase_since_ms: self.clock_now(),
                ..wire::AgentStatus::default()
            })),
            ..wire::Agent::default()
        };
        pairing::ask(&*edge, ClientRequest::AwaitChat(Box::new(chat))).await?;
        self.remember_provider(&sandbox.repository, provider_id)?;
        // Last: once it is in the list, it is looked after.
        self.keep_sandbox(id, &sandbox)
    }

    /// The account a task runs on: the one named, else the one the
    /// repository's last ran on, else the only one there is.
    fn provider_for(&self, named: Vec<u8>, address: &str) -> Result<Vec<u8>, wire::Error> {
        let (known, last) = self.shared().read(|list| {
            let known: Vec<Vec<u8>> = connected(list)
                .map(|(id, _)| id.as_bytes().to_vec())
                .collect();
            (known, repository(list, address))
        });
        let last = last.map(|repository| repository.provider_id);
        let named = Some(named).filter(|named| !named.is_empty());
        named
            .or(last)
            .filter(|id| known.contains(id))
            .or_else(|| known.first().filter(|_| known.len() == 1).cloned())
            .ok_or_else(|| {
                wire_error(
                    ErrorCode::FailedPrecondition,
                    "say which connected provider the sandbox is to run on",
                )
            })
    }

    fn remember_provider(&self, address: &str, provider_id: Vec<u8>) -> Result<(), wire::Error> {
        if address.is_empty() {
            return Ok(());
        }
        let held = self.shared().read(|list| repository(list, address));
        let kept = SharedRepository {
            provider_id,
            ..held.unwrap_or_default()
        };
        self.shared()
            .set(&format!("{REPOSITORY}{address}"), kept.encode_to_vec())
            .map(drop)
            .map_err(|error| error.to_wire())
    }

    fn task_path(&self, id: HostId) -> PathBuf {
        self.dir().join(TASKS).join(id.to_string())
    }

    pub(super) fn has_task_for(&self, id: HostId) -> bool {
        self.task_path(id).exists()
    }

    /// What the sandbox `id`, started here, is still to be handed.
    pub(super) fn task_for(&self, id: HostId) -> Option<SandboxConfig> {
        SandboxConfig::decode(&*std::fs::read(self.task_path(id)).ok()?).ok()
    }

    /// The sandbox `id` has its task, or never will.
    pub(super) fn has_its_task(&self, id: HostId) {
        let _ = std::fs::remove_file(self.task_path(id));
    }
}

/// Who this device's Git says makes its commits; nothing where it has no Git
/// or was never told.
async fn git_person() -> (String, String) {
    os::task::aside(|| {
        let of = |key: &str| {
            let home = std::env::home_dir().unwrap_or_default();
            crate::workspaces::git(&home, &["config", "--get", key]).unwrap_or_default()
        };
        (of("user.name"), of("user.email"))
    })
    .await
    .unwrap_or_default()
}
