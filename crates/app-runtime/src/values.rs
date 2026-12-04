//! The values the phone bridge carries that are not views of one model:
//! what a host asks for and what an act came to. Like the views, they cross
//! as JSON and their Swift mirrors are generated from these definitions.

use std::net::SocketAddr;
use std::path::PathBuf;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ui_state::{AgentKey, Connection, InputState, Key, PhaseView, Refusal};
use ui_view::{
    AskCard, ChatAgents, Comparison, ComposerView, ContextView, ControlsSummary, FleetView,
    FormValue, HostGroup, OnboardingView, Overview, PLACEHOLDER, QuestionResponse, QueuedRow,
    Reach, RefusedPrompt, Repository, ReviewAnchor, ReviewChip, ReviewContextAsk, ReviewPage,
    ReviewView, Row, SentPrompt, SentReviewRef, SettingChange, SettingsView, SetupStep, SignInView,
    Splice,
};
use wire::{BlobRef, Platform, RouteKind};

/// What an embedded runtime starts from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct StartConfig {
    /// The installation's directory: identity, trust, the store and reports.
    pub data_dir: PathBuf,
    /// What this device calls itself to the machines it pairs with.
    pub device_name: String,
    /// The runtime's own log, which a dump includes.
    #[serde(default)]
    pub log_path: Option<PathBuf>,
    /// Discovery candidates are listed only when their scope equals this.
    #[serde(default)]
    pub discovery_scope: String,
    /// Listen for and dial direct links on the local network.
    #[serde(default = "yes")]
    pub lan: bool,
    /// Where direct links listen, instead of every interface. Only a
    /// driving build reads it, to keep a simulator run on loopback.
    #[serde(default)]
    pub lan_bind: Option<SocketAddr>,
    /// Dial the relay's TCP carrier here in plaintext, instead of where the
    /// account service names it. Only a driving build reads it, to reach a
    /// served test relay.
    #[serde(default)]
    pub relay_tcp: Option<SocketAddr>,
    /// Dial the relay's QUIC carrier here, instead of where the account
    /// service names it, trusting `relay_root`. Only a driving build reads
    /// it, to reach a served test relay the way a phone reaches the cloud.
    #[serde(default)]
    pub relay_quic: Option<SocketAddr>,
    /// The served relay's self-signed certificate, DER as hex.
    #[serde(default)]
    pub relay_root: Option<String>,
    /// Whether a published build sends product analytics, as the person
    /// set it in the app's settings.
    #[serde(default = "yes")]
    pub telemetry: bool,
    /// Whether the dumps a check asks for are sent to the account the
    /// profile is signed in to, as the person set it in the app's settings.
    #[serde(default)]
    pub auto_reports: bool,
}

/// How a desktop app attaches to amux on this machine, which it does not
/// host: the daemon's profiles and agents, reached over its sockets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AttachConfig {
    /// The installation's config file; none is the default one, which is
    /// what every app uses outside tests.
    #[serde(default)]
    pub config: Option<PathBuf>,
}

/// What a desktop app asks of the installer before it attaches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct InstallOptions {
    /// The installation's config file; none is the default one.
    #[serde(default)]
    pub config: Option<PathBuf>,
}

/// What the installer found or did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum Installed {
    /// amux was already answering; nothing was touched.
    Running,
    /// amux was installed but stopped, and is now started.
    Started,
    /// amux was downloaded from the stable channel, set up and started.
    Installed { version: String },
}

/// What a desktop app asks when it looks for a newer version of itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct UpdateCheck {
    /// The installation config whose `releases_url` and `channel` name the
    /// app's feed; none is the default one.
    #[serde(default)]
    pub config: Option<PathBuf>,
    /// The running app's version.
    pub current: String,
    /// Where updates are staged; a directory the app keeps for nothing else.
    pub dir: PathBuf,
}

/// A newer version of the app, unpacked and ready to replace the running
/// one when it quits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AppUpdate {
    pub version: String,
    /// The staged app bundle.
    pub app: PathBuf,
}

/// Where a person's report went: written on the device, and sent to their
/// account when the profile is signed in to one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ReportSent {
    /// The report's directory on the device.
    pub report_path: String,
    /// The account service's id for it; empty when it was not sent.
    pub id: String,
    pub received_at_ms: i64,
    /// Why it was not sent, in words to show; empty when it was.
    pub not_sent: String,
}

fn yes() -> bool {
    true
}

/// What moved in an open chat since the host last heard: each field only
/// when it moved.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ChatDelta {
    /// The chat's id within its fleet.
    pub chat: u64,
    pub keys: Option<KeysMoved>,
    /// The rows of every id a splice inserts or a reload hands over, and of
    /// those that changed among the ids the host held: the host holds a row
    /// for every id and reads none as it draws.
    pub rows: Vec<Row>,
    pub frame: Option<ChatFrame>,
    pub ask: Option<AskMoved>,
    pub overview: Option<Overview>,
    pub settings: Option<SettingsView>,
    /// How each agent the held rows open stands, from the fleet, and what
    /// each group of them comes to: a row that opens an agent draws its
    /// state from here, since the fleet moving changes no row.
    pub agents: Option<ChatAgents>,
    /// The review page open on the chat, whole, when it moved: the rows an
    /// anchor's indices count are those of the page handed over last.
    pub review: Option<ReviewPage>,
    /// The draft this device kept for the agent, once, when it has been
    /// read: the chat opens without waiting for it, and the host puts it
    /// back if nothing has been typed meanwhile.
    pub kept_draft: Option<Draft>,
}

/// How the feed's row ids moved. An id never changes and rows never trade
/// places, but a turn opening, folding or filling in changes the middle of
/// the sequence, so it moves by splices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum KeysMoved {
    /// Every key may be new: the whole window, oldest first.
    Reload(Vec<Key>),
    /// The rows moved: each splice, top first, takes the rows `removed`
    /// out after the row `after` (None: at the top) and puts `inserted` in
    /// their place. Rows both feeds hold never trade places.
    Splices(Vec<Splice>),
}

/// The head ask moved: the card waiting now, if any.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AskMoved {
    pub card: Option<AskCard>,
}

/// Everything around a chat's rows that a screen draws at once.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ChatFrame {
    pub agent: AgentKey,
    pub name: String,
    /// The program it runs, as its host names it.
    pub provider: ProviderLabel,
    /// What it can do: which controls its chat offers.
    pub capabilities: Capabilities,
    pub phase: PhaseView,
    /// Structured exit standing when `phase` is `Exited` (resolves `Failed >
    /// Settled > Finished > Stopped` once in Rust).
    pub exit: Option<ui_view::AgentExit>,
    pub composer: ComposerView,
    /// The model, effort in force, and a permission or mode other than the
    /// normal one, as the composer says them.
    pub controls: ControlsSummary,
    /// The agent's branch and change totals as of its last turn end; None
    /// outside a repository.
    pub git: Option<wire::Git>,
    pub context: Option<ContextView>,
    /// Only a problem; a notice above the composer, which still sends.
    pub sign_in: Option<SignInView>,
    pub connection: Connection,
    /// The rows are current with the agent's host.
    pub caught_up: bool,
    /// Older rows exist below the held window.
    pub has_older: bool,
    /// Rows arrived above the window while the reader is in history: the
    /// new-activity affordance shows from this.
    pub arrivals_held: bool,
    pub queue: Vec<QueuedRow>,
    /// This client's prompts on their way: at the feed's end or in the
    /// queue, sending or perhaps never arrived.
    pub underway: Vec<SentPrompt>,
    /// This client's prompts the agent refused, until the person takes
    /// their words back into the composer.
    pub refused: Vec<RefusedPrompt>,
    /// The input answering the head ask, which a card that was not
    /// confirmed resends or discards.
    pub ask_input: Option<Vec<u8>>,
    /// The runtime no longer serves this chat: the agent is gone.
    pub ended: Option<String>,
    /// The chip the composer shows while the agent's review holds drafts,
    /// from the review's entry on the agent's row.
    pub review_chip: Option<ReviewChip>,
}

/// A prompt as the composer holds it: runs of words and attachments in
/// reading order.
///
/// A prompt on the wire is text with one placeholder per attachment, and
/// an attachment whose placeholder is missing never reaches the model. A
/// draft holds its attachments in place among its words instead, so it
/// cannot be built with the two out of step; the placeholders are written
/// only when it is sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Draft {
    pub parts: Vec<DraftPart>,
}

/// One run of a draft's words, or one attachment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum DraftPart {
    Text(String),
    Attachment(DraftAttachment),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum DraftAttachment {
    /// Stored with put_blob first.
    Image(BlobRef),
    File(BlobRef),
    Text {
        name: String,
        text: String,
    },
    /// Comments on a web page, whose screenshots were stored with put_blob
    /// first.
    Page(wire::PageReview),
}

