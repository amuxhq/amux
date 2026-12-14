//! The front door: the installation's own socket, where a client lists the
//! profiles, finds each one's client socket, creates, names, deletes and
//! signs them in, and manages the installation.

use std::pin::Pin;

use agent_dir::local_socket::LocalListener;
use futures_util::stream::FuturesUnordered;
use futures_util::{Stream, StreamExt as _};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tonic::{Request, Response, Status};
use uuid::Uuid;
use wire::installation_service_server::{InstallationService, InstallationServiceServer};
use wire::{
    AnswerAskRequest, AnswerAskResponse, AnswerOnboardingRequest, AnswerOnboardingResponse,
    AnswerSignInRequest, AnswerSignInResponse, BindProfileRequest, BindProfileResponse,
    CreateProfileRequest, CreateProfileResponse, DeleteProfileRequest, DeleteProfileResponse,
    Empty, ErrorCode, GetInstallationRequest, GetInstallationResponse, GetSettingsRequest,
    GetSettingsResponse, ListProfilesRequest, ListProfilesResponse, RenameProfileRequest,
    RenameProfileResponse, ShutdownRequest, ShutdownResponse, SignInRequest, SignInResponse,
    SubscribeAsksRequest, SubscribeAsksResponse, SubscribeOnboardingRequest,
    SubscribeOnboardingResponse, SubscribeProfilesRequest, SubscribeProfilesResponse,
    UpdateSettingsRequest, UpdateSettingsResponse,
};

use crate::Tier;
use crate::account_service::OverHttps;
use crate::edge::{Cloud, Relay};
use crate::grpc::{self, status, wire_error};
use crate::registry::{ProfileRefusal, ProfileState, Registry, SignIn};
use crate::sign_in::{self, Asking};

/// A profile as the front door describes it.
pub fn info(state: ProfileState) -> wire::Profile {
    use wire::cloud_standing::Standing;
    use wire::relay_link::State;
    let standing = match &state.cloud {
        Cloud::Unbound => Standing::Unbound(Empty {}),
        Cloud::SignedOut => Standing::SignedOut(Empty {}),
        Cloud::SignedIn(relay) => Standing::SignedIn(wire::RelayLink {
            state: Some(match relay {
                Relay::Connecting => State::Connecting(wire::RelayConnecting {}),
                Relay::Connected { tier, .. } => State::Connected(wire::RelayConnected {
                    tier: match tier {
                        Tier::Free => wire::Tier::Free,
                        Tier::Pro => wire::Tier::Pro,
                    } as i32,
                }),
                Relay::Retrying => State::Retrying(wire::RelayRetrying {}),
                Relay::SignInAgain => State::SignInAgain(wire::RelaySignInAgain {}),
                Relay::VersionMismatch => State::VersionMismatch(wire::RelayVersionMismatch {}),
            }),
        }),
    };
    let account = state.account.unwrap_or_default();
    wire::Profile {
        email: account.email.unwrap_or_default(),
        account_name: account.name.unwrap_or_default(),
        picture_url: account.picture.unwrap_or_default(),
        account_subject: account.subject,
        cloud: Some(wire::CloudStanding {
            standing: Some(standing),
        }),
        id: state.id.as_bytes().to_vec(),
        label: state.label,
        socket_path: state.socket.to_string_lossy().into_owned(),
    }
}

/// Serves the profile and installation services on the front door until
/// the task is aborted.
pub(crate) fn serve(listener: LocalListener, registry: Registry) -> JoinHandle<()> {
    let door = FrontDoor::new(registry);
    tokio::spawn(async move {
        let served = tonic::transport::Server::builder()
            .add_service(InstallationServiceServer::new(door))
            .serve_with_incoming(grpc::incoming(listener))
            .await;
        if let Err(error) = served {
            tracing::warn!(%error, "the front door stopped serving");
        }
    })
}

/// The profile and installation services, served on the front door's
/// socket.
#[derive(Clone)]
pub struct FrontDoor {
    registry: Registry,
    /// Sign-ins waiting for their client to say whether to adopt a profile
    /// that holds data.
    asking: Asking,
}

