//! Signing in, with the account service's answers given by the test: a code
//! approved, refused, left waiting or never made, a profile that holds data
//! asked about, and one device's account offered to another. The profiles
//! and their account files are real; there is no network and no runtime, so
//! a sign-in that waits is one that has not been answered, never one that is
//! slow.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use futures_util::{FutureExt as _, Stream, StreamExt as _};
use node::account_service::{AccountError, AccountService, CloudServiceId, UserInfo};
use node::profiles::{AccountKey, Standing, create_labelled};
use node::sign_in::{self, Asking, Profiles, SignInVia};
use node::{
    Account, Answered, HostId, Login, ProfileId, ProfileRefusal, SignIn, SignInOffers, profile_dir,
};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;
use wire::sign_in_event::Of;
use wire::{ErrorCode, SignInResponse};

use crate::support::now;

const SERVICE: &str = "https://account.example";

type Approval = Result<String, AccountError>;

fn unreachable() -> AccountError {
    AccountError::Unreachable("the line is down".into())
}

/// An account service the test answers for. A session token is the name of
/// whoever it signs in, followed by how many there have been.
#[derive(Default)]
struct Cloud {
    down: Cell<bool>,
    /// The code waiting to be approved.
    code: RefCell<Option<oneshot::Sender<Approval>>>,
    /// Who each live session token signs in.
    sessions: RefCell<HashMap<String, String>>,
    /// Who each unspent ticket signs in, and where.
    tickets: RefCell<HashMap<String, (String, HostId)>>,
    made: Cell<u64>,
}

impl Cloud {
    fn next(&self) -> u64 {
        self.made.set(self.made.get() + 1);
        self.made.get()
    }

    fn session(&self, who: &str) -> String {
        let token = format!("{who}-{}", self.next());
        self.sessions
            .borrow_mut()
            .insert(token.clone(), who.to_owned());
        token
    }

    /// The person answers the code on show.
    fn answer(&self, approval: Approval) {
        let code = self.code.borrow_mut().take().expect("a code is on show");
        let _ = code.send(approval);
    }

    fn up(&self) -> Result<(), AccountError> {
        match self.down.get() {
            true => Err(unreachable()),
            false => Ok(()),
        }
    }

    fn owner(&self, token: &str) -> Result<String, AccountError> {
        self.up()?;
        self.sessions
            .borrow()
            .get(token)
            .cloned()
            .ok_or_else(|| AccountError::Refused("no such session".into()))
    }
}

impl AccountService for &Cloud {
    type Waiting = oneshot::Receiver<Approval>;

    async fn start_sign_in(
        &self,
        at: &str,
        _device_name: &str,
        _profile: Option<ProfileId>,
    ) -> Result<(wire::SignInCode, Self::Waiting), AccountError> {
        self.up()?;
        let (answer, waiting) = oneshot::channel();
        *self.code.borrow_mut() = Some(answer);
        let code = wire::SignInCode {
            verification_uri: format!("{at}/device"),
            user_code: "BCDF-GHJK".into(),
            ..Default::default()
        };
        Ok((code, waiting))
    }

    async fn approved(&self, waiting: Self::Waiting) -> Approval {
        waiting.await.unwrap_or_else(|_| Err(unreachable()))
    }

    async fn who_is(&self, _at: &str, session_token: &str) -> Result<UserInfo, AccountError> {
        let who = self.owner(session_token)?;
        Ok(UserInfo {
            sub: who.clone(),
            email: Some(format!("{who}@example.com")),
            name: Some(who),
            ..Default::default()
        })
    }

    async fn revoke(&self, _at: &str, session_token: &str) -> Result<(), AccountError> {
        self.owner(session_token)?;
        self.sessions.borrow_mut().remove(session_token);
        Ok(())
    }

    async fn mint_ticket(
        &self,
        _at: &str,
        session_token: &str,
        peer: HostId,
    ) -> Result<String, AccountError> {
        let who = self.owner(session_token)?;
        let ticket = format!("ticket-{}", self.next());
        self.tickets
            .borrow_mut()
            .insert(ticket.clone(), (who, peer));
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
        self.up()?;
        match self.tickets.borrow_mut().remove(ticket) {
            Some((who, minted_for)) if minted_for == host => Ok(self.session(&who)),
            _ => Err(AccountError::Refused("a ticket nobody minted".into())),
        }
    }

