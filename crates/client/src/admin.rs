//! The profile's administration, answered by the client's own node only:
//! signing out, its identity, pairing and its paired hosts, sign-in offers,
//! dumps and reports.

use futures_util::StreamExt as _;
use tonic::transport::Channel;
use wire::profile_admin_service_client::ProfileAdminServiceClient;

use crate::{Conn, EventStream, RpcError, Surface, events, held, held_events, stub};

#[derive(Clone)]
pub struct Admin {
    conn: Conn,
}

impl Admin {
    pub(crate) fn new(conn: Conn) -> Admin {
        Admin { conn }
    }

    /// The administration on the node's channel of a socket being
    /// connected, before the client exists.
    pub(crate) fn on(node: &Channel, surface: Surface) -> Admin {
        Admin::new(Conn::on_node(node.clone(), surface))
    }

    fn stub(&self) -> ProfileAdminServiceClient<Conn> {
        stub!(
            ProfileAdminServiceClient<Conn>,
            (self.conn.clone(), self.conn.origin())
        )
    }

    /// Writes a dump of the profile, the client's sessions as `request`
    /// carries them included.
    pub async fn dump(&self, request: wire::DumpRequest) -> Result<wire::DumpResponse, RpcError> {
        Ok(self.stub().dump(request).await?.into_inner())
    }

    /// Writes a person's report around a dump and sends it on.
    pub async fn submit_report(
        &self,
        request: wire::SubmitReportRequest,
    ) -> Result<wire::SubmitReportResponse, RpcError> {
        Ok(self.stub().submit_report(request).await?.into_inner())
    }

    /// Hands over what the system told this app of its own last crash.
    pub async fn report_crash(
        &self,
        diagnostic: Vec<u8>,
    ) -> Result<wire::ReportCrashResponse, RpcError> {
        Ok(self
            .stub()
            .report_crash(wire::ReportCrashRequest { diagnostic })
            .await?
            .into_inner())
    }

    /// Sends a crash [`Admin::report_crash`] kept.
    pub async fn send_crash(
        &self,
        report_path: String,
    ) -> Result<wire::SendCrashResponse, RpcError> {
        Ok(self
            .stub()
            .send_crash(wire::SendCrashRequest { report_path })
            .await?
            .into_inner())
    }

    /// Signs the profile out: its relay link goes down and its refresh
    /// token is forgotten, but it stays tied to its account.
    pub async fn sign_out(&self) -> Result<(), RpcError> {
        self.stub().sign_out(wire::SignOutRequest {}).await?;
        Ok(())
    }

    /// This profile's identity as its peers pin it: its host id among it.
    pub async fn get_device_identity(&self) -> Result<wire::DeviceIdentity, RpcError> {
        let request = wire::GetDeviceIdentityRequest {};
        held(
            self.stub()
                .get_device_identity(request)
                .await?
                .into_inner()
                .identity,
        )
    }

    /// Asks a device to pair: the number to compare, which
    /// [`Installation::answer_ask`](crate::Installation::answer_ask)
    /// answers, and then who was paired. Dropping the stream withdraws the
    /// ask. Why it came to nothing is [`RpcError::pairing`].
    pub async fn ask_to_pair(
        &self,
        of: wire::ask_to_pair_request::Of,
    ) -> Result<EventStream<wire::ask_to_pair_response::News>, RpcError> {
        let request = wire::AskToPairRequest { of: Some(of) };
        let stream = self.stub().ask_to_pair(request).await?.into_inner();
        Ok(held_events(stream, |response| response.news))
    }

    /// Shows a code or link to pair by, for as long as the stream is held:
    /// the link first, then who scanned it and who paired by it.
    pub async fn invite(
        &self,
        request: wire::InviteRequest,
    ) -> Result<EventStream<wire::invite_response::News>, RpcError> {
        let stream = self.stub().invite(request).await?.into_inner();
        Ok(held_events(stream, |response| response.news))
    }