impl FrontDoor {
    pub(crate) fn new(registry: Registry) -> FrontDoor {
        FrontDoor {
            registry,
            asking: Asking::default(),
        }
    }
}

/// How many events of a sign-in wait for its client to read them.
const SIGN_IN_AHEAD: usize = 4;

type EventStream<T> = Pin<Box<dyn Stream<Item = Result<T, Status>> + Send>>;

/// A response stream of what arrives on `received`, ending when its
/// sender does.
fn receiving<T: Send + 'static>(received: mpsc::Receiver<Result<T, Status>>) -> EventStream<T> {
    Box::pin(futures_util::stream::unfold(
        received,
        |mut received| async move { received.recv().await.map(|item| (item, received)) },
    ))
}

impl From<ProfileRefusal> for Status {
    fn from(refusal: ProfileRefusal) -> Status {
        status(refusal.to_wire())
    }
}

pub(crate) fn failed(code: ErrorCode, message: impl Into<String>) -> Status {
    status(wire_error(code, message))
}

/// An ask waiting in the profile `id`, as every client shows it.
fn waiting_ask(id: Uuid, ask: daemon_core::pairing::WaitingAsk) -> wire::WaitingAsk {
    wire::WaitingAsk {
        profile_id: id.as_bytes().to_vec(),
        token: ask.token,
        peer: Some(wire::PairPeer {
            host_id: ask.host.0.to_vec(),
            name: ask.name,
            platform: ask.platform,
        }),
        number: ask.number,
        answered: ask.answered,
        until_ms: ask.until_ms,
        others: Some(crate::edge::asking::wire_others(ask.others)),
    }
}

fn profile_id(bytes: &[u8]) -> Result<Uuid, Status> {
    sign_in::profile_id(bytes).map_err(status)
}

#[tonic::async_trait]
impl InstallationService for FrontDoor {
    type SubscribeProfilesStream = EventStream<SubscribeProfilesResponse>;
    type SignInStream = EventStream<SignInResponse>;
    type SubscribeAsksStream = EventStream<SubscribeAsksResponse>;
    type SubscribeOnboardingStream = EventStream<SubscribeOnboardingResponse>;

    async fn get_settings(
        &self,
        _request: Request<GetSettingsRequest>,
    ) -> Result<Response<GetSettingsResponse>, Status> {
        let installation = self.registry.installation()?;
        // A change made beside the daemon, by `amux config` or an editor,
        // is in force for the client asking now, not only at the next poll.
        let reread = installation.clone();
        tokio::task::spawn_blocking(move || {
            if reread.settings.reread().is_some() {
                reread.apply();
            }
        })
        .await
        .map_err(|error| failed(ErrorCode::Internal, error.to_string()))?;
        let settings = &installation.settings;
        Ok(Response::new(GetSettingsResponse {
            settings: Some(crate::host_settings::to_wire(
                &settings.current(),
                &installation.host_name(),
                settings.supervised(),
                installation.running_experiments(),
            )),
        }))
    }

    async fn update_settings(
        &self,
        request: Request<UpdateSettingsRequest>,
    ) -> Result<Response<UpdateSettingsResponse>, Status> {
        let installation = self.registry.installation()?;
        let request = request.into_inner();
        let config = {
            let installation = installation.clone();
            tokio::task::spawn_blocking(move || installation.settings.update(&request))
                .await
                .map_err(|error| failed(ErrorCode::Internal, error.to_string()))?
                .map_err(|error| status(error.to_wire()))?
        };
        installation.apply();
        Ok(Response::new(UpdateSettingsResponse {
            settings: Some(crate::host_settings::to_wire(
                &config,
                &installation.host_name(),
                installation.settings.supervised(),
                installation.running_experiments(),
            )),
        }))
    }

    async fn subscribe_onboarding(
        &self,
        request: Request<SubscribeOnboardingRequest>,
    ) -> Result<Response<Self::SubscribeOnboardingStream>, Status> {
        let request = request.into_inner();
        let profile = (!request.profile_id.is_empty())
            .then(|| profile_id(&request.profile_id))
            .transpose()?;
        let steps = self.registry.subscribe_onboarding(profile)?;
        Ok(Response::new(Box::pin(futures_util::stream::unfold(
            steps,
            |mut steps| async move {
                let now = steps.recv().await?;
                let response = SubscribeOnboardingResponse {
                    onboarding: Some(now),
                };
                Some((Ok(response), steps))
            },
        ))))
    }

