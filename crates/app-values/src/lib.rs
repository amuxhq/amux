//! The values the phone bridge carries that are not views of one model:
//! what a host asks for and what an act came to. Like the views, they cross
//! as JSON and their Swift mirrors are generated from these definitions.

uniffi::setup_scaffolding!("amux_values");
// What the desktop and phone apps' cores show is drawn with no core
// running too.
app_desk::uniffi_reexport_scaffolding!();
app_phone::uniffi_reexport_scaffolding!();

mod bridge;
mod code;
mod terminal;
use std::net::SocketAddr;
use std::path::PathBuf;

pub use bridge::*;
pub use code::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub use terminal::*;
use ui_state::{AgentKey, Connection, InputState, Key, PhaseView, Refusal};
use ui_view::{
    AskCard, ChatAgents, ComposerView, ControlsSummary, DeviceLine, DevicePlace, FleetView,
    OnboardingView, Overview, PLACEHOLDER, PairEnd, QueuedRow, Reach, RefusedPrompt, Repository,
    ReviewAnchor, ReviewChip, ReviewPage, ReviewPagePatch, ReviewView, Row, SentPrompt,
    SettingsView, SetupStep, SignInView, Splice,
};
use wire::{BlobRef, Platform};

/// What an embedded runtime starts from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct StartConfig {
    /// The installation's directory: identity, trust, the store and reports.
    pub data_dir: String,
    /// What this device calls itself to the machines it pairs with.
    pub device_name: String,
    /// The runtime's own log, which a dump includes.
    #[serde(default)]
    #[uniffi(default = None)]
    pub log_path: Option<String>,
    /// Discovery candidates are listed only when their scope equals this.
    #[serde(default)]
    #[uniffi(default = "")]
    pub discovery_scope: String,
    /// Listen for and dial direct links on the local network.
    #[serde(default = "yes")]
    #[uniffi(default = true)]
    pub lan: bool,
    /// Where direct links listen, instead of every interface. Only a
    /// driving build reads it, to keep a simulator run on loopback.
    #[serde(default)]
    #[uniffi(default = None)]
    pub lan_bind: Option<String>,
    /// Dial the relay's TCP carrier here in plaintext, instead of where the
    /// account service names it. Only a driving build reads it, to reach a
    /// served test relay.
    #[serde(default)]
    #[uniffi(default = None)]
    pub relay_tcp: Option<String>,
    /// Dial the relay's QUIC carrier here, instead of where the account
    /// service names it, trusting `relay_root`. Only a driving build reads
    /// it, to reach a served test relay the way a phone reaches the cloud.
    #[serde(default)]
    #[uniffi(default = None)]
    pub relay_quic: Option<String>,
    /// The served relay's self-signed certificate, DER as hex.
    #[serde(default)]
    #[uniffi(default = None)]
    pub relay_root: Option<String>,
    /// Whether a published build sends product analytics, as the person
    /// set it in the app's settings.
    #[serde(default = "yes")]
    #[uniffi(default = true)]
    pub telemetry: bool,
    /// Whether the dumps a check asks for are sent to the account the
    /// profile is signed in to, as the person set it in the app's settings.
    #[serde(default)]
    #[uniffi(default = false)]
    pub auto_reports: bool,
}

/// How a desktop app attaches to amux on this machine, which it does not
/// host: the daemon's profiles and agents, reached over its sockets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct AttachConfig {
    /// The installation's config file; none is the default one, which is
    /// what every app uses outside tests.
    #[serde(default)]
    #[uniffi(default = None)]
    pub config: Option<String>,
}

/// What a desktop app asks of the installer before it attaches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct InstallOptions {
    /// The installation's config file; none is the default one.
    #[serde(default)]
    #[uniffi(default = None)]
    pub config: Option<String>,
}

/// What the installer found or did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum Installed {
    /// amux was already answering; nothing was touched.
    Running,
    /// amux was installed but stopped, and is now started.
    Started,
    /// amux was downloaded from the stable channel, set up and started.
    Installed { version: String },
}

/// What a desktop app asks when it looks for a newer version of itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct UpdateCheck {
    /// The installation config whose `releases_url` and `channel` name the
    /// app's feed; none is the default one.
    #[serde(default)]
    #[uniffi(default = None)]
    pub config: Option<String>,
    /// The running app's version.
    pub current: String,
    /// Where updates are staged; a directory the app keeps for nothing else.
    pub dir: String,
}

/// A newer version of the app, unpacked and ready to replace the running
/// one when it quits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct AppUpdate {
    pub version: String,
    /// The staged app bundle.
    pub app: String,
}

/// Where a report went: written on the device, and sent when it could be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReportSent {
    /// The report's directory on the device.
    pub report_path: String,
    /// The account service's id for it; empty when it was not sent.
    pub id: String,
    pub received_at_ms: i64,
    /// Why it was not sent, in words to show; empty when it was.
    pub not_sent: String,
}

/// A crash of the app, kept on the device as a report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct CrashKept {
    pub report_path: String,
    /// Whether to ask the person to send it. Not when it is being sent
    /// already, nor when it could not be.
    pub ask: bool,
}

impl StartConfig {
    pub fn data_dir_path(&self) -> PathBuf {
        PathBuf::from(&self.data_dir)
    }

    pub fn log_path_buf(&self) -> Option<PathBuf> {
        self.log_path.as_deref().map(PathBuf::from)
    }

    pub fn lan_bind_addr(&self) -> Result<Option<SocketAddr>, String> {
        parse_opt_addr("lan_bind", self.lan_bind.as_deref())
    }

