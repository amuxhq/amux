//! The family of an agent here that has subagents in sandboxes.
//!
//! On any other host a subagent follows its parent by itself: that host
//! hears of the parent's end. A sandbox hears nothing of this device's
//! agents, so this device does it for it, waking it if need be. And what
//! becomes of a machine only this device sees, so it tells the parent of a
//! subagent that will not report.
//!
//! What is to be done is read from the rows each time, and none is kept: a
//! device that was off, or restarts halfway, finds the same.

use std::collections::BTreeMap;

use prost::Message as _;
use tonic::Request;
use tonic::metadata::MetadataValue;
use uuid::Uuid;
use wire::inventory_event::Of;
use wire::{
    AgentRef, AgentSender, ChildReport, DeleteAgentRequest, DeliverReportRequest, Envelope,
    ErrorCode, ExitCause, Exited, Filing, IncarnationEnd, Lifecycle, MessageBody, SandboxTrouble,
    Sender, SetFilingRequest, SetUpUse, child_report, envelope, sender,
};

use super::setup::Before;
use super::{Runtime, Standing, awake};
use crate::HostId;
use crate::runtime::ProfileRuntime;

/// How long before what failed is tried again, and before the stream of rows
/// is opened again after it ended.
const AGAIN: std::time::Duration = std::time::Duration::from_secs(30);

/// What an agent here has its subagent in a sandbox do, by having ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follows {
    /// It stopped, or was closed.
    Stop,
    /// It was deleted.
    Delete,
}

/// Has the subagents in sandboxes follow their parents here.
pub(super) async fn follow(runtime: Runtime) {
    let mut doing: BTreeMap<HostId, tokio::task::JoinHandle<()>> = BTreeMap::new();
    loop {
        let Some(me) = runtime.upgrade() else { return };
        let own = me.host();
        let opened = me.subscribe_inventory().await;
        let mut inventory = match opened {
            Ok(inventory) => inventory,
            Err(_) => {
                drop(me);
                tokio::time::sleep(AGAIN).await;
                continue;
            }
        };
        drop(me);
        let mut ended = true;
        loop {
            let Some(me) = runtime.upgrade() else { return };
            if std::mem::take(&mut ended) {
                doing.retain(|_, doing| !doing.is_finished());
                for (sandbox, child, follows) in me.follow_now().await {
                    doing.entry(sandbox).or_insert_with(|| {
                        tokio::spawn(carry_out(runtime.clone(), sandbox, child, follows))
                    });
                }
            }
            drop(me);
            let event = tokio::select! {
                event = inventory.next() => event,
                () = tokio::time::sleep(AGAIN), if !doing.is_empty() => {
                    ended = true;
                    continue;
                }
            };
            let Some(event) = event else { break };
            ended = match &event.of {
                Some(Of::Agent(agent)) => {
                    agent.host_id == own.as_bytes()
                        && (agent.lifecycle() == Lifecycle::Exited
                            || agent.filing() == Filing::Closed)
                }
                Some(Of::AgentRemoved(removed)) => removed.host_id == own.as_bytes(),
                Some(Of::CaughtUp(_)) => true,
                _ => false,
            };
        }
    }
}

impl ProfileRuntime {
    /// The subagents in sandboxes whose parent here has ended and that have
    /// not followed it.
    async fn follow_now(&self) -> Vec<(HostId, Vec<u8>, Follows)> {
        let own = self.host();
        let rows = self.read_store(|store| store.agents()).await;
        let Ok(Ok(rows)) = rows else {
            return Vec::new();
        };
        let mut follow = Vec::new();
        for unit in self.sandboxes.all() {
            let Some(starter) = self.started_here(unit.id) else {
                continue;
            };
            let is = |key: &store::AgentKey, host: HostId| key.host == host.as_bytes();
            let parent = rows
                .iter()
                .find(|row| is(&row.agent, own) && row.agent.agent == starter.as_bytes());
            let children = rows.iter().filter(|row| {
                let of = row.parent.as_ref();
                is(&row.agent, unit.id)
                    && of.is_some_and(|of| is(of, own) && of.agent == starter.as_bytes())
            });
            for child in children {
                let follows = match parent {
                    None => Follows::Delete,
                    // One it wrote to since it was started again is of its
                    // new life.
                    Some(parent) if child.parent_incarnation > parent.incarnation => continue,
                    Some(parent)
                        if (parent.is_closed() && !child.is_closed())
                            || (parent.lifecycle == Lifecycle::Exited as i32
                                && child.lifecycle == Lifecycle::Live as i32) =>
                    {
                        Follows::Stop
                    }
                    Some(_) => continue,
                };
                follow.push((unit.id, child.agent.agent.clone(), follows));
            }
        }
        follow
    }