    async fn web_link(
        &self,
        at: &str,
        session_token: &str,
        path: &str,
    ) -> Result<String, AccountError> {
        let who = self.owner(session_token)?;
        Ok(format!("{at}/as/{who}?next={path}"))
    }
}

struct Kept {
    label: String,
    created_ms: i64,
    account: Arc<Account>,
    /// It has agents or paired devices.
    holds_data: bool,
}

/// An installation's profiles, each with its real account file.
struct Installation {
    data_dir: tempfile::TempDir,
    profiles: RefCell<BTreeMap<ProfileId, Kept>>,
    changes: tokio::sync::Mutex<()>,
    ids: Cell<u128>,
    /// How each sign-in came and whether it signed in, oldest first.
    ended: RefCell<Vec<(SignInVia, bool)>>,
}

impl Installation {
    fn new() -> Installation {
        Installation {
            data_dir: tempfile::tempdir().unwrap(),
            profiles: RefCell::default(),
            changes: tokio::sync::Mutex::default(),
            ids: Cell::new(0),
            ended: RefCell::default(),
        }
    }

    fn profile(&self, label: &str, holds_data: bool) -> ProfileId {
        let entry = create_labelled(self.data_dir.path(), label).unwrap();
        let account = Account::open(&profile_dir(self.data_dir.path(), entry.id)).unwrap();
        self.profiles.borrow_mut().insert(
            entry.id,
            Kept {
                label: entry.label,
                created_ms: entry.created_ms,
                account,
                holds_data,
            },
        );
        entry.id
    }

    fn account(&self, id: ProfileId) -> Arc<Account> {
        self.profiles.borrow()[&id].account.clone()
    }

    fn subject(&self, id: ProfileId) -> Option<String> {
        self.account(id).record().map(|record| record.subject)
    }
}

impl Profiles for &Installation {
    fn device_name(&self) -> String {
        "desk".into()
    }

    fn account_service(&self) -> Option<String> {
        None
    }

    fn new_id(&self) -> Uuid {
        self.ids.set(self.ids.get() + 1);
        Uuid::from_u128(self.ids.get())
    }

    fn changes(&self) -> &tokio::sync::Mutex<()> {
        &self.changes
    }

    fn shown(&self, id: ProfileId) -> Result<wire::Profile, ProfileRefusal> {
        let profiles = self.profiles.borrow();
        let kept = profiles.get(&id).ok_or(ProfileRefusal::NoProfile(id))?;
        Ok(wire::Profile {
            id: id.as_bytes().to_vec(),
            label: kept.label.clone(),
            account_subject: kept
                .account
                .record()
                .map(|record| record.subject)
                .unwrap_or_default(),
            ..Default::default()
        })
    }

    async fn standings(&self) -> Result<Vec<Standing>, ProfileRefusal> {
        Ok(self
            .profiles
            .borrow()
            .iter()
            .map(|(id, kept)| Standing {
                id: *id,
                created_ms: kept.created_ms,
                account: kept.account.record().map(|record| AccountKey {
                    service: record.service.as_str().to_owned(),
                    subject: record.subject,
                }),
                empty: !kept.holds_data,
            })
            .collect())
    }

    async fn create(&self, label: &str) -> Result<ProfileId, ProfileRefusal> {
        Ok(self.profile(label, false))
    }

    async fn bind(&self, id: ProfileId, login: Login) -> Result<(), ProfileRefusal> {
        self.account(id)
            .sign_in(login, 1)
            .await
            .map_err(|error| ProfileRefusal::Failed(error.to_string()))
    }

    fn ended(
        &self,
        _named: Option<ProfileId>,
        via: SignInVia,
        outcome: &Result<ProfileId, ProfileRefusal>,
    ) {
        self.ended.borrow_mut().push((via, outcome.is_ok()));
    }
}

type Events<'a> = Pin<Box<dyn Stream<Item = Result<SignInResponse, wire::Error>> + 'a>>;