    pub fn relay_tcp_addr(&self) -> Result<Option<SocketAddr>, String> {
        parse_opt_addr("relay_tcp", self.relay_tcp.as_deref())
    }

    pub fn relay_quic_addr(&self) -> Result<Option<SocketAddr>, String> {
        parse_opt_addr("relay_quic", self.relay_quic.as_deref())
    }
}

fn parse_opt_addr(field: &str, value: Option<&str>) -> Result<Option<SocketAddr>, String> {
    match value {
        Some(raw) => raw
            .parse::<SocketAddr>()
            .map(Some)
            .map_err(|err| format!("invalid {field} socket address {raw:?}: {err}")),
        None => Ok(None),
    }
}

fn yes() -> bool {
    true
}

/// What moved in an open chat since the host last heard: each field only
/// when it moved.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct ChatDelta {
    /// The chat's id within its fleet.
    pub chat: u64,
    #[uniffi(default = None)]
    pub keys: Option<KeysMoved>,
    /// The rows of every id a splice inserts or a reload hands over, and of
    /// those that changed among the ids the host held: the host holds a row
    /// for every id and reads none as it draws.
    pub rows: Vec<Row>,
    #[uniffi(default = None)]
    pub frame: Option<ChatFrame>,
    #[uniffi(default = None)]
    pub ask: Option<AskMoved>,
    #[uniffi(default = None)]
    pub live: Option<LiveMoved>,
    #[uniffi(default = None)]
    pub overview: Option<Overview>,
    #[uniffi(default = None)]
    pub settings: Option<SettingsView>,
    /// How each agent the held rows open stands, from the fleet, and what
    /// each group of them comes to: a row that opens an agent draws its
    /// state from here, since the fleet moving changes no row.
    #[uniffi(default = None)]
    pub agents: Option<ChatAgents>,
    /// The review page open on the chat, whole, when it opens or changes
    /// snapshot/view/file-list: the rows an anchor's indices count are those
    /// of the page handed over last.
    #[uniffi(default = None)]
    pub review: Option<ReviewPage>,
    /// Incremental patch to the open review page when only a subset of files
    /// changed (streaming batch, file fold, comment edit, context load).
    #[uniffi(default = None)]
    pub review_patch: Option<ReviewPagePatch>,
    /// The draft this device kept for the agent, once, when it has been
    /// read: the chat opens without waiting for it, and the host puts it
    /// back if nothing has been typed meanwhile.
    #[uniffi(default = None)]
    pub kept_draft: Option<Draft>,
    /// The workspace's terminals, whole, when the list moved while the
    /// chat follows it.
    #[uniffi(default = None)]
    pub terminals: Option<TerminalListView>,
    /// What moved in the terminal open on the chat.
    #[uniffi(default = None)]
    pub terminal: Option<TerminalDelta>,
    /// Whether what was typed last at the terminal asked for or open was
    /// dropped, its host being out of reach, when that moved. It is false
    /// for a terminal as it is asked for.
    #[uniffi(default = None)]
    pub terminal_unsent: Option<bool>,
    /// Where the person's messages are in the whole chat, oldest first, the
    /// ones not loaded among them; not sent before the chat knows.
    #[uniffi(default = None)]
    pub marks: Option<Vec<MessageMark>>,
}

/// Where one of the person's messages is in its chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct MessageMark {
    /// Its place in the chat, which never changes.
    pub order: u64,
    /// The row that draws it, while the chat holds it.
    #[uniffi(default = None)]
    pub row: Option<Key>,
}

/// One of the person's messages as a small card shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct MessageCard {
    pub order: u64,
    pub at_ms: i64,
    /// Its first words, as plain text; empty when it was only attachments.
    pub text: String,
    /// The first words of the answer; empty while there is none.
    pub answer: String,
}

/// How the feed's row ids moved. An id never changes and rows never trade
/// places, but a turn opening, folding or filling in changes the middle of
/// the sequence, so it moves by splices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum KeysMoved {
    /// Every key may be new: the whole window, oldest first.
    Reload(Vec<Key>),
    /// The rows moved: each splice, top first, takes the rows `removed`
    /// out after the row `after` (None: at the top) and puts `inserted` in
    /// their place. Rows both feeds hold never trade places.
    Splices(Vec<Splice>),
}

/// The head ask moved: the card waiting now, if any.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct AskMoved {
    #[uniffi(default = None)]
    pub card: Option<AskCard>,
}

/// The row carrying the live mark moved: the one now, if any. With none
/// while the agent works, its activity takes a line of its own under the
/// rows.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct LiveMoved {
    #[uniffi(default = None)]
    pub row: Option<ui_view::LiveRow>,
}

/// The branch an agent works on and the one its changes are counted from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BranchView {
    /// None on a detached head.
    #[uniffi(default = None)]
    pub name: Option<String>,
    /// None when no base is known, and on the base branch itself.
    #[uniffi(default = None)]
    pub base: Option<String>,
}

/// Everything around a chat's rows that a screen draws at once.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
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
    #[uniffi(default = None)]
    pub exit: Option<ui_view::AgentExit>,
    pub composer: ComposerView,
    /// The model, effort in force, and a permission or mode other than the
    /// normal one, as the composer says them.
    pub controls: ControlsSummary,
    /// What the agent has changed, as of its last turn end, counted as its
    /// review counts it; None when nothing has.
    #[uniffi(default = None)]
    pub changes: Option<wire::ChangeTotals>,
    /// The branch its folder is on; None outside Git, and until its host has
    /// looked.
    #[uniffi(default = None)]
    pub git: Option<BranchView>,
    /// Only a problem; a notice above the composer, which still sends.
    #[uniffi(default = None)]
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
    #[uniffi(default = None)]
    pub ask_input: Option<wire::ByteKey>,
    /// The runtime no longer serves this chat: the agent is gone.
    #[uniffi(default = None)]
    pub ended: Option<String>,
    /// The answer to this agent's start was lost, and the fleet does not
    /// list it: nobody here knows whether it started. A notice above the
    /// composer says so.
    #[uniffi(default = false)]
    pub start_unknown: bool,
    /// The chip the composer shows while the agent's review holds drafts,
    /// from the review's entry on the agent's row.
    #[uniffi(default = None)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Draft {
    pub parts: Vec<DraftPart>,
}

