//! The amux daemon.
//!
//! One daemon process is an installation: it holds the installation lock,
//! the profile registry and the generation file, and hosts one
//! [`ProfileRuntime`] per profile. A profile runtime owns its store and its
//! agents: every agent runs as its own process (`amux agent <dir>`) in a
//! directory under the profile, writes what happened to its journal there,
//! and the runtime ingests that journal into the store.
//!
//! [`start`] is the one startup path; [`Daemon::shutdown`] the clean
//! shutdown that marks the installation clean.

pub mod account_service;
mod activation;
mod add_over_ssh;
pub mod agents;
mod api;
mod awake;
pub mod blobs;
mod carry;
pub mod changes;
mod connection;
pub mod crashes;
pub mod create;
mod daemon;
mod delegation;
pub mod drafts;
mod driver;
mod dump;
mod edge;
pub mod files;
mod front_door;
pub use front_door::{FrontDoor, info as profile_info};
mod generation;
mod grpc;
pub mod handle;
pub mod host_settings;
pub use host_settings::SettingsOptions;
mod hosts;
mod install;
mod names;
#[cfg(windows)] // out of scope on Windows: holding sandboxes
mod no_server;
mod offers;
pub mod onboarding;
mod outbox;
mod outside;
pub mod own_agents;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
pub mod own_server;
pub mod pairing;
mod peer_calls;
mod plain_paths;
mod prices;
mod profile_admin;
pub mod profiles;
pub mod reach;
mod registry;
pub mod relay;
#[cfg(any(test, feature = "testing"))]
mod relay_host;
pub mod release;
mod replicas;
pub mod reports;
pub mod repositories;
mod retention;
pub mod reviews;
mod runtime;
pub mod sandboxed;
mod sandboxes;
mod seal;
mod serve;
mod services;
pub mod shared;
pub mod sign_in;
mod spec;
mod ssh_machines;
mod start_points;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub mod supervisor;
mod telemetry;
pub mod terminals;
pub mod usage;
mod window;
pub mod workspaces;

pub use activation::{ActivationError, ActivationPipe, InheritedPipe, PIPE_ENV, PREPARED};
pub use api::{At, Caller, CallingAgent, Owner, Surface};
pub use blobs::BlobError;
pub use crashes::{CRASH_DIR, CRASH_JSON, Crash, Frame, PANICS, Panicked, Program, Reason};
pub use daemon::{
    Daemon, RESTART_DEBOUNCE, RESTART_SETTLE_WITHIN, RestartWanted, STOP_TARGET, StartError,
    StartOptions, start,
};
pub use daemon_core::names::word_pairs;
pub use daemon_core::pairing::OverSsh;
pub use driver::{
    AGENT_DUMP, AGENT_VIOLATION_DUMP, CORE_DUMP, CORE_VIOLATION_DUMP, Cores, InventorySubscription,
    Subscription,
};
pub use dump::{
    AGENT_RECORD, CLIENT_CHECKPOINT, CLIENT_EVENTS, CLIENT_SESSIONS, CORE_JOURNALS, DAEMON_LOG,
    DumpError, MANIFEST, PERSON, REPORT_LIMIT, SUPERVISOR_LOG, pack,
};
pub use edge::account::{Account, AccountRecord, Binding, Login};
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use edge::mdns_discovery;
pub use edge::sign_in_offers::{Accepted, Answered, SignInOffers, TICKET_WAIT, no_ticket};
pub use edge::{
    Cloud, CloudLinkServer, CloudOptions, DUAL_STACK_ANY, DiscoveryFactory, Edge, EdgeOptions,
    JwtCloudLinkAuthenticator, LAN_PORT_FILE, LINK_SOCKET, LanOptions, LoopbackLink, Relay,
    RelayCarrier, RelayIdentity, RelayQuic, RelayServing, SubstrateFor, UDP_BLOCKED_MEMORY,
    account_service, test_interfaces,
};
pub use generation::{Generation, boot_id};
pub use grpc::{SURFACE_HEADER, status};
pub use install::{
    AGENTS, CORE_RING, GENERATION, INSTALLATION_LOCK, LockError, PROFILES, REPLICAS, REPORTS,
    STORE, write_durably,
};
pub use link_layer::auth::session::CLI_CLIENT_ID;
pub use link_layer::identity::LinkLiveness;
pub use link_layer::link::{PeerClient, TRUST_REVOKED, forwarder, framed, link_log, paths, socket};
pub use link_layer::pairing::qr::{QrPairingError, QrPairingPayload, parse_pair_link, qr_link};
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows far end
pub use link_layer::pairing::ssh::relay_stdio_to_unix_socket;
pub use link_layer::pairing::ssh::{read_message, ssh_stdio, write_message};
pub use link_layer::platform::firewall;
pub use link_layer::trust::{Role, Starter};
pub use offers::{CatalogueError, HostCatalogue, Offers, PROVIDERS};
pub use outbox::{
    DrainReport, HttpSender, NoopSender, Push, PushCloud, PushFuture, PushRecipient, PushSender,
};
pub use profile_admin::ProfileAdmin;
pub use profiles::{PROFILE_SOCKET, ProfileId, create_profile, create_profile_as, profile_dir};
pub use registry::{AccountState, ProfileRefusal, ProfileState, Registry, SignIn};
pub use relay::RelayError;
pub use replicas::SourcePolicy;
pub use reports::{DUMP_ARCHIVE, NotSent, REPORT_SCHEMA, Reporting, archive};
pub use retention::Retention;
pub use runtime::{
    AGENT_LOG, AgentId, DUMPS_FINISH_WITHIN, INGEST_BATCH, KEPT_SEGMENTS, Launch, Profile,
    ProfileRuntime, RegistryError, Stopped, locked, to_wire,
};
pub use serve::{MAX_PAGE, ServeError};
pub use spec::{Picked, path as spec_path};
pub use telemetry::Telemetry;
pub use workspaces::{WORKTREES, Workspaces};