impl DraftAttachment {
    pub fn to_wire(&self) -> wire::Attachment {
        use wire::attachment::Of;
        let of = match self {
            DraftAttachment::Image(blob) => Of::Image(blob.clone()),
            DraftAttachment::File(blob) => Of::File(blob.clone()),
            DraftAttachment::Text { name, text } => Of::Text(wire::InlineText {
                name: name.clone(),
                text: text.clone(),
            }),
            DraftAttachment::Page(page) => Of::Page(page.clone()),
        };
        wire::Attachment {
            of: Some(of),
            ..Default::default()
        }
    }

    /// The draft's form of an attachment a prompt carried; None for one
    /// with nothing in it.
    pub fn from_wire(attachment: &wire::Attachment) -> Option<DraftAttachment> {
        use wire::attachment::Of;
        Some(match attachment.of.as_ref()? {
            Of::Image(blob) => DraftAttachment::Image(blob.clone()),
            Of::File(blob) => DraftAttachment::File(blob.clone()),
            // A sent review names exactly the comments its text holds, and
            // only that entry lets the agent's host mark them sent; a draft
            // cannot carry the entry, so it does not carry the review. The
            // comments are still drafts on the review until a send of it
            // is accepted.
            Of::Text(_) if ui_view::sent_review::entry(attachment).is_some() => return None,
            Of::Text(inline) => DraftAttachment::Text {
                name: inline.name.clone(),
                text: inline.text.clone(),
            },
            Of::Page(page) => DraftAttachment::Page(page.clone()),
        })
    }
}

impl Draft {
    /// A draft of words alone.
    pub fn words(text: impl Into<String>) -> Draft {
        Draft {
            parts: vec![DraftPart::Text(text.into())],
        }
    }

    /// The prompt as it is sent: the words with a placeholder at each
    /// attachment's place, and the attachments in that order.
    pub fn to_prompt(&self) -> (String, Vec<wire::Attachment>) {
        let mut text = String::new();
        let mut attachments = Vec::new();
        for part in &self.parts {
            match part {
                DraftPart::Text(words) => text.push_str(words),
                DraftPart::Attachment(attachment) => {
                    text.push(PLACEHOLDER);
                    attachments.push(attachment.to_wire());
                }
            }
        }
        (text, attachments)
    }

    /// A prompt read back into a draft. Each placeholder is the next
    /// attachment, as a row draws it: one with no attachment left, or whose
    /// attachment a draft does not carry, is dropped, and attachments with
    /// no placeholder follow the words.
    fn of(text: &str, attachments: &[wire::Attachment]) -> Draft {
        let mut parts = Vec::new();
        let mut attachments = attachments.iter().map(DraftAttachment::from_wire);
        for (index, words) in text.split(PLACEHOLDER).enumerate() {
            if index > 0
                && let Some(Some(attachment)) = attachments.next()
            {
                parts.push(DraftPart::Attachment(attachment));
            }
            if !words.is_empty() {
                parts.push(DraftPart::Text(words.to_owned()));
            }
        }
        parts.extend(attachments.flatten().map(DraftPart::Attachment));
        Draft { parts }
    }

    /// A draft as this device's daemon kept it.
    pub fn kept(draft: &wire::Draft) -> Draft {
        Draft::of(&draft.text, &draft.attachments)
    }

    /// A queued prompt as a draft: its words and every attachment.
    pub fn from_queued(entry: &wire::QueuedInput) -> Draft {
        Draft::of(&entry.text, &entry.attachments)
    }

    /// A prompt this client sent, as a draft.
    pub fn from_sent(sent: &ui_state::SentInput) -> Option<Draft> {
        match &sent.what {
            ui_state::InputWhat::Prompt { text, attachments } => Some(Draft::of(text, attachments)),
            _ => None,
        }
    }
}

/// What became of a prompt: its id, and its state as the chat shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SendOutcome {
    pub input_id: Vec<u8>,
    pub state: InputState,
}

/// What the client did with a draft that names a command it runs itself
/// (`/model`, `/effort`, `/rename`), or one the agent does not run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum CommandOutcome {
    /// Not a command the client runs: send the draft as typed.
    Send,
    /// A bare `/model` or `/effort`: open amux's own picker for it.
    Pick(ui_view::ClientCommand),
    /// A bare `/rename`: ask for the agent's new name.
    AskName,
    /// A setting set or the agent renamed, or how that failed.
    Acted(ActOutcome),
    /// The agent does not run this command, and it was not sent: Codex
    /// runs only the commands amux implements for it. `offered` is what it
    /// does run; `hint` is the mention to type when the name is a skill.
    Refused {
        command: String,
        offered: Vec<String>,
        hint: Option<String>,
    },
    /// The command names a model or effort the agent does not offer.
    Unknown {
        command: ui_view::ClientCommand,
        value: String,
        offered: Vec<String>,
    },
}

/// What an act on a chat came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ActOutcome {
    Done,
    /// The agent or its host refused it.
    Rejected(Refusal),
    /// The connection dropped before the agent answered.
    NotConfirmed,
    /// The call did not reach the agent.
    Failed(String),
}

/// What asking for older rows came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum PageOutcome {
    Arrived(u32),
    /// Older history is held only by the agent's host, which cannot be
    /// reached; never an empty page.
    OriginUnreachable,
    Failed(String),
}

/// A host in the fleet as a screen lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct HostView {
    pub host_id: Vec<u8>,
    pub name: String,
    /// This device.
    pub local: bool,
    pub trusted: bool,
    /// Not paired: found nearby, or announced by the relay or a paired host.
    pub candidate: bool,
    /// How this device reaches it now, and over which route.
    pub reach: Reach,
    /// How a device list words its route and where it lists it.
    pub group: HostGroup,
    /// How many links to it this device has read come up: one more each
    /// time it reads the host linked after reading it otherwise. Two
    /// listings that read it linked with the same count read the same
    /// link, however many listings went by unread in between.
    pub link: u64,
    /// The operating system it runs, when it said.
    pub platform: Option<Platform>,
    pub version: Option<String>,
    pub last_dial_error: Option<String>,
    /// Where discovery found it; what pairing dials.
    pub addrs: Vec<String>,
    /// For a candidate no address reaches: the paired host announcing it,
    /// which carries a pairing on any plan.
    pub through: Option<String>,
    /// For a candidate: only the cloud relay reaches it, which carries a
    /// pairing only on a paid plan.
    pub relay_only: bool,
    /// For a candidate: its network advertisement says a pairing window is
    /// open on it, so a PIN can work now.
    pub pairing_open: bool,
    /// Whether it is signed in to an account: for this device, the account
    /// its profile is bound to, None while it was never bound; for another
    /// host, as its link handshake said, None until it has said.
    pub signed_in: Option<bool>,
    /// This device's copy of the host's agents has caught up with the host
    /// on a live stream: what the fleet shows for it is what it lists now.
    /// Always true for this device.
    pub current: bool,
    /// The agent programs the host offers, in its order: Claude and Codex
    /// once it has said anything, then each other agent it has asked,
    /// a person's own among them.
    pub providers: Vec<HostProvider>,
}

/// An agent program a host offers, as a new-agent screen lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct HostProvider {
    /// What it is named by: what a new agent and the host's catalogue ask
    /// for.
    pub provider: String,
    /// What people call it, as the host names it ("Claude", "OpenCode", the
    /// name a person gave their own); its id when the host gives none.
    pub name: String,
    /// What a person does to sign in to it, in its own words; empty when
    /// the host knows none.
    pub sign_in_hint: String,
    /// The program's version as the host last read it; empty where it gave
    /// none.
    pub version: String,
    /// Whether it is signed in on the host; None until the host has asked it.
    pub signed_in: Option<bool>,
    /// What an agent of it started there now can do.
    pub capabilities: Capabilities,
}

impl From<&wire::ProviderOnHost> for HostProvider {
    fn from(offer: &wire::ProviderOnHost) -> Self {
        let descriptor = offer.descriptor.clone().unwrap_or_default();
        HostProvider {
            provider: offer.provider.clone(),
            name: offer.name().to_owned(),
            sign_in_hint: descriptor.sign_in_hint,
            version: descriptor.version,
            signed_in: offer.signed_in(),
            capabilities: offer.capabilities.unwrap_or_default().into(),
        }
    }
}

/// How a chat names the program its agent runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ProviderLabel {
    /// Its id ("claude", "opencode", one a person chose).
    pub provider: String,
    /// What people call it, as the agent's host names it; the id while the
    /// host has not said.
    pub name: String,
}