/// One run of a draft's words, or one attachment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum DraftPart {
    Text(String),
    Attachment(DraftAttachment),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
    /// A terminal's command, rows or screen, captured on the agent's host:
    /// its text inline, or a stored file when long, with what the chat's
    /// terminal card draws.
    Terminal(TerminalAttachment),
}

/// A capture of a terminal, as a draft holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct TerminalAttachment {
    /// The file name the agent sees: `cargo-output.txt`.
    pub name: String,
    /// The command it is of; empty for rows or a screen.
    pub command: String,
    pub exit_code: Option<i32>,
    /// The text, when short enough to travel inline.
    pub text: Option<String>,
    /// The stored file, when not.
    pub file: Option<BlobRef>,
    /// The terminal's entry, as the attachment carries it.
    pub card: Vec<u8>,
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
            DraftAttachment::Terminal(terminal) => {
                let of = match (&terminal.file, &terminal.text) {
                    (Some(file), _) => Of::File(file.clone()),
                    (None, text) => Of::Text(wire::InlineText {
                        name: terminal.name.clone(),
                        text: text.clone().unwrap_or_default(),
                    }),
                };
                let mut experimental = std::collections::BTreeMap::new();
                experimental.insert(
                    wire::experimental::TERMINAL_CAPTURE.version().to_owned(),
                    terminal.card.clone(),
                );
                return wire::Attachment {
                    of: Some(of),
                    experimental,
                    review: None,
                };
            }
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
        if let Some(capture) = wire::experimental::TERMINAL_CAPTURE.get(&attachment.experimental) {
            let (name, text, file) = match attachment.of.as_ref()? {
                Of::Text(inline) => (inline.name.clone(), Some(inline.text.clone()), None),
                Of::File(blob) => (blob.name.clone(), None, Some(blob.clone())),
                _ => return None,
            };
            return Some(DraftAttachment::Terminal(TerminalAttachment {
                name,
                command: capture.command,
                exit_code: capture.exit_code,
                text,
                file,
                card: attachment.experimental[wire::experimental::TERMINAL_CAPTURE.version()]
                    .clone(),
            }));
        }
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SendOutcome {
    pub input_id: wire::ByteKey,
    pub state: InputState,
}

/// What the client did with a draft that names a command it runs itself
/// (`/model`, `/effort`, `/rename`), or one the agent does not run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum PageOutcome {
    Arrived(u32),
    /// Older history is held only by the agent's host, which cannot be
    /// reached; never an empty page.
    OriginUnreachable,
    Failed(String),
}

/// A host in the fleet as a screen lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct HostView {
    pub host_id: wire::ByteKey,
    pub name: String,
    /// Where a device list puts it.
    pub place: DevicePlace,
    /// What its row says of how it stands with this device.
    pub line: DeviceLine,
    /// New on the list, and not looked at yet.
    #[uniffi(default = false)]
    pub fresh: bool,
    /// When this device paired with it; None when nobody kept it.
    #[uniffi(default = None)]
    pub paired_at_ms: Option<i64>,
    /// When the two were last connected, when they have been and the time
    /// was kept.
    #[uniffi(default = None)]
    pub last_seen_ms: Option<i64>,
    /// The paired device that introduced it, by name.
    #[uniffi(default = None)]
    pub introduced_by: Option<String>,
    /// The other paired devices that can be told to unpair it too, by name.
    #[uniffi(default = [])]
    pub unpair_others: Vec<String>,
    /// How this device reaches it now, and over which route.
    pub reach: Reach,
    /// How many links to it this device has read come up: one more each
    /// time it reads the host linked after reading it otherwise. Two
    /// listings that read it linked with the same count read the same
    /// link, however many listings went by unread in between.
    pub link: u64,
    /// The operating system it runs, when it said.
    #[uniffi(default = None)]
    pub platform: Option<Platform>,
    #[uniffi(default = None)]
    pub version: Option<String>,
    #[uniffi(default = None)]
    pub last_dial_error: Option<String>,
    /// Where discovery found it; what pairing dials.
    pub addrs: Vec<String>,
    /// Whether it is signed in to an account: for this device, the account
    /// its profile is bound to, None while it was never bound; for another
    /// host, as its link handshake said, None until it has said.
    #[uniffi(default = None)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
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
    #[uniffi(default = None)]
    pub signed_in: Option<bool>,
    /// What an agent of it started there now can do.
    pub capabilities: Capabilities,
    /// Whether its program is on the host; an ACP agent always is.
    #[uniffi(default = true)]
    pub installed: bool,
    /// Where its makers say how to install it; empty when amux knows none.
    #[uniffi(default = "")]
    pub install_url: String,
    /// The command that signs in to it, to run on the host; empty when amux
    /// knows none.
    #[uniffi(default = "")]
    pub sign_in_command: String,
}