/// Internals the testnet harness assembles topologies from. Hidden and
/// unstable: reachable only for test infrastructure, never for products.
#[cfg(any(test, feature = "testing"))]
#[doc(hidden)]
pub mod harness {
    pub use agent_dir::SystemClock;
    pub use link_layer::auth::claims::Tier;
    pub use link_layer::discovery::{Advertisement, Discovery, DiscoveryEvent, ScriptedDiscovery};
    pub use link_layer::identity::{
        DeviceIdentity, device_key_path, load_or_create_device_identity_in,
    };
    pub use link_layer::link::quic::DEVICE_SERVER_NAME;
    pub use link_layer::link::run::{AuthenticatedLinkUser, LinkTokenAuthenticator};
    pub use link_layer::link::{ByteStream, LinkEndpoint};
    pub use link_layer::routing::LiveRoute;
    pub use link_layer::transport::{
        pairing_quic_client_config, relay_quic_client_config_with_roots,
        relay_quic_server_config_from_der,
    };

    pub use crate::api::testing::{Calling, InMemory, Served, served_as};
    pub use crate::relay_host::RelayHost;
    pub use crate::reviews::files::files_highlighted;

    /// Writes the account file of a profile that signed in at `service` as
    /// `subject` and has signed out since, as this build writes one: a
    /// profile tied to an account, with no service to sign in at.
    pub fn write_signed_out_account(
        profile_dir: &std::path::Path,
        service: &str,
        subject: &str,
        email: &str,
    ) -> std::io::Result<()> {
        crate::edge::account::write_signed_out(profile_dir, service, subject, email)
    }

    /// A discovery factory whose instances share one scripted bus.
    pub fn scripted_discovery(bus: &ScriptedDiscovery) -> crate::edge::DiscoveryFactory {
        let bus = bus.clone();
        std::sync::Arc::new(move || {
            Ok(std::sync::Arc::new(bus.clone()) as std::sync::Arc<dyn Discovery>)
        })
    }
}

pub use agent_dir::Clock;
pub use link_layer::auth::claims::Tier;
pub use link_layer::link::client_tickets::CLIENT_TICKETS_DIR;
pub use link_layer::link::resumption::{RELAY_TICKETS, SessionTickets, TICKETS_DIR};
pub use link_layer::link::validation::CLIENT_TOKENS_DIR;
pub use link_layer::transport::{create_tls_acceptor, relay_quic_server_config};
pub use link_layer::{HostId, discovery};
/// This binary's version, as stamped: the one it writes into every spec.
pub use release::version;