/// What an agent can do, which decides the controls a client offers it.
/// False is the safe reading of each: a control left out is all it costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Capabilities {
    /// One background job can be stopped on its own.
    pub stops_job: bool,
    /// Once it has exited, it can be resumed.
    pub resumable: bool,
    /// A queued prompt can be sent into its running turn.
    pub sends_now: bool,
    /// A prompt may carry images.
    pub images: bool,
    /// A slash command it does not list goes to it as typed.
    pub passes_unknown_commands: bool,
}

impl From<wire::AgentCapabilities> for Capabilities {
    fn from(can: wire::AgentCapabilities) -> Self {
        Capabilities {
            stops_job: can.stops_job,
            resumable: can.resumable,
            sends_now: can.sends_now,
            images: can.images,
            passes_unknown_commands: can.passes_unknown_commands,
        }
    }
}

/// What moved in a profile's fleet since the host last heard: each field
/// only when it moved.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct FleetDelta {
    /// Home's sections.
    pub view: Option<FleetView>,
    /// Every host, this device first: whenever the host list moved, even
    /// where no view of a host did.
    pub hosts: Option<Vec<HostView>>,
}

/// Pairing with a machine: the PIN its person reads out, or the link its
/// QR code carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum PairRequest {
    Pin {
        /// Empty when pairing by address alone.
        #[serde(default)]
        host_id: Vec<u8>,
        pin: String,
        /// Where to dial it.
        addrs: Vec<String>,
    },
    Link(String),
}

/// An agent to start on a host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct NewAgent {
    pub host_id: Vec<u8>,
    /// The agent program to start, by the id the host's entry lists it by;
    /// the host's entry says which kind of agent that starts.
    pub provider: String,
    pub cwd: String,
    pub name: String,
    /// The provider's model, effort, permission and mode, by their values
    /// in the host's catalogue; the host's default for each one absent, and
    /// for a mode, the agent's own. One the provider takes no pick of at
    /// start is not sent.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub permission: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    /// Start it in a worktree of its own, made from the folder's repository.
    #[serde(default)]
    pub new_worktree: bool,
}

/// A directory a host offers to start an agent in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Directory {
    pub path: String,
    pub name: String,
    /// The repository it is a checkout of, marked as the agents in any
    /// checkout of it are: by its remote where the host says it, else by
    /// its path.
    pub repository: Option<Repository>,
}

/// What a host offers to start an agent in: where agents ran lately and the
/// repositories its person chose.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Directories {
    pub recent: Vec<Directory>,
    pub repositories: Vec<Directory>,
    /// Where Claude Code and Codex ran lately on the host, outside amux.
    #[serde(default)]
    pub history: Vec<Directory>,
}

/// A request on an open chat that answers at once (`amux_session_request`),
/// as `{"Ok": answer}` or `{"Err": reason}`; each case says its answer.
/// Inputs are named by their id's bytes and attachments by their hash's.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ChatRequest {
    /// The chat whole, for a model opening on it: every key, the frame and
    /// the views around it. No step hands over a delta of the chat before
    /// this; every one after says what moved since. A `ChatDelta`.
    Opening,
    /// Whether the reader is at the newest row (true) or has scrolled into
    /// history (false); a chat opens following. Null.
    Follow(bool),
    /// The draft this device kept for the agent when the chat opened: a
    /// `Draft`, or null.
    KeptDraft,
    /// Keeps a draft with this device's daemon as it now stands, so it
    /// outlives the chat and the app; an empty one is forgotten. Null.
    KeepDraft(Draft),
    /// The rows for these keys, in order, skipping keys not held, each run
    /// folded to its newest step unless `ToggleRun` opened it: for a row
    /// drawn for the first time, or after a reload. `[Row]`.
    RowsFor(Vec<Key>),
    /// Opens or closes the run the row named belongs to; the next step hands
    /// over its rows drawn so. An open run stays open as it grows, as older
    /// steps page in and as the window trims it. Null.
    ToggleRun(Key),
    /// Opens or closes the group of calls that opened agents the row named
    /// belongs to ("3 subagents"); the next step hands over its rows drawn
    /// so. Opening a row's agent is a gesture apart: a chat opened on the
    /// agent the delta's `agents` names for the row's `opens`. Null.
    ToggleGroup(Key),
    /// Opens or closes a finished turn by its id, as its `TurnLine` row
    /// names it: the line reads open at once, and a turn whose work is not
    /// held is read in behind, its rows spliced in under the line in later
    /// steps. Null.
    ToggleTurn(u64),
    /// A queued or sent prompt, by its input id, as the `Draft` it came
    /// from, its words and every attachment whole, or null: what a withdraw
    /// or an edit puts back in the composer.
    DraftOf(Vec<u8>),
    /// Forgets a not-confirmed input, by its id. Null.
    Discard(Vec<u8>),
    /// Why an attachment of `size` bytes would be refused before anything
    /// of it is read or stored (too large, or a kind the agent takes none
    /// of), in words naming the file, or null when it may go.
    AttachmentRefusal {
        name: String,
        mime: String,
        size: u64,
    },
    /// Whether fetching an attachment's bytes failed, by its hash: a bool.
    BlobFailed(Vec<u8>),
    /// Fetches an attachment's bytes again, by its hash, after a failure;
    /// the rows that show it change when it lands. Null.
    FetchBlob(Vec<u8>),
    /// A choice on the review page: a view switched to, a file folded or
    /// opened, an outdated comment opened or folded. The next step hands
    /// over the page drawn so; with no page open nothing happens. Null.
    ChooseInReview(ReviewChoice),
    /// The review page open on the chat, for a model opening on a page
    /// already open: a `ReviewPage`, or null with none open. It is the page
    /// handed over from then, which `ReviewAnchor` counts rows of.
    ReviewPage,
    /// Where a comment on a selection of the page's rows goes: the rows from
    /// index `from` to `to`, in either order, of the page handed over last,
    /// as a `ReviewAnchor` for a `Comment` change, or null for a selection
    /// with no line, across files, or with no page open.
    ReviewAnchor { from: u32, to: u32 },
    /// Closes the review page open on the chat: it stops following the
    /// agent's row, and no delta carries it again. Its acts in flight are
    /// answered all the same. Null.
    CloseReview,
}

/// A request on an open chat whose answer comes back from a later step
/// (`amux_session_act`): the call returns a ticket at once, and the step
/// hands over `{"Ok": answer}` or `{"Err": reason}` under it, after what the
/// act moved in the chat. A `SendOutcome` for `Send` and `SendWithReview`,
/// a `CommandOutcome` for `Command`, a `SendOutcome` or null for `Resend`, a
/// `PageOutcome` for `PageOlder` and an `ActOutcome` for the rest of the
/// chat's own acts; the overview's and the review's say theirs.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ChatAct {
    Send(Draft),
    /// Sends the draft with the review's drafts after its words, as the
    /// review's text attachment naming exactly those comments: the round
    /// closes when the agent's host accepts the message. Answers
    /// `{"Ok": SendOutcome}`, or `{"Err": ..}` without sending when the
    /// review cannot be read or holds no drafts.
    SendWithReview(Draft),
    /// A draft that names a command the client handles itself (`/model`,
    /// `/effort`, `/rename`) or one the agent does not run; the outcome's
    /// `Send` says to send it as typed.
    Command(Draft),
    /// Answers the head ask, named by its key, with the choice at `choice`
    /// on its card; `note` goes back with a choice that takes one.
    Answer {
        ask: String,
        choice: u32,
        note: String,
    },
    /// Submits the head form ask with one value per field, in the form's
    /// order; the shared view checks and encodes them.
    AnswerForm {
        ask: String,
        values: Vec<FormValue>,
    },
    /// Answers the head question ask with one response per question.
    AnswerQuestions {
        ask: String,
        responses: Vec<QuestionResponse>,
    },
    /// Replies to the head question ask in the person's own words instead,
    /// with what they had answered so far.
    ReplyInstead {
        ask: String,
        reply: String,
        so_far: Vec<QuestionResponse>,
    },
    /// A pick from the settings view.
    ChangeSetting(SettingChange),
    /// Takes a queued prompt, by input id, back out of the queue.
    Withdraw(Vec<u8>),
    /// Steers a queued prompt into the running turn.
    SendNow(Vec<u8>),
    /// Sends a not-confirmed input again under a new id.
    Resend(Vec<u8>),
    /// Stops the agent's turn; the agent stays.
    Interrupt,
    /// Stops one background job by the key its `JobStop` gives: a job in
    /// the overview, or a provider subagent's own, which its composer's
    /// `Native` mode offers.
    StopJob(String),
    /// The exited composer's one tap: resumes the agent with the draft as
    /// its first prompt; on anything but Done the draft stays the
    /// composer's.
    Resume(Draft),
    /// A page of older outline entries, below the oldest held, of the
    /// session's page size.
    PageOlder,
    /// The files changed for a comparison, as the agent's host lists them
    /// when the overview opens: an `Overview`.
    OpenOverview(Comparison),
    /// Opens the agent's review page on the chat, or opens the open page's
    /// review again: `base_branch` (none keeps the review's) picks its base
    /// anew, and `refresh` takes a snapshot even with drafts, moving them
    /// onto it. From then the chat's deltas carry the page whole whenever
    /// it moved, until `CloseReview`, and the page says too what the open
    /// learned. A `ReviewOutcome`.
    OpenReview {
        base_branch: Option<String>,
        refresh: bool,
    },
    /// Fetches file bodies for the view the page shows, those on screen
    /// first, or with none named every file the page lists in `to_fetch`.
    /// The page moves as each batch lands; a `ReviewOutcome` once all have.
    ReviewFiles(Vec<String>),
    /// Loads more context, one of a gap's asks; the gap draws as loading
    /// until the lines arrive. A `ReviewOutcome`.
    ReviewContext(ReviewContextAsk),
    /// Changes the review at the agent's host, all the changes or none;
    /// with no page open too, as the chip's discard does. A
    /// `ReviewOutcome`.
    EditReview(Vec<ReviewChange>),
    /// Opens the round a review sent into the chat closed, by the reference
    /// its attachment draws with: the round's `ReviewPage`, its whole diff
    /// and the comments it sent, read from the agent's host (or with the
    /// host out of reach, from what was loaded, saying so: with none of it
    /// loaded, a page with no header and only that banner), or null when the
    /// message closed no round or the host no longer holds it, and the chip
    /// shows its text instead. It opens no page on the chat and moves none
    /// open there.
    ReviewRound(SentReviewRef),
}