impl From<&wire::ProviderOnHost> for HostProvider {
    fn from(offer: &wire::ProviderOnHost) -> Self {
        let descriptor = offer.descriptor.clone().unwrap_or_default();
        HostProvider {
            provider: offer.provider.clone(),
            name: offer.name().to_owned(),
            sign_in_hint: descriptor.sign_in_hint,
            version: descriptor.version,
            signed_in: offer.signed_in,
            capabilities: offer.capabilities.unwrap_or_default().into(),
            installed: offer.installed,
            install_url: offer.install_url.clone(),
            sign_in_command: wire::agents::provider(&offer.provider)
                .map_or_else(String::new, |known| known.sign_in_command.to_owned()),
        }
    }
}

/// How a chat names the program its agent runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ProviderLabel {
    /// Its id ("claude", "opencode", one a person chose).
    pub provider: String,
    /// What people call it, as the agent's host names it; the id while the
    /// host has not said.
    pub name: String,
}

/// What an agent can do, which decides the controls a client offers it.
/// False is the safe reading of each: a control left out is all it costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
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
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct FleetDelta {
    /// Home's sections.
    #[uniffi(default = None)]
    pub view: Option<FleetView>,
    /// Every host, this device first: whenever the host list moved, even
    /// where no view of a host did.
    #[uniffi(default = None)]
    pub hosts: Option<Vec<HostView>>,
}

/// The device a person asks to pair with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum PairTarget {
    /// One on the device list.
    Device(wire::ByteKey),
    /// The one whose QR code this link came from.
    Link(String),
}

/// The device at the other end of a pairing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct PairingDevice {
    pub host_id: wire::ByteKey,
    pub name: String,
    /// The operating system it runs, when it said.
    #[uniffi(default = None)]
    pub platform: Option<Platform>,
}

/// This device's other paired devices, which can be paired with a new one
/// as well, each when it is next connected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct PairOthers {
    /// By name; empty when there is none to offer.
    pub names: Vec<String>,
    /// Whether the offer starts switched on.
    pub on: bool,
}

impl From<Option<wire::PairOthers>> for PairOthers {
    fn from(others: Option<wire::PairOthers>) -> Self {
        let others = others.unwrap_or_default();
        PairOthers {
            names: others.names,
            on: others.on,
        }
    }
}

/// A machine SSH reaches and nobody has paired, from this device's SSH
/// config or its tailnet.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SshMachine {
    /// What ssh is given.
    pub target: String,
    /// What the person calls it.
    pub name: String,
    /// Who ssh would sign in as.
    pub user: String,
    /// As its tailnet says. One on Windows cannot be added.
    pub platform: Option<Platform>,
    /// Known from the tailnet rather than only from the SSH config.
    pub on_tailnet: bool,
}

