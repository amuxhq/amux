//! One-tap sign-in between paired devices.
//!
//! The relay joins only devices on the same account, so a device paired
//! with a signed-in one is offered that account rather than made to sign
//! in again. The signed-in side's person consents for one peer
//! ([`SignInOffers::offer`]); that offer stands here, in memory, until the
//! peer dismisses it, a link from the peer says it is signed in, or the
//! peer is unpaired, and goes to the peer on each link it opens while its
//! handshake says it is signed out. The peer's person sees the account's
//! email and answers; accepting asks the offerer for a ticket, which the
//! offerer mints from the account service for the peer's host id and sends
//! back over the same encrypted link. The peer redeems it at once for its
//! own tokens under its own sign-in client and binds the profile the offer
//! reached.
//!
//! Accepting ends nothing by itself: the offer stands on both sides until
//! the peer is signed in, so an acceptance that fails anywhere along the
//! way (the account service, the link, the redemption) leaves the person
//! an offer to accept again.
//!
//! An offer is no token: it carries the account's name and where it lives,
//! and only the person accepting turns it into a ticket, which the account
//! service binds to the accepting host and honours once, within seconds.
//! Pairing is still the only trust decision; signing in adds a route.
//!
//! [`SignInOffers`] is all of that but the waiting: it writes to the links
//! it is given and starts nothing. [`Edge`] gives a ticket its time and the
//! offerer's errand a task, and counts the answers.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::Stream;
use tokio::sync::{mpsc, oneshot, watch};
use tonic::Status;
use wire::link_message::Body;

use super::{Account, Edge};
use crate::HostId;
use crate::account_service::{AccountService, OverHttps};
use crate::grpc::{status, wire_error};

/// How long an accepted offer waits for the offerer's ticket: the offerer
/// asks the account service and answers over a live link, so this is a
/// slow network's answer, not a person's.
pub const TICKET_WAIT: Duration = Duration::from_secs(30);

/// The offers this profile made and was made, and the links they travel on.
pub struct SignInOffers {
    account: Arc<Account>,
    state: Mutex<State>,
    /// The offers paired peers made this profile, as clients are shown them.
    received: watch::Sender<Vec<wire::SignInOffer>>,
}

#[derive(Default)]
struct State {
    /// The peers this profile's person offered the account to.
    standing: HashSet<HostId>,
    /// Each paired peer's live links: where a frame to it goes, and whether
    /// the link's handshake said the peer is signed in.
    links: HashMap<HostId, Vec<PeerLink>>,
    /// The offers peers made this profile, with the account service each
    /// names.
    received: BTreeMap<HostId, (wire::SignInOffer, String)>,
    /// The peers whose offer this profile's person dismissed. Their offers
    /// are answered with the dismissal again rather than shown: one that
    /// was standing when the dismissal could not be sent arrives on the
    /// next link, and one already in flight crosses the dismissal.
    dismissed: HashSet<HostId>,
    /// Acceptances waiting for the offering peer's ticket.
    awaiting: HashMap<HostId, oneshot::Sender<wire::SignInTicket>>,
}

struct PeerLink {
    out: mpsc::Sender<wire::LinkMessage>,
    signed_in: bool,
}

impl State {
    /// The peer's links still open.
    fn open(&mut self, peer: HostId) -> impl Iterator<Item = &PeerLink> {
        let links = self.links.entry(peer).or_default();
        links.retain(|link| !link.out.is_closed());
        links.iter()
    }

    /// Sends `body` on one of the peer's open links; false when none is up
    /// or it would not take the frame.
    fn send(&mut self, peer: HostId, body: Body) -> bool {
        let message = wire::LinkMessage { body: Some(body) };
        self.open(peer)
            .any(|link| link.out.try_send(message.clone()).is_ok())
    }
}

fn dismissal() -> Body {
    Body::SignInAnswer(wire::SignInOfferAnswer { accept: false })
}

fn ticket_error(code: wire::ErrorCode, message: &str) -> Body {
    Body::SignInTicket(wire::SignInTicket {
        outcome: Some(wire::sign_in_ticket::Outcome::Error(
            wire::google::rpc::Status {
                code: code as i32,
                message: message.to_owned(),
                details: Vec::new(),
            },
        )),
    })
}

/// What a peer answered to an offer that stood.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "an accepted offer is owed a ticket"]
pub enum Answered {
    /// It waits for its ticket: [`SignInOffers::send_ticket`].
    Accepted,
    Dismissed,
}

