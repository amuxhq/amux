//! Pairing two hosts through their own sockets, as a person at each would:
//! one shows a code or is asked, the other scans or asks, and each side
//! says yes.

use std::net::SocketAddr;

use tonic::transport::Channel;
use tonic::{Status, Streaming};
use uuid::Uuid;
use wire::answer_ask_request::Answer;
use wire::installation_service_client::InstallationServiceClient;
use wire::profile_admin_service_client::ProfileAdminServiceClient;
use wire::{ask_to_pair_request, ask_to_pair_response, invite_response};

pub const YES: Answer = Answer::Pair(wire::PairYes { introduce: false });
/// Yes, and pair it with this person's other devices too.
pub const YES_OTHERS_TOO: Answer = Answer::Pair(wire::PairYes { introduce: true });
pub const NO: Answer = Answer::No(wire::PairNo { ignore: false });
pub const IGNORE: Answer = Answer::No(wire::PairNo { ignore: true });

/// A host's person as they pair it: its front door and its one profile.
#[derive(Clone)]
pub struct Pairer {
    pub door: InstallationServiceClient<Channel>,
    pub admin: ProfileAdminServiceClient<Channel>,
    pub profile: Uuid,
}

/// A code on show. Dropping it puts the code away.
pub struct Shown {
    pub link: String,
    pub addrs: Vec<String>,
    news: Streaming<wire::InviteResponse>,
}

impl Shown {
    /// What the code did next; none once it is used up.
    pub async fn next(&mut self) -> Result<Option<invite_response::News>, Status> {
        Ok(self.news.message().await?.and_then(|said| said.news))
    }

    /// Waits until a device has paired by it.
    pub async fn paired(&mut self) -> Result<wire::Peer, Status> {
        loop {
            match self.next().await? {
                Some(invite_response::News::Paired(peer)) => return Ok(peer),
                Some(_) => {}
                None => return Err(Status::aborted("the code was put away unused")),
            }
        }
    }
}

/// An ask this host made. Dropping it withdraws the ask.
pub struct Asking(Streaming<wire::AskToPairResponse>);

impl Asking {
    /// The number to compare, or the device a link named.
    pub async fn compare(&mut self) -> Result<wire::PairCompare, Status> {
        match self.next().await? {
            Some(ask_to_pair_response::News::Compare(compare)) => Ok(compare),
            other => Err(Status::aborted(format!(
                "not a number to compare: {other:?}"
            ))),
        }
    }

    /// Waits until the two are paired, or says why they are not.
    pub async fn paired(&mut self) -> Result<wire::Peer, Status> {
        loop {
            match self.next().await? {
                Some(ask_to_pair_response::News::Paired(peer)) => return Ok(peer),
                Some(_) => {}
                None => return Err(Status::aborted("the ask ended unpaired")),
            }
        }
    }

    async fn next(&mut self) -> Result<Option<ask_to_pair_response::News>, Status> {
        Ok(self.0.message().await?.and_then(|said| said.news))
    }
}

impl Pairer {
    /// Shows a code.
    pub async fn invite(&mut self, request: wire::InviteRequest) -> Result<Shown, Status> {
        let mut news = self.admin.invite(request).await?.into_inner();
        match news.message().await?.and_then(|said| said.news) {
            Some(invite_response::News::Open(open)) => Ok(Shown {
                link: open.link,
                addrs: open.addrs,
                news,
            }),
            other => Err(Status::aborted(format!("not a code: {other:?}"))),
        }
    }

    /// Presses Pair on a device, or scans its link.
    pub async fn ask(&mut self, of: ask_to_pair_request::Of) -> Result<Asking, Status> {
        let request = wire::AskToPairRequest { of: Some(of) };
        Ok(Asking(self.admin.ask_to_pair(request).await?.into_inner()))
    }

    /// Answers an ask, on either side of it.
    pub async fn answer(&mut self, token: &[u8], answer: Answer) -> Result<(), Status> {
        self.door
            .answer_ask(wire::AnswerAskRequest {
                profile_id: self.profile.as_bytes().to_vec(),
                token: token.to_vec(),
                answer: Some(answer),
            })
            .await?;
        Ok(())
    }

    /// The asks its clients show, now and on every change.
    pub async fn asks(&mut self) -> Result<Streaming<wire::SubscribeAsksResponse>, Status> {
        Ok(self
            .door
            .subscribe_asks(wire::SubscribeAsksRequest {})
            .await?
            .into_inner())
    }

    /// Waits for an ask to show, and returns it.
    pub async fn asked(&mut self) -> Result<wire::WaitingAsk, Status> {
        let mut asks = self.asks().await?;
        loop {
            let now = asks
                .message()
                .await?
                .ok_or_else(|| Status::aborted("the asks ended"))?;
            if let Some(ask) = now.asks.into_iter().next() {
                return Ok(ask);
            }
        }
    }

    /// Scans a link and says yes to whichever device it names.
    pub async fn scan(&mut self, link: &str) -> Result<wire::Peer, Status> {
        let mut asking = self
            .ask(ask_to_pair_request::Of::Link(link.to_owned()))
            .await?;
        let compare = asking.compare().await?;
        self.answer(&compare.token, YES).await?;
        asking.paired().await
    }
}

/// `link`, its device dialled at `addr` instead of where it says.
pub fn link_at(link: &str, addr: SocketAddr) -> String {
    let mut invitation = node::parse_pair_link(link).expect("a pairing link");
    let SocketAddr::V4(addr) = addr else {
        panic!("a pairing link names IPv4 addresses, not {addr}");
    };
    invitation.port = addr.port();
    invitation.addrs = vec![*addr.ip()];
    let page = link
        .split_once("/p#")
        .map(|(page, _)| page)
        .expect("a pairing link");
    node::qr_link(page, &invitation)
}