impl From<wire::SshMachine> for SshMachine {
    fn from(machine: wire::SshMachine) -> Self {
        SshMachine {
            platform: Some(machine.platform()).filter(|said| *said != Platform::Unspecified),
            target: machine.target,
            name: machine.name,
            user: machine.user,
            on_tailnet: machine.on_tailnet,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SshMachines {
    pub machines: Vec<SshMachine>,
    /// This device's others by name, which one added is paired with too.
    pub others: Vec<String>,
}

/// A machine to add over SSH, and what it is given.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AddMachine {
    /// A name ssh knows, or `user@host`.
    pub target: String,
    /// Who ssh would sign in as; empty when only ssh knows.
    pub user: String,
    /// What it is to be called, when amux is new there.
    pub name: String,
    /// Pairs it with this device's others too.
    pub introduce: bool,
    /// The account to sign it in to, unless it is signed in already.
    pub account: Option<String>,
    pub start_at_boot: bool,
}

/// Where adding a machine stands.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AddProgress {
    /// Every step in order.
    pub steps: Vec<AddStep>,
    /// What ssh waits to be told.
    pub question: Option<SshQuestion>,
    /// It is paired: nothing more is coming.
    pub added: Option<AddedMachine>,
    /// Why it stopped, as a sentence to show: nothing more is coming.
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AddStep {
    pub state: ui_view::AddStepState,
    pub words: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SshQuestion {
    pub text: String,
    /// The answer is not to be shown as it is typed.
    pub secret: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AddedMachine {
    pub host_id: wire::ByteKey,
    /// What it is called, which is its own name when it had amux already.
    pub name: String,
    /// The account it had before, which is left alone.
    pub own_account: Option<String>,
    /// A command for the person to run there before amux starts by itself
    /// when it restarts; none when it does.
    pub run_there: Option<String>,
    /// The others that will pair with it too.
    pub others: Vec<String>,
}

impl From<&ui_view::Adding> for AddProgress {
    fn from(adding: &ui_view::Adding) -> Self {
        let steps = adding.steps().into_iter();
        let (added, failed) = match &adding.end {
            None => (None, None),
            Some(ui_view::AddEnd::Failed(why)) => (None, Some(why.clone())),
            Some(ui_view::AddEnd::Added(added)) => {
                let peer = added.peer.clone().unwrap_or_default();
                let added = AddedMachine {
                    host_id: wire::ByteKey(peer.host_id),
                    name: peer.name,
                    own_account: adding.own_account().map(str::to_owned),
                    run_there: Some(added.run_there.clone()).filter(|run| !run.is_empty()),
                    others: added.others.clone(),
                };
                (Some(added), None)
            }
        };
        AddProgress {
            steps: steps
                .map(|(state, words)| AddStep { state, words })
                .collect(),
            question: adding.question.clone().map(|question| SshQuestion {
                text: question.text,
                secret: question.secret,
            }),
            added,
            failed,
        }
    }
}

impl From<wire::PairPeer> for PairingDevice {
    fn from(peer: wire::PairPeer) -> Self {
        PairingDevice {
            platform: Some(peer.platform()).filter(|said| *said != Platform::Unspecified),
            host_id: wire::ByteKey(peer.host_id),
            name: peer.name,
        }
    }
}

impl From<wire::Peer> for PairingDevice {
    fn from(peer: wire::Peer) -> Self {
        PairingDevice {
            platform: None,
            host_id: wire::ByteKey(peer.host_id),
            name: peer.name,
        }
    }
}

/// Where an ask this device made stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum PairProgress {
    /// Still reaching the device.
    Connecting,
    /// It answered, and its person and this one's decide.
    Compare {
        /// What answers it.
        token: wire::ByteKey,
        device: PairingDevice,
        /// What both screens show, "482 913"; none for a link, which already
        /// proved the device.
        #[uniffi(default = None)]
        digits: Option<String>,
        others: PairOthers,
    },
    Paired(PairingDevice),
    Ended(PairEnd),
}

impl From<wire::ask_to_pair_response::News> for PairProgress {
    fn from(news: wire::ask_to_pair_response::News) -> Self {
        match news {
            wire::ask_to_pair_response::News::Compare(compare) => PairProgress::Compare {
                token: wire::ByteKey(compare.token),
                device: compare.peer.unwrap_or_default().into(),
                digits: compare.number.map(ui_view::pairing_digits),
                others: compare.others.into(),
            },
            wire::ask_to_pair_response::News::Paired(peer) => PairProgress::Paired(peer.into()),
        }
    }
}

/// Where a code this device shows stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum InviteProgress {
    /// On show: what the QR code says.
    Open { link: String, others: PairOthers },
    /// A device scanned it, and its person is deciding.
    Joining(PairingDevice),
    /// It paired, which uses the code up.
    Paired(PairingDevice),
}

impl From<wire::invite_response::News> for InviteProgress {
    fn from(news: wire::invite_response::News) -> Self {
        match news {
            wire::invite_response::News::Open(open) => InviteProgress::Open {
                link: open.link,
                others: open.others.into(),
            },
            wire::invite_response::News::Joining(peer) => InviteProgress::Joining(peer.into()),
            wire::invite_response::News::Paired(peer) => InviteProgress::Paired(peer.into()),
        }
    }
}

/// A device asking to pair with this one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct WaitingAsk {
    /// The profile it asks.
    pub profile: String,
    /// What answers it.
    pub token: wire::ByteKey,
    pub device: PairingDevice,
    /// What both screens show, "482 913".
    pub digits: String,
    /// Somebody here said yes, and the other side has not yet.
    pub answered: bool,
    /// When it ends by itself, in Unix time.
    pub until_ms: i64,
    pub others: PairOthers,
}

impl From<wire::WaitingAsk> for WaitingAsk {
    fn from(ask: wire::WaitingAsk) -> Self {
        WaitingAsk {
            profile: uuid_text(&ask.profile_id),
            token: wire::ByteKey(ask.token),
            device: ask.peer.unwrap_or_default().into(),
            digits: ui_view::pairing_digits(ask.number),
            answered: ask.answered,
            until_ms: i64::try_from(ask.until_ms).unwrap_or(i64::MAX),
            others: ask.others.into(),
        }
    }
}

/// What a person says to an ask, on either side of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AskAnswer {
    /// Yes; and with `introduce`, pair it with the others offered too.
    Pair {
        introduce: bool,
    },
    NotNow,
    /// Not now, nor again.
    Ignore,
}

impl From<AskAnswer> for wire::answer_ask_request::Answer {
    fn from(answer: AskAnswer) -> Self {
        use wire::answer_ask_request::Answer;
        match answer {
            AskAnswer::Pair { introduce } => Answer::Pair(wire::PairYes { introduce }),
            AskAnswer::NotNow => Answer::No(wire::PairNo { ignore: false }),
            AskAnswer::Ignore => Answer::No(wire::PairNo { ignore: true }),
        }
    }
}

/// An agent to start on a host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct NewAgent {
    pub host_id: wire::ByteKey,
    /// The agent program to start, by the id the host's entry lists it by;
    /// the host's entry says which kind of agent that starts.
    pub provider: String,
    pub folder: String,
    pub name: String,
    /// The provider's model, effort, permission and mode, by their values
    /// in the host's catalogue; the host's default for each one absent, and
    /// for a mode, the agent's own. One the provider takes no pick of at
    /// start is not sent.
    #[serde(default)]
    #[uniffi(default = None)]
    pub model: Option<String>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub effort: Option<String>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub permission: Option<String>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub mode: Option<String>,
    /// Start it in a worktree of its own, made from the folder's repository.
    #[serde(default)]
    #[uniffi(default = false)]
    pub new_worktree: bool,
    /// Its first message, if it has one. It goes with the agent, so
    /// nothing the person sends can come before it.
    #[serde(default)]
    #[uniffi(default = None)]
    pub first: Option<Draft>,
    /// The bytes of the photos and files in `first`, which wait on the
    /// device until the agent exists to store them.
    #[serde(default)]
    #[uniffi(default = [])]
    pub files: Vec<HeldFile>,
}

/// A photo or file in a new agent's first message, by the hash its
/// attachment names it by, with its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct HeldFile {
    pub hash: wire::ByteKey,
    pub bytes: Vec<u8>,
}

/// What the host answered a start. A made agent's first message is its
/// chat's from the press: one that did not go comes back to its composer as
/// any refused prompt does. Two starts under way are answered each for
/// itself, by the key each chat opened on.
// One is made per start, so its size costs nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum StartOutcome {
    /// The host made the agent, or its answer was lost and it may have: the
    /// agent's chat has the message and says which
    /// ([`ChatFrame::start_unknown`]), so nothing comes back to start again.
    Started { agent: AgentKey },
    /// The host did not make it, and why. Its chat is ended; the new-agent
    /// screen comes back with `asked`, the message and choices as sent.
    Refused {
        agent: AgentKey,
        reason: String,
        asked: NewAgent,
    },
}