/// An offer accepted here, whose ticket its offerer was asked for.
pub struct Accepted {
    from: HostId,
    /// The account service the ticket is to be redeemed at.
    pub cloud_url: String,
    ticket: oneshot::Receiver<wire::SignInTicket>,
}

/// What a person hears once [`TICKET_WAIT`] is over.
pub fn no_ticket() -> wire::Error {
    failed(
        wire::ErrorCode::DeadlineExceeded,
        "the offering device sent no sign-in ticket",
    )
}

fn failed(code: wire::ErrorCode, message: impl Into<String>) -> wire::Error {
    wire_error(code, message)
}

impl SignInOffers {
    pub fn new(account: Arc<Account>) -> Self {
        SignInOffers {
            account,
            state: Mutex::default(),
            received: watch::Sender::new(Vec::new()),
        }
    }

    fn publish(&self, state: &State) {
        let offers = state
            .received
            .values()
            .map(|(offer, _)| offer.clone())
            .collect::<Vec<_>>();
        self.received.send_if_modified(|current| {
            let changed = *current != offers;
            *current = offers;
            changed
        });
    }

    /// The offer this profile's account makes a peer, when it is signed in.
    fn frame(&self) -> Option<Body> {
        if !self.account.wants_cloud() {
            return None;
        }
        let record = self.account.record()?;
        Some(Body::SignInOffer(wire::SignInOfferMade {
            email: record.email.unwrap_or_default(),
            account_name: record.name.unwrap_or_default(),
            cloud_url: record.service.as_str().to_owned(),
        }))
    }

    /// The person consents to offering `host`, `paired` with this profile or
    /// not, this profile's account. The offer stands until the peer
    /// dismisses it, signs in or is unpaired, and is sent now on a link that
    /// says the peer is signed out.
    pub fn offer(&self, host: HostId, paired: bool) -> Result<(), wire::Error> {
        let Some(frame) = self.frame() else {
            return Err(failed(
                wire::ErrorCode::FailedPrecondition,
                "sign this profile in before offering its account",
            ));
        };
        if !paired {
            return Err(failed(
                wire::ErrorCode::NotFound,
                format!("peer {host} is not paired"),
            ));
        }
        let mut state = self.state.lock().unwrap();
        let links = state
            .open(host)
            .map(|link| link.signed_in)
            .collect::<Vec<_>>();
        // A peer that says it is signed in is not offered another account.
        if links.iter().any(|signed_in| *signed_in) {
            state.standing.remove(&host);
            return Ok(());
        }
        state.standing.insert(host);
        state.send(host, frame);
        Ok(())
    }

    /// A link to the paired `peer` came up, its handshake saying whether
    /// the peer is signed in: a standing offer goes on it while the peer is
    /// signed out, and one the peer has signed in since is let go.
    pub fn link_up(&self, peer: HostId, signed_in: bool, out: mpsc::Sender<wire::LinkMessage>) {
        let frame = self.frame();
        let mut state = self.state.lock().unwrap();
        state.open(peer).for_each(drop);
        state
            .links
            .entry(peer)
            .or_default()
            .push(PeerLink { out, signed_in });
        if signed_in {
            state.standing.remove(&peer);
        } else if state.standing.contains(&peer)
            && let Some(frame) = frame
        {
            state.send(peer, frame);
        }
    }

    /// A sign-in frame the paired `peer`, called `name` here, sent on its
    /// link; what it answered, when it answered an offer of this profile's.
    pub fn arrived(&self, peer: HostId, name: Option<String>, body: Body) -> Option<Answered> {
        match body {
            Body::SignInOffer(made) => {
                if let Some(name) = name {
                    self.offered(peer, name, made);
                }
                None
            }
            Body::SignInAnswer(answer) => self.answered(peer, answer.accept),
            Body::SignInTicket(ticket) => {
                let waiter = self.state.lock().unwrap().awaiting.remove(&peer);
                if let Some(waiter) = waiter {
                    let _ = waiter.send(ticket);
                }
                None
            }
            _ => None,
        }
    }

    /// A peer offered this profile its account: shown to clients while this
    /// profile is signed out, unless its person dismissed that peer's offer.
    fn offered(&self, peer: HostId, name: String, made: wire::SignInOfferMade) {
        if self.account.wants_cloud() {
            return;
        }
        let offer = wire::SignInOffer {
            host_id: peer.as_bytes().to_vec(),
            host_name: name,
            email: made.email,
            account_name: made.account_name,
        };
        let mut state = self.state.lock().unwrap();
        if state.dismissed.contains(&peer) {
            state.send(peer, dismissal());
            return;
        }
        state.received.insert(peer, (offer, made.cloud_url));
        self.publish(&state);
    }