    /// The machines this person reaches over SSH that are not paired here.
    pub async fn list_ssh_machines(&self) -> Result<wire::ListSshMachinesResponse, RpcError> {
        let request = wire::ListSshMachinesRequest {};
        Ok(self.stub().list_ssh_machines(request).await?.into_inner())
    }

    /// Adds a machine over SSH and says what happens; what ssh asks is
    /// answered on `replies`. Letting go of the news stops it after the step
    /// under way.
    pub async fn add_over_ssh(
        &self,
        machine: wire::AddMachine,
        replies: tokio::sync::mpsc::UnboundedReceiver<String>,
    ) -> Result<EventStream<wire::add_over_ssh_response::News>, RpcError> {
        use wire::add_over_ssh_request::Of;
        let replies = futures_util::stream::unfold(replies, async |mut replies| {
            let reply = replies.recv().await?;
            Some((Of::Reply(reply), replies))
        });
        let requests = futures_util::stream::iter([Of::Add(machine)])
            .chain(replies)
            .map(|of| wire::AddOverSshRequest { of: Some(of) });
        let stream = self.stub().add_over_ssh(requests).await?.into_inner();
        Ok(held_events(stream, |response| response.news))
    }

    /// Signs the profile in with a ticket a signed-in device got for it.
    pub async fn redeem_sign_in(&self, with: wire::SignInWith) -> Result<(), RpcError> {
        let request = wire::RedeemSignInRequest { with: Some(with) };
        self.stub().redeem_sign_in(request).await?;
        Ok(())
    }

    /// Trusts a host whose identity SSH carried.
    pub async fn trust_ssh_peer(&self, request: wire::TrustSshPeerRequest) -> Result<(), RpcError> {
        self.stub().trust_ssh_peer(request).await?;
        Ok(())
    }

    /// The hosts this profile trusts.
    pub async fn list_peers(&self) -> Result<Vec<wire::Peer>, RpcError> {
        let request = wire::ListPeersRequest {};
        Ok(self.stub().list_peers(request).await?.into_inner().peers)
    }

    /// Stops trusting the paired host `host_id`, returning it as it was, and
    /// with `others_too` has the other paired hosts forget it as well.
    pub async fn unpair(&self, host_id: Vec<u8>, others_too: bool) -> Result<wire::Peer, RpcError> {
        let request = wire::UnpairRequest {
            host_id,
            others_too,
        };
        held(self.stub().unpair(request).await?.into_inner().peer)
    }

    /// Ignores a device this profile is not paired with, or stops ignoring
    /// it.
    pub async fn set_ignored(&self, host_id: Vec<u8>, ignored: bool) -> Result<(), RpcError> {
        self.stub()
            .set_ignored(wire::SetIgnoredRequest { host_id, ignored })
            .await?;
        Ok(())
    }

    /// Says the person looked at the profile's device list.
    pub async fn devices_seen(&self) -> Result<(), RpcError> {
        self.stub()
            .devices_seen(wire::DevicesSeenRequest {})
            .await?;
        Ok(())
    }

    /// Offers the paired host `host_id` this profile's account.
    pub async fn offer_sign_in(&self, host_id: Vec<u8>) -> Result<(), RpcError> {
        self.stub()
            .offer_sign_in(wire::OfferSignInRequest { host_id })
            .await?;
        Ok(())
    }

    /// The offers paired hosts made this profile, now and on every change.
    pub async fn subscribe_sign_in_offers(
        &self,
    ) -> Result<EventStream<wire::SubscribeSignInOffersResponse>, RpcError> {
        let stream = self
            .stub()
            .subscribe_sign_in_offers(wire::SubscribeSignInOffersRequest {})
            .await?
            .into_inner();
        Ok(events(stream))
    }

    /// Accepts an offer, which signs this profile in, or dismisses it.
    pub async fn answer_sign_in_offer(
        &self,
        request: wire::AnswerSignInOfferRequest,
    ) -> Result<wire::Profile, RpcError> {
        held(
            self.stub()
                .answer_sign_in_offer(request)
                .await?
                .into_inner()
                .profile,
        )
    }
}