/// A request that needs no handle (`amux_request`): one of the shared rules
/// applied to values the app already holds, or a desktop app's installer.
/// It answers at once, as `{"Ok": answer}` or `{"Err": reason}`; each case
/// says its answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum StatelessRequest {
    /// Why a name cannot name an agent, the rule every host holds a create
    /// or a rename to: an `AgentNameProblem`, or null when it can.
    AgentNameProblem(String),
    /// A new agent's pickers from a host's catalogue and what is chosen so
    /// far: a `SettingsView`.
    NewAgentSettings {
        catalogue: wire::Catalogue,
        chosen: ui_view::NewAgentChoices,
    },
    /// What is chosen for a new agent after a pick, with the rules a pick
    /// carries (another model starts at its default effort, and so on): a
    /// `NewAgentChoices`.
    NewAgentPick {
        catalogue: wire::Catalogue,
        chosen: ui_view::NewAgentChoices,
        pick: ui_view::NewAgentPick,
    },
    /// The step a run of setting up shows after `after` (from the start
    /// when none): the next one still needed and, when the person came back
    /// to finish, the next one skipped too. A `SetupStep`, or null when the
    /// run is over.
    OnboardingNext {
        onboarding: OnboardingState,
        after: Option<SetupStep>,
        finishing: bool,
    },
    /// Each field's problem with the values entered, in the form's order:
    /// `[FormProblem]`, empty when the form can be submitted.
    FormProblems {
        fields: Vec<ui_view::FormField>,
        values: Vec<FormValue>,
    },
    /// Initializes an ask card's interactive draft and derived view state: an
    /// `AskTransition`.
    AskInit {
        spec: ui_view::AskSpec,
        kept: Option<ui_view::AskDraft>,
        #[serde(default)]
        preselect_recommended: bool,
    },
    /// Applies one interactive event to an ask card's draft, returning the
    /// next draft, derived view state, and optional submission intent: an
    /// `AskTransition`.
    AskReduce {
        spec: ui_view::AskSpec,
        draft: ui_view::AskDraft,
        event: ui_view::AskEvent,
    },
    /// The agent's commands matching the word a draft ends in, each with
    /// the draft it leaves once picked: `[CommandMatch]`.
    CommandMatches {
        commands: Vec<ui_view::CommandView>,
        draft: String,
    },
    /// A fenced block of an agent's markdown coloured by kind of token: the
    /// code, the fence's info string (its first word names the language),
    /// and whether it is the block still being written, the last of a
    /// message still streaming. A `HighlightedCode`; one not `settled` is
    /// drawn as it is and asked for again within a tenth of a second.
    /// Finished code is kept by content, so asking again costs a lookup.
    HighlightBlock {
        code: String,
        info: String,
        streaming: bool,
    },
    /// One file's hunks, as an edit ask's card carries them, each coloured
    /// as a fragment of its own as the file at `path` is: a
    /// `HighlightedCode` with one line for each of the hunks' lines.
    HighlightPatch {
        path: String,
        hunks: Vec<ui_view::PatchHunk>,
    },
    /// Whether text arriving in a draft in one paste joins it as one text
    /// attachment rather than as words: a bool.
    PastesAsAttachment(String),
    /// The most an attachment may hold, in bytes: a number.
    AttachmentLimit,
    /// A desktop app's first request: makes sure amux is installed and
    /// answering, installing the app's own copy or a checked download when
    /// it is missing, and starting it. An `Installed`. It blocks for as
    /// long as that takes, so it is made off the main thread.
    Install(InstallOptions),
    /// Looks for a newer version of the Mac app in the feed beside amux's
    /// own: an `AppUpdate` once that version is downloaded, checked and
    /// unpacked, or null when the running app is current. It blocks for as
    /// long as the download takes, so it is made off the main thread.
    CheckForUpdate(UpdateCheck),
    /// A call on the account service: an `AccountReply`. It blocks until
    /// the service answers, so it is made off the main thread.
    Account(AccountRequest),
    /// Where a subscription bought through a store is stopped: that store's
    /// own page, or null for one bought on the web, which only a one-time
    /// link into the billing provider's portal stops.
    SubscriptionsPage(PurchaseSource),
}

/// A request on the runtime that answers at once (`amux_runtime_request`),
/// as `{"Ok": answer}` or `{"Err": reason}`; each case says its answer.
/// Profiles are named by their id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum RuntimeRequest {
    /// Keeps a source open for every listed agent of the profile in front
    /// of somebody, and only for the chats that open on every other
    /// profile; none, for the app in the background, lists none. Null.
    ListSources { profile: Option<String> },
    /// Whether every listed agent of a profile keeps a source open: a bool.
    SourcePolicyListed { profile: String },
    /// The whole set of machines the platform found on the local network,
    /// handed to every profile. Null.
    Discovered(Vec<Found>),
    /// The app's Share Usage setting moved; off holds back what is waiting
    /// too. Null.
    SetTelemetry(bool),
    /// The app's Send Automatic Reports setting moved: whether a report one
    /// of amux's checks takes is sent to the account on its own. Null.
    SetAutoReports(bool),
    /// Records what only the app sees (the paywall opening, a purchase
    /// starting) on the profile it concerns, or on every profile with none.
    /// Null.
    Record {
        profile: Option<String>,
        event: UsageEvent,
    },
    /// Cancels the device sign-in in flight, closing the daemon's stream so
    /// its polling stops; the sign-in's act answers that it was cancelled.
    /// Null.
    CancelSignIn,
}

