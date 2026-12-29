//! The committed protobuf messages of every amux protocol boundary: the session
//! records the journal frames and the store keeps, the agent process's spec
//! and control frames, and the client, pairing, profile and installation
//! services.

uniffi::setup_scaffolding!("amux_wire");

/// The most chats started outside amux that setup brings in
/// ([`v1::RepositoriesKept`]): a client's count stops here too.
pub const RECENT_CHATS_BROUGHT_IN: u32 = 10;

mod uniffi_bridge;
pub use uniffi_bridge::{BlobRefView, ByteKey, SaidData, SandboxStopData, WantsData};

/// A sized client and server constructor for each service that carries
/// large payloads (attachments, dumps, reports): every message may be as
/// large as [`CHANNEL_MESSAGE_SIZE_LIMIT`]. The client builds on any service
/// from a request to a response, so a caller in the same process as its node
/// calls the router with no socket between them.
macro_rules! sized_service {
    ($client_fn:ident, $server_fn:ident, $client_mod:ident, $client:ident, $server_mod:ident, $server:ident, $service:ident) => {
        #[cfg(feature = "grpc")]
        pub fn $client_fn<T>(inner: T) -> $client_mod::$client<T>
        where
            T: tonic::client::GrpcService<tonic::body::Body>,
            T::Error: Into<tonic::codegen::StdError>,
            T::ResponseBody: tonic::codegen::Body<Data = tonic::codegen::Bytes> + Send + 'static,
            <T::ResponseBody as tonic::codegen::Body>::Error: Into<tonic::codegen::StdError> + Send,
        {
            $client_mod::$client::new(inner)
                .max_decoding_message_size($crate::CHANNEL_MESSAGE_SIZE_LIMIT)
                .max_encoding_message_size($crate::CHANNEL_MESSAGE_SIZE_LIMIT)
        }

        #[cfg(feature = "grpc")]
        pub fn $server_fn<T>(service: T) -> $server_mod::$server<T>
        where
            T: $server_mod::$service,
        {
            $server_mod::$server::new(service)
                .max_decoding_message_size($crate::CHANNEL_MESSAGE_SIZE_LIMIT)
                .max_encoding_message_size($crate::CHANNEL_MESSAGE_SIZE_LIMIT)
        }
    };
}

pub mod amux {
    pub mod v1 {
        #![allow(dead_code, clippy::enum_variant_names, clippy::large_enum_variant)]
        include!("generated/amux.v1.rs");

        sized_service!(
            inventory_service_client,
            inventory_service_server,
            inventory_service_client,
            InventoryServiceClient,
            inventory_service_server,
            InventoryServiceServer,
            InventoryService
        );
        sized_service!(
            session_service_client,
            session_service_server,
            session_service_client,
            SessionServiceClient,
            session_service_server,
            SessionServiceServer,
            SessionService
        );
        sized_service!(
            draft_service_client,
            draft_service_server,
            draft_service_client,
            DraftServiceClient,
            draft_service_server,
            DraftServiceServer,
            DraftService
        );
        sized_service!(
            agent_service_client,
            agent_service_server,
            agent_service_client,
            AgentServiceClient,
            agent_service_server,
            AgentServiceServer,
            AgentService
        );
        sized_service!(
            host_service_client,
            host_service_server,
            host_service_client,
            HostServiceClient,
            host_service_server,
            HostServiceServer,
            HostService
        );
        sized_service!(
            review_service_client,
            review_service_server,
            review_service_client,
            ReviewServiceClient,
            review_service_server,
            ReviewServiceServer,
            ReviewService
        );
        sized_service!(
            file_service_client,
            file_service_server,
            file_service_client,
            FileServiceClient,
            file_service_server,
            FileServiceServer,
            FileService
        );
        sized_service!(
            terminal_service_client,
            terminal_service_server,
            terminal_service_client,
            TerminalServiceClient,
            terminal_service_server,
            TerminalServiceServer,
            TerminalService
        );
        sized_service!(
            tunnel_service_client,
            tunnel_service_server,
            tunnel_service_client,
            TunnelServiceClient,
            tunnel_service_server,
            TunnelServiceServer,
            TunnelService
        );
        sized_service!(
            machine_service_client,
            machine_service_server,
            machine_service_client,
            MachineServiceClient,
            machine_service_server,
            MachineServiceServer,
            MachineService
        );
        sized_service!(
            machine_admin_service_client,
            machine_admin_service_server,
            machine_admin_service_client,
            MachineAdminServiceClient,
            machine_admin_service_server,
            MachineAdminServiceServer,
            MachineAdminService
        );
        sized_service!(
            sandbox_service_client,
            sandbox_service_server,
            sandbox_service_client,
            SandboxServiceClient,
            sandbox_service_server,
            SandboxServiceServer,
            SandboxService
        );
        sized_service!(
            sandbox_control_service_client,
            sandbox_control_service_server,
            sandbox_control_service_client,
            SandboxControlServiceClient,
            sandbox_control_service_server,
            SandboxControlServiceServer,
            SandboxControlService
        );
        sized_service!(
            secret_service_client,
            secret_service_server,
            secret_service_client,
            SecretServiceClient,
            secret_service_server,
            SecretServiceServer,
            SecretService
        );
        sized_service!(
            approval_service_client,
            approval_service_server,
            approval_service_client,
            ApprovalServiceClient,
            approval_service_server,
            ApprovalServiceServer,
            ApprovalService
        );
        sized_service!(
            peer_service_client,
            peer_service_server,
            peer_service_client,
            PeerServiceClient,
            peer_service_server,
            PeerServiceServer,
            PeerService
        );
        sized_service!(
            profile_admin_service_client,
            profile_admin_service_server,
            profile_admin_service_client,
            ProfileAdminServiceClient,
            profile_admin_service_server,
            ProfileAdminServiceServer,
            ProfileAdminService
        );
    }

