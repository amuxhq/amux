//! One profile's administration on its own socket: its account connection,
//! its pairing, the hosts it trusts and its diagnostic dump. The socket names the profile, so
//! no call carries its id.

use tonic::{Request, Response, Status};
use wire::profile_admin_service_server::{ProfileAdminService, ProfileAdminServiceServer};
use wire::{
    AddOverSshRequest, AddOverSshResponse, AnswerSignInOfferRequest, AnswerSignInOfferResponse,
    AskToPairRequest, AskToPairResponse, DevicesSeenRequest, DevicesSeenResponse, ErrorCode,
    GetDeviceIdentityRequest, GetDeviceIdentityResponse, InviteRequest, InviteResponse,
    ListPeersRequest, ListPeersResponse, ListSshMachinesRequest, ListSshMachinesResponse,
    OfferSignInRequest, OfferSignInResponse, RedeemSignInRequest, RedeemSignInResponse,
    SetDeviceYoursRequest, SetDeviceYoursResponse, SetIgnoredRequest, SetIgnoredResponse,
    SignOutRequest, SignOutResponse, SubscribeSignInOffersRequest, SubscribeSignInOffersResponse,
    TrustSshPeerRequest, TrustSshPeerResponse, UnpairRequest, UnpairResponse,
};

use crate::account_service::OverHttps;
use crate::api::Caller;
use crate::edge::Edge;
use crate::front_door::{failed, info};
use crate::grpc::{status, streamed};
use crate::registry::Registry;
use crate::sign_in::{self, Profiles as _};
use crate::{ProfileId, crashes, pairing, reports};

/// News of a pairing a client has not read yet: there is a handful in all.
const ROOM: usize = 16;

/// The administration service of the profile whose socket serves it, or
/// called in process.
#[derive(Clone)]
pub struct ProfileAdmin {
    registry: Registry,
    profile: ProfileId,
}

impl ProfileAdmin {
    pub(crate) fn new(registry: Registry, profile: ProfileId) -> ProfileAdmin {
        ProfileAdmin { registry, profile }
    }

    pub(crate) fn server(self) -> ProfileAdminServiceServer<Self> {
        wire::profile_admin_service_server(self)
    }

    fn edge(&self) -> Result<std::sync::Arc<Edge>, Status> {
        Ok(self.registry.edge(self.profile)?)
    }

    /// Signs the profile in with a ticket a paired device had minted for it.
    async fn redeem(
        &self,
        edge: &Edge,
        ticket: &str,
        cloud_url: &str,
    ) -> Result<wire::Profile, Status> {
        let installation = self.registry.installation()?;
        let client = edge.sign_in_client();
        let profile = sign_in::redeem(
            &OverHttps,
            &installation,
            self.profile,
            client,
            ticket,
            cloud_url,
        )
        .await
        .map_err(status)?;
        Ok(installation.shown(profile)?)
    }
}

/// The paired host a call names.
fn host(bytes: &[u8]) -> Result<uuid::Uuid, Status> {
    uuid::Uuid::from_slice(bytes)
        .map_err(|_| failed(ErrorCode::InvalidArgument, "host_id names no host"))
}

#[tonic::async_trait]
impl ProfileAdminService for ProfileAdmin {
    type AddOverSshStream = tonic::codegen::BoxStream<AddOverSshResponse>;
    type AskToPairStream = tonic::codegen::BoxStream<AskToPairResponse>;
    type InviteStream = tonic::codegen::BoxStream<InviteResponse>;
    type SubscribeSignInOffersStream = tonic::codegen::BoxStream<SubscribeSignInOffersResponse>;

    async fn ask_to_pair(
        &self,
        request: Request<AskToPairRequest>,
    ) -> Result<Response<Self::AskToPairStream>, Status> {
        let news = pairing::ask_to_pair(self.edge()?, request.into_inner()).map_err(status)?;
        Ok(streamed(Box::pin(news), ROOM))
    }

