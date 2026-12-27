//! The daemon, hosted in the phone's own process.
//!
//! The phone runs no agents, but it is a host like any other to the
//! machines it pairs with. It is one installation with one profile per
//! account, exactly as a desktop is: each profile has its own identity and
//! trust, its own store of replica rows, direct links on the local network
//! and a relay link once an account is bound. The daemon's profile registry
//! creates, binds, signs out and deletes them; every call here names
//! the profile it is for. Chats read a profile's store through the same
//! services and stubs the terminal calls over a socket, called in memory
//! here through the node's router, which carries a call addressed to
//! another host to it; no client opens the store.
//!
//! Which replica agents keep a source open is switchable per profile: every
//! listed agent for the profile in front of somebody, and only the ones a
//! chat asks for otherwise.

mod log;
mod phone;

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_values::{Bearer, BillingInterval, Found, PaywallFrom};
pub use app_values::{ProfileView, StartConfig, UsageEvent};
use client::{Client, Clock, Installation, Surface};
use node::{
    CloudOptions, Daemon, DiscoveryFactory, EdgeOptions, LanOptions, ProfileRefusal,
    ProfileRuntime, Registry, StartError, StartOptions,
};
pub use node::{Cores, ProfileId, SourcePolicy};
pub use phone::Phone;
use wire::installation_service_server::InstallationServiceServer;

/// What a test or a driving build changes about the network edge.
#[derive(Clone)]
pub struct EdgeOverrides {
    /// Where the relay link dials instead of where the cloud names.
    pub cloud: CloudOptions,
    /// Local-network discovery; the phone's system browses and hands its
    /// results over, so there is none by default.
    pub discovery: Option<DiscoveryFactory>,
    /// Where direct links listen: every interface of both families by
    /// default.
    pub lan_bind: SocketAddr,
    /// Whether this is the app as published, which sends product
    /// analytics; tests and driving builds are not, and send none unless
    /// `AMUX_ANALYTICS_URL` names a server.
    pub published: bool,
    /// Where profiles record analytics instead of sending it: for tests.
    pub recording: Option<Arc<dyn analytics::Sink>>,
}

impl Default for EdgeOverrides {
    fn default() -> Self {
        EdgeOverrides {
            cloud: CloudOptions::default(),
            discovery: None,
            lan_bind: node::DUAL_STACK_ANY,
            published: false,
            recording: None,
        }
    }
}

/// A client opening again within this long is the same visit.
const CLIENT_OPENED_EVERY: Duration = Duration::from_secs(60 * 60);
/// The client kind the phone signs in as, the one its browser sign-in
/// names too.
pub const MOBILE_CLIENT_ID: &str = "mobile";
/// How long a flush as the app leaves the screen may take.
const BACKGROUND_FLUSH: Duration = Duration::from_secs(3);