fn started<'a>(
    cloud: &'a Cloud,
    installation: &'a Installation,
    asking: &Asking,
    named: Option<ProfileId>,
) -> Result<Events<'a>, wire::Error> {
    let request = wire::SignInRequest {
        profile_id: named.map(|id| id.as_bytes().to_vec()),
        cloud_url: SERVICE.into(),
        ..Default::default()
    };
    let events = now(sign_in::start(
        cloud,
        move || Ok(installation),
        asking.clone(),
        request,
    ))?;
    let mut events: Events<'a> = Box::pin(events);
    let Of::Code(code) = next(&mut events).unwrap() else {
        panic!("a sign-in begins with its code");
    };
    assert_eq!(code.user_code, "BCDF-GHJK");
    Ok(events)
}

fn next(events: &mut Events<'_>) -> Result<Of, wire::Error> {
    now(events.next())
        .expect("the sign-in goes on")
        .map(|response| response.event.unwrap().of.unwrap())
}

fn waits(events: &mut Events<'_>) -> bool {
    events.next().now_or_never().is_none()
}

fn code(error: &wire::Error) -> ErrorCode {
    ErrorCode::try_from(error.code).unwrap()
}

#[test]
fn a_code_approved_in_its_own_time_signs_the_profile_in() {
    let (cloud, installation, asking) = (Cloud::default(), Installation::new(), Asking::default());
    let desk = installation.profile("default", true);
    let began = Instant::now();

    let mut events = started(&cloud, &installation, &asking, None).unwrap();
    assert!(waits(&mut events), "nobody has approved the code");
    assert!(waits(&mut events));
    cloud.answer(Ok(cloud.session("ada")));
    let Of::SignedIn(profile) = next(&mut events).unwrap() else {
        panic!("the installation's only profile is asked nothing about");
    };
    assert_eq!(profile.id, desk.as_bytes());
    assert_eq!(profile.account_subject, "ada");
    assert!(now(events.next()).is_none(), "and the sign-in is over");

    // A second account finds no profile of its own and is given one.
    let mut events = started(&cloud, &installation, &asking, None).unwrap();
    cloud.answer(Ok(cloud.session("bob")));
    let Of::SignedIn(profile) = next(&mut events).unwrap() else {
        panic!("a new profile is asked nothing about");
    };
    assert_eq!(
        (profile.label.as_str(), &*profile.account_subject),
        ("bob", "bob")
    );
    assert_eq!(
        *installation.ended.borrow(),
        [(SignInVia::Browser, true), (SignInVia::Browser, true)]
    );

    // The account's page opens in a browser, until the profile signs out
    // and its session ends with it.
    let account = installation.account(desk);
    let link = now(account.web_link(&&cloud, "/offer")).unwrap();
    assert_eq!(link, format!("{SERVICE}/as/ada?next=/offer"));
    let elsewhere = now(account.web_link(&&cloud, "//elsewhere.example")).unwrap_err();
    assert_eq!(code(&elsewhere), ErrorCode::InvalidArgument);
    now(account.sign_out(&&cloud)).unwrap();
    assert!(!cloud.sessions.borrow().values().any(|who| who == "ada"));
    assert_eq!(installation.subject(desk).as_deref(), Some("ada"));
    let signed_out = now(account.web_link(&&cloud, "/offer")).unwrap_err();
    assert_eq!(code(&signed_out), ErrorCode::FailedPrecondition);

    println!(
        "two sign-ins and a sign-out with no runtime: {:?}",
        began.elapsed()
    );
}

#[test]
fn a_sign_in_that_names_no_service_is_refused_where_there_is_none() {
    let (cloud, installation) = (Cloud::default(), Installation::new());
    let begun = now(sign_in::start(
        &cloud,
        || Ok(&installation),
        Asking::default(),
        wire::SignInRequest::default(),
    ));
    let refused = begun.err().expect("nobody is asked for a code");
    assert_eq!(refused.message, "this test network has no account service");
}

