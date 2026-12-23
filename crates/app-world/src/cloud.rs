//! The account service, as the devices of a world ask it, and how each of
//! their profiles stands with it. It stands in for the real one, which is
//! asked over the network; what is done with its answers is the daemon's.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::pin::pin;
use std::rc::Rc;
use std::task::Poll;

use app_core::kit::{Ms, Response};
use daemon_core::Input;
use futures_util::{FutureExt as _, Stream, StreamExt as _, TryStreamExt as _, stream};
use node::account_service::{AccountError, AccountService, UserInfo};
use node::handle::Host as _;
use node::profiles::{AccountKey, Standing};
use node::sign_in::{self, Profiles, SignInVia};
use node::{
    Account, Answered, Binding, HostId, Login, ProfileId, ProfileRefusal, Relay, RelayCarrier,
    SignIn, Tier,
};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::here::Here;
use crate::inside::Inside;
use crate::install::named;

/// Where a person signs in when an app names no other service.
pub(crate) const SERVICE: &str = settings::DEFAULT_CLOUD_URL;

/// An account as its service has it, under the email it is known by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CloudAccount {
    /// What its person is called; their email when nobody said.
    pub name: Option<String>,
    /// Whether it pays for what the relay carries.
    pub pays: bool,
    /// The free trial it may start, in days.
    pub trial_days: Option<u32>,
}

/// What the service knows the account under this email by.
pub(crate) fn subject(email: &str) -> String {
    format!("the account of {email}")
}

type Approval = Result<String, AccountError>;

#[derive(Clone, Default)]
pub(crate) struct Cloud(Rc<RefCell<State>>);

#[derive(Default)]
struct State {
    down: bool,
    accounts: BTreeMap<String, CloudAccount>,
    /// The codes nobody has answered, oldest first.
    codes: Vec<oneshot::Sender<Approval>>,
    /// The account each live session token signs in to.
    sessions: BTreeMap<String, String>,
    /// The account each unspent ticket signs in to, and the host it is for.
    tickets: BTreeMap<String, (String, HostId)>,
    made: u64,
}

impl State {
    fn next(&mut self, what: &str) -> String {
        self.made += 1;
        format!("{what}-{}", self.made)
    }

    fn up(&self) -> Result<(), AccountError> {
        match self.down {
            true => Err(AccountError::Unreachable(
                "the account service cannot be reached".to_owned(),
            )),
            false => Ok(()),
        }
    }

    fn owner(&self, session: &str) -> Result<String, AccountError> {
        self.up()?;
        let owner = self.sessions.get(session).cloned();
        owner.ok_or_else(|| AccountError::Refused("no such session".to_owned()))
    }
}

impl Cloud {
    pub(crate) fn goes_down(&self, down: bool) {
        self.0.borrow_mut().down = down;
    }

    pub(crate) fn change(&self, email: &str, change: impl FnOnce(&mut CloudAccount)) {
        change(
            self.0
                .borrow_mut()
                .accounts
                .entry(email.to_owned())
                .or_default(),
        );
    }

    /// A session of the account's, as signing in to it ends with.
    pub(crate) fn session(&self, email: &str) -> String {
        self.change(email, |_| ());
        let mut state = self.0.borrow_mut();
        let token = state.next("session");
        state.sessions.insert(token.clone(), email.to_owned());
        token
    }

    pub(crate) fn end_sessions(&self, email: &str) {
        let mut state = self.0.borrow_mut();
        state.sessions.retain(|_, owner| owner != email);
    }

    /// The newest code on show is answered.
    pub(crate) fn answer(&self, approval: Approval) {
        let mut state = self.0.borrow_mut();
        // One whose app gave the sign-in up is on no screen.
        state.codes.retain(|code| !code.is_closed());
        let code = state.codes.pop().expect("a sign-in code is on show");
        let _ = code.send(approval);
    }

    /// How a profile with this account stands.
    pub(crate) fn standing(&self, account: &Account) -> node::Cloud {
        let state = self.0.borrow();
        let session = match account.binding() {
            Binding::Unbound => return node::Cloud::Unbound,
            Binding::SignedOut => return node::Cloud::SignedOut,
            Binding::SignedIn => account.session_token().unwrap_or_default(),
        };
        node::Cloud::SignedIn(match state.owner(&session) {
            Ok(owner) => Relay::Connected {
                tier: match state.accounts[&owner].pays {
                    true => Tier::Pro,
                    false => Tier::Free,
                },
                carrier: RelayCarrier::Quic,
            },
            Err(AccountError::Refused(_)) => Relay::SignInAgain,
            Err(AccountError::Unreachable(_)) => Relay::Retrying,
        })
    }
}