    async fn invite(
        &self,
        request: Request<InviteRequest>,
    ) -> Result<Response<Self::InviteStream>, Status> {
        let news = pairing::invite(self.edge()?, request.into_inner()).map_err(status)?;
        Ok(streamed(Box::pin(news), ROOM))
    }

    async fn offer_sign_in(
        &self,
        request: Request<OfferSignInRequest>,
    ) -> Result<Response<OfferSignInResponse>, Status> {
        let host = host(&request.into_inner().host_id)?;
        let edge = self.edge()?;
        edge.offers()
            .offer(host, edge.is_trusted(host))
            .map_err(status)?;
        Ok(Response::new(OfferSignInResponse {}))
    }

    async fn subscribe_sign_in_offers(
        &self,
        _request: Request<SubscribeSignInOffersRequest>,
    ) -> Result<Response<Self::SubscribeSignInOffersStream>, Status> {
        use futures_util::StreamExt as _;
        Ok(Response::new(Box::pin(
            self.edge()?.offers().watch().map(Ok),
        )))
    }

    async fn answer_sign_in_offer(
        &self,
        request: Request<AnswerSignInOfferRequest>,
    ) -> Result<Response<AnswerSignInOfferResponse>, Status> {
        let request = request.into_inner();
        let host = host(&request.host_id)?;
        let edge = self.edge()?;
        if !request.accept {
            edge.dismiss_sign_in_offer(host)?;
            let state = self
                .registry
                .list()?
                .into_iter()
                .find(|state| state.id == self.profile)
                .ok_or_else(|| failed(ErrorCode::NotFound, "the profile is gone"))?;
            return Ok(Response::new(AnswerSignInOfferResponse {
                profile: Some(info(state)),
            }));
        }
        let (ticket, cloud_url) = edge.take_sign_in_ticket(host).await?;
        Ok(Response::new(AnswerSignInOfferResponse {
            profile: Some(self.redeem(&edge, &ticket, &cloud_url).await?),
        }))
    }

    async fn sign_out(
        &self,
        _request: Request<SignOutRequest>,
    ) -> Result<Response<SignOutResponse>, Status> {
        Ok(Response::new(SignOutResponse {
            profile: Some(info(self.registry.sign_out(self.profile).await?)),
        }))
    }

    async fn get_device_identity(
        &self,
        _request: Request<GetDeviceIdentityRequest>,
    ) -> Result<Response<GetDeviceIdentityResponse>, Status> {
        Ok(Response::new(GetDeviceIdentityResponse {
            identity: Some(pairing::device_identity(&*self.edge()?)),
        }))
    }

    async fn trust_ssh_peer(
        &self,
        request: Request<TrustSshPeerRequest>,
    ) -> Result<Response<TrustSshPeerResponse>, Status> {
        let request = request.into_inner();
        let peer = request
            .peer
            .ok_or_else(|| failed(ErrorCode::InvalidArgument, "name the peer"))?;
        let over = daemon_core::pairing::OverSsh {
            addrs: request.addrs,
            ..Default::default()
        };
        self.edge()?.pair_over_ssh(peer, over).await?;
        Ok(Response::new(TrustSshPeerResponse {}))
    }

    async fn list_ssh_machines(
        &self,
        _request: Request<ListSshMachinesRequest>,
    ) -> Result<Response<ListSshMachinesResponse>, Status> {
        Ok(Response::new(pairing::ssh_machines(&*self.edge()?).await))
    }

    async fn add_over_ssh(
        &self,
        request: Request<tonic::Streaming<AddOverSshRequest>>,
    ) -> Result<Response<Self::AddOverSshStream>, Status> {
        let news = crate::add_over_ssh::add(self.edge()?, request.into_inner()).await?;
        Ok(Response::new(Box::pin(news)))
    }

