//! Signing in: a code shown until a person approves it, the profile its
//! account goes to, and the account a paired device's ticket carries here.
//!
//! What is asked of the account service goes through [`AccountService`] and
//! what is done to the installation through [`Profiles`], so a test that
//! answers for both runs a sign-in from its code to its profile with no
//! network and no runtime. The front door and a profile's administration
//! are the calls; nothing here knows who made them.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

pub use analytics::SignInVia;
use futures_util::{Stream, StreamExt as _, stream};
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;
use wire::{ErrorCode, SignInResponse, sign_in_event};

use crate::ProfileId;
use crate::account_service::{AccountError, AccountService, CloudServiceId};
use crate::daemon::Installation;
use crate::edge::account::Login;
use crate::grpc::wire_error;
use crate::profiles::{AccountKey, Standing, signed_in_on};
use crate::registry::{ProfileRefusal, SignIn};

/// The installation's profiles as a sign-in finds and changes them.
///
/// As with [`crate::handle::Host`], its futures are not promised to be
/// `Send`; the node's are.
pub trait Profiles {
    /// The name this device goes by, which the account service's approval
    /// page shows.
    fn device_name(&self) -> String;

    /// The account service of a sign-in that names none. `None` where there
    /// is none to go to.
    fn account_service(&self) -> Option<String>;

    /// An id nothing else has.
    fn new_id(&self) -> Uuid;

    /// Held while one caller finds a profile and changes it, so that two
    /// sign-ins never both take the one that was empty.
    fn changes(&self) -> &tokio::sync::Mutex<()>;

    /// The profile `id` as clients are shown it.
    fn shown(&self, id: ProfileId) -> Result<wire::Profile, ProfileRefusal>;

    /// Every profile in service.
    fn standings(&self) -> impl Future<Output = Result<Vec<Standing>, ProfileRefusal>>;

    /// Makes a profile nobody has signed in on, called `label` or something
    /// near it no other profile is called.
    fn create(&self, label: &str) -> impl Future<Output = Result<ProfileId, ProfileRefusal>>;

    /// Signs the profile `id` in.
    fn bind(&self, id: ProfileId, login: Login)
    -> impl Future<Output = Result<(), ProfileRefusal>>;

    /// A sign-in that came `via` that way, and named the profile `named` if
    /// any, signed in on the profile `outcome` says or was refused.
    fn ended(
        &self,
        named: Option<ProfileId>,
        via: SignInVia,
        outcome: &Result<ProfileId, ProfileRefusal>,
    );
}

/// Sign-ins waiting for their client to say whether to adopt a profile that
/// already holds data, each by the id it asked under.
#[derive(Clone, Default)]
pub struct Asking(Arc<Mutex<HashMap<Uuid, oneshot::Sender<bool>>>>);

impl Asking {
    fn ask(&self, id: Uuid) -> oneshot::Receiver<bool> {
        let (answer, answered) = oneshot::channel();
        let mut waiting = self.0.lock().unwrap();
        // A sign-in whose client went away while it was asked left its
        // question behind.
        waiting.retain(|_, answer| !answer.is_closed());
        waiting.insert(id, answer);
        answered
    }

    /// What the person said to a [`wire::SignInAdopt`].
    pub fn answer(&self, request: &wire::AnswerSignInRequest) -> Result<(), wire::Error> {
        let id = Uuid::from_slice(&request.sign_in_id)
            .map_err(|_| wire_error(ErrorCode::InvalidArgument, "a sign-in id is 16 bytes"))?;
        let asked = self.0.lock().unwrap().remove(&id);
        asked
            .and_then(|answer| answer.send(request.adopt).ok())
            .ok_or_else(|| wire_error(ErrorCode::NotFound, "no sign-in is waiting for that answer"))
    }
}

/// The profile a call names.
pub(crate) fn profile_id(bytes: &[u8]) -> Result<ProfileId, wire::Error> {
    Uuid::from_slice(bytes)
        .map_err(|_| wire_error(ErrorCode::InvalidArgument, "a profile id is 16 bytes"))
}

fn event(of: sign_in_event::Of) -> SignInResponse {
    SignInResponse {
        event: Some(wire::SignInEvent { of: Some(of) }),
    }
}