impl AccountService for Cloud {
    type Waiting = oneshot::Receiver<Approval>;

    async fn start_sign_in(
        &self,
        at: &str,
        _device_name: &str,
        _profile: Option<ProfileId>,
    ) -> Result<(wire::SignInCode, Self::Waiting), AccountError> {
        let mut state = self.0.borrow_mut();
        state.up()?;
        let (answer, waiting) = oneshot::channel();
        state.codes.push(answer);
        let code = wire::SignInCode {
            verification_uri: format!("{at}/device"),
            verification_uri_complete: format!("{at}/device?code=BCDF-GHJK"),
            user_code: "BCDF-GHJK".to_owned(),
            // Longer than any test waits.
            expires_at_ms: Ms::MAX,
        };
        Ok((code, waiting))
    }

    async fn approved(&self, waiting: Self::Waiting) -> Approval {
        waiting.await.expect("a code is answered while it is shown")
    }

    async fn who_is(&self, _at: &str, session_token: &str) -> Result<UserInfo, AccountError> {
        let state = self.0.borrow();
        let email = state.owner(session_token)?;
        let account = &state.accounts[&email];
        Ok(UserInfo {
            sub: subject(&email),
            name: Some(account.name.clone().unwrap_or_else(|| email.clone())),
            trial_days: account.trial_days,
            email: Some(email),
            ..UserInfo::default()
        })
    }

    async fn revoke(&self, _at: &str, session_token: &str) -> Result<(), AccountError> {
        let mut state = self.0.borrow_mut();
        state.owner(session_token)?;
        state.sessions.remove(session_token);
        Ok(())
    }

    async fn mint_ticket(
        &self,
        _at: &str,
        session_token: &str,
        peer: HostId,
    ) -> Result<String, AccountError> {
        let mut state = self.0.borrow_mut();
        let owner = state.owner(session_token)?;
        let ticket = state.next("ticket");
        state.tickets.insert(ticket.clone(), (owner, peer));
        Ok(ticket)
    }

    async fn redeem_ticket(
        &self,
        _at: &str,
        ticket: &str,
        host: HostId,
        _client: &str,
        _device_name: &str,
    ) -> Result<String, AccountError> {
        self.0.borrow().up()?;
        let held = self.0.borrow_mut().tickets.remove(ticket);
        match held {
            Some((owner, minted_for)) if minted_for == host => Ok(self.session(&owner)),
            _ => Err(AccountError::Refused("a ticket nobody minted".to_owned())),
        }
    }

    async fn web_link(
        &self,
        at: &str,
        session_token: &str,
        path: &str,
    ) -> Result<String, AccountError> {
        let owner = self.0.borrow().owner(session_token)?;
        Ok(format!("{at}/as/{owner}?next={path}"))
    }
}

/// One way along a link between two profiles, for the words about signing in
/// that the daemon's own core has no part in.
pub(crate) struct Post {
    link: usize,
    from: usize,
    to: usize,
    mail: mpsc::Receiver<wire::LinkMessage>,
}

/// More than two devices have to say to each other of an offer.
const MOST_MAIL: usize = 16;

impl Inside {
    /// How an account stands moved: its profile's, or every one's as the
    /// service itself did.
    pub(crate) fn accounts_moved(&mut self) {
        for at in 0..self.devices.len() {
            let shell = self.devices[at].shell.clone();
            if self.devices[at].gone() || !self.net.is_up(at) {
                continue;
            }
            shell.install.moved();
            shell.moved.set(true);
            if let Some((tier, _)) = self.cloud.standing(&shell.account).connected() {
                let pays = tier == Tier::Pro;
                if shell.said_pays.replace(Some(pays)) != Some(pays) {
                    self.net.feed(at, Input::Plan { pays });
                }
            }
        }
        self.asked += 1;
    }

    /// Opens the post along each link that came up since the last step, and
    /// ends it along each that went.
    pub(crate) fn links_moved(&mut self) {
        for link in 0..self.net.links() {
            let open = self.posts.iter().any(|post| post.link == link);
            match self.net.is_live(link) {
                true if !open => {
                    let (a, b) = self.net.link_ends(link);
                    for (from, to) in [(a, b), (b, a)] {
                        let (out, mail) = mpsc::channel(MOST_MAIL);
                        self.posts.push(Post {
                            link,
                            from,
                            to,
                            mail,
                        });
                        let peer = &self.devices[to].shell;
                        let signed_in = peer.account.wants_cloud();
                        let offers = self.devices[from].shell.sign_ins.borrow();
                        offers.link_up(Uuid::from_bytes(peer.id.0), signed_in, out);
                    }
                }
                false if open => self.posts.retain(|post| post.link != link),
                _ => {}
            }
        }
    }