    /// What a client writes into a dump, read back only by the build that
    /// wrote it; outside the protocol's compatibility promises.
    pub mod dump {
        #![allow(dead_code, clippy::enum_variant_names, clippy::large_enum_variant)]
        include!("generated/amux.dump.rs");
    }

    /// The shapes of experiments, carried as bytes in the `experimental`
    /// maps of amux.v1 messages; outside the protocol's compatibility
    /// promises, so they change freely.
    pub mod experimental {
        pub use crate::experimental_entry::{Entry, Map};
    }
}

/// The service path prefix of every `TunnelService` call, which the link
/// carries on a channel of its own.
pub const TUNNEL_SERVICE_PATH: &str = "/amux.v1.TunnelService/";

/// The HTTP/2 window every connection on a channel carrying tunnels shares,
/// each way: far more than its streams' windows add up to in practice, so a
/// connection whose reader stopped holds back only its own bytes. What a
/// stalled connection buffers is bounded by its stream window, not this.
pub const TUNNEL_CONNECTION_WINDOW: u32 = 1 << 30;

/// The HTTP/2 window of one tunnelled connection, each way: what a reader
/// that stopped reading leaves buffered, and enough in flight to keep a
/// download moving over a slow route (1 MiB a round trip).
pub const TUNNEL_STREAM_WINDOW: u32 = 1 << 20;

/// The opaque workspace identifier for `(host_id, folder)`: a deterministic
/// UUID v5 keyed by the host id as namespace and the folder path as name.
pub fn workspace_id(host: &[u8], folder: &str) -> uuid::Uuid {
    let namespace = uuid::Uuid::from_slice(host).unwrap_or(uuid::Uuid::nil());
    uuid::Uuid::new_v5(&namespace, folder.as_bytes())
}

pub use amux::{dump, experimental};

/// gRPC's richer error model, from the vendored googleapis protos.
pub mod google {
    pub mod rpc {
        #![allow(dead_code, clippy::enum_variant_names, clippy::doc_lazy_continuation)]
        include!("generated/google.rpc.rs");
    }
}

pub use google::rpc;

pub mod agents;
mod authority;
mod caller_header;
mod capabilities;
pub mod clouds;
pub mod codex;
mod error;
mod experimental_entry;
mod host_name;
pub mod permissions;
#[cfg(test)]
mod pinned;
mod said;
mod secrets;
mod usage;
pub use amux::v1::*;
pub use authority::{authority, format_uuid, host_of_authority, parse_uuid};
pub use caller_header::CallerHeaderError;
pub use host_name::{HostName, HostNameError, MAX_HOST_NAME_CHARS};
/// An error's code, gRPC's own.
pub use rpc::Code as ErrorCode;
/// amux's error, a `google.rpc.Status`: named apart so it never reads as
/// tonic's `Status`, the transport's carrier for it.
pub use rpc::Status as Error;
pub use said::{Said, SandboxStop, Wants, command_line, command_word, key_called, one_key};

/// Bound for link-control messages.
pub const MESSAGE_SIZE_LIMIT: usize = 16 * 1024 * 1024;
/// Bound for a link's first message, its Hello or the answer to one, read
/// before anything has checked who sent it. Its fields are bounded but for
/// the neighbors, one host entry per link the sender holds: this fits well
/// over a hundred neighbors at the longest names.
pub const HELLO_SIZE_LIMIT: usize = 64 * 1024;
/// The largest attachment a person may send: 64 MiB of the file's own
/// bytes. Clients word it "64 MB".
pub const ATTACHMENT_SIZE_LIMIT: usize = 64 * 1024 * 1024;
/// RPC payloads: the largest attachment plus room for the protobuf framing
/// around it (a `PutBlobRequest`'s agent id, name and mime type), so a file
/// at the attachment limit still fits in one message.
pub const CHANNEL_MESSAGE_SIZE_LIMIT: usize = ATTACHMENT_SIZE_LIMIT + 1024 * 1024;

/// How many of the running turn's newest items a chat's opening by outline
/// entries carries, the running turn being one entry of it: about a
/// screen of steps anywhere. Its earlier work is read only when the reader
/// asks for it, and a client that closes that work again keeps this many.
pub const RUNNING_TURN_TAIL: u32 = 24;

impl Step {
    /// The record of the turn this step reports ended: an interpreter
    /// writes the end record and the report in the same step.
    pub fn reported(&self) -> Option<&Turn> {
        let report = self.report.as_ref()?;
        self.turns.iter().find(|turn| turn.id == report.turn_id)
    }
}

/// The request header a client of a profile socket names itself in, for
/// the usage counts only: `terminal`, `mac`, `ios`, `android` or `browser`.
/// It is optional: a client that sends none, or a word amux doesn't know,
/// is counted as `other`.
pub const SURFACE_HEADER: &str = "amux-surface";

