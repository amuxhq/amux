//! One profile's administration on its own socket: its account connection,
//! its pairing, the hosts it trusts and its diagnostic dump. The socket names the profile, so
//! no call carries its id.

use tonic::{Request, Response, Status};
use wire::profile_admin_service_server::{ProfileAdminService, ProfileAdminServiceServer};
use wire::{
    AnswerSignInOfferRequest, AnswerSignInOfferResponse, AskToPairRequest, AskToPairResponse,
    DevicesSeenRequest, DevicesSeenResponse, ErrorCode, GetDeviceIdentityRequest,
    GetDeviceIdentityResponse, InviteRequest, InviteResponse, ListPeersRequest, ListPeersResponse,
    OfferSignInRequest, OfferSignInResponse, SetIgnoredRequest, SetIgnoredResponse, SignOutRequest,
    SignOutResponse, SubscribeSignInOffersRequest, SubscribeSignInOffersResponse,
    TrustSshPeerRequest, TrustSshPeerResponse, UnpairRequest, UnpairResponse,
};

use crate::ProfileId;
use crate::edge::Edge;
use crate::front_door::{failed, info};
use crate::registry::Registry;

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
        ProfileAdminServiceServer::new(self)
    }

    fn edge(&self) -> Result<std::sync::Arc<Edge>, Status> {
        Ok(self.registry.edge(self.profile)?)
    }
}

/// The paired host a call names.
fn host(bytes: &[u8]) -> Result<uuid::Uuid, Status> {
    uuid::Uuid::from_slice(bytes)
        .map_err(|_| failed(ErrorCode::InvalidArgument, "host_id names no host"))
}

#[tonic::async_trait]
impl ProfileAdminService for ProfileAdmin {
    type AskToPairStream = tonic::codegen::BoxStream<AskToPairResponse>;
    type InviteStream = tonic::codegen::BoxStream<InviteResponse>;
    type SubscribeSignInOffersStream = tonic::codegen::BoxStream<SubscribeSignInOffersResponse>;

    async fn ask_to_pair(
        &self,
        request: Request<AskToPairRequest>,
    ) -> Result<Response<Self::AskToPairStream>, Status> {
        let news = self.edge()?.ask_to_pair(request.into_inner()).await?;
        Ok(Response::new(Box::pin(news)))
    }

    async fn invite(
        &self,
        request: Request<InviteRequest>,
    ) -> Result<Response<Self::InviteStream>, Status> {
        let news = self.edge()?.invite(request.into_inner()).await?;
        Ok(Response::new(Box::pin(news)))
    }

    async fn offer_sign_in(
        &self,
        request: Request<OfferSignInRequest>,
    ) -> Result<Response<OfferSignInResponse>, Status> {
        let host = host(&request.into_inner().host_id)?;
        self.edge()?.offer_sign_in(host)?;
        Ok(Response::new(OfferSignInResponse {}))
    }

    async fn subscribe_sign_in_offers(
        &self,
        _request: Request<SubscribeSignInOffersRequest>,
    ) -> Result<Response<Self::SubscribeSignInOffersStream>, Status> {
        use futures_util::StreamExt as _;
        Ok(Response::new(Box::pin(
            self.edge()?.watch_sign_in_offers().map(Ok),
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
        let state = crate::edge::sign_in_offers::redeem_and_bind(
            &self.registry,
            self.profile,
            &edge,
            ticket,
            cloud_url,
        )
        .await?;
        Ok(Response::new(AnswerSignInOfferResponse {
            profile: Some(info(state)),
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
            identity: Some(self.edge()?.device_identity()),
        }))
    }

    async fn trust_ssh_peer(
        &self,
        request: Request<TrustSshPeerRequest>,
    ) -> Result<Response<TrustSshPeerResponse>, Status> {
        self.edge()?.trust_ssh_peer(request.into_inner()).await?;
        Ok(Response::new(TrustSshPeerResponse {}))
    }

    async fn list_peers(
        &self,
        _request: Request<ListPeersRequest>,
    ) -> Result<Response<ListPeersResponse>, Status> {
        Ok(Response::new(ListPeersResponse {
            peers: self.edge()?.list_peers()?,
        }))
    }

    async fn unpair(
        &self,
        request: Request<UnpairRequest>,
    ) -> Result<Response<UnpairResponse>, Status> {
        let request = request.into_inner();
        let unpaired = self
            .edge()?
            .unpair(&request.host_id, request.others_too)
            .await?;
        Ok(Response::new(UnpairResponse {
            peer: Some(unpaired),
        }))
    }

    async fn set_ignored(
        &self,
        request: Request<SetIgnoredRequest>,
    ) -> Result<Response<SetIgnoredResponse>, Status> {
        let request = request.into_inner();
        self.edge()?
            .set_ignored(&request.host_id, request.ignored)
            .await?;
        Ok(Response::new(SetIgnoredResponse {}))
    }

    async fn devices_seen(
        &self,
        _request: Request<DevicesSeenRequest>,
    ) -> Result<Response<DevicesSeenResponse>, Status> {
        self.edge()?.devices_seen().await?;
        Ok(Response::new(DevicesSeenResponse {}))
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
        let response = self
            .registry
            .runtime(self.profile)?
            .submit_report(request.into_inner())
            .await
            .map_err(|error| crate::grpc::status(error.to_wire()))?;
        Ok(Response::new(response))
    }
}