/// A request on the runtime whose answer comes back from a later step
/// (`amux_runtime_act`): the call returns a ticket at once, and the step
/// hands over `{"Ok": answer}` or `{"Err": reason}` under it, after what the
/// act moved. Each case says its answer. Profiles are named by their id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum RuntimeAct {
    /// A profile nobody has signed in on: its `ProfileView`.
    CreateProfile,
    /// Deletes a profile: its key, the machines it trusts and its store.
    /// The installation keeps at least one; close it first. Null.
    DeleteProfile { profile: String },
    /// Binds a profile to an account with the opaque session token a
    /// sign-in obtained from the account service at `cloud_url`; the relay
    /// link comes up from there. A named profile is adopted even when it
    /// paired machines before; none lets the registry pick the account's
    /// own profile, else one that holds nothing, else a new one. Its
    /// `ProfileView`.
    Bind {
        profile: Option<String>,
        cloud_url: String,
        session_token: String,
    },
    /// Signs in through the daemon's device flow. The browser approval code
    /// comes in a step's `sign_in_code`, under this act's ticket; the
    /// answer is the signed-in `ProfileView`. A new sign-in cancels the one
    /// in flight.
    SignIn {
        profile: Option<String>,
        cloud_url: Option<String>,
    },
    /// Signs a profile out of its account; it stays tied to the account.
    /// Its `ProfileView`.
    SignOut { profile: String },
    /// Every profile whose trust store holds a host, by the host's id,
    /// oldest first: `[String]`, profile ids.
    TrustingProfiles { host_id: Vec<u8> },
    /// Opens pairing mode on a profile: the link its QR code would carry.
    /// Only a driving build offers one, so tests can pair two profiles.
    OfferPairing { profile: String },
    /// A bearer for a profile's account service, from its stored session
    /// token, without a network call: a `Bearer`.
    AccessToken { profile: String },
    /// A profile's host id, which a notification for it is addressed to:
    /// the id's bytes.
    HostId { profile: String },
    /// Says whether a profile wants notifications: the public key they are
    /// sealed to, or none to take the wish back. Nothing keeps it, so the
    /// app says it at every start. Null.
    WantNotifications {
        profile: String,
        key: Option<Vec<u8>>,
    },
    /// Asks the account service what a profile's account buys now, over its
    /// relay link, so a purchase lifts the relay's tier at once. Null.
    RefreshEntitlement { profile: String },
    /// The installation's everyday settings: a `MachineSettings`.
    Settings,
    /// Changes the installation's settings, each in force at once: the
    /// `MachineSettings` the change left.
    UpdateSettings(SettingsChange),
    /// A one-time link that signs the browser in to a profile's account and
    /// opens `path` on its account service (`/offer` after a sign-in on
    /// this computer): the link, or an error for a profile signed out.
    WebSignInLink { profile: String, path: String },
}

/// A request on an open profile or its fleet that answers at once
/// (`amux_profile_request`), as `{"Ok": answer}` or `{"Err": reason}`; each
/// case says its answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ProfileRequest {
    /// The fleet whole: home's sections, each family placed by its loudest
    /// member, with the members of the families `ToggleFamily` opened listed
    /// under their heads, narrowed by the last `Filter`; and every host,
    /// this device first. Every step after it hands over what moved since.
    /// A `FleetDelta`.
    FleetOpening,
    /// Lists a family's members under its head, or folds them away again;
    /// the next step hands over the list as it then stands. Null.
    ToggleFamily(AgentKey),
    /// Narrows home's list to what a filter keeps (the default keeps every
    /// agent); the next step hands over the list as it then stands. Null.
    Filter(ui_view::FleetFilter),
    /// One agent's card, whether or not home lists it as a row (a folded
    /// family's members have cards too): a `FleetCard`, or null for an
    /// agent the fleet does not hold.
    Card(AgentKey),
    /// The family around an agent's chat, its parent and its children: a
    /// `FamilyHeader`, or null.
    Family(AgentKey),
    /// What settling an agent costs, by the shared rule: whether to ask
    /// first and what to say. A `SettleWarning`, or null for an agent the
    /// fleet does not hold.
    SettleWarning(AgentKey),
    /// The app leaving (false) or returning to (true) the foreground: every
    /// agent's stream closes, or reopens, and open chats catch up when it
    /// does. Null.
    SetForeground(bool),
    /// The hosts, by their id's bytes, the app is still dialling since it
    /// last came to the foreground and has not heard fail, replacing what it
    /// said before: each lists as `HostGroup::Connecting` while it is out of
    /// reach for no known reason. Sent whenever the set changes; the next
    /// step hands over the hosts as they then stand. Null.
    Dialling(Vec<Vec<u8>>),
    /// Follows the profile's setting up: the next step hands over the steps
    /// as the daemon keeps them, and every step after one that moved them
    /// does, until the profile closes. Following twice changes nothing.
    /// Null.
    WatchOnboarding,
}

/// A request on an open profile whose answer comes back from a later step
/// (`amux_profile_act`): the call returns a ticket at once, and the step
/// hands over `{"Ok": answer}` or `{"Err": reason}` under it, after what the
/// act moved in the fleet. Each case says its answer. Hosts are named by
/// their id's bytes.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ProfileAct {
    /// Writes a dump of the profile with the fleet's part and the record of
    /// every chat on screen, saying why it was taken: the one bundle,
    /// whether it is then saved or sent with a person's report. The
    /// bundle's directory.
    Dump { reason: String },
    /// Reaches and authenticates a machine; nothing is trusted until
    /// `ConfirmPair`. A `PendingPair`.
    BeginPair(PairRequest),
    /// Trusts the machine a pending pairing reached, by its token. Null.
    ConfirmPair { token: Vec<u8> },
    /// Turns away the machine a pending pairing reached, by its token.
    /// Null.
    AbandonPair { token: Vec<u8> },
    /// Offers a paired machine this profile's account: the person here
    /// consents for that machine, and the offer stands until it answers.
    /// Null.
    OfferSignIn { host_id: Vec<u8> },
    /// Answers a paired machine's offer of its account. A
    /// `SignInOfferOutcome`: accepting signs this profile in to that account
    /// and answers it signed in, with the profile list moving too;
    /// declining ends the offer; accepting while the offering machine cannot
    /// be reached says so, and the offer stays in the profile's list while
    /// it still stands.
    AnswerSignInOffer(SignInAnswer),
    /// Tells the daemon what the person did with setting up this profile,
    /// counted for this app: the `OnboardingState` after it.
    AnswerOnboarding(OnboardingAnswer),
    /// Opens a pairing window that takes the PIN or the QR code's secret,
    /// for `ttl_seconds` (0 for the daemon's own), closing any window open
    /// first, and follows its status: every step after it moved hands over
    /// a `PairingStatusView` until `ClosePairing`. A `PairingWindowView`.
    OpenPairing { ttl_seconds: u64 },
    /// Closes the profile's pairing window and stops following it. Null.
    ClosePairing,
    /// Stops trusting a paired machine, telling it so where it can be
    /// reached. Null.
    Unpair { host_id: Vec<u8> },
    /// This device's identity in the profile and the machines it trusts: a
    /// `Roster`. Only an installation hosted here has one.
    Roster,
    /// Starts an agent: its `AgentKey`.
    CreateAgent(NewAgent),
    /// Where a host offers to start an agent, matching `query` (everything
    /// when it is empty), at most `limit` of each kind: a `Directories`.
    Directories {
        host_id: Vec<u8>,
        query: String,
        limit: u32,
    },
    /// Pins a folder among a host's repositories, or unpins it; the host's
    /// entry says the change once it has made it. Null.
    PinFolder {
        host_id: Vec<u8>,
        path: String,
        pinned: bool,
    },
    /// Renames, settles, pins or deletes an agent. Null.
    AgentAct { agent: AgentKey, act: AgentAct },
    /// What deleting an agent does to its workspace, as its host previews
    /// it: a `DeleteWarning` (`Unknown` when the host could not be asked),
    /// or null when the workspace stays.
    DeleteWarning(AgentKey),
    /// What an agent program, by the id the host lists it by, offers on a
    /// host with no agent running there: a `Catalogue`.
    HostCatalogue { host_id: Vec<u8>, provider: String },
}

/// A change to the review open on a chat, made at the agent's host, all of
/// a call's changes or none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ReviewChange {
    /// A new draft on the lines `anchor` names, as the chat's
    /// `ReviewAnchor` request gives them for a selection of the page's rows.
    Comment { anchor: ReviewAnchor, text: String },
    /// New words for a comment, draft or sent, by its id; it stays where
    /// it was written.
    Reword { id: Vec<u8>, text: String },
    /// Deletes a comment, draft or sent, by its id; the chat keeps a sent
    /// one.
    Delete(Vec<u8>),
    /// Deletes every draft, leaving sent comments: the chip's ✕, once the
    /// person confirmed it.
    DiscardDrafts,
    /// Deletes the review: the next look is a first look.
    StartOver,
}

/// A choice the person makes on the review page, kept by the chat and
/// drawn at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ReviewChoice {
    /// Switches to a view the page's header offers.
    View(ReviewView),
    /// Folds an open file or opens a folded one, by path.
    ToggleFile(String),
    /// Opens a folded outdated comment or folds it again, by id.
    ToggleComment(Vec<u8>),
}

/// What a call on the review came to. The page says what it learned too:
/// a host it could not reach, or why there is no review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ReviewOutcome {
    Done,
    /// The agent's host could not be reached: nothing changed there.
    Unreachable,
    /// The connection dropped before the host answered: a change may have
    /// been made, and the page shows the review as the host says next.
    NotConfirmed,
    /// The agent has no review to be had: its host does not offer reviews,
    /// or its folder is not a repository.
    Unavailable,
    Failed(String),
}