    /// The peer answered this profile's offer: a dismissal ends it, an
    /// acceptance leaves it standing, so a failure on the way to the peer's
    /// ticket can be answered by accepting again.
    fn answered(&self, peer: HostId, accept: bool) -> Option<Answered> {
        let mut state = self.state.lock().unwrap();
        if !accept {
            return state.standing.remove(&peer).then_some(Answered::Dismissed);
        }
        if state.standing.contains(&peer) {
            return Some(Answered::Accepted);
        }
        state.send(
            peer,
            ticket_error(
                wire::ErrorCode::FailedPrecondition,
                "no offer of this account stands for this device",
            ),
        );
        None
    }

    /// Asks the account service for the ticket `peer` accepted, and sends it
    /// there, or why there is none.
    pub async fn send_ticket(&self, accounts: &impl AccountService, peer: HostId) {
        let frame = match self.account.mint_ticket(accounts, peer).await {
            Ok(ticket) => Body::SignInTicket(wire::SignInTicket {
                outcome: Some(wire::sign_in_ticket::Outcome::Ticket(ticket)),
            }),
            Err(error) => {
                tracing::warn!(%peer, error = %error.message, "could not mint a sign-in ticket");
                ticket_error(
                    wire::ErrorCode::try_from(error.code).unwrap_or(wire::ErrorCode::Unknown),
                    &error.message,
                )
            }
        };
        self.state.lock().unwrap().send(peer, frame);
    }

    /// The offers paired peers made this profile, now and on every change.
    pub fn watch(&self) -> impl Stream<Item = wire::SubscribeSignInOffersResponse> + use<> {
        let watched = self.received.subscribe();
        futures_util::stream::unfold((watched, true), |(mut watched, first)| async move {
            if !first && watched.changed().await.is_err() {
                return None;
            }
            let offers = watched.borrow_and_update().clone();
            Some((
                wire::SubscribeSignInOffersResponse { offers },
                (watched, false),
            ))
        })
    }

    /// The person turned `host`'s offer down: the offer ends there too, now
    /// if a link is up and otherwise when `host` next offers it.
    pub fn dismiss(&self, host: HostId) -> Result<(), wire::Error> {
        let mut state = self.state.lock().unwrap();
        if state.received.remove(&host).is_none() {
            return Err(failed(
                wire::ErrorCode::NotFound,
                format!("{host} made this profile no offer"),
            ));
        }
        self.publish(&state);
        state.dismissed.insert(host);
        state.send(host, dismissal());
        Ok(())
    }

    /// Refuses an account for a profile that is signed in to one.
    pub fn takes_an_account(&self) -> Result<(), wire::Error> {
        if self.account.wants_cloud() {
            return Err(failed(
                wire::ErrorCode::FailedPrecondition,
                "this profile is signed in already; sign it out to take another account",
            ));
        }
        Ok(())
    }

    /// The person accepted `host`'s offer: the offerer is asked for a ticket
    /// for this host. The offer stays listed until the profile is signed in,
    /// so a failure on the way leaves it to accept again.
    pub fn accept(&self, host: HostId) -> Result<Accepted, wire::Error> {
        self.takes_an_account()?;
        let mut state = self.state.lock().unwrap();
        let Some((offer, cloud_url)) = state.received.get(&host).cloned() else {
            return Err(failed(
                wire::ErrorCode::NotFound,
                format!("{host} made this profile no offer"),
            ));
        };
        // An accept still waiting holds the receiving end of its ticket; one
        // that gave up, or whose client quit mid-wait, dropped it, and is
        // replaced rather than left to refuse every later accept.
        if state
            .awaiting
            .get(&host)
            .is_some_and(|waiter| !waiter.is_closed())
        {
            return Err(failed(
                wire::ErrorCode::Aborted,
                format!("{} is already being asked for a ticket", offer.host_name),
            ));
        }
        let (answer, ticket) = oneshot::channel();
        state.awaiting.insert(host, answer);
        let asked = state.send(
            host,
            Body::SignInAnswer(wire::SignInOfferAnswer { accept: true }),
        );
        if !asked {
            state.awaiting.remove(&host);
            return Err(failed(
                wire::ErrorCode::Unavailable,
                format!(
                    "{} is not connected; open amux there and try again",
                    offer.host_name
                ),
            ));
        }
        Ok(Accepted {
            from: host,
            cloud_url,
            ticket,
        })
    }