#[test]
fn a_sign_in_the_service_turns_down_or_cannot_hear_says_so() {
    let (cloud, installation, asking) = (Cloud::default(), Installation::new(), Asking::default());
    let desk = installation.profile("default", false);

    // No code could be had.
    cloud.down.set(true);
    let refused = started(&cloud, &installation, &asking, None).err().unwrap();
    assert_eq!(code(&refused), ErrorCode::Unavailable);
    cloud.down.set(false);

    // The person said no, or the code ran out.
    let mut events = started(&cloud, &installation, &asking, None).unwrap();
    cloud.answer(Err(AccountError::Refused("access_denied".into())));
    let refused = next(&mut events).unwrap_err();
    assert_eq!(code(&refused), ErrorCode::Unauthenticated);
    assert_eq!(refused.message, "access_denied");

    // Approved, and then the service says it knows no such session.
    let mut events = started(&cloud, &installation, &asking, None).unwrap();
    cloud.answer(Ok("stale".into()));
    let refused = next(&mut events).unwrap_err();
    assert_eq!(code(&refused), ErrorCode::Unauthenticated);

    // Approved, and then the service is gone.
    let mut events = started(&cloud, &installation, &asking, None).unwrap();
    cloud.answer(Ok(cloud.session("ada")));
    cloud.down.set(true);
    let refused = next(&mut events).unwrap_err();
    assert_eq!(code(&refused), ErrorCode::Unavailable);

    assert_eq!(installation.subject(desk), None);
    let nobody = Uuid::from_u128(9);
    let refused = started(&cloud, &installation, &asking, Some(nobody))
        .err()
        .unwrap();
    assert_eq!(code(&refused), ErrorCode::NotFound);
}

#[test]
fn a_profile_that_holds_data_is_adopted_only_when_the_person_says_so() {
    let (cloud, installation, asking) = (Cloud::default(), Installation::new(), Asking::default());
    let desk = installation.profile("default", true);
    let answer = |sign_in_id: &[u8], adopt| {
        asking.answer(&wire::AnswerSignInRequest {
            sign_in_id: sign_in_id.to_vec(),
            adopt,
        })
    };
    let asked = || {
        let mut events = started(&cloud, &installation, &asking, Some(desk)).unwrap();
        cloud.answer(Ok(cloud.session("ada")));
        let Of::Adopt(question) = next(&mut events).unwrap() else {
            panic!("the profile holds data");
        };
        assert_eq!(question.profile.unwrap().label, "default");
        (events, question.sign_in_id)
    };

    let (mut events, question) = asked();
    assert!(waits(&mut events));
    answer(&question, false).unwrap();
    assert_eq!(code(&next(&mut events).unwrap_err()), ErrorCode::Cancelled);
    assert_eq!(installation.subject(desk), None);

    // A client that left is no longer asking.
    let (events, question) = asked();
    drop(events);
    let late = answer(&question, true).unwrap_err();
    assert_eq!(code(&late), ErrorCode::NotFound);

    let (mut events, question) = asked();
    answer(&question, true).unwrap();
    assert!(matches!(next(&mut events), Ok(Of::SignedIn(_))));
    assert_eq!(installation.subject(desk).as_deref(), Some("ada"));
}

/// Two paired devices' offers over one link, whose frames the test carries.
struct Pair {
    desk: ProfileId,
    laptop: ProfileId,
    offerer: SignInOffers,
    receiver: SignInOffers,
    to_laptop: mpsc::Receiver<wire::LinkMessage>,
    to_desk: mpsc::Receiver<wire::LinkMessage>,
}

impl Pair {
    /// `desk` on one installation is signed in; `laptop` on the other is not.
    fn new(desk: (ProfileId, Arc<Account>), laptop: (ProfileId, Arc<Account>)) -> Pair {
        let (offerer, receiver) = (SignInOffers::new(desk.1), SignInOffers::new(laptop.1));
        let (laptop_out, to_laptop) = mpsc::channel(8);
        let (desk_out, to_desk) = mpsc::channel(8);
        offerer.link_up(laptop.0, false, laptop_out);
        receiver.link_up(desk.0, true, desk_out);
        Pair {
            desk: desk.0,
            laptop: laptop.0,
            offerer,
            receiver,
            to_laptop,
            to_desk,
        }
    }

    /// Carries every frame sent so far, minting the tickets they ask for.
    fn carry(&mut self, cloud: &Cloud) {
        while let Ok(frame) = self.to_desk.try_recv() {
            let body = frame.body.unwrap();
            let answered = self
                .offerer
                .arrived(self.laptop, Some("laptop".into()), body);
            if answered == Some(Answered::Accepted) {
                now(self.offerer.send_ticket(&cloud, self.laptop));
            }
        }
        while let Ok(frame) = self.to_laptop.try_recv() {
            let body = frame.body.unwrap();
            let _ = self.receiver.arrived(self.desk, Some("desk".into()), body);
        }
    }