/// A directory a host offers to start an agent in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Directory {
    pub path: String,
    pub name: String,
    /// The repository it is a checkout of, marked as the agents in any
    /// checkout of it are: by its remote where the host says it, else by
    /// its path.
    #[uniffi(default = None)]
    pub repository: Option<Repository>,
    /// When an agent was last started there, a repository or not, on the
    /// host's clock; none when none was.
    #[serde(default)]
    #[uniffi(default = None)]
    pub last_used_ms: Option<i64>,
}

/// What a host offers to start an agent in: where agents ran lately and the
/// repositories its person chose.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Directories {
    pub recent: Vec<Directory>,
    pub repositories: Vec<Directory>,
    /// Where the person's chats outside amux ran lately on the host.
    #[serde(default)]
    #[uniffi(default = [])]
    pub history: Vec<Directory>,
}

/// A change to the review open on a chat, made at the agent's host, all of
/// a call's changes or none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum ReviewChange {
    /// A new draft on the lines `anchor` names, as the chat's
    /// `ReviewAnchor` request gives them for a selection of the page's rows.
    Comment { anchor: ReviewAnchor, text: String },
    /// New words for a comment, draft or sent, by its id; it stays where
    /// it was written.
    Reword { id: wire::ByteKey, text: String },
    /// Deletes a comment, draft or sent, by its id; the chat keeps a sent
    /// one.
    Delete(wire::ByteKey),
    /// Marks a file read, or unread again, at the content the page shows. It
    /// folds and opens with its mark, and the page shows both at once.
    Read { path: String, read: bool },
    /// Deletes every draft, leaving sent comments: the chip's ✕, once the
    /// person confirmed it.
    DiscardDrafts,
    /// Deletes the review: the next look is a first look.
    StartOver,
}

/// A choice the person makes on the review page, kept by the chat and
/// drawn at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum ReviewChoice {
    /// Switches to a view the page's header offers.
    View(ReviewView),
    /// Folds a file, or opens a folded one.
    Fold { path: String, folded: bool },
    /// Lets go of every line opened out of a file's breaks.
    OnlyChanges(String),
    /// Opens a folded outdated comment or folds it again, by id.
    ToggleComment(wire::ByteKey),
}

/// What a call on the review came to. The page says what it learned too:
/// a host it could not reach, or why there is no review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum ReviewOutcome {
    Done,
    /// The agent's host could not be reached: nothing changed there.
    Unreachable,
    /// The connection dropped before the host answered: a change may have
    /// been made, and the page shows the review as the host says next.
    NotConfirmed,
    /// The agent's folder is not a repository, so it has no review.
    Unavailable,
    Failed(String),
}

/// A change to one agent from outside its chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum OfferRole {
    /// Signed in, offering a paired device its account.
    Offerer,
    /// Signed out, offered a paired device's account.
    Receiver,
}

/// A paired machine's offer of its account to this device's profile: shown
/// with the account's email, so the person knows whose account it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SignInOfferView {
    /// The machine that offered.
    pub host_id: wire::ByteKey,
    pub host_name: String,
    pub email: String,
    pub account_name: String,
}

impl From<&wire::SignInOffer> for SignInOfferView {
    fn from(offer: &wire::SignInOffer) -> Self {
        SignInOfferView {
            host_id: wire::ByteKey(offer.host_id.clone()),
            host_name: offer.host_name.clone(),
            email: offer.email.clone(),
            account_name: offer.account_name.clone(),
        }
    }
}

/// The person's answer to a paired machine's offer of its account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SignInAnswer {
    /// The machine that offered.
    pub host_id: wire::ByteKey,
    /// Accepting signs this device's profile in to the account; declining
    /// ends the offer.
    pub accept: bool,
}

/// What answering a paired machine's offer of its account came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct MachineSettings {
    /// What paired devices call this machine; never empty.
    pub host_name: String,
    /// Whether amux starts at login; None on an install without a
    /// supervisor, which has nothing to start.
    #[uniffi(default = None)]
    pub start_at_login: Option<bool>,
    /// On power the machine stays awake while amux runs; on battery only
    /// while an agent works.
    pub keep_awake: bool,
    /// Usage counts are sent.
    #[uniffi(default = true)]
    pub telemetry: bool,
    /// A report is sent on its own when something goes wrong.
    #[uniffi(default = true)]
    pub auto_reports: bool,
    /// The machine follows the nightly channel rather than stable. While
    /// it does, `telemetry` and `auto_reports` are on and stay on: a
    /// settings screen shows them locked.
    #[uniffi(default = false)]
    pub nightly: bool,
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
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
            nightly: settings.nightly,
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SettingsChange {
    /// Empty returns to the machine's own name.
    #[serde(default)]
    #[uniffi(default = None)]
    pub host_name: Option<String>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub start_at_login: Option<bool>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub keep_awake: Option<bool>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub telemetry: Option<bool>,
    #[serde(default)]
    #[uniffi(default = None)]
    pub auto_reports: Option<bool>,
    /// Follow the nightly channel, or stable. Turning it on with usage
    /// counts or reports off is refused, so a client turning it on sends
    /// both as true with it.
    #[serde(default)]
    #[uniffi(default = None)]
    pub nightly: Option<bool>,
    /// The names of the experiments to switch on, the whole new list;
    /// every other one the build implements is switched off.
    #[serde(default)]
    #[uniffi(default = None)]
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
            nightly: change.nightly,
            experiments: change
                .experiments
                .map(|names| wire::ExperimentList { names }),
        }
    }
}