/// The request header a node writes beside a call it carries to another
/// host, naming the person or agent the call is for: a `Caller`, encoded,
/// as gRPC writes a binary header. A host reads it only on a link, where
/// the host it speaks for is the one the link's handshake authenticated.
pub const CALLER_HEADER: &str = "amux-caller-bin";

/// The request header that marks a call which does no more when it arrives
/// twice than once, as an input does by its id. A node that carried one to
/// another host and lost the answer sends it again itself.
pub const REPEATABLE_HEADER: &str = "amux-repeatable";

/// `message` as a request marked with [`REPEATABLE_HEADER`].
pub fn repeatable<T>(message: T) -> tonic::Request<T> {
    let mut request = tonic::Request::new(message);
    let marked = tonic::metadata::MetadataValue::from_static("1");
    request.metadata_mut().insert(REPEATABLE_HEADER, marked);
    request
}

/// What a caller says of a method its host does not have. gRPC's own answer
/// to an unknown method has no words, and a caller's "could not start the
/// agent: " would end at the colon.
pub const HOST_NEEDS_UPDATE: &str = "that device needs updating to do this";

/// A person's input as its kind's own message: what a client builds and
/// what the agent of that kind decodes from [`Input::body`].
#[derive(Clone, Debug, PartialEq)]
pub enum KindInput {
    Claude(ClaudeInput),
    Codex(CodexInput),
    Acp(AcpInput),
}

impl KindInput {
    pub fn kind(&self) -> Kind {
        match self {
            Self::Claude(_) => Kind::Claude,
            Self::Codex(_) => Kind::Codex,
            Self::Acp(_) => Kind::Acp,
        }
    }

    fn encode(&self) -> Vec<u8> {
        use prost::Message as _;
        match self {
            Self::Claude(input) => input.encode_to_vec(),
            Self::Codex(input) => input.encode_to_vec(),
            Self::Acp(input) => input.encode_to_vec(),
        }
    }
}

impl From<ClaudeInput> for KindInput {
    fn from(input: ClaudeInput) -> Self {
        Self::Claude(input)
    }
}

impl From<CodexInput> for KindInput {
    fn from(input: CodexInput) -> Self {
        Self::Codex(input)
    }
}

impl From<AcpInput> for KindInput {
    fn from(input: AcpInput) -> Self {
        Self::Acp(input)
    }
}

impl TerminalCapture {
    pub fn encode_bytes(&self) -> Vec<u8> {
        use prost::Message as _;
        self.encode_to_vec()
    }

    pub fn decode_bytes(bytes: &[u8]) -> Option<Self> {
        <Self as prost::Message>::decode(bytes).ok()
    }
}

impl Input {
    /// `input` encoded under its kind, with the client's input id.
    pub fn new(input_id: Vec<u8>, input: impl Into<KindInput>) -> Self {
        let input = input.into();
        Self {
            input_id,
            kind: input.kind() as i32,
            body: input.encode(),
        }
    }

    /// The body read as the kind it names. None for a kind this build does
    /// not know or a body that does not decode; an arm this build does not
    /// know decodes as a message with no arm set.
    pub fn decode_body(&self) -> Option<KindInput> {
        use prost::Message as _;
        let body = self.body.as_slice();
        match Kind::try_from(self.kind).ok()? {
            Kind::Claude => ClaudeInput::decode(body).ok().map(KindInput::Claude),
            Kind::Codex => CodexInput::decode(body).ok().map(KindInput::Codex),
            Kind::Acp => AcpInput::decode(body).ok().map(KindInput::Acp),
            Kind::Unspecified => None,
        }
    }
}

impl CreateAgentRequest {
    /// A create of the agent program `provider` names, on its own settings.
    pub fn of(provider: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            ..Self::default()
        }
    }

    /// The same create, starting on `settings`.
    #[must_use]
    pub fn with_settings(mut self, settings: AgentSettings) -> Self {
        self.settings = Some(settings);
        self
    }

    /// The settings it asks for; none chosen when absent.
    pub fn settings(&self) -> &AgentSettings {
        self.settings
            .as_ref()
            .unwrap_or(const { &AgentSettings::NONE })
    }
}

impl AgentSettings {
    /// No setting chosen or known.
    pub const NONE: Self = Self {
        model: None,
        effort: None,
        permission: None,
        mode: None,
    };

    /// Whether nothing is chosen or known.
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }
}

impl AgentStatus {
    /// The status before an agent's first snapshot says anything.
    pub const NONE: Self = Self {
        phase: 0,
        phase_since_ms: 0,
        working_on: None,
        git: None,
        background_jobs: 0,
        title: None,
        settings: None,
        newest_job_at_ms: 0,
        notice: None,
        line: None,
    };

    /// A status saying only `phase`, as a snapshot or row holds it.
    pub fn in_phase(phase: Phase) -> Option<Box<Self>> {
        Some(Box::new(Self {
            phase: phase as i32,
            ..Self::NONE
        }))
    }

    /// The settings it reports; none known when absent.
    pub fn settings(&self) -> &AgentSettings {
        self.settings
            .as_ref()
            .unwrap_or(const { &AgentSettings::NONE })
    }
}

impl Agent {
    /// What the agent's newest snapshot said of it.
    pub fn status(&self) -> &AgentStatus {
        self.status
            .as_deref()
            .unwrap_or(const { &AgentStatus::NONE })
    }

    /// The status, to change it.
    pub fn status_mut(&mut self) -> &mut AgentStatus {
        self.status.get_or_insert_with(Box::default)
    }

