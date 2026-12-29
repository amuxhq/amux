//! The installation's profiles as a person manages them: listed and
//! watched, created, renamed and deleted, signed in and out. The
//! front door serves these on its socket; an embedder that serves no
//! sockets calls them here.

use std::path::PathBuf;
use std::sync::{Arc, Weak};

use tokio::sync::watch;
use wire::ErrorCode;

use crate::ProfileId;
use crate::account_service::OverHttps;
use crate::api::Entrance;
use crate::daemon::{Hosted, Installation};
use crate::edge::{Cloud, Edge};
use crate::profiles::{self, PROFILE_SOCKET};
use crate::runtime::ProfileRuntime;
use crate::sign_in::{self, SignInVia};

/// How long a profile's removal waits for its store to close before it
/// removes the profile's files.
const PROFILE_CLOSES_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// A hosted profile as the registry lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileState {
    pub id: ProfileId,
    pub label: String,
    /// Where the profile's client socket is when the daemon serves sockets.
    pub socket: PathBuf,
    /// The account it is bound to, kept after a sign-out; none for a
    /// profile nobody has signed in on.
    pub account: Option<AccountState>,
    /// Its standing with that account; unbound for a profile not in
    /// service.
    pub cloud: Cloud,
}

/// The account a profile is bound to, as its service described it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountState {
    /// The account's subject at its service.
    pub subject: String,
    pub name: Option<String>,
    pub email: Option<String>,
    pub picture: Option<String>,
    /// The free trial of Pro it can start.
    pub trial_days: Option<u32>,
}

/// A sign-in to bind a profile with: the opaque session token (`amux_...`)
/// obtained from the account service.
pub struct SignIn {
    /// The profile to bind; none lets the registry pick one.
    pub profile: Option<ProfileId>,
    pub cloud_url: String,
    pub session_token: String,
    /// Whether a profile that already holds agents or paired hosts is
    /// adopted.
    pub adopt: bool,
}

/// Why the registry refused.
#[derive(Debug, thiserror::Error)]
pub enum ProfileRefusal {
    #[error("amux is shutting down")]
    Stopping,
    #[error("no profile {0}")]
    NoProfile(ProfileId),
    #[error("the profile is not in service")]
    NotInService,
    #[error("a profile needs a name")]
    NoName,
    #[error("another profile is named {0}")]
    NameTaken(String),
    #[error("an installation keeps at least one profile")]
    LastProfile,
    #[error("the profile has running agents; stop them first")]
    AgentsRunning,
    #[error("{0}")]
    BadService(String),
    #[error("the login carries no session token")]
    NoSessionToken,
    /// The account service turned the login's session token down.
    #[error("{0}")]
    Rejected(String),
    /// The account service could not be asked who the login is.
    #[error("{0}")]
    Unreachable(String),
    #[error("that account is already signed in on another profile")]
    AccountElsewhere,
    #[error("the profile belongs to another account")]
    OtherAccount,
    #[error("the profile already holds agents or paired hosts; confirm adopting it")]
    HoldsData,
    /// An onboarding answer the daemon cannot take.
    #[error("{0}")]
    BadAnswer(String),
    #[error("{0}")]
    Failed(String),
}

impl ProfileRefusal {
    pub fn to_wire(&self) -> wire::Error {
        let code = match self {
            Self::Stopping | Self::NotInService | Self::Unreachable(_) => ErrorCode::Unavailable,
            Self::NoProfile(_) => ErrorCode::NotFound,
            Self::NoName | Self::BadService(_) | Self::NoSessionToken | Self::BadAnswer(_) => {
                ErrorCode::InvalidArgument
            }
            Self::NameTaken(_) | Self::AccountElsewhere => ErrorCode::AlreadyExists,
            Self::LastProfile | Self::AgentsRunning | Self::OtherAccount | Self::HoldsData => {
                ErrorCode::FailedPrecondition
            }
            Self::Rejected(_) => ErrorCode::Unauthenticated,
            Self::Failed(_) => ErrorCode::Internal,
        };
        crate::grpc::wire_error(code, self.to_string())
    }