    async fn redeem_sign_in(
        &self,
        request: Request<RedeemSignInRequest>,
    ) -> Result<Response<RedeemSignInResponse>, Status> {
        let with = request
            .into_inner()
            .with
            .ok_or_else(|| failed(ErrorCode::InvalidArgument, "name the ticket"))?;
        let edge = self.edge()?;
        edge.offers().takes_an_account().map_err(status)?;
        Ok(Response::new(RedeemSignInResponse {
            profile: Some(self.redeem(&edge, &with.ticket, &with.cloud_url).await?),
        }))
    }

    async fn list_peers(
        &self,
        _request: Request<ListPeersRequest>,
    ) -> Result<Response<ListPeersResponse>, Status> {
        Ok(Response::new(ListPeersResponse {
            peers: pairing::list_peers(&*self.edge()?),
        }))
    }

    async fn unpair(
        &self,
        request: Request<UnpairRequest>,
    ) -> Result<Response<UnpairResponse>, Status> {
        let runtime = self.registry.runtime(self.profile)?;
        let unpaired = runtime.unpair(request.into_inner()).await;
        unpaired.map(Response::new).map_err(status)
    }

    async fn set_device_yours(
        &self,
        request: Request<SetDeviceYoursRequest>,
    ) -> Result<Response<SetDeviceYoursResponse>, Status> {
        let SetDeviceYoursRequest { host_id, yours } = request.into_inner();
        let host = pairing::named_host(&host_id).map_err(status)?;
        self.registry
            .runtime(self.profile)?
            .say_yours(host, yours)
            .map_err(|error| status(error.to_wire()))?;
        Ok(Response::new(SetDeviceYoursResponse {}))
    }

    async fn set_ignored(
        &self,
        request: Request<SetIgnoredRequest>,
    ) -> Result<Response<SetIgnoredResponse>, Status> {
        let ignored = pairing::set_ignored(&*self.edge()?, request.into_inner()).await;
        ignored.map(Response::new).map_err(status)
    }

    async fn devices_seen(
        &self,
        _request: Request<DevicesSeenRequest>,
    ) -> Result<Response<DevicesSeenResponse>, Status> {
        let seen = pairing::devices_seen(&*self.edge()?).await;
        seen.map(Response::new).map_err(status)
    }

    async fn dump(
        &self,
        request: Request<wire::DumpRequest>,
    ) -> Result<Response<wire::DumpResponse>, Status> {
        // A local caller reads the bundle where it was written.
        let path = self
            .registry
            .runtime(self.profile)?
            .dump(request.into_inner())
            .await
            .map_err(|error| crate::grpc::status(error.to_wire()))?;
        Ok(Response::new(wire::DumpResponse {
            report_path: path.to_string_lossy().into_owned(),
        }))
    }

    async fn submit_report(
        &self,
        request: Request<wire::SubmitReportRequest>,
    ) -> Result<Response<wire::SubmitReportResponse>, Status> {
        let runtime = self.registry.runtime(self.profile)?;
        let response = reports::submit(&*runtime, request.into_inner())
            .await
            .map_err(|error| crate::grpc::status(error.to_wire()))?;
        Ok(Response::new(response))
    }

    async fn report_crash(
        &self,
        request: Request<wire::ReportCrashRequest>,
    ) -> Result<Response<wire::ReportCrashResponse>, Status> {
        let Caller::Person { surface, .. } = Caller::of(&request)? else {
            return Err(Status::permission_denied("an agent is no app of amux's"));
        };
        let kept = self
            .registry
            .runtime(self.profile)?
            .report_crash(surface, &request.into_inner().diagnostic)
            .map_err(|error| crate::grpc::status(error.to_wire()))?;
        Ok(Response::new(kept))
    }

    async fn send_crash(
        &self,
        request: Request<wire::SendCrashRequest>,
    ) -> Result<Response<wire::SendCrashResponse>, Status> {
        let runtime = self.registry.runtime(self.profile)?;
        let sent = crashes::send(&*runtime, &request.into_inner().report_path)
            .await
            .map_err(|error| crate::grpc::status(error.to_wire()))?;
        Ok(Response::new(sent))
    }
}