    pub fn phase(&self) -> Phase {
        self.status().phase()
    }

    pub fn working_on(&self) -> Option<&str> {
        self.status().working_on.as_deref()
    }

    pub fn title(&self) -> Option<&str> {
        self.status().title.as_deref()
    }

    /// What its fleet row says it last did or said.
    pub fn line(&self) -> Option<&agent_status::Line> {
        self.status().line.as_ref()
    }

    /// What it wants of the person.
    pub fn notice(&self) -> Option<&Notice> {
        self.status().notice.as_deref()
    }

    pub fn git(&self) -> Option<&Git> {
        self.status().git.as_ref()
    }

    pub fn settings(&self) -> &AgentSettings {
        self.status().settings()
    }

    /// Why the newest incarnation ended; unspecified while it runs.
    pub fn exit_cause(&self) -> ExitCause {
        self.exit
            .as_ref()
            .map_or(ExitCause::Unspecified, IncarnationEnd::cause)
    }

    /// What its newest incarnation's end says beyond its cause, in words
    /// ([`IncarnationEnd::words`]); None while it runs or when there is
    /// nothing more.
    pub fn exit_words(&self) -> Option<String> {
        self.exit.as_ref()?.words()
    }
}

impl Snapshot {
    /// What the snapshot says the row repeats.
    pub fn status(&self) -> &AgentStatus {
        self.status
            .as_deref()
            .unwrap_or(const { &AgentStatus::NONE })
    }

    /// The status, to change it.
    pub fn status_mut(&mut self) -> &mut AgentStatus {
        self.status.get_or_insert_with(Box::default)
    }

    pub fn phase(&self) -> Phase {
        self.status().phase()
    }

    pub fn settings(&self) -> &AgentSettings {
        self.status().settings()
    }
}

impl IncarnationEnd {
    /// An end for `cause`, in the cause's own words when it has any.
    pub fn new(cause: ExitCause, detail: Option<String>) -> Self {
        Self {
            cause: cause as i32,
            detail,
            ..Self::default()
        }
    }
}

impl Profile {
    /// The profile's standing with its cloud account.
    pub fn standing(&self) -> Option<&cloud_standing::Standing> {
        self.cloud.as_ref()?.standing.as_ref()
    }

    /// The profile's relay link, while it is signed in and connected.
    pub fn relay_connected(&self) -> Option<&RelayConnected> {
        match self.standing()? {
            cloud_standing::Standing::SignedIn(RelayLink {
                state: Some(relay_link::State::Connected(connected)),
                ..
            }) => Some(connected),
            _ => None,
        }
    }

    /// The plan the account is on; None while the relay link is not up, when
    /// the daemon holds no word of it.
    pub fn tier(&self) -> Option<Tier> {
        self.relay_connected().map(RelayConnected::tier)
    }
}

impl Online {
    /// Online by `route`.
    pub fn via(route: RouteKind) -> Self {
        Self {
            route: route as i32,
        }
    }
}

impl HostEntry {
    /// A trusted host as `reach` says it reads.
    pub fn trusted_host(
        host_id: impl Into<Vec<u8>>,
        name: impl Into<String>,
        reach: trusted::Reach,
    ) -> Self {
        Self {
            host: Some(Host {
                host_id: host_id.into(),
                name: name.into(),
                ..Host::default()
            }),
            standing: Some(host_entry::Standing::Trusted(Trusted {
                reach: Some(reach),
                last_seen_ms: Some(0),
                ..Trusted::default()
            })),
            ..Self::default()
        }
    }

    /// A host discovery found at `addrs`, never paired.
    pub fn candidate_host(
        host_id: impl Into<Vec<u8>>,
        name: impl Into<String>,
        addrs: Vec<String>,
    ) -> Self {
        Self {
            host: Some(Host {
                host_id: host_id.into(),
                name: name.into(),
                ..Host::default()
            }),
            standing: Some(host_entry::Standing::Candidate(Candidate {
                addrs,
                ..Candidate::default()
            })),
            ..Self::default()
        }
    }

    /// The host's id, as its handshake gave it.
    pub fn host_id(&self) -> &[u8] {
        self.host.as_ref().map_or(&[], |host| &host.host_id)
    }

    pub fn name(&self) -> &str {
        self.host.as_ref().map_or("", |host| &host.name)
    }

    /// Paired with this machine, or this machine itself.
    pub fn trusted(&self) -> Option<&Trusted> {
        match &self.standing {
            Some(host_entry::Standing::Trusted(trusted)) => Some(trusted),
            _ => None,
        }
    }

    /// Never paired: found by discovery, or announced by a neighbor.
    pub fn candidate(&self) -> Option<&Candidate> {
        match &self.standing {
            Some(host_entry::Standing::Candidate(candidate)) => Some(candidate),
            _ => None,
        }
    }

    /// How a trusted host reads; none for a candidate.
    pub fn reach(&self) -> Option<&trusted::Reach> {
        self.trusted()?.reach.as_ref()
    }

    /// The kind of route a trusted host is online over; none for this
    /// machine itself, which is reached by no route.
    pub fn online(&self) -> Option<RouteKind> {
        match self.reach()? {
            trusted::Reach::Online(online) => Some(online.route()),
            _ => None,
        }
    }

    /// Whether the host is this machine itself.
    pub fn here(&self) -> bool {
        matches!(self.reach(), Some(trusted::Reach::Here(_)))
    }