/// A change to one agent from outside its chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AgentAct {
    Rename(String),
    /// Files it as done with, stopping it now when live. One whose host
    /// cannot be reached is held, shown on its card, and goes when the
    /// host is back.
    Close,
    /// Takes back a held close.
    CancelClose,
    /// Keeps it at the top of the fleet; only an agent with no parent.
    Pin,
    /// Files it back as open: un-pinned, or reopened without resuming.
    Unfile,
    /// Deletes it, keeping the uncommitted changes of a workspace that goes
    /// with it: such a workspace stays on disk, no longer amux's.
    Delete,
    /// Deletes it, agreeing to lose the uncommitted changes of the workspace
    /// that goes with it, which its delete warning names. Sent only
    /// after the person read those and confirmed.
    DeleteDiscardingChanges,
}

/// What only the app sees, which the runtime records for product
/// analytics on a profile's behalf.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum UsageEvent {
    /// The subscription page opened, from one of the app's tabs.
    PaywallViewed { from: PaywallFrom },
    /// A purchase began with the App Store.
    PurchaseStarted { interval: BillingInterval },
    /// A one-tap sign-in offer was put in front of the person: on the
    /// signed-out side the offer itself, on the signed-in side the choice
    /// to offer a paired device the account.
    SignInOfferShown { role: OfferRole },
}

/// Which side of a one-tap sign-in this device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum OfferRole {
    /// Signed in, offering a paired device its account.
    Offerer,
    /// Signed out, offered a paired device's account.
    Receiver,
}

/// A paired machine's offer of its account to this device's profile: shown
/// with the account's email, so the person knows whose account it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SignInOfferView {
    /// The machine that offered.
    pub host_id: Vec<u8>,
    pub host_name: String,
    pub email: String,
    pub account_name: String,
}

impl From<&wire::SignInOffer> for SignInOfferView {
    fn from(offer: &wire::SignInOffer) -> Self {
        SignInOfferView {
            host_id: offer.host_id.clone(),
            host_name: offer.host_name.clone(),
            email: offer.email.clone(),
            account_name: offer.account_name.clone(),
        }
    }
}

/// The person's answer to a paired machine's offer of its account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SignInAnswer {
    /// The machine that offered.
    pub host_id: Vec<u8>,
    /// Accepting signs this device's profile in to the account; declining
    /// ends the offer.
    pub accept: bool,
}

/// What answering a paired machine's offer of its account came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum SignInOfferOutcome {
    /// Accepted: this device's profile is signed in to the account now.
    SignedIn(ProfileView),
    /// Declined: the offer is gone, here and on the machine that made it.
    Declined,
    /// Accepted while the machine that offered could not be reached, or it
    /// went away before it answered. An offer that still stands stays
    /// listed, and accepting it again once that machine is back can work.
    Unreachable,
}

// --- setting up a desktop ------------------------------------------------

/// The installation's everyday settings, as a desktop client shows them.
/// Which interface the terminal chats in is the terminal's to show and is
/// left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct MachineSettings {
    /// What paired devices call this machine; never empty.
    pub host_name: String,
    /// Whether amux starts at login; None on an install without a
    /// supervisor, which has nothing to start.
    pub start_at_login: Option<bool>,
    /// On power the machine stays awake while amux runs; on battery only
    /// while an agent works.
    pub keep_awake: bool,
    /// Usage counts are sent.
    pub telemetry: bool,
    /// A report is sent on its own when something goes wrong.
    pub auto_reports: bool,
    /// The folders the machine's config pins, as absolute paths, whether
    /// or not each is there now; changed only by pinning.
    pub repositories: Vec<String>,
    /// Every experiment the machine's build implements, in the order they
    /// are listed. amux restarts itself to apply a switch, and says it is
    /// being applied until it has.
    pub experiments: Vec<ExperimentView>,
}

/// An experiment a machine's build implements: a feature still taking
/// shape, which a person switches on for the whole machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ExperimentView {
    /// What it is switched by, e.g. "workspaces".
    pub name: String,
    /// The shape the build implements, e.g. "workspaces/1".
    pub version: String,
    /// One line to show beside the switch.
    pub description: String,
    /// Whether the machine's settings switch it on.
    pub enabled: bool,
    /// amux runs it otherwise than `enabled` says, and is restarting to
    /// apply the switch: show it as being applied, neither on nor off.
    pub applying: bool,
}

impl From<&wire::Settings> for MachineSettings {
    fn from(settings: &wire::Settings) -> Self {
        MachineSettings {
            host_name: settings.host_name.clone(),
            start_at_login: settings.start_at_login,
            keep_awake: settings.keep_awake,
            telemetry: settings.telemetry,
            auto_reports: settings.auto_reports,
            repositories: settings.repositories.clone(),
            experiments: settings
                .experiments
                .iter()
                .map(|experiment| ExperimentView {
                    name: experiment.name.clone(),
                    version: experiment.version.clone(),
                    description: experiment.description.clone(),
                    enabled: experiment.enabled,
                    applying: experiment.applying,
                })
                .collect(),
        }
    }
}

/// A change to the installation's settings: what is None is left as it
/// is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SettingsChange {
    /// Empty returns to the machine's own name.
    #[serde(default)]
    pub host_name: Option<String>,
    #[serde(default)]
    pub start_at_login: Option<bool>,
    #[serde(default)]
    pub keep_awake: Option<bool>,
    #[serde(default)]
    pub telemetry: Option<bool>,
    #[serde(default)]
    pub auto_reports: Option<bool>,
    /// The names of the experiments to switch on, the whole new list;
    /// every other one the build implements is switched off.
    #[serde(default)]
    pub experiments: Option<Vec<String>>,
}

impl From<SettingsChange> for wire::UpdateSettingsRequest {
    fn from(change: SettingsChange) -> Self {
        wire::UpdateSettingsRequest {
            host_name: change.host_name,
            start_at_login: change.start_at_login,
            keep_awake: change.keep_awake,
            telemetry: change.telemetry,
            auto_reports: change.auto_reports,
            experiments: change
                .experiments
                .map(|names| wire::ExperimentList { names }),
        }
    }
}

/// Where one step of setting up stands, as the daemon keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Needed,
    Done,
    Skipped,
    NotNeeded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct OnboardingStepState {
    pub step: SetupStep,
    pub state: StepState,
}

/// A profile's setting up as the daemon serves it, with what the shared
/// rules make of it: where onboarding opens and how many steps "Finish
/// setting up" offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct OnboardingState {
    /// In the order they are shown; steps this build has no name for are
    /// left out.
    pub steps: Vec<OnboardingStepState>,
    /// The person dismissed finishing what they skipped.
    pub dismissed: bool,
    pub view: OnboardingView,
    /// The steps still to do: needed, or skipped.
    pub open: Vec<SetupStep>,
}

impl From<&wire::Onboarding> for OnboardingState {
    fn from(onboarding: &wire::Onboarding) -> Self {
        let steps = onboarding
            .steps
            .iter()
            .filter_map(|step| {
                let state = match step.state() {
                    wire::StepState::Needed => StepState::Needed,
                    wire::StepState::Done => StepState::Done,
                    wire::StepState::Skipped => StepState::Skipped,
                    wire::StepState::NotNeeded => StepState::NotNeeded,
                    wire::StepState::Unspecified => return None,
                };
                Some(OnboardingStepState {
                    step: SetupStep::of(step.id())?,
                    state,
                })
            })
            .collect::<Vec<_>>();
        OnboardingState {
            open: steps
                .iter()
                .map(|step| step.step)
                .filter(|step| ui_view::step_open(onboarding, *step))
                .collect(),
            steps,
            dismissed: onboarding.dismissed,
            view: ui_view::onboarding_view(onboarding),
        }
    }
}

impl From<&OnboardingState> for wire::Onboarding {
    /// The steps as the daemon would serve them, for the shared rules to
    /// read.
    fn from(state: &OnboardingState) -> Self {
        wire::Onboarding {
            profile_id: Vec::new(),
            steps: state
                .steps
                .iter()
                .map(|step| wire::OnboardingStep {
                    id: step.step.id() as i32,
                    state: match step.state {
                        StepState::Needed => wire::StepState::Needed,
                        StepState::Done => wire::StepState::Done,
                        StepState::Skipped => wire::StepState::Skipped,
                        StepState::NotNeeded => wire::StepState::NotNeeded,
                    } as i32,
                })
                .collect(),
            dismissed: state.dismissed,
        }
    }
}