    async fn answer_onboarding(
        &self,
        request: Request<AnswerOnboardingRequest>,
    ) -> Result<Response<AnswerOnboardingResponse>, Status> {
        let registry = self.registry.clone();
        // Every client of ours names itself in a header, the phone's
        // in-memory calls too; one that names nothing is somebody else's.
        let surface = request
            .metadata()
            .get(grpc::SURFACE_HEADER)
            .and_then(|value| value.to_str().ok())
            .map_or(analytics::Client::Other, crate::api::surface_named);
        let request = request.into_inner();
        // The answer is written to disk.
        let answered =
            tokio::task::spawn_blocking(move || registry.answer_onboarding(&request, surface))
                .await
                .map_err(|error| failed(ErrorCode::Internal, error.to_string()))??;
        Ok(Response::new(AnswerOnboardingResponse {
            onboarding: Some(answered),
        }))
    }

    async fn web_sign_in_link(
        &self,
        request: Request<wire::WebSignInLinkRequest>,
    ) -> Result<Response<wire::WebSignInLinkResponse>, Status> {
        let request = request.into_inner();
        let edge = self.registry.edge(profile_id(&request.profile_id)?)?;
        let url = edge
            .account()
            .web_link(&OverHttps, &request.path)
            .await
            .map_err(status)?;
        Ok(Response::new(wire::WebSignInLinkResponse { url }))
    }

    async fn subscribe_profiles(
        &self,
        _request: Request<SubscribeProfilesRequest>,
    ) -> Result<Response<Self::SubscribeProfilesStream>, Status> {
        let mut moved = self.registry.subscribe()?;
        let registry = self.registry.clone();
        let (events, received) = mpsc::channel(4);
        tokio::spawn(async move {
            // The list is read after the watch is marked seen, so a change
            // between the two rings again rather than being lost.
            loop {
                moved.borrow_and_update();
                let listed = registry.list().map(|states| SubscribeProfilesResponse {
                    profiles: states.into_iter().map(info).collect(),
                });
                let stopping = listed.is_err();
                if events.send(listed.map_err(Status::from)).await.is_err() || stopping {
                    return;
                }
                tokio::select! {
                    changed = moved.changed() => if changed.is_err() { return },
                    () = events.closed() => return,
                }
            }
        });
        Ok(Response::new(receiving(received)))
    }

    async fn subscribe_asks(
        &self,
        _request: Request<SubscribeAsksRequest>,
    ) -> Result<Response<Self::SubscribeAsksStream>, Status> {
        let mut profiles = self.registry.subscribe()?;
        let registry = self.registry.clone();
        let (events, received) = mpsc::channel(4);
        tokio::spawn(async move {
            let mut said = None;
            loop {
                // Each watch is marked seen before it is read, so a change
                // between the two rings again rather than being lost.
                profiles.borrow_and_update();
                let Ok(listed) = registry.list() else { return };
                let mut watched: Vec<_> = listed
                    .iter()
                    .filter_map(|state| Some((state.id, registry.edge(state.id).ok()?)))
                    .map(|(id, edge)| (id, edge.pairing_status()))
                    .collect();
                let asks = watched
                    .iter_mut()
                    .filter_map(|(id, status)| {
                        let ask = status.borrow_and_update().ask.clone()?;
                        Some(waiting_ask(*id, ask))
                    })
                    .collect();
                let now = SubscribeAsksResponse { asks };
                if said.as_ref() != Some(&now) {
                    if events.send(Ok(now.clone())).await.is_err() {
                        return;
                    }
                    said = Some(now);
                }
                // A profile that went ends its own watch, and the profiles'
                // says so: its end alone is nothing to look at again for.
                let mut moved: FuturesUnordered<_> = watched
                    .iter_mut()
                    .map(|(_, status)| async {
                        if status.changed().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    })
                    .collect();
                tokio::select! {
                    changed = profiles.changed() => if changed.is_err() { return },
                    Some(()) = moved.next() => {}
                    () = events.closed() => return,
                }
            }
        });
        Ok(Response::new(receiving(received)))
    }