    /// Whether the host reads reachable: this machine, online, or a sandbox
    /// asleep, which a call wakes.
    pub fn reachable(&self) -> bool {
        matches!(
            self.reach(),
            Some(trusted::Reach::Here(_) | trusted::Reach::Online(_) | trusted::Reach::Asleep(_))
        )
    }

    /// Whether the host is a sandbox this machine controls.
    pub fn is_sandbox(&self) -> bool {
        self.trusted().is_some_and(|trusted| trusted.sandbox)
    }

    /// Whether the person is still to say that this paired device is theirs.
    pub fn asks_whose(&self) -> bool {
        self.trusted()
            .is_some_and(|it| it.yours.is_none() && !it.sandbox && !it.controls)
    }

    pub fn away(&self) -> bool {
        matches!(self.reach(), Some(trusted::Reach::Away(_)))
    }

    /// Why a trusted host reads offline.
    pub fn offline(&self) -> Option<&Offline> {
        match self.reach()? {
            trusted::Reach::Offline(offline) => Some(offline),
            _ => None,
        }
    }

    /// Whether a trusted host said it no longer trusts this machine.
    pub fn revoked(&self) -> bool {
        self.offline().is_some_and(|offline| offline.revoked)
    }

    /// Whether this machine's copy of a trusted host's agents has caught up.
    pub fn current(&self) -> bool {
        self.trusted().is_some_and(|trusted| trusted.current)
    }

    /// The build the host runs, once it has said.
    pub fn version(&self) -> Option<&str> {
        Some(self.host.as_ref()?.version.as_str()).filter(|version| !version.is_empty())
    }

    pub fn platform(&self) -> Platform {
        self.host
            .as_ref()
            .map_or(Platform::Unspecified, Host::platform)
    }

    /// Whether the host is signed in to its account, as it said.
    pub fn account_signed_in(&self) -> Option<bool> {
        self.host.as_ref()?.account_signed_in
    }
}

impl HostEntry {
    /// What the host says of the provider with this id, when it runs it.
    pub fn provider(&self, id: &str) -> Option<&ProviderOnHost> {
        self.providers
            .iter()
            .find(|provider| provider.provider == id)
    }
}

impl ProviderOnHost {
    /// What people call it, else its id.
    pub fn name(&self) -> &str {
        self.descriptor
            .as_ref()
            .map(|descriptor| descriptor.name.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| agents::name_or_id(&self.provider))
    }
}

impl Candidate {
    /// Discovery found it on this network, where pairing dials it on any
    /// plan.
    pub fn nearby(&self) -> bool {
        !self.addrs.is_empty()
    }

    /// The paired hosts announcing it, any of which carries a pairing on any
    /// plan.
    pub fn through_paired(&self) -> impl Iterator<Item = &Host> {
        self.announced_by
            .iter()
            .filter(|host| !host.is_cloud_relay())
    }

    /// Only the cloud relay reaches it, which carries a pairing only for a
    /// paid account.
    pub fn relay_only(&self) -> bool {
        !self.nearby()
            && !self.announced_by.is_empty()
            && self.announced_by.iter().all(Host::is_cloud_relay)
    }
}

impl Platform {
    /// The operating system this build was compiled for, and nothing more,
    /// as a value: what an agent and its host say of themselves. A client
    /// describing another host's agent uses that host's platform instead.
    pub fn here() -> Self {
        match std::env::consts::OS {
            "macos" => Platform::Macos,
            "linux" => Platform::Linux,
            "windows" => Platform::Windows,
            "ios" => Platform::Ios,
            "android" => Platform::Android,
            _ => Platform::Unspecified,
        }
    }

    /// A phone: iOS or Android.
    pub fn is_phone(self) -> bool {
        matches!(self, Platform::Ios | Platform::Android)
    }

    /// What the computer a person is at goes by among their others, which go
    /// by their names. None for a phone.
    pub fn this(self) -> Option<ThisComputer> {
        let (name, starts, within) = match self {
            Platform::Macos => ("This Mac", "This Mac", "this Mac"),
            Platform::Linux => ("This Computer", "This computer", "this computer"),
            Platform::Windows => ("This PC", "This PC", "this PC"),
            Platform::Ios | Platform::Android | Platform::Unspecified => return None,
        };
        Some(ThisComputer {
            name,
            starts,
            within,
        })
    }

    /// What a person calls a device that runs it.
    fn device_word(self) -> Option<&'static str> {
        match self {
            Platform::Macos => Some("Mac"),
            Platform::Linux => Some("Linux"),
            Platform::Windows => Some("Windows"),
            Platform::Ios => Some("iPhone"),
            Platform::Android => Some("Android"),
            Platform::Unspecified => None,
        }
    }
}

/// "This Mac", as it is written where a name stands by itself, where it starts
/// a sentence, and within one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThisComputer {
    pub name: &'static str,
    pub starts: &'static str,
    pub within: &'static str,
}

/// A device's name without the ".local" a Mac adds to it on its own
/// network: every Mac has it, so it tells devices apart not at all and
/// costs a quarter of the line.
pub fn bare_device_name(name: &str) -> &str {
    const SUFFIX: &str = ".local";
    match name.len().checked_sub(SUFFIX.len()) {
        Some(at)
            if at > 0 && name.is_char_boundary(at) && name[at..].eq_ignore_ascii_case(SUFFIX) =>
        {
            &name[..at]
        }
        _ => name,
    }
}

