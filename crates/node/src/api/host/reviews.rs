//! ReviewService: what changed in this host's agents' working trees, and a
//! person's review of one's changes.
//!
//! Answered only for this host's own agents, whose working trees and
//! snapshots are here: a copy of another host's agent is not found,
//! naming the host that runs it. A person may ask what changed of any
//! agent, and an agent of its own children. The review's calls are a
//! person's alone, whichever way an agent's call comes: reviews are
//! written by people, and an agent reads what it is sent. A provider's
//! subagent has none: its changes are in its parent's.

use std::sync::{Arc, Weak};

use store::AgentRow;
use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status};
use wire::review_service_server::ReviewService;
use wire::{
    EditReviewRequest, EditReviewResponse, ErrorCode, GetChangesRequest, GetChangesResponse,
    GetReviewFilesRequest, GetReviewFilesResponse, OpenReviewRequest, OpenReviewResponse,
};

use crate::api::caller::{Caller, for_a_caller};
use crate::grpc::{EventStream, agent_id, status, upgrade, wire_error};
use crate::runtime::ProfileRuntime;

/// Mounts ReviewService: on every entry, since who may make each of its
/// calls is the same wherever the call came in.
pub(in crate::api) fn mount(routes: &mut RoutesBuilder, runtime: &Weak<ProfileRuntime>) {
    routes.add_service(for_a_caller(wire::review_service_server(Reviews {
        runtime: runtime.clone(),
    })));
}

#[derive(Clone)]
struct Reviews {
    runtime: Weak<ProfileRuntime>,
}

/// What a call is answered with: the runtime, the own agent's row the
/// call names, and the request.
type Asked<T> = (Arc<ProfileRuntime>, AgentRow, T);

impl Reviews {
    /// `request` as a person asks it of one of this host's own agents,
    /// named by `agent`; refused for an agent, for an agent this host only
    /// holds a copy of, and for a provider's subagent.
    async fn asked<T>(
        &self,
        request: Request<T>,
        agent: impl FnOnce(&T) -> &[u8],
    ) -> Result<Asked<T>, Status> {
        if let Caller::Agent { .. } = Caller::of(&request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "reviews are written by people",
            )));
        }
        let runtime = upgrade(&self.runtime)?;
        let request = request.into_inner();
        let row = runtime
            .own_row(agent_id(agent(&request))?)
            .await
            .map_err(|error| status(error.to_wire()))?;
        // A provider's subagent works in its parent's folder, so its changes
        // are its parent's review's. It has no directory of its own either:
        // the daemon's startup sweep counts none for it and removes one made
        // under its id, which would strand the review's rows.
        if row.native.is_some() {
            return Err(status(wire_error(
                ErrorCode::FailedPrecondition,
                "a provider's subagent works in its parent's folder, so its changes are in its parent's review",
            )));
        }
        Ok((runtime, row, request))
    }
}

#[tonic::async_trait]
impl ReviewService for Reviews {
    async fn get_changes(
        &self,
        request: Request<GetChangesRequest>,
    ) -> Result<Response<GetChangesResponse>, Status> {
        let caller = Caller::of(&request)?;
        let runtime = upgrade(&self.runtime)?;
        super::changes::get_changes(&runtime, request.into_inner(), &caller)
            .await
            .map(Response::new)
    }

    async fn open_review(
        &self,
        request: Request<OpenReviewRequest>,
    ) -> Result<Response<OpenReviewResponse>, Status> {
        let (runtime, row, request) = self
            .asked(request, |request| request.agent_id.as_slice())
            .await?;
        let review = crate::reviews::open(&runtime, row, request).await?;
        Ok(Response::new(OpenReviewResponse {
            review: Some(review),
        }))
    }

    type GetReviewFilesStream = EventStream<GetReviewFilesResponse>;

    async fn get_review_files(
        &self,
        request: Request<GetReviewFilesRequest>,
    ) -> Result<Response<Self::GetReviewFilesStream>, Status> {
        let (runtime, row, request) = self
            .asked(request, |request| request.agent_id.as_slice())
            .await?;
        let rx = crate::reviews::files::get_files(&runtime, row, request).await?;
        Ok(super::files::streamed(rx))
    }