/// Signs this device in: first the code a person approves, then the profile
/// it signed in on, with a question between them where that profile already
/// holds data. Nothing happens unless the answer is read, and dropping it
/// gives the sign-in up.
///
/// `profiles` is the installation while it runs. A person may take minutes
/// over a code, and a sign-in waiting on one must not keep an installation
/// that is stopping.
pub async fn start<A: AccountService, P: Profiles>(
    accounts: A,
    profiles: impl Fn() -> Result<P, ProfileRefusal>,
    asking: Asking,
    request: wire::SignInRequest,
) -> Result<impl Stream<Item = Result<SignInResponse, wire::Error>>, wire::Error> {
    let named = request.profile_id.as_deref().map(profile_id).transpose()?;
    let (device_name, usual) = {
        let profiles = profiles().map_err(|refusal| refusal.to_wire())?;
        if let Some(id) = named {
            profiles.shown(id).map_err(|refusal| refusal.to_wire())?;
        }
        (profiles.device_name(), profiles.account_service())
    };
    let cloud_url = match request.cloud_url.trim() {
        "" => usual.ok_or_else(|| {
            let why = "this test network has no account service";
            wire_error(ErrorCode::Unavailable, why)
        })?,
        url => url.trim_end_matches('/').to_owned(),
    };
    let (code, waiting) = accounts
        .start_sign_in(&cloud_url, &device_name, named)
        .await
        .map_err(|error| wire_error(ErrorCode::Unavailable, error.to_string()))?;
    let rest = crate::handle::worked_out(move |events| async move {
        let signed_in = async {
            let session_token = accounts
                .approved(waiting)
                .await
                .map_err(|error| wire_error(ErrorCode::Unauthenticated, error.to_string()))?;
            let sign_in = SignIn {
                profile: named,
                cloud_url,
                session_token,
                adopt: request.adopt_non_pristine,
            };
            asking_first(&accounts, &profiles, &asking, &events, sign_in).await
        };
        let last = signed_in
            .await
            .map(|profile| event(sign_in_event::Of::SignedIn(profile)));
        let _ = events.send(last).await;
    });
    let first = Ok(event(sign_in_event::Of::Code(code)));
    Ok(stream::once(std::future::ready(first)).chain(rest))
}

/// Binds the profile `sign_in` names, or the one that is found for it,
/// having asked the client first where the profile holds data.
async fn asking_first<P: Profiles>(
    accounts: &impl AccountService,
    profiles: &impl Fn() -> Result<P, ProfileRefusal>,
    asking: &Asking,
    events: &mpsc::Sender<Result<SignInResponse, wire::Error>>,
    mut sign_in: SignIn,
) -> Result<wire::Profile, wire::Error> {
    loop {
        let here = profiles().map_err(|refusal| refusal.to_wire())?;
        match bind(accounts, &here, &sign_in, SignInVia::Browser).await {
            Ok(id) => return here.shown(id).map_err(|refusal| refusal.to_wire()),
            Err(ProfileRefusal::HoldsData) if !sign_in.adopt => {}
            Err(refusal) => return Err(refusal.to_wire()),
        }
        let id = here.new_id();
        let question = wire::SignInAdopt {
            sign_in_id: id.as_bytes().to_vec(),
            profile: sign_in.profile.and_then(|named| here.shown(named).ok()),
        };
        drop(here);
        let answered = asking.ask(id);
        let _ = events
            .send(Ok(event(sign_in_event::Of::Adopt(question))))
            .await;
        if !answered.await.unwrap_or(false) {
            return Err(wire_error(ErrorCode::Cancelled, "not signed in"));
        }
        sign_in.adopt = true;
    }
}

/// Binds a profile to the account a sign-in names: the profile the request
/// names, or the one already bound to that account, or the one profile that
/// holds nothing yet, or a new one. A profile that already holds agents or
/// paired hosts is adopted only when the request says so.
pub async fn bind(
    accounts: &impl AccountService,
    profiles: &impl Profiles,
    sign_in: &SignIn,
    via: SignInVia,
) -> Result<ProfileId, ProfileRefusal> {
    let outcome = async {
        // A sign-in refused because its profile holds data comes back with
        // `adopt` and the same session token, which proves who it is again
        // just as well, so nothing is kept between the two.
        let login = authenticate(accounts, sign_in).await?;
        place(profiles, sign_in, login).await
    }
    .await;
    profiles.ended(sign_in.profile, via, &outcome);
    outcome
}

async fn authenticate(
    accounts: &impl AccountService,
    sign_in: &SignIn,
) -> Result<Login, ProfileRefusal> {
    let service = CloudServiceId::canonicalize(&sign_in.cloud_url)
        .map_err(|error| ProfileRefusal::BadService(error.to_string()))?;
    if sign_in.session_token.trim().is_empty() {
        return Err(ProfileRefusal::NoSessionToken);
    }
    let info = accounts
        .who_is(service.as_str(), &sign_in.session_token)
        .await
        .map_err(|error| match error {
            AccountError::Refused(said) => ProfileRefusal::Rejected(said),
            AccountError::Unreachable(said) => ProfileRefusal::Unreachable(said),
        })?;
    Ok(Login {
        service,
        session_token: sign_in.session_token.clone(),
        info,
    })
}