    /// The posts with something in them.
    pub(crate) fn posted(&self) -> impl Iterator<Item = usize> {
        (0..self.posts.len()).filter(|at| !self.posts[*at].mail.is_empty())
    }

    /// The next of what one profile said to another arrives.
    pub(crate) fn post(&mut self, at: usize) {
        let Post { from, to, mail, .. } = &mut self.posts[at];
        let (from, to) = (*from, *to);
        let message = mail.try_recv().expect("something was posted");
        let body = message.body.expect("a message says something");
        let peer = self.devices[from].shell.id;
        let trusted = self.net.read_held(to, |store| store.trusted_hosts());
        let mut trusted = trusted.expect("the store reads").into_iter();
        let name = trusted.find(|host| host.host_id == peer.0);
        let name = name.map(|host| host.name);
        let peer = Uuid::from_bytes(peer.0);
        let offers = self.devices[to].shell.sign_ins.borrow().clone();
        if offers.arrived(peer, name, body) == Some(Answered::Accepted) {
            let sent = offers.send_ticket(&self.cloud, peer).now_or_never();
            sent.expect("the account service answers at once");
        }
    }
}

/// The device's profiles, as a sign-in finds and changes them.
impl Profiles for Here {
    fn device_name(&self) -> String {
        self.shell.name()
    }

    fn account_service(&self) -> Option<String> {
        Some(SERVICE.to_owned())
    }

    fn new_id(&self) -> Uuid {
        node::handle::Host::new_id(self)
    }

    fn changes(&self) -> &tokio::sync::Mutex<()> {
        &self.shell.install.changing
    }

    fn shown(&self, id: ProfileId) -> Result<wire::Profile, ProfileRefusal> {
        let profile = self.shell.install.profile(id);
        profile.ok_or(ProfileRefusal::NoProfile(id))
    }

    async fn standings(&self) -> Result<Vec<Standing>, ProfileRefusal> {
        let entries = self.shell.install.profiles.borrow().clone();
        Ok(self.look(|inside| {
            let standing = |entry: node::profiles::ProfileEntry| {
                let at = inside.device_of(entry.id).expect("the profile is there");
                let record = inside.devices[at].shell.account.record();
                let holds = inside.net.read_held(at, |store| {
                    Ok::<_, store::StoreError>(
                        !store.agents()?.is_empty() || !store.trusted_hosts()?.is_empty(),
                    )
                });
                Standing {
                    id: entry.id,
                    created_ms: entry.created_ms,
                    account: record.map(|record| AccountKey {
                        service: record.service.as_str().to_owned(),
                        subject: record.subject,
                    }),
                    empty: !holds.expect("the store reads"),
                }
            };
            entries.into_iter().map(standing).collect()
        }))
    }

    async fn create(&self, label: &str) -> Result<ProfileId, ProfileRefusal> {
        let install = &self.shell.install;
        let at = self.act(|inside| inside.add_profile(install, label));
        Ok(Uuid::from_bytes(
            self.look(|inside| inside.devices[at].shell.id.0),
        ))
    }

    async fn bind(&self, id: ProfileId, login: Login) -> Result<(), ProfileRefusal> {
        let now = self.now_ms();
        let shell = self.look(|inside| {
            let at = inside.device_of(id).expect("the profile is there");
            inside.devices[at].shell.clone()
        });
        let bound = shell.account.sign_in(login, now).await;
        bound.expect("the account file is written");
        shell.sign_ins.borrow().account_moved();
        Ok(())
    }

    fn ended(
        &self,
        _: Option<ProfileId>,
        _: SignInVia,
        outcome: &Result<ProfileId, ProfileRefusal>,
    ) {
        if outcome.is_ok() {
            self.act(Inside::accounts_moved);
        }
    }
}

type Refused<T> = Result<T, wire::Error>;

impl Here {
    /// The account of the profile a call of the installation names.
    fn account_of(&self, profile: ProfileId) -> Refused<std::sync::Arc<Account>> {
        let found = self.look(|inside| {
            let at = inside.device_of(profile)?;
            let device = &inside.devices[at];
            (!device.gone()).then(|| device.shell.account.clone())
        });
        found.ok_or_else(|| ProfileRefusal::NoProfile(profile).to_wire())
    }

    pub(crate) fn sign_in(
        self,
        request: wire::SignInRequest,
    ) -> impl Stream<Item = Refused<Response>> {
        let (cloud, asking) = (
            self.shell.install.cloud.clone(),
            self.shell.install.asking.clone(),
        );
        let started =
            async move { sign_in::start(cloud, move || Ok(self.clone()), asking, request).await };
        stream::once(started)
            .try_flatten()
            .map_ok(|said| Response::SignIn(Box::new(said)))
    }