    async fn answer_ask(
        &self,
        request: Request<AnswerAskRequest>,
    ) -> Result<Response<AnswerAskResponse>, Status> {
        use daemon_core::pairing::Press;
        use wire::answer_ask_request::Answer;
        let request = request.into_inner();
        let edge = self.registry.edge(profile_id(&request.profile_id)?)?;
        let press = match request.answer {
            Some(Answer::Pair(wire::PairYes { introduce })) => Press::Pair { introduce },
            Some(Answer::No(wire::PairNo { ignore })) => Press::No { ignore },
            None => return Err(failed(ErrorCode::InvalidArgument, "say yes or no")),
        };
        edge.answer_ask(request.token, press).await?;
        Ok(Response::new(AnswerAskResponse {}))
    }

    async fn sign_in(
        &self,
        request: Request<SignInRequest>,
    ) -> Result<Response<Self::SignInStream>, Status> {
        let registry = self.registry.clone();
        let events = sign_in::start(
            OverHttps,
            move || registry.installation(),
            self.asking.clone(),
            request.into_inner(),
        )
        .await
        .map_err(status)?;
        // A task of its own sees the client leave and gives the sign-in up.
        Ok(grpc::streamed(Box::pin(events), SIGN_IN_AHEAD))
    }

    async fn answer_sign_in(
        &self,
        request: Request<AnswerSignInRequest>,
    ) -> Result<Response<AnswerSignInResponse>, Status> {
        self.asking.answer(request.get_ref()).map_err(status)?;
        Ok(Response::new(AnswerSignInResponse {}))
    }

    async fn list_profiles(
        &self,
        _request: Request<ListProfilesRequest>,
    ) -> Result<Response<ListProfilesResponse>, Status> {
        Ok(Response::new(ListProfilesResponse {
            profiles: self.registry.list()?.into_iter().map(info).collect(),
        }))
    }

    async fn create_profile(
        &self,
        request: Request<CreateProfileRequest>,
    ) -> Result<Response<CreateProfileResponse>, Status> {
        let label = request.into_inner().label;
        Ok(Response::new(CreateProfileResponse {
            profile: Some(info(self.registry.create(label.as_deref()).await?)),
        }))
    }

    async fn rename_profile(
        &self,
        request: Request<RenameProfileRequest>,
    ) -> Result<Response<RenameProfileResponse>, Status> {
        let request = request.into_inner();
        let id = profile_id(&request.profile_id)?;
        Ok(Response::new(RenameProfileResponse {
            profile: Some(info(self.registry.rename(id, &request.name).await?)),
        }))
    }

    async fn delete_profile(
        &self,
        request: Request<DeleteProfileRequest>,
    ) -> Result<Response<DeleteProfileResponse>, Status> {
        let id = profile_id(&request.into_inner().profile_id)?;
        self.registry.delete(id).await?;
        Ok(Response::new(DeleteProfileResponse {}))
    }

    async fn bind_profile(
        &self,
        request: Request<BindProfileRequest>,
    ) -> Result<Response<BindProfileResponse>, Status> {
        let request = request.into_inner();
        let sign_in = SignIn {
            profile: request.profile_id.as_deref().map(profile_id).transpose()?,
            cloud_url: request.cloud_url,
            session_token: request.session_token,
            adopt: request.adopt_non_pristine,
        };
        Ok(Response::new(BindProfileResponse {
            profile: Some(info(self.registry.bind(sign_in).await?)),
        }))
    }

    async fn get_installation(
        &self,
        _request: Request<GetInstallationRequest>,
    ) -> Result<Response<GetInstallationResponse>, Status> {
        self.registry.installation()?;
        Ok(Response::new(GetInstallationResponse {
            installation: Some(wire::Installation {
                version: crate::version().to_owned(),
            }),
        }))
    }

    async fn shutdown(
        &self,
        _request: Request<ShutdownRequest>,
    ) -> Result<Response<ShutdownResponse>, Status> {
        self.registry.installation()?.request_shutdown();
        Ok(Response::new(ShutdownResponse {}))
    }
}