/// What a client tells the daemon of setting up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum OnboardingAnswer {
    /// The step is on screen: counted, nothing kept.
    Shown(SetupStep),
    /// The person confirmed a step only they can confirm: keeping it
    /// reachable, the repositories, helping improve amux.
    Done(SetupStep),
    /// "Later".
    Skip(SetupStep),
    /// "Finish setting up" dismissed: every step still needed is skipped.
    Dismiss,
    /// A one-tap sign-in was put in front of the person, on this side.
    SignInOfferShown(OfferRole),
}

impl From<OnboardingAnswer> for wire::answer_onboarding_request::Answer {
    fn from(answer: OnboardingAnswer) -> Self {
        use wire::answer_onboarding_request::Answer;
        match answer {
            OnboardingAnswer::Shown(step) => Answer::Shown(step.id() as i32),
            OnboardingAnswer::Done(step) => Answer::Done(step.id() as i32),
            OnboardingAnswer::Skip(step) => Answer::Skip(step.id() as i32),
            OnboardingAnswer::Dismiss => Answer::Dismiss(wire::Empty {}),
            OnboardingAnswer::SignInOfferShown(role) => Answer::SignInOfferShown(match role {
                OfferRole::Offerer => wire::OfferRole::Offerer,
                OfferRole::Receiver => wire::OfferRole::Receiver,
            }
                as i32),
        }
    }
}

/// A pairing window open on this machine: one that takes the PIN typed on
/// a phone or the secret its QR code carries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct PairingWindowView {
    /// Six digits; empty when the window takes none.
    pub pin: String,
    /// What the QR code shows: a link that opens the app at the
    /// confirmation, or sends a phone without it to the App Store.
    pub qr_link: String,
    /// How long the window stays open from when it opened.
    pub ttl_seconds: u64,
}

impl From<&wire::PairingWindow> for PairingWindowView {
    fn from(window: &wire::PairingWindow) -> Self {
        PairingWindowView {
            pin: window.pin.clone().unwrap_or_default(),
            qr_link: window.qr_link.clone(),
            ttl_seconds: window.ttl_seconds,
        }
    }
}

/// Where this machine's pairing window stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct PairingStatusView {
    /// A window is open.
    pub active: bool,
    /// A device proved the window's secret and is confirming.
    pub joining: bool,
    /// Too many wrong codes closed the last window.
    pub locked_out: bool,
    /// The device the window's last pairing trusted.
    pub paired: Option<PairedDevice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct PairedDevice {
    pub host_id: Vec<u8>,
    pub name: String,
}

impl From<&wire::PairingStatus> for PairingStatusView {
    fn from(status: &wire::PairingStatus) -> Self {
        PairingStatusView {
            active: status.active,
            joining: status.joining,
            locked_out: status.locked_out,
            paired: status.paired.as_ref().map(|peer| PairedDevice {
                host_id: peer.host_id.clone(),
                name: peer.name.clone(),
            }),
        }
    }
}

/// The tab the subscription page was opened from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PaywallFrom {
    Agents,
    Hosts,
    You,
}

/// How often a subscription bills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum BillingInterval {
    Monthly,
    Yearly,
}

/// A machine a pairing has reached and authenticated, before this device
/// trusts it: what the person compares and then accepts or turns away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct PendingPair {
    /// Names this attempt to confirm or abandon it.
    pub token: Vec<u8>,
    pub host_id: Vec<u8>,
    pub name: String,
    /// The machine's key, as hex of its SHA-256.
    pub fingerprint: String,
    /// When the machine stops holding this attempt open.
    pub expires_at_ms: i64,
    pub via: RouteKind,
}

/// This device as the machines it pairs with know it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Identity {
    pub host_id: Vec<u8>,
    pub name: String,
    pub fingerprint: String,
}

/// A machine this device trusts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct PairedPeer {
    pub host_id: Vec<u8>,
    pub name: String,
    pub fingerprint: String,
}

/// This device and the machines it trusts, by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Roster {
    pub identity: Identity,
    pub peers: Vec<PairedPeer>,
}

/// A machine the phone's own browser found on the local network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Found {
    pub host_id: Vec<u8>,
    pub name: String,
    /// Resolved addresses as `ip:port`, IPv6 in brackets.
    pub addrs: Vec<String>,
    pub scope: String,
    /// Its TXT record carries `pair=1`: a pairing window is open on it.
    #[serde(default)]
    pub pairing_open: bool,
}

/// One of this device's profiles, one per account it signed in to, and the
/// one nobody has signed in on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ProfileView {
    pub id: String,
    pub label: String,
    /// The bound account's subject at its service, kept after a sign-out;
    /// empty for a profile nobody has signed in on.
    pub subject: String,
    pub account: AccountView,
}

impl From<&wire::Profile> for ProfileView {
    /// A profile as the installation describes it, over its socket or in
    /// process.
    fn from(profile: &wire::Profile) -> ProfileView {
        use wire::cloud_standing::Standing;
        use wire::relay_link::State;
        let standing = profile
            .cloud
            .as_ref()
            .and_then(|cloud| cloud.standing.as_ref());
        let link = match standing {
            Some(Standing::SignedIn(link)) => link.state.as_ref(),
            _ => None,
        };
        ProfileView {
            id: uuid_text(&profile.id),
            label: profile.label.clone(),
            subject: profile.account_subject.clone(),
            account: AccountView {
                binding: match standing {
                    Some(Standing::SignedIn(_)) => AccountBinding::SignedIn,
                    Some(Standing::SignedOut(_)) => AccountBinding::SignedOut,
                    Some(Standing::Unbound(_)) | None => AccountBinding::Unbound,
                },
                email: profile.email.clone(),
                name: profile.account_name.clone(),
                picture: profile.picture_url.clone(),
                pro: match link {
                    Some(State::Connected(connected)) => Some(connected.tier() == wire::Tier::Pro),
                    _ => None,
                },
                relay: match (standing, link) {
                    (Some(Standing::SignedIn(_)), Some(State::Connecting(_)) | None) => {
                        RelayLink::Connecting
                    }
                    (Some(Standing::SignedIn(_)), Some(State::Connected(_))) => {
                        RelayLink::Connected
                    }
                    (Some(Standing::SignedIn(_)), Some(State::Retrying(_))) => RelayLink::Retrying,
                    (Some(Standing::SignedIn(_)), Some(State::SignInAgain(_))) => {
                        RelayLink::SignInAgain
                    }
                    (Some(Standing::SignedIn(_)), Some(State::VersionMismatch(_))) => {
                        RelayLink::VersionMismatch
                    }
                    _ => RelayLink::Off,
                },
            },
        }
    }
}

/// A 16-byte id in its text form; anything else as hex, which no id
/// parses from.
fn uuid_text(id: &[u8]) -> String {
    match <[u8; 16]>::try_from(id) {
        Ok(bytes) => {
            let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            format!(
                "{}-{}-{}-{}-{}",
                &hex[0..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..32]
            )
        }
        Err(_) => id.iter().map(|byte| format!("{byte:02x}")).collect(),
    }
}

/// The account this device's profile is bound to, as the account screens
/// show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AccountView {
    pub binding: AccountBinding,
    pub email: String,
    pub name: String,
    /// The account's profile picture URL; empty when it has none.
    pub picture: String,
    /// Whether the account buys the relay, as the relay link last heard.
    pub pro: Option<bool>,
    pub relay: RelayLink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AccountBinding {
    /// Never signed in: this device works on its own network.
    Unbound,
    SignedIn,
    SignedOut,
}

/// The relay link, as far as a person needs to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum RelayLink {
    Off,
    Connecting,
    Connected,
    Retrying,
    /// The account service wants the person to sign in again.
    SignInAgain,
    /// The account service refuses this build as too old.
    VersionMismatch,
}