/// Where one step of setting up stands, as the daemon keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Needed,
    Done,
    Skipped,
    NotNeeded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct OnboardingStepState {
    pub step: SetupStep,
    pub state: StepState,
}

/// A profile's setting up as the daemon serves it, with what the shared
/// rules make of it: where onboarding opens and how many steps "Finish
/// setting up" offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct OnboardingState {
    /// In the order they are shown; steps this build has no name for are
    /// left out.
    pub steps: Vec<OnboardingStepState>,
    /// The person dismissed finishing what they skipped.
    pub dismissed: bool,
    pub view: OnboardingView,
    /// The steps still to do: needed, or skipped.
    pub open: Vec<SetupStep>,
    /// The machine has an address in a private range: a phone on the same
    /// network could reach it.
    pub private_address: bool,
    /// The machine's Tailscale address, or empty.
    pub tailscale_address: String,
    /// The paired phone's name, or empty.
    pub paired_phone: String,
    /// The first agent a paired device started here, and which device.
    #[uniffi(default = None)]
    pub first_agent: Option<FirstAgentStarted>,
    /// Home's cards, in order.
    pub cards: Vec<ui_view::HomeCard>,
    /// How many recent chats started outside amux each repository has, for
    /// `recent_chats_in` to count in the ones kept.
    pub recent_chats: Vec<RecentChats>,
    /// Which comes first for an app on the machine, the phone or the
    /// account: an app is never over SSH, so only the machine's addresses
    /// decide.
    pub order: ui_view::SetupOrder,
}

/// A repository's recent chats started outside amux.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct RecentChats {
    pub folder: String,
    pub chats: u32,
}

/// The first agent a paired device started on this machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct FirstAgentStarted {
    pub agent_id: Vec<u8>,
    pub device_name: String,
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
            private_address: onboarding
                .reach
                .as_ref()
                .is_some_and(|reach| reach.private_address),
            tailscale_address: onboarding
                .reach
                .as_ref()
                .map(|reach| reach.tailscale_address.clone())
                .unwrap_or_default(),
            paired_phone: onboarding.paired_phone.clone(),
            first_agent: onboarding
                .first_agent
                .as_ref()
                .map(|first| FirstAgentStarted {
                    agent_id: first.agent_id.clone(),
                    device_name: first.device_name.clone(),
                }),
            cards: ui_view::home_cards(onboarding),
            recent_chats: onboarding
                .recent_chats
                .iter()
                .map(|recent| RecentChats {
                    folder: recent.folder.clone(),
                    chats: recent.chats,
                })
                .collect(),
            order: ui_view::setup_order(onboarding.reach.as_ref(), false),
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
            reach: Some(wire::Reach {
                private_address: state.private_address,
                tailscale_address: state.tailscale_address.clone(),
            }),
            paired_phone: state.paired_phone.clone(),
            first_agent: state.first_agent.as_ref().map(|first| wire::FirstAgent {
                agent_id: first.agent_id.clone(),
                device_name: first.device_name.clone(),
            }),
            trial_days: state
                .cards
                .iter()
                .find_map(|card| match card {
                    ui_view::HomeCard::Trial { days } => Some(*days),
                    ui_view::HomeCard::TryFromPhone { .. } => None,
                })
                .unwrap_or(0),
            recent_chats: state
                .recent_chats
                .iter()
                .map(|recent| wire::RecentChats {
                    folder: recent.folder.clone(),
                    chats: recent.chats,
                })
                .collect(),
        }
    }
}

/// What a client tells the daemon of setting up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum OnboardingAnswer {
    /// The step is on screen: counted, nothing kept.
    Shown(SetupStep),
    /// The person confirmed a step only they can confirm: welcome,
    /// keeping it reachable, home's first-agent card.
    Done(SetupStep),
    /// Repositories confirmed, bringing in the recent chats started
    /// outside amux when `bring_in_recent_chats`.
    RepositoriesKept { bring_in_recent_chats: bool },
    /// "Later".
    Skip(SetupStep),
    /// "Finish setting up" dismissed: every step still needed is skipped.
    Dismiss,
    /// A one-tap sign-in was put in front of the person, on this side.
    SignInOfferShown(OfferRole),
    /// Home's trial card dismissed, for good.
    DismissTrialOffer,
}

impl OnboardingAnswer {
    /// The request that carries the answer for `profile_id`.
    pub fn request(self, profile_id: Vec<u8>) -> wire::AnswerOnboardingRequest {
        wire::AnswerOnboardingRequest {
            profile_id,
            answer: Some(self.into()),
        }
    }
}

impl From<OnboardingAnswer> for wire::answer_onboarding_request::Answer {
    fn from(answer: OnboardingAnswer) -> Self {
        use wire::answer_onboarding_request::Answer;
        match answer {
            OnboardingAnswer::Shown(step) => Answer::Shown(step.id() as i32),
            OnboardingAnswer::Done(step) => Answer::Done(step.id() as i32),
            OnboardingAnswer::RepositoriesKept {
                bring_in_recent_chats,
            } => Answer::RepositoriesKept(wire::RepositoriesKept {
                bring_in_recent_chats,
            }),
            OnboardingAnswer::DismissTrialOffer => Answer::DismissTrialOffer(wire::Empty {}),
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

/// The tab the subscription page was opened from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum PaywallFrom {
    Agents,
    Hosts,
    You,
}

/// How often a subscription bills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum BillingInterval {
    Monthly,
    Yearly,
}

/// This device as the machines it pairs with know it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Identity {
    pub host_id: wire::ByteKey,
    pub name: String,
    pub fingerprint: String,
}