    async fn edit_review(
        &self,
        request: Request<EditReviewRequest>,
    ) -> Result<Response<EditReviewResponse>, Status> {
        let (runtime, row, request) = self
            .asked(request, |request| request.agent_id.as_slice())
            .await?;
        let review = crate::reviews::edit(&runtime, row, request).await?;
        Ok(Response::new(EditReviewResponse {
            review: Some(review),
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use store::AgentKey;
    use wire::review_service_client;

    use super::*;
    use crate::api::testing::{Calling, Served, served_as};
    use crate::{AgentId, HostId};

    /// A host with one agent of its own, `own`, a provider's subagent of
    /// it, `native`, and a copy of `away`, which the paired host `paired`
    /// runs; all exited.
    struct Host {
        _root: tempfile::TempDir,
        daemon: Option<crate::Daemon>,
        runtime: Arc<ProfileRuntime>,
        here: HostId,
        paired: HostId,
        own: AgentId,
        native: AgentId,
        away: AgentId,
    }

    impl Host {
        async fn start() -> Self {
            let root = tempfile::tempdir().unwrap();
            let work = root.path().join("work");
            std::fs::create_dir_all(&work).unwrap();
            let data_dir = root.path().join("data");
            let here = crate::create_profile(&data_dir).unwrap();
            let profile = crate::profile_dir(&data_dir, here);
            let paired = HostId::new_v4();
            let [own, native, away] = std::array::from_fn(|_| AgentId::new_v4());
            let mut store = store::Sqlite::open(
                &profile.join(crate::install::STORE),
                here.as_bytes().to_vec(),
            )
            .unwrap();
            for (host, agent, name) in [(here, own, "own"), (paired, away, "away")] {
                let mut row = AgentRow::new(
                    AgentKey::new(host.as_bytes().to_vec(), agent.as_bytes().to_vec()),
                    wire::Kind::Claude,
                    work.to_string_lossy(),
                );
                row.name = name.to_owned();
                row.lifecycle = wire::Lifecycle::Exited as i32;
                row.exit_cause = wire::ExitCause::Finished as i32;
                row.incarnation = 1;
                row.created_at_ms = 1;
                store.put_agent(&row).unwrap();
                if host == here {
                    let dir = profile.join(crate::install::AGENTS).join(agent.to_string());
                    std::fs::create_dir_all(&dir).unwrap();
                    journal::synthetic::SyntheticWriter::open(
                        dir.join(agent_dir::JOURNAL),
                        1 << 20,
                    )
                    .unwrap();
                }
            }
            // A subagent the provider ran, in its parent's folder, with no
            // directory of its own.
            let mut row = AgentRow::new(
                AgentKey::new(here.as_bytes().to_vec(), native.as_bytes().to_vec()),
                wire::Kind::Claude,
                work.to_string_lossy(),
            );
            row.name = "sub-0000".to_owned();
            row.parent = Some(AgentKey::new(
                here.as_bytes().to_vec(),
                own.as_bytes().to_vec(),
            ));
            row.native = Some(wire::NativeChild {
                provider_child_id: "toolu_1".to_owned(),
            });
            row.lifecycle = wire::Lifecycle::Exited as i32;
            row.exit_cause = wire::ExitCause::Finished as i32;
            row.incarnation = 1;
            row.created_at_ms = 1;
            store.put_agent(&row).unwrap();
            // Paired, so its copy is kept: never reached in these tests.
            store
                .put_trusted_host(&store::TrustedHost {
                    host_id: paired.as_bytes().to_vec(),
                    pubkey: vec![7; 1952],
                    name: "desk".to_owned(),
                    on_account: false,
                    signed_in: None,
                    platform: 0,
                    ssh: None,
                    direct: "[]".to_owned(),
                    listed: "[]".to_owned(),
                    push_key: None,
                    paired_at_ms: 0,
                    last_seen_ms: None,
                    introduced_by: None,
                    seen: true,
                })
                .unwrap();
            drop(store);

            let launch = crate::Launch {
                install_path: "/nonexistent/amux".into(),
                step_budget: daemon_core::StepBudget::UNLIMITED,
                agent_step_budget_micros: daemon_core::StepBudget::UNLIMITED.micros,
                ..crate::Launch::default()
            };
            let daemon = crate::start(
                crate::StartOptions {
                    settings: Default::default(),
                    data_dir,
                    boot_id: Some("boot-1".to_owned()),
                    launch,
                    clock: Arc::new(agent_dir::SystemClock),
                    push: Arc::new(crate::NoopSender),
                    daemon_log: None,
                    supervisor_log: None,
                    front_door: None,
                    edge: crate::EdgeOptions::default(),
                    analytics: crate::Telemetry::Off,
                    auto_reports: crate::AutoReports::off(),
                },
                None,
            )
            .await
            .unwrap();
            let runtime = daemon.profile(here).unwrap();
            Self {
                _root: root,
                daemon: Some(daemon),
                runtime,
                here,
                paired,
                own,
                native,
                away,
            }
        }

        async fn stop(self) {
            let Self {
                _root: root,
                daemon,
                runtime,
                ..
            } = self;
            drop(runtime);
            daemon.unwrap().shutdown().await.unwrap();
            drop(root);
        }

        /// Each of the service's calls about `agent`, made on `served` as
        /// `calling`, in the order open, get files, edit.
        async fn every_call(
            &self,
            served: Served,
            calling: Calling,
            agent: AgentId,
        ) -> [Result<(), Status>; 3] {
            let mut client = review_service_client(served_as(&self.runtime, served, calling));
            let agent_id = agent.as_bytes().to_vec();
            let open = client
                .open_review(OpenReviewRequest {
                    agent_id: agent_id.clone(),
                    ..Default::default()
                })
                .await
                .map(drop);
            let files = client
                .get_review_files(GetReviewFilesRequest {
                    agent_id: agent_id.clone(),
                    ..Default::default()
                })
                .await
                .map(drop);
            let edit = client
                .edit_review(EditReviewRequest {
                    agent_id,
                    ..Default::default()
                })
                .await
                .map(drop);
            [open, files, edit]
        }

        /// Open about `agent`, made on `served` as `calling`.
        async fn open(
            &self,
            served: Served,
            calling: Calling,
            agent: AgentId,
        ) -> Result<(), Status> {
            let [open, ..] = self.every_call(served, calling, agent).await;
            open
        }

        /// Every entry a person comes in on, with the person on it.
        fn people(&self) -> [(Served, Calling); 3] {
            [
                (
                    Served::Profile,
                    Calling::PersonHere(analytics::Client::Terminal),
                ),
                (Served::Phone, Calling::PersonHere(analytics::Client::Ios)),
                (
                    Served::Link,
                    Calling::PersonAt(self.paired, analytics::Client::Mac),
                ),
            ]
        }

        /// The agent `own`, calling on its tools socket.
        fn own_agent(&self) -> Calling {
            Calling::Agent {
                host: self.here,
                agent: self.own,
                name: "own".to_owned(),
                incarnation: 1,
                provider: "claude".into(),
                permission: Some("auto".into()),
            }
        }
    }

    fn code(answer: &Result<(), Status>) -> Option<tonic::Code> {
        answer.as_ref().err().map(Status::code)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_is_refused_wherever_its_call_arrives() {
        let host = Host::start().await;
        let afar = Calling::Agent {
            host: host.paired,
            agent: AgentId::new_v4(),
            name: "remote".to_owned(),
            incarnation: 1,
            provider: "claude".into(),
            permission: Some("auto".into()),
        };
        for (served, calling) in [
            (Served::Link, afar),
            (Served::Profile, host.own_agent()),
            (Served::Phone, host.own_agent()),
            (Served::Tools(host.own), host.own_agent()),
        ] {
            for answer in host.every_call(served, calling.clone(), host.own).await {
                let refused = answer.unwrap_err();
                assert_eq!(
                    refused.code(),
                    tonic::Code::PermissionDenied,
                    "{served:?} {calling:?}: {refused:?}"
                );
                assert!(
                    refused.message().contains("people"),
                    "{}",
                    refused.message()
                );
            }
        }
        host.stop().await;
    }

    /// A person on every entry gets past the service's own refusals to the
    /// review itself.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_person_reaches_the_review_on_every_entry() {
        let host = Host::start().await;
        for (served, calling) in host.people() {
            let answer = host.open(served, calling.clone(), host.own).await;
            assert!(
                !matches!(
                    code(&answer),
                    Some(
                        tonic::Code::PermissionDenied
                            | tonic::Code::NotFound
                            | tonic::Code::Unimplemented
                    )
                ),
                "{served:?} {calling:?}: {answer:?}"
            );
        }
        host.stop().await;
    }

    /// A provider's subagent works in its parent's folder, so its changes
    /// are in its parent's review; and it has no directory of its own for a
    /// review to be kept in. Every call is refused before any review is
    /// begun, naming why.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_providers_subagent_has_no_review_of_its_own() {
        let host = Host::start().await;
        // A repository, so nothing but the refusal stops a review.
        let made = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(host._root.path().join("work"))
            .output()
            .unwrap();
        assert!(made.status.success());
        for (served, calling) in host.people() {
            for answer in host.every_call(served, calling.clone(), host.native).await {
                let refused = answer.unwrap_err();
                assert_eq!(
                    refused.code(),
                    tonic::Code::FailedPrecondition,
                    "{served:?} {calling:?}: {refused:?}"
                );
                assert!(
                    refused.message().contains("parent's review"),
                    "{}",
                    refused.message()
                );
            }
        }
        let native = host.native.as_bytes().to_vec();
        let review = host
            .runtime
            .read_rows(move |store| store.review(&native))
            .await
            .unwrap();
        assert!(review.is_none(), "no review was begun: {review:?}");
        host.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_copy_is_not_found_and_names_the_host_that_runs_it() {
        let host = Host::start().await;
        for (served, calling) in host.people() {
            for answer in host.every_call(served, calling.clone(), host.away).await {
                let refused = answer.unwrap_err();
                assert_eq!(refused.code(), tonic::Code::NotFound, "{refused:?}");
                assert!(
                    refused.message().contains("runs on desk")
                        && refused.message().contains(&host.paired.to_string()),
                    "{}",
                    refused.message()
                );
            }
            let unknown = host.open(served, calling, AgentId::new_v4()).await;
            assert_eq!(code(&unknown), Some(tonic::Code::NotFound));
        }
        host.stop().await;
    }
}