    /// The sandbox is no longer an agent's: its chat is one of the person's.
    fn let_go_by_its_starter(&self, sandbox: HostId) -> Result<(), wire::Error> {
        let Some(mut held) = self.shared_sandbox(sandbox) else {
            return Ok(());
        };
        (held.parent, held.started_by) = (None, None);
        self.keep_sandbox(sandbox, &held)
    }

    /// The report the agent here that waits for the subagent in `sandbox`
    /// gets in place of the subagent's own, for one that will not come: it is
    /// told what a subagent's end tells it anywhere. None where none waits.
    /// The same end has the same id, and is told once.
    pub(crate) async fn owed_for(
        &self,
        sandbox: HostId,
        cause: ExitCause,
        detail: String,
    ) -> Option<DeliverReportRequest> {
        let starter = self.started_here(sandbox)?;
        let own = self.host();
        let rows = self.read_store(|store| store.agents()).await.ok()?.ok()?;
        let child = rows.into_iter().find(|row| {
            row.agent.host == sandbox.as_bytes()
                && row.lifecycle == Lifecycle::Live as i32
                && row
                    .parent
                    .as_ref()
                    .is_some_and(|of| of.host == own.as_bytes() && of.agent == starter.as_bytes())
        })?;
        let mut of = sandbox.as_bytes().to_vec();
        of.extend(child.incarnation.to_be_bytes());
        of.extend(detail.as_bytes());
        Some(DeliverReportRequest {
            id: Uuid::new_v5(&Uuid::NAMESPACE_OID, &of).as_bytes().to_vec(),
            child_agent_id: child.agent.agent,
            child_name: child.name,
            parent_agent_id: starter.as_bytes().to_vec(),
            report: Some(ChildReport {
                to_incarnation: child.parent_incarnation,
                from_incarnation: child.incarnation,
                end: Some(child_report::End::Exited(Exited {
                    ended: Some(IncarnationEnd {
                        cause: cause as i32,
                        detail: Some(detail),
                        ..IncarnationEnd::default()
                    }),
                })),
            }),
        })
    }

    /// Delivers what [`Self::owed_for`] answered.
    pub(crate) async fn tell_parent(&self, sandbox: HostId, report: DeliverReportRequest) {
        if let Err(error) = self.deliver_report(sandbox, report).await {
            tracing::info!(%error, %sandbox, "its parent was not told what became of a subagent");
        }
    }
}

/// Tells the parent of the subagent in `sandbox` that it starts on a plain
/// clone, where it waited for its repository's setup and that was given up. A
/// parent that heard as much when it started it is told nothing.
pub(super) async fn starts_bare(runtime: Runtime, sandbox: HostId) {
    let Some(me) = runtime.upgrade() else { return };
    let (Some(shared), Some(task)) = (me.shared_sandbox(sandbox), me.task_for(sandbox)) else {
        return;
    };
    let (Some(parent), Some(chat)) = (&shared.parent, &shared.chat) else {
        return;
    };
    let before = me.set_up_before(&shared);
    let Some(gave_up @ Before::GaveUp(_)) = before else {
        return;
    };
    if parent.host_id != me.host().as_bytes() || task.set_up_use() == SetUpUse::GaveUp {
        return;
    }
    let envelope = Envelope {
        // The same after a restart, and taken once.
        id: Uuid::new_v5(&Uuid::NAMESPACE_OID, sandbox.as_bytes())
            .as_bytes()
            .to_vec(),
        from: Some(Sender {
            value: Some(sender::Value::Agent(AgentSender {
                agent: Some(AgentRef {
                    host_id: sandbox.as_bytes().to_vec(),
                    agent_id: chat.agent_id.clone(),
                }),
                name: chat.name.clone(),
            })),
        }),
        to: Some(parent.clone()),
        body: Some(envelope::Body::Message(MessageBody {
            text: gave_up.to_string(),
            attachments: Vec::new(),
        })),
    };
    if let Err(error) = me.send_envelope(envelope).await {
        tracing::info!(%error, %sandbox, "its parent was not told that a subagent starts bare");
    }
}