/// A call an app makes on the account service (`StatelessRequest::Account`)
/// for an account it holds a session token of: a sign-in in the browser,
/// what the account may do, a purchase, where its notifications go, and
/// deleting it. `cloud` is the service's base URL and `token` the account's
/// opaque session token, which the app keeps and hands in with each call.
/// Each answers an `AccountReply`: the case it names, or `Failed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AccountRequest {
    /// The page a browser sign-in opens, with the secrets finishing it
    /// takes back: a `SignInPage`. Nothing leaves the device.
    /// `login_hint` is the address of an account somebody is signing back
    /// into, so the service's form has it filled in.
    StartSignIn {
        cloud: String,
        login_hint: Option<String>,
    },
    /// Reads the URL the browser came back to and redeems the code it
    /// carries: `SignedIn`. A callback that names an error, answers another
    /// page's state or carries no code is refused before anything is sent.
    FinishSignIn {
        cloud: String,
        page: SignInPage,
        callback: String,
    },
    /// Revokes a session token nothing keeps: `Done`, whatever the service
    /// answers.
    SignOut { cloud: String, token: String },
    /// What the account may do, and why: `Access`. `store` is the store
    /// this app sells through.
    Access {
        cloud: String,
        token: String,
        store: PurchaseSource,
    },
    /// Hands a purchase a store signed to the service: `Done` once the
    /// service has taken it.
    RecordPurchase {
        cloud: String,
        token: String,
        purchase: StorePurchase,
    },
    /// Says where a profile's notifications go, under the host id a daemon
    /// addresses them to; a repeat replaces what was there: `Done`.
    RegisterDevice {
        cloud: String,
        token: String,
        host: String,
        device: PushRegistration,
    },
    /// Says a profile's notifications go nowhere any more: `Done`.
    RemoveDevice {
        cloud: String,
        token: String,
        host: String,
    },
    /// Deletes the account, once the address somebody typed is the one the
    /// service holds for it: `Deletion`. `store` is the store this app
    /// sells through.
    DeleteAccount {
        cloud: String,
        token: String,
        typed_address: String,
        store: PurchaseSource,
    },
}

/// What an `AccountRequest` came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AccountReply {
    /// It went through, with nothing to read back.
    Done,
    SignInPage(SignInPage),
    SignedIn(IssuedSession),
    Access(AccountAccess),
    Deletion(DeletionAnswer),
    /// It did not go through, and why.
    Failed(AccountFailure),
}

/// Why an account call did not go through. The app words each one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AccountFailure {
    /// The service did not take the session token.
    Unauthenticated,
    /// The service did not answer in time.
    Timeout,
    /// The call never reached the service, in the network's own words.
    Network { message: String },
    /// `payment_required`: the account has nothing bought. It is the gate
    /// the app already draws, so it is worded as that gate is.
    NoSubscription,
    /// The address typed to confirm a deletion is not the account's, or
    /// nothing was typed.
    NotThisAccount,
    /// The browser came back from a sign-in this device did not start.
    OtherSignIn,
    /// The browser came back with no sign-in.
    NoSignIn,
    /// The service answered in a shape this build does not read.
    Unreadable,
    /// The service refused, in its own words when it gave any.
    Refused { reason: Option<String> },
}

/// Where a browser sign-in starts, and what finishing it needs back.
///
/// The challenge in `url` is the SHA-256 of `verifier`, a secret made for
/// this one sign-in; `state` is a second secret, only ever compared with
/// what comes back. Together they stop another app on the device claiming
/// the callback and redeeming somebody else's code, so both stay in the
/// app's memory and nowhere else until `FinishSignIn` hands them back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SignInPage {
    /// The page the system's web sign-in sheet opens.
    pub url: String,
    /// The scheme the service sends the browser back on, which ends the
    /// sheet.
    pub callback_scheme: String,
    pub verifier: String,
    pub state: String,
}

/// Who signed in, and the opaque session token the service issued them.
/// Whoever signed in is not always the account that was asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct IssuedSession {
    pub token: String,
    /// The account's id, which everything else is keyed by.
    pub account: String,
    /// Empty when the service holds no address for the account.
    pub email: String,
    pub name: Option<String>,
    /// The account's picture, where it has one.
    pub picture: Option<String>,
}

/// What an account may do, as the service answers it.
///
/// It is never inferred from whether a billing record exists: an account can
/// be entitled without anybody having paid, and reading the absence of a
/// purchase as the absence of access is the mistake this shape prevents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AccountAccess {
    /// Nothing, or a lapse nobody can date.
    NotEntitled,
    /// It may act. `renews_at_ms` is when it is charged again, where
    /// anything is.
    Active {
        grant: AccountGrant,
        renews_at_ms: Option<i64>,
    },
    /// It had access, until then.
    Lapsed {
        grant: AccountGrant,
        ended_at_ms: i64,
    },
}

/// Why an account has what it has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum AccountGrant {
    /// Bought, in the place it was bought.
    Purchased(PurchaseSource),
    /// Given: complimentary, an employee, a beta. Nothing is billed and
    /// there is nothing to cancel.
    Granted,
}

/// Where a subscription is bought, and so where it is stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum PurchaseSource {
    AppStore,
    PlayStore,
    Web,
}

/// A purchase a store signed, carried whole and unread: what the service
/// reconciles it against is the service's business.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum StorePurchase {
    /// The App Store's signed transaction (its JWS).
    AppStore { signed_transaction: String },
    /// Google Play's purchase token and the product it bought.
    PlayStore {
        purchase_token: String,
        product_id: String,
    },
}

/// Where a device's notifications go: its token from the platform's push
/// service, as hex, and which of that service's environments issued it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct PushRegistration {
    pub transport: PushTransport,
    pub environment: PushEnvironment,
    pub token: String,
}

/// The platform's push service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum PushTransport {
    Apns,
    Fcm,
}

/// A development build's token means nothing to the production service,
/// and the other way about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum PushEnvironment {
    Sandbox,
    Production,
}

/// What asking to delete an account came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum DeletionAnswer {
    Deleted,
    /// A subscription is still set to renew, so the account stays. The
    /// page at `manage_url` is the one place that stops it: the store's own
    /// subscriptions page, or the billing provider's.
    Blocked {
        source: PurchaseSource,
        manage_url: String,
    },
}

/// What a device sign-in asks the person to open in their browser while
/// waiting for approval.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SignInCodeView {
    /// The act ticket of the `sign_in` call that produced this code.
    pub ticket: u64,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    pub user_code: String,
    pub expires_at_ms: i64,
}

/// A bearer for the account service, borrowed from the profile's stored opaque
/// session token. It carries no expiry: the service alone knows when a
/// session ends, and a `401` says it has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Bearer {
    pub bearer: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(name: &str) -> BlobRef {
        BlobRef {
            hash: name.as_bytes().to_vec(),
            name: name.to_owned(),
            mime: "application/octet-stream".to_owned(),
            size: 3,
        }
    }

    /// A prompt's attachments come back into a draft whole, as they were
    /// sent.
    #[test]
    fn every_attachment_comes_back_from_the_wire_as_it_was_sent() {
        let sent = [
            DraftAttachment::Image(blob("photo")),
            DraftAttachment::File(blob("notes")),
            DraftAttachment::Text {
                name: "Pasted text".into(),
                text: "one\ntwo\nthree".into(),
            },
            DraftAttachment::Page(wire::PageReview {
                url: "http://localhost:5173/".into(),
                title: "Pricing".into(),
                comments: vec![wire::PageComment {
                    text: "Say annual pricing.".into(),
                    ..Default::default()
                }],
            }),
        ];
        let wire: Vec<wire::Attachment> = sent.iter().map(DraftAttachment::to_wire).collect();
        let back = Draft::of("look", &wire);
        let mut parts = vec![DraftPart::Text("look".into())];
        parts.extend(sent.iter().cloned().map(DraftPart::Attachment));
        assert_eq!(
            back.parts, parts,
            "attachments with no placeholder follow the words"
        );
        assert_eq!(
            DraftAttachment::from_wire(&wire::Attachment {
                of: None,
                ..Default::default()
            }),
            None
        );
    }

    /// An attachment a draft does not carry, such as one of a kind this
    /// build does not read, goes with its placeholder: the next attachment
    /// stays at its own place.
    #[test]
    fn an_attachment_a_draft_does_not_carry_goes_with_its_placeholder() {
        let unread = wire::Attachment::default();
        let image = DraftAttachment::Image(blob("photo"));
        let text = format!("see {PLACEHOLDER} and {PLACEHOLDER}");
        assert_eq!(
            Draft::of(&text, &[unread, image.to_wire()]).parts,
            vec![
                DraftPart::Text("see ".into()),
                DraftPart::Text(" and ".into()),
                DraftPart::Attachment(image),
            ]
        );
    }

    /// A sent review taken back into a draft, by a withdraw or an edit,
    /// leaves only the words: sending its text again without its entry
    /// would give the agent comments its host never marks sent.
    #[test]
    fn a_sent_review_does_not_come_back_into_a_draft() {
        let summary = wire::experimental::ReviewSummary {
            id: b"review".to_vec(),
            snapshot: "5".repeat(40),
            ..Default::default()
        };
        let comment = wire::experimental::ReviewerComment {
            id: b"one".to_vec(),
            text: "Keep it.".into(),
            ..Default::default()
        };
        let review = ui_view::sent_review::attachment(&summary, &[comment]);
        let text = format!("look{PLACEHOLDER}");
        assert_eq!(
            Draft::of(&text, &[review]).parts,
            vec![DraftPart::Text("look".into())]
        );
    }
}