/// What only the app sees, as the event it is sent as.
fn usage_event(event: UsageEvent) -> analytics::Event {
    match event {
        UsageEvent::PaywallViewed { from } => analytics::Event::PaywallViewed {
            from: match from {
                PaywallFrom::Agents => analytics::PaywallFrom::Agents,
                PaywallFrom::Hosts => analytics::PaywallFrom::Hosts,
                PaywallFrom::You => analytics::PaywallFrom::You,
            },
        },
        UsageEvent::PurchaseStarted { interval } => analytics::Event::PurchaseStarted {
            interval: match interval {
                BillingInterval::Monthly => analytics::Interval::Monthly,
                BillingInterval::Yearly => analytics::Interval::Yearly,
            },
        },
        UsageEvent::SignInOfferShown { role } => analytics::Event::SignInOffer {
            role: match role {
                app_values::OfferRole::Offerer => analytics::OfferRole::Offerer,
                app_values::OfferRole::Receiver => analytics::OfferRole::Receiver,
            },
            outcome: analytics::OfferOutcome::Shown,
        },
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EmbeddedError {
    #[error(transparent)]
    Start(#[from] StartError),
    #[error("the installation hosts no profile {0}")]
    NoProfile(ProfileId),
    #[error("{}", .0.message())]
    Refused(#[from] tonic::Status),
    #[error("{0}")]
    Profile(#[from] ProfileRefusal),
    #[error("profile {0} is not signed in")]
    SignedOut(ProfileId),
    #[error("{0}")]
    Relay(String),
    #[error("checkpointing profile {0}: {1}")]
    Checkpoint(ProfileId, String),
    #[error("binding profile {0}'s link socket afresh: {1}")]
    Rebind(ProfileId, io::Error),
}

/// The installation's settings, in its data directory.
const SETTINGS_FILE: &str = "config.toml";

/// One installation with every profile it hosts, in process.
pub struct EmbeddedRuntime {
    // Held for its shutdown and to find a profile's runtime.
    daemon: Mutex<Option<Daemon>>,
    registry: Registry,
    clock: Arc<dyn Clock>,
    /// The app's telemetry setting, read before every upload.
    telemetry: Arc<AtomicBool>,
    /// The app's automatic-reports setting, read before every dump is sent.
    auto_reports: Arc<AtomicBool>,
    analytics: Option<analytics::Flusher>,
    /// The app hosting the installation, which every call it makes names
    /// and the client it counts as opening.
    surface: Surface,
}

impl EmbeddedRuntime {
    /// Starts the installation under `config.data_dir`, creating its first
    /// profile on first start. Its profiles' cores have no threads: whoever
    /// rings for `cores` steps them.
    ///
    /// A relaunch starts each core from its store as every start does,
    /// never from the checkpoint a suspend left: the rest of a checkpoint is
    /// links, channels, calls, jobs, timers and pairings bound to the
    /// process that ended, and what outlives it is read back from the
    /// store, the drafts file, the trust store and the settings.
    ///
    /// `surface` is the app hosting it (the iPhone or Android app), which its
    /// calls name to the node and its analytics count as the client opened.
    pub async fn start_with(
        config: &StartConfig,
        overrides: EdgeOverrides,
        clock: Arc<dyn Clock>,
        cores: Cores,
        surface: Surface,
    ) -> Result<EmbeddedRuntime, EmbeddedError> {
        if let Some(path) = config.log_path_buf() {
            // A log that cannot be opened costs the dump its log, never the
            // phone its runtime.
            let _ = log::write_to(&path);
        }
        let edge = EdgeOptions {
            host_name: config.device_name.clone(),
            // The phone runs no agents.
            runs_agents: false,
            server: false,
            lan: config.lan.then(|| LanOptions {
                bind: overrides.lan_bind,
                socket: None,
            }),
            discovery: overrides.discovery,
            discovery_scope: config.discovery_scope.clone(),
            dial: config.lan,
            link_socket: false,
            substrate: None,
            cloud: overrides.cloud,
            interfaces: None,
            liveness: Default::default(),
            // A ticket a paired computer hands the phone signs it in as the
            // phone's own client, as its browser sign-in does.
            sign_in_client: MOBILE_CLIENT_ID.to_owned(),
            account_service: node::account_service(),
        };
        let telemetry = Arc::new(AtomicBool::new(config.telemetry));
        let auto_reports = Arc::new(AtomicBool::new(config.auto_reports));
        let analytics = match overrides.recording {
            Some(sink) => node::Telemetry::Record(sink),
            None => match analytics::Endpoint::resolve(overrides.published) {
                Some(endpoint) => node::Telemetry::Upload {
                    endpoint,
                    channel: analytics::Channel::Stable,
                    gate: {
                        let telemetry = telemetry.clone();
                        Arc::new(move || telemetry.load(Ordering::SeqCst))
                    },
                },
                None => node::Telemetry::Off,
            },
        };
        // The person's settings outlive the app's process, as a computer's
        // config file does; one never written yet is the defaults.
        let settings_file = config.data_dir_path().join(SETTINGS_FILE);
        let options = StartOptions {
            settings: node::SettingsOptions {
                initial: settings::InstallationConfig::from_file(&settings_file)
                    .unwrap_or_default(),
                file: Some(settings_file),
                ..Default::default()
            },
            locks: config.data_dir_path(),
            data_dir: config.data_dir_path(),
            // The phone has no boot id to read; each start is its own boot.
            boot_id: Some(uuid::Uuid::new_v4().to_string()),
            launch: node::Launch {
                cores: Some(cores),
                ..node::Launch::default()
            },
            clock: clock.clone(),
            push: Arc::new(node::NoopSender),
            daemon_log: config.log_path_buf(),
            supervisor_log: None,
            front_door: None,
            edge,
            analytics,
            reporting: node::Reporting::new(
                {
                    let auto_reports = auto_reports.clone();
                    Arc::new(move || auto_reports.load(Ordering::SeqCst))
                },
                overrides
                    .published
                    .then(|| settings::DEFAULT_CLOUD_URL.to_owned()),
            ),
        };
        let daemon = node::start(options, None).await?;
        Ok(EmbeddedRuntime {
            registry: daemon.registry(),
            analytics: daemon.analytics_flusher(),
            daemon: Mutex::new(Some(daemon)),
            clock,
            telemetry,
            auto_reports,
            surface,
        })
    }

    fn hosted(&self) -> Vec<Arc<ProfileRuntime>> {
        self.daemon
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .as_ref()
            .map(Daemon::profiles)
            .unwrap_or_default()
    }

    // --- analytics -----------------------------------------------------------

    /// The app's telemetry setting changed: off stops what is waiting from
    /// going, on lets it go again.
    pub fn set_telemetry(&self, on: bool) {
        self.telemetry.store(on, Ordering::SeqCst);
    }

    /// The app's automatic-reports setting changed; the next dump a check
    /// asks for reads it.
    pub fn set_auto_reports(&self, on: bool) {
        self.auto_reports.store(on, Ordering::SeqCst);
    }

    /// The app came to the front: counted for every profile, at most once
    /// an hour.
    pub fn client_opened(&self) {
        for runtime in self.hosted() {
            runtime.analytics().record_at_most_every(
                CLIENT_OPENED_EVERY,
                analytics::Event::ClientOpened {
                    client: analytics_client(self.surface),
                },
            );
        }
    }

    /// Records what only the app sees, on the profile it concerns, or on
    /// every profile when it names none it hosts.
    pub fn record(&self, profile: Option<ProfileId>, event: UsageEvent) {
        let event = usage_event(event);
        let hosted = self.hosted();
        let named: Vec<_> = hosted
            .iter()
            .filter(|runtime| Some(runtime.profile()) == profile)
            .collect();
        let targets = if named.is_empty() {
            hosted.iter().collect()
        } else {
            named
        };
        for runtime in targets {
            runtime.analytics().record(event.clone());
        }
    }

    /// Sends what is waiting, as the app leaves the screen and may be
    /// suspended.
    pub async fn flush_analytics(&self) {
        if let Some(flusher) = &self.analytics {
            flusher.flush(BACKGROUND_FLUSH).await;
        }
    }

    /// Whether a sandbox started here has yet to be handed its work. Until
    /// then nothing of it goes on while the app is suspended.
    pub fn starts_a_sandbox(&self) -> bool {
        self.hosted()
            .iter()
            .any(|runtime| runtime.starts_a_sandbox())
    }

    /// The app is about to be suspended: every profile closes its links
    /// and dials nothing until [`EmbeddedRuntime::resume`].
    pub async fn suspend(&self) {
        for runtime in self.hosted() {
            if let Some(edge) = runtime.edge() {
                edge.suspend().await;
            }
        }
    }

    /// The app runs again, on screen or woken in the background: every
    /// profile suspended dials its hosts and the relay at once.
    pub async fn resume(&self) {
        for runtime in self.hosted() {
            if let Some(edge) = runtime.edge() {
                edge.resume().await;
            }
        }
    }

    /// Checkpoints every profile's core, each at a passive WAL checkpoint
    /// of its store, and waits until every one is on the drive: as the app
    /// is about to be suspended.
    pub async fn checkpoint(&self) -> Result<(), EmbeddedError> {
        for runtime in self.hosted() {
            runtime
                .checkpoint()
                .await
                .map_err(|error| EmbeddedError::Checkpoint(runtime.profile(), error))?;
        }
        Ok(())
    }

    fn runtime(&self, profile: ProfileId) -> Result<Arc<ProfileRuntime>, EmbeddedError> {
        self.daemon
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .as_ref()
            .and_then(|daemon| daemon.profile(profile))
            .ok_or(EmbeddedError::NoProfile(profile))
    }

    fn edge(&self, profile: ProfileId) -> Result<Arc<node::Edge>, EmbeddedError> {
        self.runtime(profile)?
            .edge()
            .ok_or(EmbeddedError::NoProfile(profile))
    }

    // --- the registry ------------------------------------------------------

    /// The installation's front door, its service called in memory: the
    /// same stubs a desktop client calls over the daemon's socket, so the
    /// app manages profiles through one seam whichever runtime it has.
    /// Opening a profile gives a client of its node in memory, as
    /// [`EmbeddedRuntime::node`] does.
    pub fn installation(&self) -> Result<Installation, EmbeddedError> {
        let door = self
            .daemon
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .as_ref()
            .map(|daemon| daemon.front_door())
            .ok_or(ProfileRefusal::Stopping)?;
        let registry = self.registry.clone();
        let surface = self.surface;
        let open = move |id: &[u8]| {
            let refused =
                |code, message: String| client::RpcError::Refused(wire::Error::new(code, message));
            let profile = ProfileId::from_slice(id).map_err(|_| {
                refused(
                    wire::ErrorCode::InvalidArgument,
                    "a profile id is 16 bytes".into(),
                )
            })?;
            in_memory(&registry, profile, surface)
                .map_err(|error| refused(wire::ErrorCode::NotFound, error.to_string()))
        };
        Ok(Installation::in_memory(
            InstallationServiceServer::new(door),
            self.surface,
            open,
        ))
    }

    /// Every profile whose trust store holds `host_id`, oldest first.
    pub fn trusting(&self, host_id: &[u8]) -> Result<Vec<ProfileId>, EmbeddedError> {
        let Ok(host) = node::HostId::from_slice(host_id) else {
            return Ok(Vec::new());
        };
        Ok(self
            .registry
            .list()?
            .into_iter()
            .map(|state| state.id)
            .filter(|profile| self.edge(*profile).is_ok_and(|edge| edge.is_trusted(host)))
            .collect())
    }

    // --- one profile ---------------------------------------------------------

    /// A client of a profile's node called in memory, as the phone's fleet
    /// and chats call it: the same stubs a socket's client uses, over the
    /// node's router, so a call addressed to another host is carried there,
    /// and the profile's administration beside them.
    pub fn node(&self, profile: ProfileId) -> Result<Client, EmbeddedError> {
        Ok(in_memory(&self.registry, profile, self.surface)?)
    }

    /// Runs `work` where the profile's core steps, between two of its
    /// steps: how a check finds out which queue that is.
    pub async fn between_steps<T: Send + 'static>(
        &self,
        profile: ProfileId,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, EmbeddedError> {
        self.runtime(profile)?
            .read_store(move |_| work())
            .await
            .map_err(|_| EmbeddedError::NoProfile(profile))
    }

    pub fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
    }

    /// A profile's host id, as its peers pin it.
    pub fn host_id(&self, profile: ProfileId) -> Result<Vec<u8>, EmbeddedError> {
        Ok(self.runtime(profile)?.host().as_bytes().to_vec())
    }

    /// `Listed`: every listed agent keeps a source, for the profile in
    /// front of somebody. `OnDemand`: only the agents a chat asks for.
    /// Every listed agent of the profile on screen keeps a source open;
    /// every other profile's, and every profile's when none is shown,
    /// opens sources only for the chats that open.
    pub fn list_sources(&self, shown: Option<ProfileId>) {
        for runtime in self.hosted() {
            runtime.set_source_policy(if Some(runtime.profile()) == shown {
                SourcePolicy::Listed
            } else {
                SourcePolicy::OnDemand
            });
        }
    }

    /// Sets the source policy for every hosted profile: `Listed` while the
    /// app is in front, `OnDemand` when woken in the background for a push.
    pub fn set_source_policy(&self, policy: SourcePolicy) {
        for runtime in self.hosted() {
            runtime.set_source_policy(policy);
        }
    }

    pub fn source_policy(&self, profile: ProfileId) -> Result<SourcePolicy, EmbeddedError> {
        Ok(self.runtime(profile)?.source_policy())
    }

    /// Hands over the whole set the phone's own browser found on the local
    /// network to every profile; only the system may browse there.
    pub fn discovered(&self, found: Vec<Found>) {
        let found: Vec<_> = found
            .into_iter()
            .filter_map(|found| {
                Some(node::discovery::Advertisement {
                    host_id: node::HostId::from_slice(&found.host_id).ok()?,
                    name: found.name,
                    addrs: found
                        .addrs
                        .iter()
                        .filter_map(|addr| addr.parse().ok())
                        .collect(),
                    scope: found.scope,
                    platform: node::discovery::platform_of(&found.os),
                })
            })
            .collect();
        for runtime in self.hosted() {
            if let Some(edge) = runtime.edge() {
                edge.hand_over_discovered(found.clone());
            }
        }
    }

    /// The phone's network changed under it: every profile's link socket
    /// is bound afresh, so its links move to the new network with their
    /// QUIC connections, and every path machine probes its paths again.
    /// Every profile is told even when one fails to rebind; the first
    /// failure is the answer.
    pub async fn network_changed(&self) -> Result<(), EmbeddedError> {
        let mut failed = None;
        for runtime in self.hosted() {
            let Some(edge) = runtime.edge() else {
                continue;
            };
            if let Err(error) = edge.network_changed() {
                failed.get_or_insert(EmbeddedError::Rebind(runtime.profile(), error));
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// A bearer for the account service: the profile's stored opaque session
    /// token, returned directly without a network call.
    pub async fn access_token(&self, profile: ProfileId) -> Result<Bearer, EmbeddedError> {
        let bearer = self
            .edge(profile)?
            .session_token()
            .ok_or(EmbeddedError::SignedOut(profile))?;
        Ok(Bearer { bearer })
    }

    /// The account service a profile is signed in to and its session
    /// there, for a caller that calls it as the account: none while the
    /// profile is signed in nowhere.
    pub fn account_session(&self, profile: ProfileId) -> Option<(String, String)> {
        self.edge(profile).ok()?.account_session()
    }

    /// Says whether a profile wants notifications, and the public key they
    /// are sealed to. Nothing keeps it, so the app says it at every start.
    pub fn want_notifications(
        &self,
        profile: ProfileId,
        public_key: Option<Vec<u8>>,
    ) -> Result<(), EmbeddedError> {
        self.runtime(profile)?.want_notifications(public_key);
        Ok(())
    }

    /// Asks the account service again what the account buys, over the
    /// relay link, so a purchase lifts the relay's tier now rather than at
    /// the link's next scheduled refresh.
    /// The answer holds only the profile's link, so a refresh still going
    /// never keeps the installation from shutting down.
    pub fn refresh_entitlement(
        &self,
        profile: ProfileId,
    ) -> impl Future<Output = Result<(), EmbeddedError>> + Send + 'static {
        let edge = self.edge(profile);
        async move {
            edge?
                .refresh_entitlement()
                .await
                .map(|_| ())
                .map_err(EmbeddedError::Relay)
        }
    }

    /// Stops serving and flushes the store; the installation is marked
    /// clean.
    pub async fn shutdown(self) -> io::Result<()> {
        self.stop().await
    }

    /// Stops serving and flushes the store, callable through a shared hold
    /// and idempotent if already stopped.
    pub async fn stop(&self) -> io::Result<()> {
        let daemon = self
            .daemon
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take();
        match daemon {
            Some(daemon) => daemon.shutdown().await,
            None => Ok(()),
        }
    }
}

/// A client of a profile's node over its routes in memory, as the app
/// hosting it.
fn in_memory(
    registry: &Registry,
    profile: ProfileId,
    surface: Surface,
) -> Result<Client, ProfileRefusal> {
    Ok(Client::in_memory(registry.routes(profile)?, surface))
}

/// The client analytics counts as opened when the app hosting the
/// installation comes to the front.
fn analytics_client(surface: Surface) -> analytics::Client {
    match surface {
        Surface::Terminal => analytics::Client::Terminal,
        Surface::Mac => analytics::Client::Mac,
        Surface::Windows => analytics::Client::Windows,
        Surface::Ios => analytics::Client::Ios,
        Surface::Android => analytics::Client::Android,
        Surface::Browser => analytics::Client::Browser,
    }
}