    fn offered(&self) -> Vec<wire::SignInOffer> {
        now(Box::pin(self.receiver.watch()).next()).unwrap().offers
    }
}

#[test]
fn an_account_offered_to_a_paired_device_signs_it_in() {
    let cloud = Cloud::default();
    let (here, there) = (Installation::new(), Installation::new());
    let desk = here.profile("default", true);
    let laptop = there.profile("default", true);
    let sign_in = SignIn {
        profile: Some(desk),
        cloud_url: SERVICE.into(),
        session_token: cloud.session("ada"),
        adopt: true,
    };
    let mut pair = Pair::new((desk, here.account(desk)), (laptop, there.account(laptop)));
    let signed_out = pair.offerer.offer(laptop, true).unwrap_err();
    assert_eq!(code(&signed_out), ErrorCode::FailedPrecondition);

    now(sign_in::bind(&&cloud, &&here, &sign_in, SignInVia::Browser)).unwrap();
    let stranger = pair.offerer.offer(laptop, false).unwrap_err();
    assert_eq!(code(&stranger), ErrorCode::NotFound);
    pair.offerer.offer(laptop, true).unwrap();
    pair.carry(&cloud);
    let offered = pair.offered();
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].host_name, "desk");
    assert_eq!(offered[0].email, "ada@example.com");

    // The service is down when the laptop accepts: the offer stays.
    cloud.down.set(true);
    let accepted = pair.receiver.accept(desk).unwrap();
    let twice = pair.receiver.accept(desk).err().unwrap();
    assert_eq!(code(&twice), ErrorCode::Aborted);
    pair.carry(&cloud);
    let failed = now(pair.receiver.ticket(accepted)).unwrap_err();
    assert_eq!(code(&failed), ErrorCode::Unavailable);
    assert_eq!(pair.offered().len(), 1);
    cloud.down.set(false);

    // A wait given up leaves it to accept again.
    let given_up = pair.receiver.accept(desk).unwrap();
    assert!(pair.receiver.ticket(given_up).now_or_never().is_none());

    let accepted = pair.receiver.accept(desk).unwrap();
    let cloud_url = accepted.cloud_url.clone();
    assert_eq!(cloud_url, SERVICE);
    pair.carry(&cloud);
    let ticket = now(pair.receiver.ticket(accepted)).unwrap();
    let on = |ticket: &str| {
        now(sign_in::redeem(
            &&cloud, &&there, laptop, "cli", ticket, &cloud_url,
        ))
    };
    assert_eq!(on(&ticket).unwrap(), laptop);
    assert_eq!(there.subject(laptop).as_deref(), Some("ada"));
    assert_eq!(*there.ended.borrow(), [(SignInVia::PairedDevice, true)]);
    let spent = on(&ticket).unwrap_err();
    assert_eq!(code(&spent), ErrorCode::PermissionDenied);

    // Signed in, it has no use for the offer and takes no other.
    pair.receiver.account_moved();
    assert!(pair.offered().is_empty());
    let again = pair.receiver.accept(desk).err().unwrap();
    assert_eq!(code(&again), ErrorCode::FailedPrecondition);
}

#[test]
fn an_offer_turned_down_is_turned_down_again_when_it_returns() {
    let cloud = Cloud::default();
    let (here, there) = (Installation::new(), Installation::new());
    let desk = here.profile("default", false);
    let laptop = there.profile("default", false);
    now(here.account(desk).sign_in(
        Login {
            service: CloudServiceId::canonicalize(SERVICE).unwrap(),
            session_token: cloud.session("ada"),
            info: UserInfo {
                sub: "ada".into(),
                ..Default::default()
            },
        },
        1,
    ))
    .unwrap();
    let mut pair = Pair::new((desk, here.account(desk)), (laptop, there.account(laptop)));
    pair.offerer.offer(laptop, true).unwrap();
    pair.carry(&cloud);
    assert_eq!(pair.offered().len(), 1);
    pair.receiver.dismiss(desk).unwrap();
    pair.carry(&cloud);
    pair.offerer.offer(laptop, true).unwrap();
    pair.carry(&cloud);
    assert!(pair.offered().is_empty());
    let gone = pair.receiver.dismiss(desk).unwrap_err();
    assert_eq!(code(&gone), ErrorCode::NotFound);
}