    pub(crate) fn failed(error: impl std::fmt::Display) -> Self {
        Self::Failed(error.to_string())
    }

    /// Why a sign-in failed, as analytics reads the refusal.
    pub(crate) fn sign_in_failure(&self) -> analytics::SignInFailure {
        use analytics::SignInFailure;
        match self {
            Self::Rejected(_) => SignInFailure::Rejected,
            Self::Unreachable(_) => SignInFailure::Unreachable,
            Self::AccountElsewhere => SignInFailure::AccountElsewhere,
            Self::OtherAccount | Self::HoldsData => SignInFailure::ProfileConflict,
            _ => SignInFailure::Other,
        }
    }
}

/// A hosted profile as the registry lists it.
pub(crate) fn state(hosted: &Hosted) -> ProfileState {
    let edge = hosted.runtime.edge();
    ProfileState {
        id: hosted.entry.id,
        label: hosted.entry.label.clone(),
        socket: hosted.runtime.dir().join(PROFILE_SOCKET),
        account: edge
            .as_ref()
            .and_then(|edge| edge.account().record())
            .map(|record| AccountState {
                subject: record.subject,
                name: record.name,
                email: record.email,
                picture: record.picture,
                trial_days: record.trial_days,
            }),
        cloud: edge.map_or(Cloud::Unbound, |edge| edge.cloud()),
    }
}

/// The hosted profile `id` as the registry lists it.
pub(crate) fn one(
    installation: &Installation,
    id: ProfileId,
) -> Result<ProfileState, ProfileRefusal> {
    installation
        .hosted
        .lock()
        .unwrap()
        .get(&id)
        .map(state)
        .ok_or(ProfileRefusal::NoProfile(id))
}

/// The network edge of the hosted profile `id`.
pub(crate) fn edge_of(
    installation: &Installation,
    id: ProfileId,
) -> Result<Arc<Edge>, ProfileRefusal> {
    installation
        .hosted
        .lock()
        .unwrap()
        .get(&id)
        .ok_or(ProfileRefusal::NoProfile(id))?
        .runtime
        .edge()
        .ok_or(ProfileRefusal::NotInService)
}

/// The installation's profiles, for the front door and for an embedder
/// that calls them in process.
#[derive(Clone)]
pub struct Registry {
    installation: Weak<Installation>,
}

impl Registry {
    pub(crate) fn new(installation: Weak<Installation>) -> Registry {
        Registry { installation }
    }

    pub(crate) fn installation(&self) -> Result<Arc<Installation>, ProfileRefusal> {
        self.installation.upgrade().ok_or(ProfileRefusal::Stopping)
    }

    /// Every hosted profile, oldest first. There is always one, so one that
    /// hosts none has let go of them to stop, and an empty list would tell a
    /// client that its profile was deleted.
    pub fn list(&self) -> Result<Vec<ProfileState>, ProfileRefusal> {
        let listed = Self::listed(&*self.installation()?);
        if listed.is_empty() {
            return Err(ProfileRefusal::Stopping);
        }
        Ok(listed)
    }

    fn listed(installation: &Installation) -> Vec<ProfileState> {
        let hosted = installation.hosted.lock().unwrap();
        let mut hosted: Vec<&Hosted> = hosted.values().collect();
        hosted.sort_by_key(|hosted| (hosted.entry.created_ms, hosted.entry.id));
        hosted.into_iter().map(state).collect()
    }

    /// A hosted profile's runtime.
    pub(crate) fn runtime(&self, id: ProfileId) -> Result<Arc<ProfileRuntime>, ProfileRefusal> {
        Ok(self
            .installation()?
            .hosted
            .lock()
            .unwrap()
            .get(&id)
            .ok_or(ProfileRefusal::NoProfile(id))?
            .runtime
            .clone())
    }