/// Whether two devices read as having one name.
pub fn same_device_name(one: &str, other: &str) -> bool {
    bare_device_name(one).eq_ignore_ascii_case(bare_device_name(other))
}

/// What a device is called where `others` may be named beside it. A name
/// none of them has is said as it is. One that is shared is told apart by
/// what the device is, "laptop · Windows", since a person knows that; and
/// where another of the name is the same thing, by the start of its id,
/// "laptop · 3f9a".
pub fn told_apart<'a>(
    name: &str,
    platform: Platform,
    host_id: &[u8],
    others: impl IntoIterator<Item = (&'a str, Platform)>,
) -> String {
    let others = others.into_iter();
    let mut twins = others
        .filter(|(other, _)| same_device_name(other, name))
        .peekable();
    if name.is_empty() || twins.peek().is_none() {
        return name.to_owned();
    }
    let name = bare_device_name(name);
    match platform.device_word() {
        Some(word) if twins.all(|(_, other)| other != platform) => format!("{name} · {word}"),
        _ => {
            let id: String = host_id.iter().take(2).map(|b| format!("{b:02x}")).collect();
            format!("{name} · {id}")
        }
    }
}

impl Host {
    /// Whether the host serves as a cloud relay.
    pub fn is_cloud_relay(&self) -> bool {
        self.capabilities
            .as_ref()
            .is_some_and(|capabilities| capabilities.cloud_relay)
    }
}

/// The longest name an agent can have.
pub const AGENT_NAME_MOST: usize = 64;

/// The tool server amux's own tools are registered under, with every
/// provider; the interpreters and the clients' views both recognise its
/// calls by it.
pub const AMUX_TOOL_SERVER: &str = "amux";
/// amux's tool that sets the caller's working_on.
pub const WORKING_ON_TOOL: &str = "set_working_on";
/// amux's tool that messages another agent.
pub const MESSAGE_TOOL: &str = "message_agent";
/// amux's tool that proposes how a repository is set up to its person.
pub const PROPOSE_SETUP_TOOL: &str = "propose_setup";
/// amux's tool that says which keys the person saved, and never a key.
pub const LIST_SECRETS_TOOL: &str = "list_secrets";
/// amux's tool that makes a web request with a key the caller never sees.
pub const REQUEST_WITH_SECRET_TOOL: &str = "request_with_secret";
/// amux's tool that runs a command with a key the caller never sees.
pub const RUN_WITH_SECRET_TOOL: &str = "run_with_secret";
/// amux's tool that attaches a file to the caller's reply.
pub const ATTACH_TOOL: &str = "attach_file";
/// amux's tool that starts a child agent.
pub const START_TOOL: &str = "start_subagent";
/// amux's tool that starts an agent of the person's own, with no parent.
pub const START_TOP_LEVEL_TOOL: &str = "start_agent";
/// amux's tool that stops one of the caller's children.
pub const STOP_TOOL: &str = "stop_subagent";
/// amux's tools that list the fleet and the trusted hosts.
pub const AGENTS_TOOL: &str = "list_agents";
pub const HOSTS_TOOL: &str = "list_hosts";

/// Why a name cannot name an agent. Each client words it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
pub enum AgentNameProblem {
    Empty,
    /// Longer than [`AGENT_NAME_MOST`].
    TooLong,
    /// Not lowercase letters, digits and hyphens starting with a letter or
    /// digit.
    Characters,
}

/// Why `name` cannot name an agent, or None when it can. A name is
/// lowercase letters, digits and hyphens, starting with a letter or digit,
/// so the same word serves as the agent's branch, its worktree's folder and
/// its handle on a command line, with nothing to translate.
pub fn agent_name_problem(name: &str) -> Option<AgentNameProblem> {
    if name.is_empty() {
        return Some(AgentNameProblem::Empty);
    }
    if name.len() > AGENT_NAME_MOST {
        return Some(AgentNameProblem::TooLong);
    }
    let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    if !name.starts_with(fits) || !name.chars().all(|c| fits(c) || c == '-') {
        return Some(AgentNameProblem::Characters);
    }
    None
}

/// The name a person means by what they typed: "My Sea" is my-sea. Letters of
/// other alphabets are theirs to spell otherwise.
pub fn agent_name(typed: &str) -> Result<String, AgentNameProblem> {
    let typed = typed.trim();
    if agent_name_problem(typed).is_none() {
        return Ok(typed.to_owned());
    }
    let mut name = String::new();
    for c in typed.chars().flat_map(char::to_lowercase) {
        match c {
            '\'' | '’' => {}
            c if c.is_alphanumeric() => name.push(c),
            _ if name.is_empty() || name.ends_with('-') => {}
            _ => name.push('-'),
        }
    }
    let name = name.trim_end_matches('-');
    match agent_name_problem(name) {
        Some(AgentNameProblem::Empty) if !typed.is_empty() => Err(AgentNameProblem::Characters),
        Some(problem) => Err(problem),
        None => Ok(name.to_owned()),
    }
}

