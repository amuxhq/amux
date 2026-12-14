//! The committed protobuf messages of every amux protocol boundary: the session
//! records the journal frames and the store keeps, the agent process's spec
//! and control frames, and the client, pairing, profile and installation
//! services.

uniffi::setup_scaffolding!("amux_wire");

/// The most chats started outside amux that setup brings in
/// ([`v1::RepositoriesKept`]): a client's count stops here too.
pub const RECENT_CHATS_BROUGHT_IN: u32 = 10;

mod uniffi_bridge;
pub use uniffi_bridge::{BlobRefView, ByteKey, SaidData, WantsData};

/// A sized client and server constructor for each service that carries
/// attachments: every message may be as large as the largest attachment.
/// The generic form builds its client on any service from a request to a
/// response, so a caller in the same process as its node calls the router
/// with no socket between them.
macro_rules! sized_service {
    ($client_fn:ident, $server_fn:ident, $client_mod:ident, $client:ident, $server_mod:ident, $server:ident, $service:ident) => {
        #[cfg(feature = "grpc")]
        pub fn $client_fn(
            channel: tonic::transport::Channel,
        ) -> $client_mod::$client<tonic::transport::Channel> {
            $client_mod::$client::new(channel)
                .max_decoding_message_size($crate::CHANNEL_MESSAGE_SIZE_LIMIT)
                .max_encoding_message_size($crate::CHANNEL_MESSAGE_SIZE_LIMIT)
        }

        sized_service!(@server $server_fn, $server_mod, $server, $service);
    };
    (generic $client_fn:ident, $server_fn:ident, $client_mod:ident, $client:ident, $server_mod:ident, $server:ident, $service:ident) => {
        #[cfg(feature = "grpc")]
        pub fn $client_fn<T>(inner: T) -> $client_mod::$client<T>
        where
            T: tonic::client::GrpcService<tonic::body::Body>,
            T::Error: Into<tonic::codegen::StdError>,
            T::ResponseBody: tonic::codegen::Body<Data = tonic::codegen::Bytes> + Send + 'static,
            <T::ResponseBody as tonic::codegen::Body>::Error:
                Into<tonic::codegen::StdError> + Send,
        {
            $client_mod::$client::new(inner)
                .max_decoding_message_size($crate::CHANNEL_MESSAGE_SIZE_LIMIT)
                .max_encoding_message_size($crate::CHANNEL_MESSAGE_SIZE_LIMIT)
        }

        sized_service!(@server $server_fn, $server_mod, $server, $service);
    };
    (@server $server_fn:ident, $server_mod:ident, $server:ident, $service:ident) => {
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
            generic inventory_service_client,
            inventory_service_server,
            inventory_service_client,
            InventoryServiceClient,
            inventory_service_server,
            InventoryServiceServer,
            InventoryService
        );
        sized_service!(
            generic session_service_client,
            session_service_server,
            session_service_client,
            SessionServiceClient,
            session_service_server,
            SessionServiceServer,
            SessionService
        );
        sized_service!(
            generic draft_service_client,
            draft_service_server,
            draft_service_client,
            DraftServiceClient,
            draft_service_server,
            DraftServiceServer,
            DraftService
        );
        sized_service!(
            generic agent_service_client,
            agent_service_server,
            agent_service_client,
            AgentServiceClient,
            agent_service_server,
            AgentServiceServer,
            AgentService
        );
        sized_service!(
            generic host_service_client,
            host_service_server,
            host_service_client,
            HostServiceClient,
            host_service_server,
            HostServiceServer,
            HostService
        );
        sized_service!(
            generic review_service_client,
            review_service_server,
            review_service_client,
            ReviewServiceClient,
            review_service_server,
            ReviewServiceServer,
            ReviewService
        );
        sized_service!(
            generic file_service_client,
            file_service_server,
            file_service_client,
            FileServiceClient,
            file_service_server,
            FileServiceServer,
            FileService
        );
        sized_service!(
            generic peer_service_client,
            peer_service_server,
            peer_service_client,
            PeerServiceClient,
            peer_service_server,
            PeerServiceServer,
            PeerService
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
        #![allow(dead_code, clippy::enum_variant_names, clippy::large_enum_variant)]
        include!("generated/amux.experimental.rs");

        pub use crate::experimental_entry::{Entry, Map};

        /// The workspaces experiment's entry on an agent's row:
        /// `Agent.experimental["workspaces/1"]`.
        pub const WORKSPACE: Entry<AgentWorkspace> = Entry::new("workspaces/1");

        /// The suspension experiment's entry in an agent's spec:
        /// `AgentSpec.experimental["suspension/1"]`.
        pub const SUSPENSION: Entry<SuspensionSpec> = Entry::new("suspension/1");

        /// The reviews experiment's entry on an agent's row:
        /// `Agent.experimental["reviews/1"]`.
        pub const REVIEW_ROW: Entry<ReviewRowEntry> = Entry::new("reviews/1");

        /// The reviews experiment's entry on a sent review's attachment:
        /// `Attachment.experimental["reviews/1"]`. The same version keys a
        /// different message on each map.
        pub const SENT_REVIEW: Entry<SentReview> = Entry::new("reviews/1");

        /// The terminals experiment's entry on a captured command's
        /// attachment: `Attachment.experimental["terminals/1"]`, what a
        /// chat draws the terminal card from.
        pub const TERMINAL_CAPTURE: Entry<TerminalCapture> = Entry::new("terminals/1");

        /// The tunnels experiment's entry on a device's own inventory entry:
        /// `HostEntry.experimental["tunnels/1"]`, there while the device
        /// answers Tunnels1.
        pub const TUNNELS: Entry<TunnelHostEntry> = Entry::new("tunnels/1");

        /// The service path prefix of every Tunnels1 call, which the link
        /// carries on a channel of its own.
        pub const TUNNELS1_PATH: &str = "/amux.experimental.Tunnels1/";

        /// The HTTP/2 window every connection on a channel carrying
        /// tunnels shares, each way: far more than its streams' windows add
        /// up to in practice, so a connection whose reader stopped holds
        /// back only its own bytes. What a stalled connection buffers is
        /// bounded by its stream window, not this.
        pub const TUNNEL_CONNECTION_WINDOW: u32 = 1 << 30;

        /// The HTTP/2 window of one tunnelled connection, each way: what a
        /// reader that stopped reading leaves buffered, and enough in
        /// flight to keep a download moving over a slow route (1 MiB a
        /// round trip).
        pub const TUNNEL_STREAM_WINDOW: u32 = 1 << 20;

        /// The workspaces experiment's entry on a delete:
        /// `DeleteAgentRequest.experimental["workspaces/1"]`.
        pub const DELETE_CONSENT: Entry<WorkspacesDeleteConsent> = Entry::new("workspaces/1");

        /// The suspension experiment's mark on the prompt that carries an
        /// agent on after its machine restarted under its turn:
        /// `PromptSubmission`, `Prompt` and `QueuedInput`'s
        /// `experimental["suspension/1"]`.
        pub const CONTINUATION: Entry<SuspensionContinuation> = Entry::new("suspension/1");

        /// Whether `map` marks its prompt as a continuation.
        pub fn continued(map: &Map) -> bool {
            map.contains_key(CONTINUATION.version())
        }

        sized_service!(
            generic reviews1_client,
            reviews1_server,
            reviews1_client,
            Reviews1Client,
            reviews1_server,
            Reviews1Server,
            Reviews1
        );
        sized_service!(
            generic terminals1_client,
            terminals1_server,
            terminals1_client,
            Terminals1Client,
            terminals1_server,
            Terminals1Server,
            Terminals1
        );
        sized_service!(
            generic workspaces1_client,
            workspaces1_server,
            workspaces1_client,
            Workspaces1Client,
            workspaces1_server,
            Workspaces1Server,
            Workspaces1
        );
        sized_service!(
            generic tunnels1_client,
            tunnels1_server,
            tunnels1_client,
            Tunnels1Client,
            tunnels1_server,
            Tunnels1Server,
            Tunnels1
        );
    }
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
pub mod codex;
mod error;
mod experimental_entry;
mod host_name;
pub mod permissions;
#[cfg(test)]
mod pinned;
mod said;
mod usage;
pub use amux::v1::*;
pub use authority::{authority, host_of_authority};
pub use caller_header::CallerHeaderError;
pub use host_name::{HostName, HostNameError, MAX_HOST_NAME_CHARS};
/// An error's code, gRPC's own.
pub use rpc::Code as ErrorCode;
/// amux's error, a `google.rpc.Status`: named apart so it never reads as
/// tonic's `Status`, the transport's carrier for it.
pub use rpc::Status as Error;
pub use said::{Said, Wants};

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
        last_said: None,
        settings: None,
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

    pub fn last_said(&self) -> Option<&str> {
        self.status().last_said.as_deref()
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

    /// Whether the host reads reachable: this machine, or online.
    pub fn reachable(&self) -> bool {
        matches!(
            self.reach(),
            Some(trusted::Reach::Here(_) | trusted::Reach::Online(_))
        )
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
    /// Whether the host answers the tunnels experiment's Tunnels1, as its
    /// own entry says: what decides, without a call, whether a page
    /// served there can be previewed.
    pub fn answers_tunnels(&self) -> bool {
        experimental::TUNNELS.get(&self.experimental).is_some()
    }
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

pub const DESCRIPTOR_SET: &[u8] = include_bytes!("generated/amux.v1.bin");

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use prost::Message as _;
    use prost_types::{DescriptorProto, FileDescriptorSet};

    use super::*;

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
        "CtlFrame",
        "AgentAsk",
        "AgentAnswer",
        "ProviderOffer",
        "OutsideChats",
        "Step",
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
            // Each experiment's values are encoded into an `experimental`
            // map entry, and a carried call's caller into its header.
            .chain(
                [
                    ".amux.experimental.AgentWorkspace",
                    ".amux.experimental.SuspensionSpec",
                    ".amux.experimental.ReviewRowEntry",
                    ".amux.experimental.SentReview",
                    ".amux.experimental.SuspensionContinuation",
                    ".amux.experimental.WorkspacesDeleteConsent",
                    ".amux.experimental.TunnelHostEntry",
                    ".amux.v1.Caller",
                    // What a daemon writes to start a terminal's process, and
                    // the frames on that process's socket.
                    ".amux.experimental.TerminalSpec",
                    ".amux.experimental.TerminalConnect",
                    ".amux.experimental.TerminalControlRequest",
                    ".amux.experimental.TerminalControlEvent",
                    // Named, not encoded: the bits of a number.
                    ".amux.experimental.TerminalMod",
                    ".amux.experimental.TerminalStyleFlag",
                ]
                .map(str::to_owned),
            )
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
        let workspace = experimental::AgentWorkspace {
            kind: experimental::WorkspaceKind::Wt as i32,
            id: "/src/app".into(),
            made_by_amux: true,
            ..Default::default()
        };
        let mut agent = Agent {
            agent_id: b"agent".to_vec(),
            name: "coder".into(),
            ..Default::default()
        };
        experimental::WORKSPACE.put(&mut agent.experimental, &workspace);
        agent
            .experimental
            .insert("workspaces/2".into(), b"another shape".to_vec());
        let mut spec = AgentSpec {
            agent_id: b"agent".to_vec(),
            name: "coder".into(),
            ..Default::default()
        };
        experimental::SUSPENSION.put(
            &mut spec.experimental,
            &experimental::SuspensionSpec { after_ms: 5 },
        );
        for bytes in [agent.encode_to_vec(), spec.encode_to_vec()] {
            assert_eq!(
                Before::decode(bytes.as_slice()).unwrap(),
                Before {
                    agent_id: b"agent".to_vec(),
                }
            );
        }
        let read = Agent::decode(agent.encode_to_vec().as_slice()).unwrap();
        assert_eq!(
            experimental::WORKSPACE.get(&read.experimental),
            Some(workspace)
        );
        // The map encodes in key order, so a row encodes the same each time.
        assert_eq!(read.encode_to_vec(), agent.encode_to_vec());
    }

    /// The reviews experiment keeps one entry on an agent's row and one on
    /// a sent review's attachment, under the same version, and each comes
    /// back whole through its message's encoding.
    #[test]
    fn the_review_entries_round_trip_through_a_row_and_an_attachment() {
        assert_eq!(experimental::REVIEW_ROW.version(), "reviews/1");
        assert_eq!(experimental::SENT_REVIEW.version(), "reviews/1");
        let entry = experimental::ReviewRowEntry {
            drafts: 3,
            counter: 41,
            moved: true,
            review_id: b"review".to_vec(),
        };
        let mut agent = Agent {
            agent_id: b"agent".to_vec(),
            ..Default::default()
        };
        experimental::REVIEW_ROW.put(&mut agent.experimental, &entry);
        let read = Agent::decode(agent.encode_to_vec().as_slice()).unwrap();
        assert_eq!(
            experimental::REVIEW_ROW.get(&read.experimental),
            Some(entry)
        );

        let sent = experimental::SentReview {
            review_id: b"review".to_vec(),
            round: 2,
            snapshot: "4f2a".into(),
            base_commit: "9c1e".into(),
            comments: vec![
                experimental::ReviewSentComment {
                    id: b"first".to_vec(),
                    revision: 1,
                    anchor: Some(experimental::ReviewAnchor {
                        commit: "4f2a".into(),
                        path: "src/store.rs".into(),
                        lines: Some(experimental::ReviewLineRange { start: 3, end: 4 }),
                    }),
                },
                experimental::ReviewSentComment {
                    id: b"second".to_vec(),
                    revision: 3,
                    anchor: None,
                },
            ],
        };
        let mut attachment = Attachment {
            of: Some(attachment::Of::Text(InlineText {
                name: "review".into(),
                text: "Two comments.".into(),
            })),
            ..Default::default()
        };
        experimental::SENT_REVIEW.put(&mut attachment.experimental, &sent);
        let read = Attachment::decode(attachment.encode_to_vec().as_slice()).unwrap();
        assert_eq!(read, attachment);
        assert_eq!(
            experimental::SENT_REVIEW.get(&read.experimental),
            Some(sent)
        );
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