    /// The services a hosted profile serves the phone in memory: what an
    /// embedder that serves no sockets calls its node through, with the
    /// same stubs a socket's client uses. A call addressed to another
    /// host's id is carried to it, as on a socket. The profile's
    /// administration is among them, as on the profile's socket: the phone
    /// is a person at this node.
    pub fn routes(&self, id: ProfileId) -> Result<Entrance, ProfileRefusal> {
        let runtime = Arc::downgrade(&self.runtime(id)?);
        let mut routes = crate::api::routes(&runtime, crate::api::Entry::Phone);
        routes.add_service(crate::ProfileAdmin::new(self.clone(), id).server());
        Ok(crate::api::entrance(
            &runtime,
            crate::api::Entry::Phone,
            routes.routes(),
        ))
    }

    /// A hosted profile's network edge.
    pub fn edge(&self, id: ProfileId) -> Result<Arc<Edge>, ProfileRefusal> {
        edge_of(&*self.installation()?, id)
    }

    /// Rings whenever the profile list moves from now on; the list is
    /// read afresh with [`Registry::list`].
    pub fn subscribe(&self) -> Result<watch::Receiver<()>, ProfileRefusal> {
        Ok(self.installation()?.moved.subscribe())
    }

    /// A new profile nobody has signed in on, named `label` or "profile".
    pub async fn create(&self, label: Option<&str>) -> Result<ProfileState, ProfileRefusal> {
        let installation = self.installation()?;
        let _change = installation.profile_changes.lock().await;
        let id = installation
            .create(profiles::label(label))
            .await
            .map_err(ProfileRefusal::failed)?;
        one(&installation, id)
    }

    /// Names a profile afresh; no two profiles share a name.
    pub async fn rename(&self, id: ProfileId, label: &str) -> Result<ProfileState, ProfileRefusal> {
        let installation = self.installation()?;
        let _change = installation.profile_changes.lock().await;
        let listed = profiles::list(&installation.data_dir).map_err(ProfileRefusal::failed)?;
        let entry = profiles::renamed(&listed, id, label)?;
        profiles::write_entry(&installation.data_dir, &entry).map_err(ProfileRefusal::failed)?;
        let renamed = {
            let mut hosted = installation.hosted.lock().unwrap();
            let hosted = hosted.get_mut(&id).ok_or(ProfileRefusal::NoProfile(id))?;
            hosted.entry = entry;
            state(hosted)
        };
        installation.publish();
        Ok(renamed)
    }

    /// Deletes a profile: its key, the machines it trusts and its store.
    /// The installation keeps at least one, and a profile with running
    /// agents stays.
    pub async fn delete(&self, id: ProfileId) -> Result<(), ProfileRefusal> {
        let installation = self.installation()?;
        let _change = installation.profile_changes.lock().await;
        let listed = profiles::list(&installation.data_dir).map_err(ProfileRefusal::failed)?;
        let runtime = installation
            .hosted
            .lock()
            .unwrap()
            .get(&id)
            .map(|hosted| hosted.runtime.clone());
        let agents_run = runtime
            .as_ref()
            .is_some_and(|runtime| !runtime.live().is_empty());
        profiles::may_delete(&listed, id, agents_run)?;
        // A terminal outlives the daemon, so one left running would outlive
        // the profile with nothing to find it by.
        if let Some(runtime) = &runtime {
            let terminals = runtime.terminals();
            let _ = tokio::task::spawn_blocking(move || terminals.end_all_blocking()).await;
        }
        let hosted = installation.hosted.lock().unwrap().remove(&id);
        let closed = runtime.as_ref().map(|runtime| runtime.driver().closed());
        if let Some(hosted) = hosted {
            hosted
                .runtime
                .stop_edge(wire::LinkCloseReason::UserShutdown)
                .await;
            // As at shutdown: a dump in flight would hold the runtime and
            // its store open past the directory's removal.
            hosted.runtime.finish_dumps().await;
            hosted.runtime.stop_background().await;
            hosted.runtime.stop_watching().await;
        }
        drop(runtime);
        // Some systems refuse to remove a file still open: the directory
        // goes once the store and the ring are closed, which may be on the
        // core thread after a step under way. A handle held elsewhere past
        // the wait leaves the removal to fail on such a system.
        if let Some(closed) = closed {
            let _ = tokio::time::timeout(PROFILE_CLOSES_WITHIN, closed).await;
        }
        // The profile file goes first, so a removal cut short leaves a
        // directory the next start tidies away rather than a profile.
        profiles::discard(&installation.data_dir, id).map_err(ProfileRefusal::failed)?;
        installation.publish();
        Ok(())
    }