/// A machine this device trusts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct PairedPeer {
    pub host_id: wire::ByteKey,
    pub name: String,
    pub fingerprint: String,
}

/// This device and the machines it trusts, by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Roster {
    pub identity: Identity,
    pub peers: Vec<PairedPeer>,
}

impl Roster {
    /// What the daemon says of this device and its peers.
    pub fn new(identity: &wire::DeviceIdentity, peers: Vec<wire::Peer>) -> Self {
        let mut peers: Vec<PairedPeer> = peers
            .into_iter()
            .map(|peer| PairedPeer {
                fingerprint: fingerprint(&peer.pubkey),
                host_id: wire::ByteKey(peer.host_id),
                name: peer.name,
            })
            .collect();
        peers.sort_by_key(|peer| peer.name.to_lowercase());
        Self {
            identity: Identity {
                fingerprint: fingerprint(&identity.pubkey),
                host_id: wire::ByteKey(identity.host_id.clone()),
                name: identity.name.clone(),
            },
            peers,
        }
    }
}

/// A key as a person compares it: hex of its SHA-256.
pub fn fingerprint(pubkey: &[u8]) -> String {
    Sha256::digest(pubkey)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A machine the phone's own browser found on the local network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Found {
    pub host_id: wire::ByteKey,
    pub name: String,
    /// Resolved addresses as `ip:port`, IPv6 in brackets.
    pub addrs: Vec<String>,
    pub scope: String,
    /// The operating system its TXT record names as `os`.
    pub os: String,
}

/// One of this device's profiles, one per account it signed in to, and the
/// one nobody has signed in on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct AccountView {
    pub binding: AccountBinding,
    pub email: String,
    pub name: String,
    /// The account's profile picture URL; empty when it has none.
    pub picture: String,
    /// Whether the account buys the relay, as the relay link last heard.
    #[uniffi(default = None)]
    pub pro: Option<bool>,
    pub relay: RelayLink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AccountBinding {
    /// Never signed in: this device works on its own network.
    Unbound,
    SignedIn,
    SignedOut,
}

/// The relay link, as far as a person needs to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
    /// What the account may do, and why: `Access`.
    Access { cloud: String, token: String },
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
    /// service holds for it: `Deletion`.
    DeleteAccount {
        cloud: String,
        token: String,
        typed_address: String,
    },
}

/// What an `AccountRequest` came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct IssuedSession {
    pub token: String,
    /// The account's id, which everything else is keyed by.
    pub account: String,
    /// Empty when the service holds no address for the account.
    pub email: String,
    #[uniffi(default = None)]
    pub name: Option<String>,
    /// The account's picture, where it has one.
    #[uniffi(default = None)]
    pub picture: Option<String>,
}

/// What an account may do, as the service answers it.
///
/// It is never inferred from whether a billing record exists: an account can
/// be entitled without anybody having paid, and reading the absence of a
/// purchase as the absence of access is the mistake this shape prevents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum AccountGrant {
    /// Bought, in the place it was bought.
    Purchased(PurchaseSource),
    /// Given: complimentary, an employee, a beta. Nothing is billed and
    /// there is nothing to cancel.
    Granted,
}

/// Where a subscription is bought, and so where it is stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum PurchaseSource {
    AppStore,
    PlayStore,
    Web,
}

/// A purchase a store signed, carried whole and unread: what the service
/// reconciles it against is the service's business.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct PushRegistration {
    pub transport: PushTransport,
    pub environment: PushEnvironment,
    pub token: String,
}

/// The platform's push service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum PushTransport {
    Apns,
    Fcm,
}

/// A development build's token means nothing to the production service,
/// and the other way about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum PushEnvironment {
    Sandbox,
    Production,
}

/// What asking to delete an account came to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Bearer {
    pub bearer: String,
}

/// A preview's proxy, open: the SOCKS5 listener on this device's loopback
/// a web view's data store sends names under `.localhost` through, to the
/// workspace's device.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PreviewProxy {
    /// Which preview, for closing it and asking after it.
    pub preview: u64,
    /// The port on `127.0.0.1`, kept for as long as the preview is open.
    pub port: u16,
}

/// A file a page opened from the chat asked for, as the app serves it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PageFile {
    /// The type it is served as, by its name.
    pub mime: String,
    /// Its bytes, or their start when it is very long.
    pub bytes: Vec<u8>,
}

/// What a preview's last connection that failed ran into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PreviewProblemKind {
    /// Nothing on the device listens on the port: the dev server is not
    /// running, the commonest case.
    NothingListening,
    /// The device cannot be reached now.
    Unreachable,
    /// Only the relay reaches the device, and the plan lapsed.
    PlanLapsed,
    /// The device does not answer tunnels: the experiment is off there.
    TunnelsOff,
    /// The page asked for a name that is not the device.
    NotTheDevice,
    /// Anything else, as the device or transport said it.
    Failed,
}

/// Why a preview's page did not load, in words its pane shows in place of
/// the web view's own error page.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PreviewProblem {
    pub kind: PreviewProblemKind,
    /// The host and port the failed connection asked for.
    pub host: String,
    pub port: u16,
    /// One line: what happened.
    pub title: String,
    /// What to do about it.
    pub detail: String,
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
        let summary = wire::ReviewSummary {
            id: b"review".to_vec(),
            snapshot: "5".repeat(40),
            ..Default::default()
        };
        let comment = wire::ReviewComment {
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