    /// Waits for the ticket the offerer was asked for. The offer goes only
    /// when the offerer says it no longer stands. How long to wait is the
    /// caller's to say: a wait it drops leaves the offer to accept again.
    pub async fn ticket(&self, accepted: Accepted) -> Result<String, wire::Error> {
        let Ok(ticket) = accepted.ticket.await else {
            return Err(failed(
                wire::ErrorCode::Unavailable,
                "the offering device went away",
            ));
        };
        match ticket.outcome {
            Some(wire::sign_in_ticket::Outcome::Ticket(ticket)) => Ok(ticket),
            Some(wire::sign_in_ticket::Outcome::Error(error)) => {
                let code =
                    wire::ErrorCode::try_from(error.code).unwrap_or(wire::ErrorCode::Unknown);
                // The offerer keeps no offer for this host any more (it
                // restarted, or signed out): there is nothing to accept again.
                if code == wire::ErrorCode::FailedPrecondition {
                    let mut state = self.state.lock().unwrap();
                    state.received.remove(&accepted.from);
                    self.publish(&state);
                }
                Err(failed(code, error.message))
            }
            None => Err(failed(
                wire::ErrorCode::Unavailable,
                "the offering device sent an empty ticket",
            )),
        }
    }

    /// Forgets every offer to and from `host`: it is no longer paired.
    pub fn forget(&self, host: HostId) {
        let mut state = self.state.lock().unwrap();
        state.standing.remove(&host);
        state.received.remove(&host);
        state.dismissed.remove(&host);
        state.links.remove(&host);
        self.publish(&state);
    }

    /// The profile signed in or out: offers made to it go once it is signed
    /// in, since only a signed-out profile takes one, and offers it made go
    /// once it is signed out, since it can no longer mint their tickets.
    pub fn account_moved(&self) {
        let mut state = self.state.lock().unwrap();
        if self.account.wants_cloud() {
            state.received.clear();
            state.dismissed.clear();
        } else {
            state.standing.clear();
        }
        self.publish(&state);
    }
}

impl Edge {
    pub(crate) fn offers(&self) -> &SignInOffers {
        &self.sign_in_offers
    }

    /// A sign-in frame a paired peer sent on its link.
    pub(crate) fn sign_in_frame(self: &Arc<Self>, peer: HostId, body: Body) {
        let name = self
            .trust
            .read()
            .ok()
            .and_then(|store| store.entry(peer).map(|entry| entry.name.clone()));
        let Some(answered) = self.offers().arrived(peer, name, body) else {
            return;
        };
        self.count_offer(
            analytics::OfferRole::Offerer,
            match answered {
                Answered::Accepted => analytics::OfferOutcome::Accepted,
                Answered::Dismissed => analytics::OfferOutcome::Dismissed,
            },
        );
        if answered == Answered::Accepted {
            let edge = self.clone();
            tokio::spawn(async move { edge.offers().send_ticket(&OverHttps, peer).await });
        }
    }

    /// The person answered `host`'s offer with a no.
    pub(crate) fn dismiss_sign_in_offer(&self, host: HostId) -> Result<(), Status> {
        self.offers().dismiss(host).map_err(status)?;
        self.count_offer(
            analytics::OfferRole::Receiver,
            analytics::OfferOutcome::Dismissed,
        );
        Ok(())
    }

    /// The person accepted `host`'s offer: the ticket the offerer minted for
    /// this host, and the account service to redeem it at.
    pub(crate) async fn take_sign_in_ticket(
        &self,
        host: HostId,
    ) -> Result<(String, String), Status> {
        let accepted = self.offers().accept(host).map_err(status)?;
        self.count_offer(
            analytics::OfferRole::Receiver,
            analytics::OfferOutcome::Accepted,
        );
        let cloud_url = accepted.cloud_url.clone();
        let ticket = tokio::time::timeout(TICKET_WAIT, self.offers().ticket(accepted))
            .await
            .map_err(|_| status(no_ticket()))?
            .map_err(status)?;
        Ok((ticket, cloud_url))
    }

    fn count_offer(&self, role: analytics::OfferRole, outcome: analytics::OfferOutcome) {
        self.analytics
            .record(analytics::Event::SignInOffer { role, outcome });
    }
}