    /// Binds a profile to the account a sign-in names; the relay link comes
    /// up from there. Named, that profile is bound; unnamed, the registry
    /// picks the profile already bound to that account, else one that
    /// holds nothing, else a new one.
    pub async fn bind(&self, sign_in: SignIn) -> Result<ProfileState, ProfileRefusal> {
        let installation = self.installation()?;
        let id = sign_in::bind(&OverHttps, &installation, &sign_in, SignInVia::Browser).await?;
        one(&installation, id)
    }

    /// Signs a profile out: its relay link goes down and its session is
    /// revoked and forgotten, but it stays tied to its account.
    pub async fn sign_out(&self, id: ProfileId) -> Result<ProfileState, ProfileRefusal> {
        let installation = self.installation()?;
        let edge = edge_of(&installation, id)?;
        edge.sign_out().await.map_err(ProfileRefusal::failed)?;
        edge.analytics().record(analytics::Event::SignedOut);
        installation.publish();
        one(&installation, id)
    }
}

#[cfg(test)]
mod tests {
    use futures_util::StreamExt as _;
    use tonic::Request;
    use wire::installation_service_server::InstallationService as _;

    /// The links still close, and say so, after a stopping daemon has let go
    /// of its profiles. A client told then that there are none would leave
    /// the chat it has open. Its stream ends with no refusal, which would
    /// keep it from asking the daemon that starts next.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_daemon_that_stops_never_says_it_has_no_profiles() {
        let root = tempfile::tempdir().unwrap();
        let daemon = crate::start(
            crate::StartOptions {
                settings: Default::default(),
                data_dir: root.path().join("data"),
                boot_id: Some("boot-1".to_owned()),
                launch: crate::Launch {
                    install_path: "/nonexistent/amux".into(),
                    step_budget: daemon_core::StepBudget::UNLIMITED,
                    ..crate::Launch::default()
                },
                clock: std::sync::Arc::new(agent_dir::SystemClock),
                push: std::sync::Arc::new(crate::NoopSender),
                daemon_log: None,
                supervisor_log: None,
                front_door: None,
                edge: crate::EdgeOptions::default(),
                analytics: crate::Telemetry::Off,
                reporting: crate::Reporting::off(),
            },
            None,
        )
        .await
        .unwrap();
        let door = daemon.front_door();
        // Held past the stop, as whatever is still at work then holds it.
        let installation = daemon.registry().installation().unwrap();
        let subscribe = || door.subscribe_profiles(Request::new(Default::default()));
        let mut open = subscribe().await.unwrap().into_inner();
        let first = open.next().await.unwrap().unwrap();
        assert_eq!(first.profiles.len(), 1);

        daemon.shutdown().await.unwrap();
        installation.publish();
        while let Some(said) = open.next().await {
            let listed = said.expect("the stream ends without a refusal");
            assert_eq!(listed.profiles.len(), 1);
        }
        let mut late = subscribe().await.unwrap().into_inner();
        assert!(late.next().await.is_none());
    }
}