pub const DESCRIPTOR_SET: &[u8] = include_bytes!("generated/amux.v1.bin");

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use prost::Message as _;
    use prost_types::{DescriptorProto, FileDescriptorSet};

    use super::*;

    #[test]
    fn devices_of_one_name_are_told_apart_by_system_and_then_by_id() {
        const ID: [u8; 16] = [0x3f; 16];
        use Platform::{Linux, Macos, Unspecified, Windows};
        let called = |name, platform, others: &[(&'static str, Platform)]| {
            told_apart(name, platform, &ID, others.iter().copied())
        };
        for (name, platform, others, shown) in [
            ("laptop", Macos, &[][..], "laptop"),
            ("laptop", Macos, &[("studio", Macos)], "laptop"),
            ("laptop.local", Macos, &[("studio", Macos)], "laptop.local"),
            ("laptop", Macos, &[("laptop", Windows)], "laptop · Mac"),
            ("laptop", Windows, &[("laptop", Macos)], "laptop · Windows"),
            ("laptop", Macos, &[("laptop", Macos)], "laptop · 3f3f"),
            // The system says which of them it is only where one has it.
            (
                "laptop",
                Linux,
                &[("laptop", Macos), ("laptop", Macos)],
                "laptop · Linux",
            ),
            (
                "laptop",
                Macos,
                &[("laptop", Linux), ("laptop", Macos)],
                "laptop · 3f3f",
            ),
            ("laptop", Unspecified, &[("laptop", Macos)], "laptop · 3f3f"),
            // They read as one name, so they are one.
            ("Laptop.local", Macos, &[("laptop", Linux)], "Laptop · Mac"),
            ("", Macos, &[("", Linux)], ""),
        ] {
            assert_eq!(called(name, platform, others), shown, "{name} {others:?}");
        }
    }

    fn descriptor() -> FileDescriptorSet {
        FileDescriptorSet::decode(DESCRIPTOR_SET).expect("descriptor set should decode")
    }

    /// Every top-level enum, with its values named under it.
    fn enums(set: &FileDescriptorSet) -> BTreeMap<String, Vec<(String, i32)>> {
        set.file
            .iter()
            .filter(|file| file.package() == "amux.v1")
            .flat_map(|file| file.enum_type.iter())
            .map(|enumeration| {
                let values = enumeration
                    .value
                    .iter()
                    .map(|value| (value.name().to_owned(), value.number()))
                    .collect();
                (enumeration.name().to_owned(), values)
            })
            .collect()
    }

    /// Every enum's zero says nothing is known, so an absent field, and a
    /// value from a newer build, read as that rather than as a meaning.
    #[test]
    fn every_enum_zero_is_unspecified_or_unknown() {
        for (enumeration, values) in enums(&descriptor()) {
            let zero = values
                .iter()
                .find(|(_, number)| *number == 0)
                .map(|(name, _)| name.as_str());
            assert!(
                zero.is_some_and(
                    |name| name.ends_with("_UNSPECIFIED") || name.ends_with("_UNKNOWN")
                ),
                "{enumeration}'s zero is {zero:?}"
            );
        }
    }

    /// The types code encodes on its own rather than inside another
    /// message or a call: frames on an agent's socket, the journal's
    /// steps, the spec an agent starts from, the link's framing, the error
    /// reason, each provider's item, input and snapshot bodies, and a turn
    /// record's body, which travel as bytes.
    const ENCODED_ON_THEIR_OWN: &[&str] = &[
        "AgentSpec",
        // The bytes of a shared value under `deleted/`.
        "SharedDeleted",
        "CtlFrame",
        "AgentAsk",
        "AgentAnswer",
        "ProviderOffer",
        "OutsideChats",
        "Step",
        // What an agent's own record keeps of a request's news.
        "RequestNews",
        "LinkMessage",
        // Named, not encoded: an ErrorInfo's reason is a value's name.
        "ErrorReason",
        // Why a pairing ended, in the details of the status that ended it.
        "PairingError",
        // What the two ends of an SSH pairing say over its session.
        "SshReady",
        "SshAdopt",
        "SshNext",
        "SshStep",
        "ClaudeItem",
        "ClaudeSnapshot",
        "ClaudeInput",
        "CodexItem",
        "CodexInput",
        "CodexSnapshot",
        "AcpItem",
        "AcpInput",
        "AcpSnapshot",
        "TurnBody",
        // What a daemon writes to start a terminal's process, and the frames
        // on that process's socket.
        "TerminalSpec",
        "TerminalConnect",
        "TerminalControlRequest",
        "TerminalControlEvent",
        // What a sandbox is told as it starts, on a command's input.
        "SandboxConfig",
        "SaysWhose",
        // What one keeps of its part in a setup, on its own disk.
        "SetUpKept",
        // The values on the list a person's devices share.
        "SharedDevice",
        "SharedStanding",
        "SharedSandboxProvider",
        "SharedSignIn",
        "SharedFile",
        "SharedSecret",
        // Encoded inside it, so that its lock is bound to those bytes.
        "SharedSecret.About",
        "SharedRepository",
        "SharedSetUp",
        "SharedSetUpScript",
        "SharedSetUpNo",
        "SharedSetUpProposal",
        "SharedSetUpAnswered",
        "SharedSetUpReady",
        "SharedSandbox",
        "SharedSandboxMachine",
        "SharedSandboxFiled",
        "SharedSandboxSaid",
        // Named, not encoded: the bits of a number.
        "TerminalMod",
        "TerminalStyleFlag",
    ];

    /// Every message, nested ones included, and every enum, by full name.
    fn types(set: &FileDescriptorSet) -> (BTreeMap<String, DescriptorProto>, BTreeSet<String>) {
        fn walk(
            prefix: &str,
            message: &DescriptorProto,
            messages: &mut BTreeMap<String, DescriptorProto>,
            enums: &mut BTreeSet<String>,
        ) {
            let name = format!("{prefix}.{}", message.name());
            for enumeration in &message.enum_type {
                enums.insert(format!("{name}.{}", enumeration.name()));
            }
            for nested in &message.nested_type {
                walk(&name, nested, messages, enums);
            }
            messages.insert(name, message.clone());
        }
        let (mut messages, mut enums) = (BTreeMap::new(), BTreeSet::new());
        // The vendored googleapis files are google's, outside amux's package.
        for file in set
            .file
            .iter()
            .filter(|file| file.package().starts_with("amux."))
        {
            let package = format!(".{}", file.package());
            for message in &file.message_type {
                walk(&package, message, &mut messages, &mut enums);
            }
            for enumeration in &file.enum_type {
                enums.insert(format!("{package}.{}", enumeration.name()));
            }
        }
        (messages, enums)
    }

    /// A type stays only while something carries it. The compiler cannot
    /// tell: a generated type is public, so deleting the last field or call
    /// that used a message would otherwise leave it behind unnoticed.
    #[test]
    fn every_type_is_reachable_from_a_call_or_a_type_encoded_on_its_own() {
        let set = descriptor();
        let (messages, enums) = types(&set);
        for name in ENCODED_ON_THEIR_OWN {
            assert!(
                messages.contains_key(&format!(".amux.v1.{name}"))
                    || enums.contains(&format!(".amux.v1.{name}")),
                "{name} is listed as encoded on its own but not declared"
            );
        }
        let mut pending = set
            .file
            .iter()
            .flat_map(|file| file.service.iter())
            .flat_map(|service| service.method.iter())
            .flat_map(|method| {
                [
                    method.input_type().to_owned(),
                    method.output_type().to_owned(),
                ]
            })
            .chain(
                ENCODED_ON_THEIR_OWN
                    .iter()
                    .map(|name| format!(".amux.v1.{name}")),
            )
            // A client encodes its session history into DumpRequest.sessions.
            .chain([".amux.dump.ClientSessionHistory".to_owned()])
            // A carried call's caller is encoded into its header.
            .chain([".amux.v1.Caller".to_owned()])
            .collect::<Vec<_>>();
        let mut reached = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if let Some(message) = messages.get(&name)
                && !reached.contains(&name)
            {
                pending.extend(
                    message
                        .field
                        .iter()
                        .map(|field| field.type_name().to_owned())
                        .filter(|name| !name.is_empty()),
                );
            }
            reached.insert(name);
        }
        let unreached = messages
            .keys()
            .chain(&enums)
            .filter(|name| !reached.contains(*name))
            .collect::<Vec<_>>();
        assert!(
            unreached.is_empty(),
            "nothing carries these; delete them, or list a type code encodes on its own: {unreached:?}"
        );
    }

    /// What a build that knows no `experimental` map decodes an `Agent` row
    /// and an `AgentSpec` as: their first field and nothing at 1000.
    #[derive(Clone, PartialEq, prost::Message)]
    struct Before {
        #[prost(bytes = "vec", tag = "1")]
        agent_id: Vec<u8>,
    }

    /// An `experimental` entry is only field 1000 to a build that does not
    /// know the map, so it reads a row or a spec carrying one as it reads it
    /// without, and an entry under a version a build does not run is only
    /// bytes under a key it never asks for.
    #[test]
    fn a_build_without_the_experimental_maps_reads_past_them() {
        #[derive(Clone, PartialEq, prost::Message)]
        struct Sample {
            #[prost(string, tag = "1")]
            label: String,
        }
        const SAMPLE: experimental::Entry<Sample> = experimental::Entry::new("sample/1");
        let sample = Sample {
            label: "hello".into(),
        };
        let mut agent = Agent {
            agent_id: b"agent".to_vec(),
            name: "coder".into(),
            ..Default::default()
        };
        SAMPLE.put(&mut agent.experimental, &sample);
        agent
            .experimental
            .insert("sample/2".into(), b"another shape".to_vec());
        let mut spec = AgentSpec {
            agent_id: b"agent".to_vec(),
            name: "coder".into(),
            ..Default::default()
        };
        SAMPLE.put(&mut spec.experimental, &sample);
        for bytes in [agent.encode_to_vec(), spec.encode_to_vec()] {
            assert_eq!(
                Before::decode(bytes.as_slice()).unwrap(),
                Before {
                    agent_id: b"agent".to_vec(),
                }
            );
        }
        let read = Agent::decode(agent.encode_to_vec().as_slice()).unwrap();
        assert_eq!(SAMPLE.get(&read.experimental), Some(sample));
        // The map encodes in key order, so a row encodes the same each time.
        assert_eq!(read.encode_to_vec(), agent.encode_to_vec());
    }

    /// Top-level enum values share one namespace in the package, so each
    /// carries its enum's name as a prefix; prost strips it in Rust.
    #[test]
    fn every_top_level_enum_value_carries_its_enum_prefix() {
        for (enumeration, values) in enums(&descriptor()) {
            let mut prefix = String::new();
            for (at, letter) in enumeration.chars().enumerate() {
                if letter.is_ascii_uppercase() && at > 0 {
                    prefix.push('_');
                }
                prefix.push(letter.to_ascii_uppercase());
            }
            prefix.push('_');
            for (name, _) in values {
                assert!(
                    name.starts_with(&prefix),
                    "{enumeration}.{name} lacks the {prefix} prefix"
                );
            }
        }
    }
}