    pub(crate) async fn bind(
        &self,
        request: wire::BindProfileRequest,
    ) -> Refused<wire::BindProfileResponse> {
        let sign_in = SignIn {
            profile: request.profile_id.as_deref().map(named),
            cloud_url: request.cloud_url,
            session_token: request.session_token,
            adopt: request.adopt_non_pristine,
        };
        let bound = sign_in::bind(
            &self.shell.install.cloud,
            self,
            &sign_in,
            SignInVia::Browser,
        )
        .await;
        let bound = bound.map_err(|refusal| refusal.to_wire())?;
        let profile = self.shell.install.profile(bound);
        Ok(wire::BindProfileResponse { profile })
    }

    /// The profile this is, as the calls about its account answer with it.
    fn itself(&self) -> Option<wire::Profile> {
        self.shell.install.profile(self.id())
    }

    pub(crate) async fn sign_out(&self) -> Refused<wire::SignOutResponse> {
        let gone = self.shell.account.sign_out(&self.shell.install.cloud).await;
        gone.expect("the account file is written");
        self.shell.sign_ins.borrow().account_moved();
        self.act(Inside::accounts_moved);
        let profile = self.itself();
        Ok(wire::SignOutResponse { profile })
    }

    pub(crate) async fn web_sign_in_link(
        &self,
        request: wire::WebSignInLinkRequest,
    ) -> Refused<wire::WebSignInLinkResponse> {
        let account = self.account_of(named(&request.profile_id))?;
        let url = account
            .web_link(&self.shell.install.cloud, &request.path)
            .await?;
        Ok(wire::WebSignInLinkResponse { url })
    }

    pub(crate) async fn offer_sign_in(
        &self,
        request: wire::OfferSignInRequest,
    ) -> Refused<wire::OfferSignInResponse> {
        let trusted =
            self.look(|inside| inside.net.read_held(self.at, |store| store.trusted_hosts()));
        let mut trusted = trusted.expect("the store reads").into_iter();
        let paired = trusted.any(|host| host.host_id == request.host_id);
        let offers = self.shell.sign_ins.borrow().clone();
        offers.offer(named(&request.host_id), paired)?;
        Ok(wire::OfferSignInResponse {})
    }

    pub(crate) fn sign_in_offers(&self) -> impl Stream<Item = Refused<Response>> + use<> {
        let offers = self.shell.sign_ins.borrow().watch();
        offers.map(|offers| Ok(Response::SignInOffers(Box::new(offers))))
    }

    pub(crate) async fn answer_sign_in_offer(
        &self,
        request: wire::AnswerSignInOfferRequest,
    ) -> Refused<wire::AnswerSignInOfferResponse> {
        let offers = self.shell.sign_ins.borrow().clone();
        let host = named(&request.host_id);
        if !request.accept {
            offers.dismiss(host)?;
            let profile = self.itself();
            return Ok(wire::AnswerSignInOfferResponse { profile });
        }
        let accepted = offers.accept(host)?;
        let cloud_url = accepted.cloud_url.clone();
        let until = self.now_ms() + node::TICKET_WAIT.as_millis() as Ms;
        let ticket = {
            let mut ticket = pin!(offers.ticket(accepted));
            std::future::poll_fn(|cx| match ticket.as_mut().poll(cx) {
                Poll::Ready(ticket) => Poll::Ready(ticket),
                Poll::Pending if self.now_ms() >= until => Poll::Ready(Err(node::no_ticket())),
                Poll::Pending => {
                    self.look(|inside| inside.sleeping.insert(until));
                    Poll::Pending
                }
            })
            .await?
        };
        let profile = self.redeem(&ticket, &cloud_url).await?;
        Ok(wire::AnswerSignInOfferResponse { profile })
    }

    pub(crate) async fn redeem_sign_in(
        &self,
        request: wire::RedeemSignInRequest,
    ) -> Refused<wire::RedeemSignInResponse> {
        let with = request.with.expect("an app names the ticket");
        self.shell.sign_ins.borrow().takes_an_account()?;
        let profile = self.redeem(&with.ticket, &with.cloud_url).await?;
        Ok(wire::RedeemSignInResponse { profile })
    }

    async fn redeem(&self, ticket: &str, cloud_url: &str) -> Refused<Option<wire::Profile>> {
        let client = node::CLI_CLIENT_ID;
        let cloud = &self.shell.install.cloud;
        let bound = sign_in::redeem(cloud, self, self.id(), client, ticket, cloud_url).await?;
        Ok(self.shell.install.profile(bound))
    }
}