async fn place(
    profiles: &impl Profiles,
    sign_in: &SignIn,
    login: Login,
) -> Result<ProfileId, ProfileRefusal> {
    let account = AccountKey {
        service: login.service.as_str().to_owned(),
        subject: login.info.sub.clone(),
    };
    let _change = profiles.changes().lock().await;
    let standings = profiles.standings().await?;
    let id = match signed_in_on(&standings, sign_in.profile, &account, sign_in.adopt)? {
        Some(id) => id,
        None => {
            profiles
                .create(login.info.name.as_deref().unwrap_or("account"))
                .await?
        }
    };
    profiles.bind(id, login).await?;
    Ok(id)
}

/// Signs `profile` in with a `ticket` a device signed in at `cloud_url` had
/// minted for it, redeemed under this device's own kind of `client`.
pub async fn redeem(
    accounts: &impl AccountService,
    profiles: &impl Profiles,
    profile: ProfileId,
    client: &str,
    ticket: &str,
    cloud_url: &str,
) -> Result<ProfileId, wire::Error> {
    // A profile's id is the host id its paired devices know it by, which is
    // who the ticket was minted for.
    let session_token = accounts
        .redeem_ticket(cloud_url, ticket, profile, client, &profiles.device_name())
        .await
        .map_err(|error| wire_error(ErrorCode::PermissionDenied, error.to_string()))?;
    let sign_in = SignIn {
        profile: Some(profile),
        cloud_url: cloud_url.to_owned(),
        session_token,
        // The ticket was for this profile, which is paired with the device
        // that had it minted: what it holds is adopted, not refused.
        adopt: true,
    };
    bind(accounts, profiles, &sign_in, SignInVia::PairedDevice)
        .await
        .map_err(|refusal| refusal.to_wire())
}

impl Profiles for Arc<Installation> {
    fn device_name(&self) -> String {
        wire::HostName::lossy(&self.host_name()).into_string()
    }

    fn account_service(&self) -> Option<String> {
        Installation::account_service(self)
    }

    fn new_id(&self) -> Uuid {
        Uuid::new_v4()
    }

    fn changes(&self) -> &tokio::sync::Mutex<()> {
        &self.profile_changes
    }

    fn shown(&self, id: ProfileId) -> Result<wire::Profile, ProfileRefusal> {
        crate::registry::one(self, id).map(crate::profile_info)
    }

    async fn standings(&self) -> Result<Vec<Standing>, ProfileRefusal> {
        let hosted: Vec<_> = self
            .hosted
            .lock()
            .unwrap()
            .values()
            .filter_map(|hosted| {
                let edge = hosted.runtime.edge()?;
                Some((hosted.entry.clone(), hosted.runtime.clone(), edge))
            })
            .collect();
        let mut standings = Vec::with_capacity(hosted.len());
        for (entry, runtime, edge) in hosted {
            let account = edge.account().record().map(|record| AccountKey {
                service: record.service.as_str().to_owned(),
                subject: record.subject,
            });
            standings.push(Standing {
                id: entry.id,
                created_ms: entry.created_ms,
                // Only asked of a profile nobody has signed in on.
                empty: account.is_none()
                    && edge.has_no_peers()
                    && runtime
                        .read_rows(|store| store.agents())
                        .await
                        .map_err(ProfileRefusal::failed)?
                        .is_empty(),
                account,
            });
        }
        Ok(standings)
    }

    async fn create(&self, label: &str) -> Result<ProfileId, ProfileRefusal> {
        Installation::create(self, label)
            .await
            .map_err(ProfileRefusal::failed)
    }

    async fn bind(&self, id: ProfileId, login: Login) -> Result<(), ProfileRefusal> {
        crate::registry::edge_of(self, id)?
            .bind_account(login)
            .await
            .map_err(ProfileRefusal::failed)
    }

    fn ended(
        &self,
        named: Option<ProfileId>,
        via: SignInVia,
        outcome: &Result<ProfileId, ProfileRefusal>,
    ) {
        // A failure that named no profile is the installation's: its oldest
        // profile records it.
        let analytics = outcome
            .as_ref()
            .ok()
            .copied()
            .or(named)
            .and_then(|profile| {
                let hosted = self.hosted.lock().unwrap();
                hosted
                    .get(&profile)
                    .map(|hosted| hosted.runtime.analytics().clone())
            })
            .or_else(|| self.first_analytics());
        if let Some(analytics) = analytics {
            analytics.record(match outcome {
                Ok(_) => analytics::Event::SignedIn { via },
                Err(refusal) => analytics::Event::SignInFailed {
                    reason: refusal.sign_in_failure(),
                },
            });
        }
        if outcome.is_ok() {
            self.publish();
        }
    }
}