/// Tells the parent of the subagent in `sandbox` that it stands so that no
/// report is coming until a person does something, or ever.
pub(super) async fn will_not_report(runtime: Runtime, sandbox: HostId, stands: Standing) {
    let Some(me) = runtime.upgrade() else { return };
    let on = me.host_name(sandbox);
    let (cause, detail) = match stands.trouble {
        SandboxTrouble::Gone => (
            ExitCause::EndedUnexpectedly,
            format!("{on} no longer has its sandbox, and what it had not pushed is lost"),
        ),
        _ => (
            ExitCause::CouldNotStart,
            format!(
                "its sandbox on {on} is not up, and stays so until the person sees to it: {}",
                stands.said
            ),
        ),
    };
    if let Some(report) = me.owed_for(sandbox, cause, detail).await {
        me.tell_parent(sandbox, report).await;
    }
}

async fn carry_out(runtime: Runtime, sandbox: HostId, child: Vec<u8>, follows: Follows) {
    if let Err(error) = followed(&runtime, sandbox, child, follows).await {
        // Looked at again before long, and whenever this device starts.
        tracing::info!(message = %error.message, %sandbox, ?follows, "a subagent has yet to follow its parent");
        tokio::time::sleep(AGAIN).await;
    }
}

async fn followed(
    runtime: &Runtime,
    sandbox: HostId,
    child: Vec<u8>,
    follows: Follows,
) -> Result<(), wire::Error> {
    let gone = || crate::grpc::wire_error(ErrorCode::Unavailable, "the profile is stopping");
    if follows == Follows::Delete {
        let me = runtime.upgrade().ok_or_else(gone)?;
        let unit = me.sandbox_unit(sandbox)?;
        let lost = unit.standing().borrow().trouble == SandboxTrouble::Gone;
        if lost {
            return me.delete_sandbox(sandbox);
        }
    }
    let _awake = awake(runtime, sandbox).await?;
    let me = runtime.upgrade().ok_or_else(gone)?;
    let channel = me.reach(sandbox).await;
    let channel = channel.map_err(|why| why.error(&me.host_name(sandbox)))?;
    let mut agents = wire::agent_service_client(channel);
    let asked = match follows {
        Follows::Stop => {
            let close = SetFilingRequest {
                agent_id: child,
                filing: Filing::Closed as i32,
            };
            agents.set_filing(by_its_person(close)).await.map(drop)
        }
        Follows::Delete => {
            let delete = DeleteAgentRequest {
                agent_id: child,
                ..DeleteAgentRequest::default()
            };
            agents.delete_agent(by_its_person(delete)).await.map(drop)
        }
    };
    let Err(status) = asked else { return Ok(()) };
    match link_layer::net_error::from_status(&status) {
        Some(error) if error.code() == ErrorCode::NotFound => Ok(()),
        // It has work that is nowhere else, which nobody said may go: the
        // chat stays, as one of the person's own.
        Some(error)
            if follows == Follows::Delete && error.code() == ErrorCode::FailedPrecondition =>
        {
            me.let_go_by_its_starter(sandbox)
        }
        Some(error) => Err(error),
        None => Err(crate::grpc::wire_error(
            ErrorCode::Unavailable,
            status.message(),
        )),
    }
}

/// `message` as asked by the person here, whose agent it was.
fn by_its_person<T>(message: T) -> Request<T> {
    let mut request = Request::new(message);
    let caller = wire::Caller::person(analytics::Token::as_str(analytics::Client::Other));
    let caller = MetadataValue::from_bytes(&caller.encode_to_vec());
    request
        .metadata_mut()
        .insert_bin(wire::CALLER_HEADER, caller);
    request
}
