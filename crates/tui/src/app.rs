//! The terminal client's model: the fleet driver, at most one open chat,
//! the views' state, and the keys that move between them. Effects run as
//! tasks against the drivers and report back as [`AppEvent`]s, so the
//! loop never waits on the network with a key in hand.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use client::{Client, SystemClock};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use prost::Message as _;
use ratatui::Frame as Paint;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use tokio::sync::mpsc;
use ui_runtime::files::Files;
use ui_runtime::review::{Comparison, Followed, Review, ReviewError, RowMark};
use ui_runtime::{FirstMessage, Fleet, InputError, NotMade, Session, Window, inputs};
use ui_state::{AgentKey, Composer, PhaseView};
use ui_view::family_header;
use wire::{Agent, AgentRef, Attachment};

mod desk;
mod usage;
pub use desk::DeskConfig;

use crate::chat::files::FilesAsk;
use crate::chat::layout::CAP;
use crate::chat::{ChatEffect, ChatView, START_UNKNOWN};
use crate::clipboard::read_clipboard;
use crate::home::{FleetEffect, Home, Place};
use crate::setup::OfferedFolder;
use crate::text::{self, push};
use crate::theme::Theme;
use crate::{open, tool_servers};

/// How long a second Ctrl+C has to arrive to quit.
const QUIT_WINDOW: Duration = Duration::from_secs(3);
/// How long a notice stays in the footer.
const NOTICE_FOR: Duration = Duration::from_secs(5);
/// How long the leader waits before its panel shows: typed quickly, a
/// chord never draws it.
const PANEL_AFTER: Duration = Duration::from_millis(400);

/// What the terminal client is configured with at the CLI edge; the TUI
/// itself reads no environment.
#[derive(Clone, Debug)]
pub struct TuiConfig {
    /// Where agents created from the fleet work.
    pub working_dir: std::path::PathBuf,
    /// The leader's letter: `a` makes Ctrl+A the leader.
    pub leader: char,
    pub theme: Theme,
    /// A chat to open once its inventory row arrives.
    pub initial_chat: Option<Vec<u8>>,
    /// This build's version, compared with the daemon's.
    pub version: String,
    /// The profile's host on this machine.
    pub local_host: Vec<u8>,
    /// Where this client keeps its layout between runs; None keeps it for
    /// this run only.
    pub layout: Option<std::path::PathBuf>,
    /// This client runs on the machine the person sits at, so a copy can
    /// go straight to its clipboard as well as through the terminal.
    pub system_clipboard: bool,
    /// The binary to start again once a newer amux replaces it and the
    /// person has left the client idle; none never restarts.
    pub self_update: Option<crate::update::SelfUpdate>,
}

/// How this client lays its screens out, kept between runs: a person's
/// preference, shared by every terminal on the installation and by no other
/// kind of client.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Layout {
    /// Text dragged over in a chat stays off the clipboard until `c`.
    #[serde(default)]
    pub no_copy_on_select: bool,
    /// Each chat that differs from the defaults, by agent id in hex. Only
    /// the [`CHATS_KEPT`] most recently changed are kept: an agent deleted
    /// elsewhere, or on a host this client cannot see now, is never named
    /// to it, so the file is bounded by age instead.
    #[serde(default)]
    pub chats: std::collections::BTreeMap<String, ChatLayout>,
}

/// How many chats' layouts the file keeps.
pub const CHATS_KEPT: usize = 200;

/// One chat's layout.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChatLayout {
    /// Its overview pane is open: each chat keeps its own, as it was left.
    #[serde(default)]
    pub overview: bool,
    /// Its folded overview sections.
    #[serde(default)]
    pub folds: Vec<String>,
    /// When it last changed, in Unix milliseconds.
    pub changed_ms: i64,
}

impl Layout {
    fn chat(&self, agent_id: &[u8]) -> Option<&ChatLayout> {
        self.chats.get(&hex(agent_id))
    }

    pub(crate) fn overview_of(&self, agent_id: &[u8]) -> bool {
        self.chat(agent_id).is_some_and(|chat| chat.overview)
    }

    pub(crate) fn folds_of(&self, agent_id: &[u8]) -> HashSet<crate::chat::pane::Section> {
        self.chat(agent_id)
            .into_iter()
            .flat_map(|chat| &chat.folds)
            .filter_map(|key| crate::chat::pane::Section::from_key(key))
            .collect()
    }

    /// Changes one chat's layout; returns whether it changed. A chat back
    /// at the defaults is no longer named.
    fn change(&mut self, agent_id: &[u8], change: impl FnOnce(&mut ChatLayout)) -> bool {
        let id = hex(agent_id);
        let before = self.chats.get(&id).cloned().unwrap_or_default();
        let mut after = before.clone();
        change(&mut after);
        if (&after.folds, after.overview) == (&before.folds, before.overview) {
            return false;
        }
        if after.folds.is_empty() && !after.overview {
            self.chats.remove(&id);
        } else {
            after.changed_ms = now_ms();
            self.chats.insert(id, after);
        }
        true
    }

    /// Records whether a chat's overview is open and its folds; returns
    /// whether either changed.
    pub(crate) fn set_pane(
        &mut self,
        agent_id: &[u8],
        open: bool,
        folds: &HashSet<crate::chat::pane::Section>,
    ) -> bool {
        let mut keys: Vec<String> = folds.iter().map(|s| s.key().to_owned()).collect();
        keys.sort();
        self.change(agent_id, |chat| {
            chat.overview = open;
            chat.folds = keys;
        })
    }

    pub(crate) fn load(path: Option<&std::path::Path>) -> Layout {
        path.and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Best effort: a layout that cannot be written is only forgotten.
    /// Written whole through a file of this process's own, so two terminals
    /// saving at once leave one of their layouts, never a mix.
    pub(crate) fn save(&mut self, path: Option<&std::path::Path>) {
        let Some(path) = path else {
            return;
        };
        if self.chats.len() > CHATS_KEPT {
            let mut ages: Vec<i64> = self.chats.values().map(|chat| chat.changed_ms).collect();
            ages.sort_unstable_by(|a, b| b.cmp(a));
            let oldest_kept = ages[CHATS_KEPT - 1];
            self.chats.retain(|_, chat| chat.changed_ms >= oldest_kept);
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let Ok(bytes) = serde_json::to_vec_pretty(self) else {
            return;
        };
        let mut temp = path.as_os_str().to_owned();
        temp.push(format!(".{}.tmp", std::process::id()));
        if std::fs::write(&temp, bytes).is_err() || std::fs::rename(&temp, path).is_err() {
            let _ = std::fs::remove_file(&temp);
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hands the open chat's review page what the review holds now: its
/// summary, the bodies fetched for each view, and the answers to the
/// page's asks for more context.
fn sync_review_page(chat: &mut OpenChat) {
    let (Some(link), Some(page)) = (&chat.review, &mut chat.view.review_page) else {
        return;
    };
    let review = &link.review;
    let summary = review.summary();
    let fetched = |view| {
        summary
            .as_deref()
            .and_then(|summary| Comparison::shown(summary, view))
            .map(|comparison| review.fetched(&comparison))
            .unwrap_or_default()
    };
    let context = page
        .asks()
        .iter()
        .filter_map(|ask| {
            let lines = wire::ReviewLineRange {
                start: ask.start,
                end: ask.end,
            };
            let held = review.context_held(&ask.commit, &ask.path, lines)?;
            Some((ask.clone(), held.to_vec()))
        })
        .collect();
    page.notice(
        ui_view::ReviewNotice::NotARepository,
        review.not_a_repository(),
    );
    page.update(crate::chat::review::Fetched {
        all: fetched(wire::ReviewView::All),
        since_last: fetched(wire::ReviewView::SinceLast),
        summary,
        context,
    });
}

use ui_runtime::review::unreachable;

/// Sends a prompt carrying the review's drafts: read from the agent's host
/// as they are now, so exactly those are named and the host marks those
/// sent. A review that cannot be read sends nothing, and the words go back
/// to the composer.
async fn send_with_review(
    session: &Session,
    review: &Review,
    agent_id: Vec<u8>,
    mut text: String,
    mut attachments: Vec<Attachment>,
) -> Option<AppEvent> {
    let summary = match review.read().await {
        Ok(summary) => summary,
        Err(error) => {
            return Some(AppEvent::Restore {
                agent_id,
                text,
                attachments,
                notice: Some(format!(
                    "not sent: could not read the review's drafts: {error}"
                )),
            });
        }
    };
    let drafts: Vec<wire::ReviewComment> = summary
        .comments
        .iter()
        .filter(|comment| comment.round.is_none())
        .cloned()
        .collect();
    if !drafts.is_empty() {
        // An attachment the text holds no place for never reaches the agent.
        text.push(attachments::PLACEHOLDER);
        attachments.push(ui_view::sent_review::attachment(&summary, &drafts));
    }
    if text.trim().is_empty() {
        return None;
    }
    let sent = session.send_prompt(&text, attachments).await;
    // A send that may not have landed leaves the drafts the chip's: the
    // round closes only when the agent takes the message, and until then
    // they are drafts on the agent's host either way.
    matches!(sent.outcome, ui_state::InputOutcome::Lost)
        .then_some(AppEvent::ReviewUnsent { agent_id })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Warn,
}

/// The words folders were asked for by, and the folder walked to.
type Asked = Option<(String, Option<String>)>;

/// A file of the change, and a line of it.
type At = (String, Option<u32>);

/// What a finished task reports.
pub enum AppEvent {
    Opened {
        agent: AgentKey,
        result: Result<Arc<Session>, String>,
        /// The draft this machine kept for the agent, from an earlier
        /// client.
        kept: Option<wire::Draft>,
    },
    Notice(String, Tone),
    /// Put words back in the composer of this agent's chat, saying why
    /// when there is something to say.
    Restore {
        agent_id: Vec<u8>,
        text: String,
        attachments: Vec<Attachment>,
        notice: Option<String>,
    },
    Attached {
        agent_id: Vec<u8>,
        blob: wire::BlobRef,
    },
    /// An image was decoded for this agent's chat, or could not be.
    Thumbnail {
        agent_id: Vec<u8>,
        hash: Vec<u8>,
        image: Option<image::DynamicImage>,
    },
    /// A file could not be stored for the draft.
    AttachFailed {
        agent_id: Vec<u8>,
        name: String,
        why: String,
    },
    /// An agent created with its first prompt, or one that may have been,
    /// the answer being lost; home says so when its chat did not open at
    /// the press.
    Started {
        agent: AgentKey,
        made: Option<Box<Agent>>,
        open: bool,
    },
    /// The host did not make the agent home's draft started: its chat
    /// closes, and the draft, kept, says why.
    StartFailed {
        agent: AgentKey,
        why: Box<NotMade>,
    },
    /// The agent's review answered an open: the first, which decides
    /// which page shows, or one made from the page.
    ReviewOpened {
        agent_id: Vec<u8>,
        result: Result<(), ReviewError>,
        /// The file to open the page at, and the line of it.
        at: Option<At>,
        first: bool,
    },
    /// What the agent's review page draws from changed.
    ReviewChanged {
        agent_id: Vec<u8>,
    },
    /// Edits to the agent's review landed, or did not, those of `comments`
    /// among them; `reopen` opens it again after them.
    ReviewEdited {
        agent_id: Vec<u8>,
        comments: Vec<Vec<u8>>,
        result: Result<(), ReviewError>,
        reopen: bool,
    },
    /// A fetch of the review page's file bodies ended.
    ReviewFetched {
        agent_id: Vec<u8>,
        view: ui_view::ReviewView,
        comparison: Comparison,
        result: Result<(), ReviewError>,
    },
    /// More context on the review page was read, or could not be.
    ReviewContext {
        agent_id: Vec<u8>,
        ask: ui_view::ReviewContextAsk,
        result: Result<(), ReviewError>,
    },
    /// A sent review's round read from the agent's review: none when its
    /// host holds none of it; `unreachable` when the host was out of reach
    /// and the round comes from what was loaded of it.
    ReviewRound {
        agent_id: Vec<u8>,
        review: ui_view::SentReviewRef,
        text: String,
        round: Box<Result<Option<ui_runtime::review::Round>, ReviewError>>,
    },
    /// A send carrying the review's drafts may not have landed: the chip
    /// shows them again.
    ReviewUnsent {
        agent_id: Vec<u8>,
    },
    /// Following the agent's row read the review again, or could not.
    ReviewFollowed {
        agent_id: Vec<u8>,
        result: Result<Followed, ReviewError>,
    },
    /// What an open chat's look through the files draws from moved.
    FilesMoved {
        agent_id: Vec<u8>,
    },
    /// The folders offered for a new agent moved.
    ChoicesMoved,
    /// A file read off the agent's device, or why it was not.
    File {
        agent_id: Vec<u8>,
        link: ui_view::FileLink,
        read: Result<ui_view::FilePage, ui_view::FilesProblem>,
    },
    /// The files the agent has changed, for the chat's overview.
    Changes {
        agent_id: Vec<u8>,
        changes: wire::GetChangesResponse,
    },
    /// What deleting an agent takes with it, as its host previewed it
    /// (none from a host that runs no workspaces), or why it could not be
    /// asked, for home's delete confirmation.
    DeletePreviewed {
        agent: AgentKey,
        preview: Result<Option<wire::experimental::WorkspacesPreviewDeleteResponse>, String>,
    },
    /// Onboarding's and the settings screen's calls came back.
    Desk(desk::DeskEvent),
    /// The Usage screen's questions came back.
    Usage(usage::UsageEvent),
    /// What a host offers for a provider, for a new agent there.
    HostOffer {
        host: Vec<u8>,
        provider: String,
        hash: Vec<u8>,
        catalogue: wire::Catalogue,
    },
}

/// A host, a provider, and the catalogue hash the host named when asked.
type OfferAsked = (Vec<u8>, String, Option<Vec<u8>>);

/// What the loop does after a key.
#[derive(Debug, PartialEq)]
pub enum Flow {
    Continue,
    Quit,
}

pub struct OpenChat {
    pub session: Arc<Session>,
    pub view: ChatView,
    pub agent: AgentKey,
    /// The tool server failures this chat has shown, so it can tell when
    /// one of them recovers.
    servers_shown: tool_servers::Shown,
    /// The agent's review, made when its page or its chip first needs it.
    review: Option<ReviewLink>,
    /// The look through its device's files, made when they are first asked
    /// for.
    files: Option<Arc<Files>>,
}

/// An open chat's hold on its agent's review: the calls in flight, and the
/// row entry last followed.
struct ReviewLink {
    review: Arc<Review>,
    /// The row's mark as last handed to the review; None until a row is.
    followed: Option<Option<RowMark>>,
    following: bool,
    /// The bodies being fetched now.
    fetching: bool,
    /// The comparison a fetch failed for: not asked again until the page
    /// shows another, or is opened again.
    fetch_failed: Option<Comparison>,
}

impl OpenChat {
    /// Tells the session when the reader left or returned to the newest row.
    fn tell_following(&mut self) {
        if let Some(following) = self.view.following_moved() {
            self.session.follow(following);
        }
    }
}

/// How many recently closed chats stay warm so switching back reopens
/// instantaneously without re-downloading the initial tail over the socket.
const WARM_CHATS: usize = 4;

pub struct App {
    /// The node the terminal is attached to: its reads, and every act
    /// addressed through it to the host that owns what it acts on.
    client: Client,
    pub fleet: Arc<Fleet>,
    pub home: Home,
    /// A new agent's folder being chosen: the look through its device's
    /// folders, and the words and folder last asked by.
    choosing: Option<(Arc<Files>, Asked)>,
    pub chat: Option<OpenChat>,
    /// Recently left chats kept open in LRU order (newest last).
    warm: Vec<OpenChat>,
    pub config: TuiConfig,
    leader_pending: bool,
    /// When the leader was pressed, for its panel's pause.
    leader_since: Option<Instant>,
    quit_armed: Option<Instant>,
    help: bool,
    /// The keys reference's first line on screen.
    help_scroll: usize,
    notice: Option<(String, Tone, Instant)>,
    /// The tool server failures the footer has told about, across chats.
    servers_told: tool_servers::Told,
    opening: Option<AgentKey>,
    layout: Layout,
    /// A report asked for: the next frame drawn is the one it freezes.
    report_asked: bool,
    report: Option<crate::report::Report>,
    /// What hosts offer per provider, by hash, as asked for new agents.
    host_offers: HashMap<Vec<u8>, wire::Catalogue>,
    /// Each host's provider asked once per hash the host named.
    offers_asked: HashSet<OfferAsked>,
    /// A chat closed under the person: home takes no key until
    /// [`crate::chat::ASK_ARMS_MS`] pass with none, as an ask arms, so the
    /// rest of what they were typing never acts on another agent. The last
    /// key's time, or the close's.
    home_held: Option<i64>,
    /// Onboarding and settings, when the installation is served.
    desk: Option<desk::Desk>,
    /// The Usage screen, while it is open over home.
    usage: Option<usage::UsagePage>,
    /// When the person last pressed, clicked, scrolled or pasted, which an
    /// update waits on: see [`App::restart_at`].
    last_input: Instant,
    /// The terminal window has the person's keys, as far as it says: one
    /// that never reports its focus counts as having them.
    focused: bool,
    /// The chat last said to be in front of the person.
    front: Option<AgentKey>,
    /// A daemon version found not to be this client's update: running, but
    /// from a binary other than the one this client started from. Looked
    /// at again only once the daemon runs another.
    not_an_update: Option<String>,
    events: mpsc::UnboundedSender<AppEvent>,
    pub receiver: mpsc::UnboundedReceiver<AppEvent>,
}

fn now_ms() -> i64 {
    use client::Clock as _;
    SystemClock.now_ms()
}

/// The agent a fleet key names, as a call to its host is addressed.
fn agent_ref(key: &AgentKey) -> AgentRef {
    AgentRef {
        host_id: key.host.clone(),
        agent_id: key.agent.clone(),
    }
}

/// The draft as kept for the agent: without the chips of files still being
/// stored, which no later run of this client could finish.
fn composer_draft(editor: &crate::editor::Editor) -> wire::Draft {
    let mut editor = editor.clone();
    while let Some(at) = editor.find_attachment(crate::chat::pending) {
        editor.remove_attachment(at);
    }
    wire::Draft {
        text: editor.text().to_owned(),
        attachments: editor.attachments().to_vec(),
    }
}

/// Opens `agent`'s chat with a full tail, and the draft kept for it.
async fn opened(fleet: &Fleet, agent: AgentKey) -> AppEvent {
    let window = Window {
        tail: ui_runtime::OPEN_TAIL_ENTRIES,
        cap: CAP,
    };
    let result = fleet
        .open(&agent, window)
        .await
        .map_err(|error| error.to_string());
    let kept = fleet.kept_draft(&agent).await;
    AppEvent::Opened {
        agent,
        result,
        kept,
    }
}

/// Why the open chat can no longer be served.
struct ChatGone {
    /// In the person's terms.
    why: String,
    /// Its agent was deleted, rather than its host unlinked or its session
    /// ended.
    deleted: bool,
}

fn plain(error: InputError) -> String {
    match error {
        InputError::Rejected(reason) => {
            format!("not sent: {}", crate::chat::refusal_words(&reason))
        }
        InputError::Uncertain => error.to_string(),
    }
}

impl App {
    /// The terminal client on `client`'s node, its fleet `fleet` read
    /// from the same node.
    pub fn new(client: Client, fleet: Fleet, config: TuiConfig) -> App {
        let (events, receiver) = mpsc::unbounded_channel();
        let home = Home::new(Place {
            version: config.version.clone(),
            local_host: config.local_host.clone(),
            working_dir: config.working_dir.to_string_lossy().into_owned(),
        });
        let layout = Layout::load(config.layout.as_deref());
        App {
            layout,
            client,
            fleet: Arc::new(fleet),
            home,
            choosing: None,
            chat: None,
            warm: Vec::new(),
            config,
            leader_pending: false,
            leader_since: None,
            quit_armed: None,
            help: false,
            help_scroll: 0,
            notice: None,
            opening: None,
            report_asked: false,
            report: None,
            host_offers: HashMap::new(),
            home_held: None,
            offers_asked: HashSet::new(),
            servers_told: tool_servers::Told::default(),
            desk: None,
            usage: None,
            last_input: Instant::now(),
            focused: true,
            front: None,
            not_an_update: None,
            events,
            receiver,
        }
    }

    /// Serves onboarding and the settings screen through the
    /// installation's front door, and starts reading what they show.
    pub fn with_desk(mut self, config: DeskConfig) -> App {
        self.desk = Some(desk::Desk::new(config));
        self.start_desk();
        self
    }

    fn theme(&self) -> Theme {
        self.config.theme
    }

    pub fn notice(&mut self, words: impl Into<String>, tone: Tone) {
        self.notice = Some((words.into(), tone, Instant::now()));
    }

    /// Starts the work the images just drawn asked for: fetching bytes that
    /// are not here and decoding those that are, off the draw loop.
    pub fn fetch_thumbnails(&mut self) {
        let Some(chat) = self.chat.as_mut() else {
            return;
        };
        let Some(pixels) = chat.view.thumbs.pixels() else {
            return;
        };
        let agent_id = chat.view.agent_id.clone();
        let mut decoding = Vec::new();
        for hash in chat.view.thumbs.take_wanted() {
            // Not here yet: this starts its fetch, and the row changes when
            // it lands, which brings it round again.
            if let Some(bytes) = chat.session.blob(&hash) {
                chat.view.thumbs.decoding(hash.clone());
                decoding.push((hash, bytes));
            }
        }
        for (hash, bytes) in decoding {
            let agent_id = agent_id.clone();
            self.spawn(async move {
                let image = tokio::task::spawn_blocking(move || {
                    crate::chat::thumbs::decode(&bytes, pixels)
                })
                .await
                .ok()
                .flatten();
                Some(AppEvent::Thumbnail {
                    agent_id,
                    hash,
                    image,
                })
            });
        }
    }

    fn spawn<F>(&self, task: F)
    where
        F: Future<Output = Option<AppEvent>> + Send + 'static,
    {
        let events = self.events.clone();
        tokio::spawn(async move {
            if let Some(event) = task.await {
                let _ = events.send(event);
            }
        });
    }

    /// When the loop should wake with nothing else happening: the activity
    /// line's second, the quit guard's end, a notice's end.
    pub fn next_tick(&self) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut at = |instant: Instant| {
            next = Some(next.map_or(instant, |n| n.min(instant)));
        };
        if let Some(armed) = self.quit_armed {
            at(armed + QUIT_WINDOW);
        }
        if self.leader_pending
            && let Some(since) = self.leader_since
            && since.elapsed() < PANEL_AFTER
        {
            at(since + PANEL_AFTER);
        }
        if let Some((_, _, since)) = &self.notice {
            at(*since + NOTICE_FOR);
        }
        if let Some(chat) = &self.chat {
            let state = chat.session.state();
            if state.phase() == PhaseView::Working || state.transcript().is_empty() {
                at(Instant::now() + Duration::from_millis(250));
            }
            if chat.view.selecting_past_edge() {
                at(Instant::now() + Duration::from_millis(60));
            }
        }
        if let Some(renew) = self.desk_next_tick() {
            at(renew);
        }
        if let Some(read) = self.usage_next_tick() {
            at(read);
        }
        next
    }

    /// When this client restarts into a newer amux, if nothing is pressed
    /// first: once the person has been idle for the update's wait while
    /// this machine's daemon runs another version than this client. None
    /// while the versions match, or when this client never restarts.
    pub fn restart_at(&self) -> Option<Instant> {
        let update = self.config.self_update.as_ref()?;
        let fleet = self.fleet.state();
        let running = fleet
            .host(&self.config.local_host)
            .and_then(wire::HostEntry::version)?;
        if running.is_empty()
            || running == self.config.version
            || self.not_an_update.as_deref() == Some(running)
        {
            return None;
        }
        Some(self.last_input + update.idle)
    }

    /// Whether to restart now, as [`App::restart_at`] has come. A daemon of
    /// another version whose binary did not replace this client's (one
    /// started from elsewhere) is not this client's update: it stops
    /// looking until the daemon runs yet another version, rather than
    /// asking again each time it falls idle.
    pub fn restart_due(&mut self) -> bool {
        if self.restart_at().is_none_or(|at| Instant::now() < at) {
            return false;
        }
        let Some(update) = &self.config.self_update else {
            return false;
        };
        if update.replaced() {
            return true;
        }
        let fleet = self.fleet.state();
        self.not_an_update = fleet
            .host(&self.config.local_host)
            .and_then(wire::HostEntry::version)
            .map(str::to_owned);
        false
    }

    /// Drops what has expired; true when that changed the screen.
    pub fn tick(&mut self) -> bool {
        self.desk_tick();
        let theme = self.theme();
        if let Some(chat) = &mut self.chat {
            let state = chat.session.state();
            chat.view.edge_tick(&state, theme);
        }
        let mut changed = false;
        if self
            .quit_armed
            .is_some_and(|armed| armed.elapsed() >= QUIT_WINDOW)
        {
            self.quit_armed = None;
            changed = true;
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, _, since)| since.elapsed() >= NOTICE_FOR)
        {
            self.notice = None;
            changed = true;
        }
        changed || self.chat.is_some()
    }

    /// Opens the configured first chat once its row is in the fleet. The
    /// fleet keeps the open chat's entry and host current itself.
    pub fn fleet_changed(&mut self) {
        self.desk_fleet_changed();
        let fleet_state = self.fleet.state();
        let mut removed = Vec::new();
        self.warm.retain(|chat| {
            let keep = fleet_state.agent(&chat.agent).is_some();
            if !keep {
                removed.push(chat.agent.clone());
            }
            keep
        });
        drop(fleet_state);
        for agent in removed {
            self.fleet.unpark(&agent);
        }
        if let Some(id) = self.config.initial_chat.clone() {
            let agent = self.fleet.state().find(&id).map(ui_state::agent_key);
            if let Some(agent) = agent {
                self.config.initial_chat = None;
                self.open(agent);
            }
        }
    }

    pub fn event(&mut self, event: AppEvent) -> Flow {
        match event {
            AppEvent::Opened {
                agent,
                result,
                kept,
            } => {
                if self.opening.as_ref() != Some(&agent) {
                    if result.is_ok() {
                        self.fleet.close(&agent);
                    }
                    return Flow::Continue;
                }
                self.opening = None;
                match result {
                    Ok(session) => {
                        if let Some(open) = self.chat.take() {
                            self.keep_draft(&open);
                            self.park_chat(open);
                        }
                        let mut view = ChatView::new(agent.agent.clone(), now_ms());
                        if let Some(kept) = kept {
                            view.editor.set(&kept.text, kept.attachments);
                        }
                        view.leader = self.config.leader;
                        view.local = agent.host == self.config.local_host;
                        // The chat's overview opens as it was left; the
                        // composer has the keys either way.
                        view.pane_open = self.layout.overview_of(&agent.agent);
                        view.pane_folds = self.layout.folds_of(&agent.agent);
                        view.copy_on_select = !self.layout.no_copy_on_select;
                        self.home.select(agent.clone());
                        self.chat = Some(OpenChat {
                            session,
                            view,
                            agent,
                            servers_shown: tool_servers::Shown::default(),
                            review: None,
                            files: None,
                        });
                    }
                    Err(error) => {
                        self.notice(format!("could not open the chat: {error}"), Tone::Warn)
                    }
                }
            }
            AppEvent::Notice(words, tone) => self.notice(words, tone),
            AppEvent::DeletePreviewed { agent, preview } => {
                self.home
                    .delete_previewed(&agent, preview.as_ref().map(Option::as_ref));
            }
            AppEvent::Desk(event) => self.desk_event(event),
            AppEvent::Usage(event) => self.usage_event(event),
            AppEvent::Restore {
                agent_id,
                text,
                attachments,
                notice,
            } => {
                if let Some(notice) = notice {
                    self.notice(notice, Tone::Warn);
                }
                if let Some(chat) = self
                    .chat
                    .as_mut()
                    .filter(|chat| chat.view.agent_id == agent_id)
                {
                    chat.view.take_back(&text, attachments);
                }
            }
            AppEvent::Thumbnail {
                agent_id,
                hash,
                image,
            } => {
                if let Some(chat) = self
                    .chat
                    .as_mut()
                    .filter(|chat| chat.view.agent_id == agent_id)
                {
                    chat.view.thumbs.decoded(hash, image);
                }
            }
            AppEvent::Attached { agent_id, blob } => {
                let effects = match self
                    .chat
                    .as_mut()
                    .filter(|chat| chat.view.agent_id == agent_id)
                {
                    Some(chat) => {
                        let state = chat.session.state();
                        chat.view.attach_blob(&state, blob)
                    }
                    None => Vec::new(),
                };
                // A send that waited for the file goes now.
                for effect in effects {
                    self.chat_effect(effect);
                }
            }
            AppEvent::AttachFailed {
                agent_id,
                name,
                why,
            } => {
                if let Some(chat) = self
                    .chat
                    .as_mut()
                    .filter(|chat| chat.view.agent_id == agent_id)
                {
                    chat.view.attach_failed(&name, &why);
                }
                self.notice(format!("could not attach {name}: {why}"), Tone::Warn);
            }
            AppEvent::ReviewOpened {
                agent_id,
                result,
                at,
                first,
            } => self.review_opened(&agent_id, result, at, first),
            AppEvent::ReviewRound {
                agent_id,
                review,
                text,
                round,
            } => {
                if let Some(chat) = self.review_chat(&agent_id) {
                    chat.view.round_read(&review, *round, &text);
                }
            }
            AppEvent::ReviewUnsent { agent_id } => {
                if let Some(chat) = self.review_chat(&agent_id) {
                    chat.view.review_unsent();
                }
            }
            AppEvent::ReviewChanged { agent_id } => {
                if let Some(chat) = self.review_chat(&agent_id) {
                    sync_review_page(chat);
                }
            }
            AppEvent::ReviewEdited {
                agent_id,
                comments,
                result,
                reopen,
            } => self.review_edited(&agent_id, &comments, result, reopen),
            AppEvent::ReviewFetched {
                agent_id,
                view,
                comparison,
                result,
            } => {
                let Some(chat) = self.review_chat(&agent_id) else {
                    return Flow::Continue;
                };
                let Some(link) = &mut chat.review else {
                    return Flow::Continue;
                };
                link.fetching = false;
                if let Err(error) = result {
                    link.fetch_failed = Some(comparison);
                    if let Some(page) = &mut chat.view.review_page {
                        // The host answers NOT_FOUND for a snapshot it no
                        // longer keeps, and DATA_LOSS for one whose commits
                        // can no longer be read. Since the last review, that
                        // is the last round's: its comments show with the
                        // code saved with them. Of all changes, it is the
                        // page's own, which a refresh replaces.
                        let gone = matches!(&error, ReviewError::Rpc(rpc) if matches!(rpc.code(), Some(wire::ErrorCode::NotFound | wire::ErrorCode::DataLoss)));
                        match view {
                            ui_view::ReviewView::SinceLast if gone => {
                                page.notice(ui_view::ReviewNotice::RoundGone, true)
                            }
                            ui_view::ReviewView::All if gone => page.notice(
                                ui_view::ReviewNotice::SnapshotFailed {
                                    message: "this snapshot is gone from the agent's device".into(),
                                },
                                true,
                            ),
                            _ => {}
                        }
                        page.notice(ui_view::ReviewNotice::Unreachable, unreachable(&error));
                    }
                    self.notice(format!("could not read the files: {error}"), Tone::Warn);
                }
            }
            AppEvent::ReviewContext {
                agent_id,
                ask,
                result,
            } => {
                if let Some(chat) = self.review_chat(&agent_id) {
                    match result {
                        Ok(()) => sync_review_page(chat),
                        Err(error) => {
                            if let Some(page) = &mut chat.view.review_page {
                                page.unask(&ask);
                            }
                            self.notice(format!("could not read more lines: {error}"), Tone::Warn);
                        }
                    }
                }
            }
            AppEvent::ReviewFollowed { agent_id, result } => {
                if let Some(chat) = self.review_chat(&agent_id)
                    && let Some(link) = &mut chat.review
                {
                    link.following = false;
                    match result {
                        Ok(Followed::Same) => {}
                        Ok(Followed::Reread | Followed::Stale) => sync_review_page(chat),
                        // Not read: the next row entry asks again.
                        Err(_) => link.followed = None,
                    }
                }
            }
            AppEvent::FilesMoved { agent_id } => {
                if let Some(chat) = self.review_chat(&agent_id)
                    && let Some(files) = &chat.files
                    && let Some(pane) = &mut chat.view.files
                {
                    pane.moved(files.take());
                }
            }
            AppEvent::ChoicesMoved => {
                if let Some((files, _)) = &self.choosing
                    && let Some(choices) = files.take().choices
                {
                    self.home.take_choices(choices);
                }
            }
            AppEvent::File {
                agent_id,
                link,
                read,
            } => {
                if let Some(chat) = self
                    .chat
                    .as_mut()
                    .filter(|chat| chat.view.agent_id == agent_id)
                    && let Some(files) = &mut chat.view.files
                {
                    files.read(&link, read);
                }
            }
            AppEvent::Changes { agent_id, changes } => {
                if let Some(chat) = self
                    .chat
                    .as_mut()
                    .filter(|chat| chat.view.agent_id == agent_id)
                {
                    chat.view.changes = Some(changes);
                }
            }
            AppEvent::HostOffer {
                host,
                provider,
                hash,
                catalogue,
            } => {
                if let Some(setup) = self.home.open_setup() {
                    setup.offer(&host, &provider, &hash, &catalogue);
                }
                self.host_offers.insert(hash, catalogue);
            }
            AppEvent::Started { agent, made, open } => {
                self.home.started();
                if !open {
                    self.home.select(agent);
                    match made {
                        Some(made) => self.notice(format!("started {}", made.name), Tone::Info),
                        None => self.notice(START_UNKNOWN.to_owned(), Tone::Warn),
                    }
                }
            }
            AppEvent::StartFailed { agent, why } => {
                if self.opening.as_ref() == Some(&agent) {
                    self.opening = None;
                }
                let error = why.error.to_string();
                // Back to the draft it was started from, which says why and
                // takes what was written in the chat since. Its composer as
                // it stands is newer than what was last kept of it.
                let mut unsent = why.unsent;
                if self.chat.as_ref().is_some_and(|chat| chat.agent == agent)
                    && let Some(chat) = self.chat.take()
                {
                    unsent = Some(composer_draft(&chat.view.editor));
                    self.fleet.close(&agent);
                } else if let Some(at) = self.warm.iter().position(|chat| chat.agent == agent) {
                    self.warm.remove(at);
                    self.fleet.unpark(&agent);
                }
                let later = why.sent.into_iter().chain(unsent);
                if !self.home.start_failed(error.clone(), later, why.files) {
                    self.notice(format!("could not start the agent: {error}"), Tone::Warn);
                }
            }
        }
        Flow::Continue
    }

    fn open(&mut self, agent: AgentKey) {
        // A new agent's chat opens before the fleet lists it.
        if self.fleet.state().agent(&agent).is_none() && self.fleet.session(&agent).is_none() {
            return;
        }
        if self.chat.as_ref().is_some_and(|chat| chat.agent == agent) {
            self.opening = None;
            return;
        }
        if let Some(pos) = self.warm.iter().position(|chat| chat.agent == agent) {
            let parked = self.warm.remove(pos);
            if parked.session.state().transcript().running_turn().is_some() {
                // The agent started a turn while parked: unpark and take the
                // cold open path so earlier work folds behind `Earlier work ›`.
                self.fleet.unpark(&agent);
            } else {
                self.opening = None;
                if let Some(open) = self.chat.take() {
                    self.keep_draft(&open);
                    self.park_chat(open);
                }
                // Start a fresh ChatView (every turn and subagent group folded,
                // following at the newest row) while reusing the warm session,
                // feed cache, and unsent draft without any RPC round-trip.
                let kept = composer_draft(&parked.view.editor);
                self.fleet.reopen_warm(
                    &agent,
                    Window {
                        tail: ui_runtime::OPEN_TAIL_ENTRIES,
                        cap: CAP,
                    },
                );
                parked.session.follow(true);
                let mut view = ChatView::new(agent.agent.clone(), now_ms());
                view.feed_cache = parked.view.feed_cache;
                view.editor.set(&kept.text, kept.attachments);
                view.leader = self.config.leader;
                view.local = agent.host == self.config.local_host;
                view.pane_open = self.layout.overview_of(&agent.agent);
                view.pane_folds = self.layout.folds_of(&agent.agent);
                view.copy_on_select = !self.layout.no_copy_on_select;
                self.home.select(agent.clone());
                self.chat = Some(OpenChat {
                    session: parked.session,
                    view,
                    agent,
                    servers_shown: tool_servers::Shown::default(),
                    review: None,
                    files: None,
                });
                return;
            }
        }
        self.opening = Some(agent.clone());
        let fleet = self.fleet.clone();
        self.spawn(async move { Some(opened(&fleet, agent).await) });
    }

    /// Parks a closed chat in the LRU warm pool, evicting the oldest entry
    /// past [`WARM_CHATS`]. A chat with a running turn closes normally so
    /// reopening mid-turn folds earlier work behind `Earlier work ›`.
    fn park_chat(&mut self, chat: OpenChat) {
        let running = chat.session.state().transcript().running_turn().is_some();
        if running || self.fleet.state().agent(&chat.agent).is_none() {
            self.fleet.close(&chat.agent);
            return;
        }
        let agent = chat.agent.clone();
        let mut evicted_dup = false;
        self.warm.retain(|held| {
            if held.agent == agent {
                evicted_dup = true;
                false
            } else {
                true
            }
        });
        if evicted_dup {
            self.fleet.unpark(&agent);
        }
        self.fleet.park(
            &agent,
            Window {
                tail: ui_runtime::OPEN_TAIL_ENTRIES,
                cap: CAP,
            },
        );
        self.warm.push(chat);
        while self.warm.len() > WARM_CHATS {
            let evicted = self.warm.remove(0);
            self.fleet.unpark(&evicted.agent);
        }
    }

    /// Back to the fleet: the chat stays warm in the LRU pool; the fleet is home.
    pub fn close_chat(&mut self) {
        if let Some(chat) = self.chat.take() {
            self.home.select(chat.agent.clone());
            self.keep_draft(&chat);
            self.park_chat(chat);
        }
    }

    /// Back to the fleet from a chat whose agent was deleted: its draft
    /// goes with it, never saved.
    fn close_deleted_chat(&mut self) {
        if let Some(chat) = self.chat.take() {
            let mut was_warm = false;
            self.warm.retain(|held| {
                if held.agent == chat.agent {
                    was_warm = true;
                    false
                } else {
                    true
                }
            });
            if was_warm {
                self.fleet.unpark(&chat.agent);
            }
            self.fleet.close(&chat.agent);
        }
    }

    /// Keeps a closing chat's draft with this machine's daemon, for when it
    /// opens again and so it outlives this client. An empty one is saved
    /// too, so the chat reopens empty.
    fn keep_draft(&mut self, chat: &OpenChat) {
        // Refused prompts its composer took back are in the editor now:
        // forgotten, so they neither come back again nor count as words
        // still on their way back to the draft.
        let taken: Vec<ui_state::InputId> = ui_view::refused_prompts(&chat.session.state())
            .into_iter()
            .map(|refused| refused.input_id.0)
            .filter(|id| chat.view.took_back(id))
            .collect();
        for id in taken {
            chat.session.discard(&id);
        }
        self.fleet
            .keep_draft(&chat.agent, composer_draft(&chat.view.editor));
    }

    /// Hands the open chat's draft to this machine's daemon after every
    /// save asked for before; awaited as the client quits.
    pub fn keep_drafts(&mut self) -> impl std::future::Future<Output = ()> + Send + 'static {
        if let Some(chat) = &self.chat {
            self.fleet
                .keep_draft(&chat.agent, composer_draft(&chat.view.editor));
        }
        for chat in self.warm.drain(..) {
            self.fleet.unpark(&chat.agent);
        }
        let fleet = self.fleet.clone();
        async move { fleet.drafts_kept().await }
    }

    fn field_text(&self) -> bool {
        if self.desk_open() {
            return self.desk_field_text().unwrap_or(false);
        }
        if self.usage.is_some() {
            return false;
        }
        match &self.chat {
            Some(chat) => {
                let state = chat.session.state();
                chat.view.field_text(&state)
            }
            None => self.home.field_text(),
        }
    }

    /// Says which chat the person has in front of them, when it changed:
    /// what its agent finishes there is seen. None while another window has
    /// the keys, so a chat left open in a background tab sees nothing, nor
    /// while settings, help, or a review or a file at full size covers it.
    pub fn show_front(&mut self) {
        let covered = self.desk_open() || self.help;
        let front = self
            .chat
            .as_ref()
            .filter(|chat| self.focused && !covered && !chat.view.hidden_by_tool())
            .map(|chat| chat.agent.clone());
        if front != self.front {
            self.front.clone_from(&front);
            self.fleet.set_front(front);
        }
    }

    pub fn input(&mut self, event: Event) -> Flow {
        if let Event::FocusGained | Event::FocusLost = event {
            self.focused = event == Event::FocusGained;
            return Flow::Continue;
        }
        self.last_input = Instant::now();
        // A report has every key, click and paste until it is saved or
        // left: the frame under it is a picture of a moment that is over.
        if let Some(report) = &mut self.report {
            match event {
                Event::Key(key) if key.kind != KeyEventKind::Release => match report.key(key) {
                    crate::report::ReportAction::None => {}
                    crate::report::ReportAction::Cancel => self.report = None,
                    crate::report::ReportAction::Save => self.save_report(),
                },
                Event::Mouse(mouse) => report.mouse(mouse),
                Event::Paste(text) => report.paste(&text),
                _ => {}
            }
            return Flow::Continue;
        }
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key),
            Event::Paste(text) => {
                if self.help {
                    return Flow::Continue;
                }
                if self.desk_open() {
                    self.desk_paste(&text);
                    return Flow::Continue;
                }
                if self.usage.is_some() {
                    return Flow::Continue;
                }
                match &mut self.chat {
                    Some(chat) => {
                        let state = chat.session.state();
                        chat.view.paste_text(&state, &text);
                    }
                    None => self.home.paste(&text),
                }
                Flow::Continue
            }
            Event::Mouse(mouse) => {
                // The keys reference scrolls with the wheel when it is
                // taller than the screen.
                if self.help {
                    match mouse.kind {
                        crossterm::event::MouseEventKind::ScrollUp => {
                            self.help_scroll = self.help_scroll.saturating_sub(3)
                        }
                        crossterm::event::MouseEventKind::ScrollDown => self.help_scroll += 3,
                        _ => {}
                    }
                    return Flow::Continue;
                }
                if self.desk_open() {
                    self.desk_mouse(mouse);
                    return Flow::Continue;
                }
                if self.usage.is_some() {
                    self.usage_mouse(mouse);
                    return Flow::Continue;
                }
                let theme = self.theme();
                if let Some(chat) = &mut self.chat {
                    let effects = {
                        let state = chat.session.state();
                        chat.view.mouse(&state, mouse, theme)
                    };
                    chat.tell_following();
                    for effect in effects {
                        if let Some(flow) = self.chat_effect(effect) {
                            return flow;
                        }
                    }
                    return Flow::Continue;
                }
                let effects = {
                    let fleet = self.fleet.state();
                    self.home.mouse(&fleet, mouse)
                };
                for effect in effects {
                    if let Some(flow) = self.fleet_effect(effect) {
                        return flow;
                    }
                }
                Flow::Continue
            }
            _ => Flow::Continue,
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Flow {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.help {
            match key.code {
                KeyCode::Down | KeyCode::Char('j') => self.help_scroll += 1,
                KeyCode::Up | KeyCode::Char('k') => {
                    self.help_scroll = self.help_scroll.saturating_sub(1)
                }
                KeyCode::PageDown | KeyCode::Char(' ') => self.help_scroll += 10,
                KeyCode::PageUp => self.help_scroll = self.help_scroll.saturating_sub(10),
                _ => {
                    self.help = false;
                    self.help_scroll = 0;
                }
            }
            return Flow::Continue;
        }
        if key.code == KeyCode::Char('c') && ctrl {
            if self.field_text() {
                self.quit_armed = None;
                if self.desk_open() {
                    self.desk_kill_field();
                    return Flow::Continue;
                }
                match &mut self.chat {
                    Some(chat) => {
                        let state = chat.session.state();
                        chat.view.kill_field(&state)
                    }
                    None => self.home.kill_field(),
                };
                return Flow::Continue;
            }
            if self.quit_armed.take().is_some() {
                return Flow::Quit;
            }
            self.quit_armed = Some(Instant::now());
            return Flow::Continue;
        }
        self.quit_armed = None;
        // Onboarding, settings and usage have every other key: they are
        // whole screens of their own, with no chat under them.
        if self.desk_open() {
            self.leader_pending = false;
            self.desk_key(key);
            return Flow::Continue;
        }
        if self.usage.is_some() {
            self.leader_pending = false;
            self.usage_key(key);
            return Flow::Continue;
        }
        if key.code == KeyCode::Char(self.config.leader) && ctrl {
            self.leader_pending = true;
            self.leader_since = Some(Instant::now());
            return Flow::Continue;
        }
        if std::mem::take(&mut self.leader_pending) {
            self.leader_since = None;
            return self.chord(key);
        }
        match self.chat.is_some() {
            true => self.chat_key(key),
            false => self.fleet_key(key),
        }
    }

    fn chord(&mut self, key: KeyEvent) -> Flow {
        if key.code == KeyCode::Char(REPORT_KEY) {
            self.report_asked = true;
            return Flow::Continue;
        }
        let Some(chat) = &mut self.chat else {
            return Flow::Continue;
        };
        let state = chat.session.state();
        match key.code {
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('s') => {
                drop(state);
                self.close_chat();
            }
            KeyCode::Char('h') => {
                drop(state);
                self.close_chat();
                for effect in self.home.open_devices() {
                    self.fleet_effect(effect);
                }
            }
            KeyCode::Char(crate::home::SETTINGS_KEY) => {
                drop(state);
                self.open_settings();
            }
            KeyCode::Char(crate::usage_screen::USAGE_KEY) => {
                drop(state);
                self.open_usage();
            }
            KeyCode::Char('d') => return Flow::Quit,
            KeyCode::Char('o') if ctrl_held(&key) => chat.view.pane_toggle_key(),
            KeyCode::Char(PANE_CHORD) => chat.view.pane_toggle_key(),
            KeyCode::Char('n') => {
                let setup = sibling_setup(
                    &state,
                    self.fleet.state().agent(&chat.agent),
                    &self.config.local_host,
                )
                .sibling(state.agent().provider.as_str());
                drop(state);
                self.close_chat();
                self.home.new_agent(setup);
            }
            KeyCode::Char('r') => {
                drop(state);
                self.review(None);
            }
            KeyCode::Char('f') => {
                drop(state);
                self.open_files();
            }
            // Bare `x` only: Ctrl+X interrupts in a chat, and Ctrl held
            // through the leader must not turn an interrupt into a settle.
            KeyCode::Char('x') if !ctrl_held(&key) => {
                let agent = chat.agent.clone();
                drop(state);
                return self.settle_chat(agent);
            }
            _ => {}
        }
        Flow::Continue
    }

    /// `<leader> x`: home, settling the chat's agent there. An agent
    /// already settled stays in its chat: on home, `x` would offer to
    /// delete it, which is not what "settle" asked for.
    fn settle_chat(&mut self, agent: AgentKey) -> Flow {
        let settled = self
            .fleet
            .state()
            .agent(&agent)
            .is_some_and(|entry| entry.filing() == wire::Filing::Closed);
        if settled {
            self.notice("already settled", Tone::Info);
            return Flow::Continue;
        }
        self.close_chat();
        let effects = {
            let fleet = self.fleet.state();
            self.home.settle_from_chat(&fleet, agent)
        };
        for effect in effects {
            if let Some(flow) = self.fleet_effect(effect) {
                return flow;
            }
        }
        Flow::Continue
    }

    /// `<leader> r`, or a `[diff]` clicked: the agent's review page, at the
    /// file `at` when one is named.
    fn review(&mut self, at: Option<At>) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let native = matches!(chat.session.state().composer(), Composer::Native { .. });
        // A subagent works in its parent's folder: the changes are the
        // parent's to review.
        if native {
            self.notice(
                "a subagent's changes are reviewed from its parent",
                Tone::Info,
            );
            return;
        }
        let first = chat.view.review_page.is_none();
        if first {
            self.notice("opening the review…", Tone::Info);
        } else {
            let at = at.as_ref().map(|(path, line)| (path.as_str(), *line));
            let page = chat.view.open_review_page(at);
            page.notice(ui_view::ReviewNotice::Unreachable, false);
        }
        self.open_review(false, at, first);
    }

    /// Opens the agent's review at its host; `first` decides from the
    /// answer which page shows.
    fn open_review(&mut self, refresh: bool, at: Option<At>, first: bool) {
        let Some(review) = self.review_link().map(|link| link.review.clone()) else {
            return;
        };
        let agent_id = self.chat.as_ref().map(|chat| chat.view.agent_id.clone());
        let Some(agent_id) = agent_id else {
            return;
        };
        if let Some(link) = self.chat.as_mut().and_then(|chat| chat.review.as_mut()) {
            link.fetch_failed = None;
        }
        self.spawn(async move {
            let result = review.open(None, refresh).await.map(drop);
            Some(AppEvent::ReviewOpened {
                agent_id,
                result,
                at,
                first,
            })
        });
    }

    /// The open chat's hold on its agent's review, made on first use, with
    /// a task telling the loop each time what its page draws from changes.
    fn review_link(&mut self) -> Option<&mut ReviewLink> {
        let events = self.events.clone();
        let chat = self.chat.as_mut()?;
        if chat.review.is_none() {
            let review = Arc::new(chat.session.reviews());
            let mut changed = review.changed();
            let agent_id = chat.view.agent_id.clone();
            // Ends when the review goes with the chat.
            tokio::spawn(async move {
                while changed.changed().await.is_ok() {
                    let event = AppEvent::ReviewChanged {
                        agent_id: agent_id.clone(),
                    };
                    if events.send(event).is_err() {
                        break;
                    }
                }
            });
            chat.review = Some(ReviewLink {
                review,
                followed: None,
                following: false,
                fetching: false,
                fetch_failed: None,
            });
        }
        chat.review.as_mut()
    }

    /// The open chat's look through its device's files, made on first use,
    /// with a task telling the loop each time what it draws from moves.
    fn files(&mut self) -> Option<Arc<Files>> {
        let events = self.events.clone();
        let fleet = self.fleet.clone();
        let chat = self.chat.as_mut()?;
        Some(
            chat.files
                .get_or_insert_with(|| {
                    let files = fleet.files(&chat.agent.host, Some(&chat.agent));
                    let mut changed = files.changed();
                    let agent_id = chat.view.agent_id.clone();
                    // Ends when the look goes with the chat.
                    tokio::spawn(async move {
                        while changed.changed().await.is_ok() {
                            let agent_id = agent_id.clone();
                            if events.send(AppEvent::FilesMoved { agent_id }).is_err() {
                                break;
                            }
                        }
                    });
                    let begun = files.clone();
                    tokio::spawn(async move { begun.begin().await });
                    files
                })
                .clone(),
        )
    }

    /// `<leader> f`, or the folder in the header clicked.
    fn open_files(&mut self) {
        if self.files().is_some()
            && let Some(chat) = &mut self.chat
        {
            chat.view.open_files();
        }
    }

    /// Asks what the reader wants of the files.
    fn ask_files(&mut self, ask: FilesAsk) {
        let Some(files) = self.files() else {
            return;
        };
        match ask {
            FilesAsk::Toggle(path) => files.toggle(&path),
            FilesAsk::Search(words) => files.search(words.as_deref()),
            FilesAsk::Whole(path) => files.whole(&path),
            FilesAsk::Refresh => {
                tokio::spawn(async move { files.refresh().await });
            }
        }
    }

    /// The open chat, when it is `agent_id`'s.
    fn review_chat(&mut self, agent_id: &[u8]) -> Option<&mut OpenChat> {
        self.chat
            .as_mut()
            .filter(|chat| chat.view.agent_id == agent_id)
    }

    fn review_opened(
        &mut self,
        agent_id: &[u8],
        result: Result<(), ReviewError>,
        at: Option<At>,
        first: bool,
    ) {
        let at = at.as_ref().map(|(path, line)| (path.as_str(), *line));
        let Some(chat) = self
            .chat
            .as_mut()
            .filter(|chat| chat.view.agent_id == agent_id)
        else {
            return;
        };
        let held = chat
            .review
            .as_ref()
            .is_some_and(|link| link.review.summary().is_some());
        if let Err(ReviewError::Rpc(error)) = &result
            && first
            && !held
        {
            self.notice(format!("could not open the review: {error}"), Tone::Warn);
            return;
        }
        if first {
            chat.view.open_review_page(at);
            self.notice = None;
        }
        let Some(page) = &mut chat.view.review_page else {
            return;
        };
        let unreachable = result.as_ref().is_err_and(unreachable);
        page.notice(ui_view::ReviewNotice::Unreachable, unreachable);
        let failed = match &result {
            Err(ReviewError::Rpc(error)) if !unreachable => Some(error.to_string()),
            _ => None,
        };
        let stale: Vec<ui_view::ReviewNotice> = page
            .state()
            .notices
            .iter()
            .filter(|notice| matches!(notice, ui_view::ReviewNotice::SnapshotFailed { .. }))
            .cloned()
            .collect();
        for notice in stale {
            page.notice(notice, false);
        }
        if let Some(message) = failed {
            page.notice(ui_view::ReviewNotice::SnapshotFailed { message }, true);
        }
        sync_review_page(chat);
        if first
            && let Some((path, line)) = at
            && let Some(page) = &mut chat.view.review_page
        {
            page.show_file(path, line);
        }
    }

    fn review_edited(
        &mut self,
        agent_id: &[u8],
        comments: &[Vec<u8>],
        result: Result<(), ReviewError>,
        reopen: bool,
    ) {
        let Some(chat) = self.review_chat(agent_id) else {
            return;
        };
        if let Some(page) = &mut chat.view.review_page {
            page.edited(comments, result.clone().map_err(|error| error.to_string()));
            page.notice(
                ui_view::ReviewNotice::Unreachable,
                result.as_ref().is_err_and(unreachable),
            );
        }
        match result {
            Ok(()) => {
                // Starting over answers a review with nothing in it, which
                // the page shows until the first look it reopens on: no
                // earlier round is left to be gone.
                if reopen && let Some(page) = &mut chat.view.review_page {
                    page.notice(ui_view::ReviewNotice::RoundGone, false);
                }
                sync_review_page(chat);
                if reopen {
                    self.open_review(false, None, false);
                }
            }
            Err(error) => self.notice(format!("the review did not change: {error}"), Tone::Warn),
        }
    }

    /// Keeps the open review page fed: follows the agent's row as its
    /// review entry moves, and fetches the bodies its view still needs.
    fn feed_review_page(&mut self) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let Some(page) = &chat.view.review_page else {
            return;
        };
        let Some(link) = &mut chat.review else {
            return;
        };
        let agent_id = chat.view.agent_id.clone();
        let mark = RowMark::of(chat.session.state().agent());
        let mut tasks: Vec<std::pin::Pin<Box<dyn Future<Output = Option<AppEvent>> + Send>>> =
            Vec::new();
        if !link.following && link.followed.as_ref() != Some(&mark) {
            link.followed = Some(mark);
            link.following = true;
            let review = link.review.clone();
            let row = chat.session.state().agent().clone();
            let agent_id = agent_id.clone();
            tasks.push(Box::pin(async move {
                let result = review.follow(&row).await;
                Some(AppEvent::ReviewFollowed { agent_id, result })
            }));
        }
        let comparison = page.page().header.as_ref().map(Comparison::of_page);
        if !link.fetching
            && !page.to_fetch().is_empty()
            && let Some(comparison) = comparison
            && link.fetch_failed.as_ref() != Some(&comparison)
        {
            link.fetching = true;
            link.fetch_failed = None;
            let review = link.review.clone();
            let view = page.view();
            let paths = page.to_fetch().to_vec();
            tasks.push(Box::pin(async move {
                let result = review.files(&comparison, &paths).await.map(drop);
                Some(AppEvent::ReviewFetched {
                    agent_id,
                    view,
                    comparison,
                    result,
                })
            }));
        }
        for task in tasks {
            self.spawn(task);
        }
    }

    fn fleet_key(&mut self, key: KeyEvent) -> Flow {
        if let Some(since) = self.home_held {
            let now = now_ms();
            if now.saturating_sub(since) < crate::chat::ASK_ARMS_MS {
                self.home_held = Some(now);
                return Flow::Continue;
            }
            self.home_held = None;
        }
        let effects = {
            let fleet = self.fleet.state();
            self.home.key(&fleet, key)
        };
        for effect in effects {
            if let Some(flow) = self.fleet_effect(effect) {
                return flow;
            }
        }
        Flow::Continue
    }

    /// Files an agent as the person asked, saying so only when it fails.
    fn file(&mut self, agent: AgentKey, filing: wire::Filing, verb: &'static str) {
        let fleet = self.fleet.clone();
        self.spawn(async move {
            fleet
                .file(&agent, filing)
                .await
                .err()
                .map(|error| AppEvent::Notice(format!("could not {verb}: {error}"), Tone::Warn))
        });
    }

    fn fleet_effect(&mut self, effect: FleetEffect) -> Option<Flow> {
        let client = self.client.clone();
        match effect {
            FleetEffect::Quit => return Some(Flow::Quit),
            FleetEffect::Help => self.help = true,
            FleetEffect::Settings => self.open_settings(),
            FleetEffect::Usage => self.open_usage(),
            FleetEffect::FinishSetup => self.finish_setup(),
            FleetEffect::DismissSetup => self.dismiss_setup(),
            FleetEffect::DismissCard(card) => self.dismiss_card(card),
            FleetEffect::OpenTrial => self.open_trial(),
            FleetEffect::Report => self.report_asked = true,
            FleetEffect::Open(agent) => self.open(agent),
            FleetEffect::PasteClipboard => {
                if let Err(error) = self.home.paste_clipboard(read_clipboard()) {
                    self.notice(error, Tone::Warn);
                }
            }
            FleetEffect::Start {
                setup,
                text,
                attachments,
                files,
                open,
            } => {
                let first = FirstMessage {
                    input_id: inputs::input_id(),
                    text,
                    attachments,
                    files,
                };
                let request = setup.request(inputs::input_id(), None);
                let start = self.fleet.start(&setup.host, request, first);
                let agent = start.key.clone();
                // The chat opens at the press, the first message drawn as
                // sent while the host makes the agent. The answer is asked
                // for once it has: a refusal closes the chat, so one that
                // came first would leave nothing to close.
                if open {
                    self.opening = Some(agent.clone());
                }
                let fleet = self.fleet.clone();
                let events = self.events.clone();
                self.spawn(async move {
                    if open {
                        let _ = events.send(opened(&fleet, agent.clone()).await);
                    }
                    Some(match start.answered().await {
                        Ok(made) => AppEvent::Started {
                            agent,
                            made: made.map(Box::new),
                            open,
                        },
                        Err(why) => AppEvent::StartFailed { agent, why },
                    })
                });
            }
            FleetEffect::Rename { agent, name } => self.spawn(async move {
                let renamed = client.agent(&agent_ref(&agent)).rename(&name).await;
                renamed
                    .err()
                    .map(|error| AppEvent::Notice(format!("could not rename: {error}"), Tone::Warn))
            }),
            FleetEffect::Ignore { host, ignored } => self.spawn(async move {
                let changed = client.admin().set_ignored(host, ignored).await;
                changed
                    .err()
                    .map(|error| AppEvent::Notice(error.to_string(), Tone::Warn))
            }),
            FleetEffect::Pair(act) => self.pair_act(act),
            FleetEffect::AddOverSsh(act) => self.add_act(act),
            FleetEffect::Unpair { host, will } => self.spawn(async move {
                let unpaired = client.admin().unpair(host, will.is_some()).await;
                Some(match unpaired {
                    Ok(peer) => AppEvent::Notice(
                        crate::pair::with_others(format!("unpaired {}", peer.name), will),
                        Tone::Info,
                    ),
                    Err(error) => {
                        AppEvent::Notice(format!("could not unpair: {error}"), Tone::Warn)
                    }
                })
            }),
            FleetEffect::DevicesSeen => self.spawn(async move {
                // Nothing to say: the dot is still there if this failed.
                let _ = client.admin().devices_seen().await;
                None
            }),
            FleetEffect::CancelClose(agent) => self.fleet.cancel_close(&agent),
            FleetEffect::Close(agent) => {
                let fleet = self.fleet.clone();
                self.spawn(async move {
                    // A settle whose host cannot be reached is held by the
                    // fleet and shown on the agent's row until it goes.
                    match fleet.close_agent(&agent).await {
                        Ok(_) => None,
                        Err(error) => Some(AppEvent::Notice(
                            format!("could not settle: {error}"),
                            Tone::Warn,
                        )),
                    }
                })
            }
            FleetEffect::RemoveFolder {
                host,
                folder,
                pinned,
            } => self.spawn(async move {
                let host = client.host(&host);
                let changed = if pinned {
                    host.pin_folder(&folder, false).await
                } else {
                    host.remove_folder(&folder).await
                };
                changed.err().map(|error| {
                    AppEvent::Notice(format!("could not remove the folder: {error}"), Tone::Warn)
                })
            }),
            FleetEffect::Pin(agent) => self.file(agent, wire::Filing::Pinned, "pin"),
            FleetEffect::Unpin(agent) => self.file(agent, wire::Filing::Open, "unpin"),
            FleetEffect::PreviewDelete(agent) => self.spawn(async move {
                let preview = client
                    .agent(&agent_ref(&agent))
                    .preview_delete()
                    .await
                    .map_err(|error| error.to_string());
                Some(AppEvent::DeletePreviewed { agent, preview })
            }),
            FleetEffect::Delete(agent, discard) => self.spawn(async move {
                let deleted = client.agent(&agent_ref(&agent)).delete(discard).await;
                Some(match deleted {
                    Ok(_) => AppEvent::Notice("deleted".into(), Tone::Info),
                    Err(error) => {
                        AppEvent::Notice(format!("could not delete: {error}"), Tone::Warn)
                    }
                })
            }),
        }
        None
    }

    fn chat_key(&mut self, key: KeyEvent) -> Flow {
        let theme = self.theme();
        let Some(chat) = &mut self.chat else {
            return Flow::Continue;
        };
        let effects = {
            let state = chat.session.state();
            if chat.view.opens_help(&state, key) {
                self.help = true;
                return Flow::Continue;
            }
            chat.view.key_at(&state, key, theme, now_ms())
        };
        // Before any send the key made: sending a prompt is a return to
        // the newest row.
        chat.tell_following();
        for effect in effects {
            if let Some(flow) = self.chat_effect(effect) {
                return flow;
            }
        }
        Flow::Continue
    }

    fn chat_effect(&mut self, effect: ChatEffect) -> Option<Flow> {
        let chat = self.chat.as_mut()?;
        let session = chat.session.clone();
        let agent_id = chat.view.agent_id.clone();
        match effect {
            // A refusal, a send that raced the exit among them, comes back
            // through the chat's own state: its words return to the
            // composer with why it was not sent.
            ChatEffect::Prompt { text, attachments } => {
                // The composer as the send left it, so the words sent do not
                // come back as the draft.
                self.fleet
                    .keep_draft(&chat.agent, composer_draft(&chat.view.editor));
                self.spawn(async move {
                    session.send_prompt(&text, attachments).await;
                    None
                })
            }
            ChatEffect::Resume { text, attachments }
                if text.trim().is_empty() && attachments.is_empty() =>
            {
                self.spawn(async move {
                    session.resume().await.err().map(|error| {
                        AppEvent::Notice(format!("could not resume: {error}"), Tone::Warn)
                    })
                })
            }
            ChatEffect::Resume { text, attachments } => self.spawn(async move {
                let prompt = inputs::submission(&text, attachments.clone());
                match session.resume_with(prompt).await {
                    Ok(_) => None,
                    Err(error) => Some(AppEvent::Restore {
                        agent_id,
                        text,
                        attachments,
                        notice: Some(format!("could not resume: {error}")),
                    }),
                }
            }),
            // The card itself says it was rejected, not confirmed or held.
            ChatEffect::Answer(input) => self.spawn(async move {
                let _ = session.answer(input).await;
                None
            }),
            ChatEffect::StopJob { key } => {
                self.spawn(async move {
                    session.stop_job(&key).await.err().map(|error| {
                        AppEvent::Notice(format!("stop job {}", plain(error)), Tone::Warn)
                    })
                })
            }
            ChatEffect::Interrupt => self.spawn(async move {
                session
                    .interrupt()
                    .await
                    .err()
                    .map(|error| AppEvent::Notice(format!("stop {}", plain(error)), Tone::Warn))
            }),
            ChatEffect::Withdraw {
                id,
                text,
                attachments,
            } => self.spawn(async move {
                match session.withdraw(&id).await {
                    Ok(()) => Some(AppEvent::Restore {
                        agent_id,
                        text,
                        attachments,
                        notice: None,
                    }),
                    Err(error) => Some(AppEvent::Notice(
                        format!("withdraw {}", plain(error)),
                        Tone::Warn,
                    )),
                }
            }),
            ChatEffect::SendNow { id } => {
                self.spawn(async move {
                    session.send_now(&id).await.err().map(|error| {
                        AppEvent::Notice(format!("send now {}", plain(error)), Tone::Warn)
                    })
                })
            }
            ChatEffect::Resend { id } => self.spawn(async move {
                session.resend(&id).await;
                None
            }),
            ChatEffect::Discard { id } => session.discard(&id),
            // Refused by the host (the name taken, the host away), the
            // command goes back to the composer to fix, with why.
            ChatEffect::Rename(name) => {
                let agent = self.client.agent(&agent_ref(&chat.agent));
                self.spawn(async move {
                    agent
                        .rename(&name)
                        .await
                        .err()
                        .map(|error| AppEvent::Restore {
                            agent_id,
                            text: format!("/rename {name}"),
                            attachments: Vec::new(),
                            notice: Some(format!("not renamed: {error}")),
                        })
                })
            }
            ChatEffect::Page => {
                {
                    let state = session.state();
                    chat.view.page_sent(&state);
                }
                self.spawn(async move {
                    session
                        .page_older()
                        .await
                        .err()
                        .map(|error| AppEvent::Notice(error.to_string(), Tone::Warn))
                });
            }
            // Its device out of reach, the turn's line says so; anything
            // else is worth a word.
            // A read that fails is told on the turn's own line, which the
            // session marks unreachable or failed, so nothing else says it.
            ChatEffect::OpenTurn(turn) => self.spawn(async move {
                let _ = session.open_turn(turn).await;
                None
            }),
            ChatEffect::CloseTurn(turn) => session.close_turn(turn),
            ChatEffect::Paste => match chat.view.paste(&session.state(), read_clipboard()) {
                Ok(Some(effect)) => return self.chat_effect(effect),
                Ok(None) => {}
                Err(error) => self.notice(error, Tone::Warn),
            },
            ChatEffect::Attach { name, mime, bytes } => {
                self.notice(format!("attaching {name}…"), Tone::Info);
                self.spawn(async move {
                    Some(match session.put_blob(&name, &mime, bytes).await {
                        Ok(blob) => AppEvent::Attached { agent_id, blob },
                        Err(error) => AppEvent::AttachFailed {
                            agent_id,
                            name,
                            why: error.to_string(),
                        },
                    })
                });
            }
            ChatEffect::Review => self.review(None),
            ChatEffect::ReviewAt { path, line } => self.review(Some((path, line))),
            ChatEffect::ReviewOpen { refresh } => self.open_review(refresh, None, false),
            ChatEffect::ReviewEdit { edits, reopen } => {
                let review = self.review_link().map(|link| link.review.clone())?;
                let comments = (edits.iter())
                    .filter_map(|edit| match edit.of.as_ref()? {
                        wire::review_edit::Of::Put(put) => Some(put.id.clone()),
                        wire::review_edit::Of::Delete(id) => Some(id.clone()),
                        _ => None,
                    })
                    .collect();
                self.spawn(async move {
                    let result = review.edit(edits).await.map(drop);
                    Some(AppEvent::ReviewEdited {
                        agent_id,
                        comments,
                        result,
                        reopen,
                    })
                });
            }
            ChatEffect::ReviewMark { path, read } => {
                let review = self.review_link().map(|link| link.review.clone())?;
                self.spawn(async move {
                    let result = review.mark(&path, read).await;
                    Some(AppEvent::ReviewEdited {
                        agent_id,
                        comments: Vec::new(),
                        result,
                        reopen: false,
                    })
                });
            }
            ChatEffect::OpenFiles => self.open_files(),
            ChatEffect::Files(ask) => self.ask_files(ask),
            ChatEffect::AddToMessage(words) => {
                let added = chat.view.add_to_message(&session.state(), &words);
                if let Err(why) = added {
                    self.notice(why, Tone::Info);
                }
            }
            ChatEffect::ReviewContext(ask) => {
                let comparison = chat
                    .view
                    .review_page
                    .as_ref()
                    .and_then(|page| page.page().header.as_ref())
                    .map(Comparison::of_page)?;
                let review = self.review_link().map(|link| link.review.clone())?;
                self.spawn(async move {
                    let lines = wire::ReviewLineRange {
                        start: ask.start,
                        end: ask.end,
                    };
                    let result = review
                        .context(&comparison, &ask.path, lines)
                        .await
                        .map(drop);
                    Some(AppEvent::ReviewContext {
                        agent_id,
                        ask,
                        result,
                    })
                });
            }
            ChatEffect::PromptWithReview { text, attachments } => {
                self.fleet
                    .keep_draft(&chat.agent, composer_draft(&chat.view.editor));
                let review = self.review_link().map(|link| link.review.clone())?;
                self.spawn(async move {
                    send_with_review(&session, &review, agent_id, text, attachments).await
                });
            }
            ChatEffect::OpenUrl(url) => {
                if let Err(error) = open_url(&url) {
                    self.notice(format!("could not open the link: {error}"), Tone::Warn);
                }
            }
            ChatEffect::ReviewRound { review, text } => {
                chat.view.open_round(&review);
                // Read apart from the review page's own review, so the
                // snapshot that page shows never moves under it.
                let reviews = chat.session.reviews();
                self.spawn(async move {
                    let round = Box::new(reviews.round(&review.review_id, &review.input_id).await);
                    Some(AppEvent::ReviewRound {
                        agent_id,
                        review,
                        text,
                        round,
                    })
                });
            }
            ChatEffect::ReadFile { link, from_top } => {
                let files = self.files()?;
                self.spawn(async move {
                    let read = match from_top {
                        true => files.read_from_top(&link).await,
                        false => files.read(&link).await,
                    };
                    Some(AppEvent::File {
                        agent_id,
                        link,
                        read,
                    })
                });
            }
            ChatEffect::OpenBytes { name, bytes } => {
                self.spawn(async move {
                    let opening = name.clone();
                    let opened =
                        tokio::task::spawn_blocking(move || open_attachment(&opening, "", &bytes))
                            .await
                            .unwrap_or_else(|error| Err(std::io::Error::other(error)));
                    opened.err().map(|error| {
                        AppEvent::Notice(format!("could not open {name}: {error}"), Tone::Warn)
                    })
                });
            }
            ChatEffect::OpenAttachment(blob) => {
                self.notice(format!("opening {}…", blob.name), Tone::Info);
                self.spawn(async move {
                    let result = match session.attachment(&blob.hash).await {
                        Ok(bytes) => {
                            let (name, mime) = (blob.name.clone(), blob.mime.clone());
                            tokio::task::spawn_blocking(move || {
                                open_attachment(&name, &mime, &bytes)
                            })
                            .await
                            .unwrap_or_else(|error| Err(std::io::Error::other(error)))
                        }
                        Err(error) => Err(std::io::Error::other(error.to_string())),
                    };
                    result.err().map(|error| {
                        AppEvent::Notice(
                            format!("could not open {}: {error}", blob.name),
                            Tone::Warn,
                        )
                    })
                });
            }
            ChatEffect::RetryBlob(hash) => session.fetch_blob(&hash),
            ChatEffect::Home => self.close_chat(),
            ChatEffect::Press(key) => {
                // The leader clicked shows its panel at once: the click is
                // the pause.
                if key.code == KeyCode::Char(self.config.leader)
                    && key.modifiers.contains(KeyModifiers::CONTROL)
                {
                    self.leader_pending = true;
                    self.leader_since = Instant::now().checked_sub(PANEL_AFTER);
                    return None;
                }
                return Some(self.key(key));
            }
            ChatEffect::Chord(letter) => {
                self.leader_pending = false;
                self.leader_since = None;
                return Some(self.chord(KeyEvent::new(KeyCode::Char(letter), KeyModifiers::NONE)));
            }
            ChatEffect::OpenAgent(agent) => {
                if self.fleet.state().agent(&agent).is_none() {
                    self.notice("that agent is not listed yet", Tone::Info);
                } else {
                    self.open(agent);
                }
            }
            ChatEffect::Notice(words) => self.notice(words, Tone::Info),
            ChatEffect::Copy(text) => self.copy(&text),
        }
        None
    }

    /// Text onto the clipboard: this machine's directly when it is the one
    /// the person sits at, since a terminal may refuse the sequence that
    /// reaches it from over ssh.
    fn copy(&mut self, text: &str) {
        if self.config.system_clipboard {
            crate::clipboard::write_text(text);
        }
        match crate::terminal::write_osc52(&mut std::io::stdout(), text) {
            Ok(Some(notice)) => self.notice(notice, Tone::Info),
            Ok(None) => {}
            Err(error) => self.notice(format!("could not copy: {error}"), Tone::Warn),
        }
    }

    /// Why the open chat can no longer be served, in the person's terms:
    /// its agent deleted, or its host no longer linked to this machine (the
    /// runtime says only that it knows no such agent). None while it can.
    fn chat_gone(&self) -> Option<ChatGone> {
        let chat = self.chat.as_ref()?;
        let fleet = self.fleet.state();
        // A new agent's chat waits for its start's answer, which closes it
        // if the host refused.
        if !chat.session.agent_exists() {
            return None;
        }
        let ended = chat.session.ended();
        let listed = fleet.agent(&chat.agent).is_some();
        // An agent the fleet stopped listing, once the fleet is current.
        let dropped =
            !listed && fleet.caught_up() && fleet.connection() == ui_state::Connection::Live;
        if ended.is_none() && !dropped {
            return None;
        }
        let state = chat.session.state();
        let linked = fleet
            .host(&chat.agent.host)
            .is_some_and(|host| host.trusted().is_some());
        let host = state
            .host()
            .map(|host| host.name().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "its device".to_owned());
        let not_found = ended
            .as_ref()
            .is_some_and(|error| error.code() == Some(wire::ErrorCode::NotFound));
        let (why, deleted) = match ended {
            _ if !linked && (dropped || not_found) => {
                (format!("{host} is no longer linked to this device"), false)
            }
            _ if dropped || not_found => (format!("{} was deleted", state.agent().name), true),
            Some(error) => (error.to_string(), false),
            None => return None,
        };
        Some(ChatGone { why, deleted })
    }

    /// What the loop does before each frame: a deleted agent's open chat
    /// closes to the fleet, a draft whose words could not go is saved, a
    /// tool server newly failing is told in the footer, and the changed
    /// files its overview lists are fetched when it asks.
    pub fn housekeep(&mut self) {
        if let Some(gone) = self.chat_gone() {
            if gone.deleted {
                self.close_deleted_chat();
            } else {
                self.close_chat();
            }
            self.home_held = Some(now_ms());
            self.notice(format!("the chat closed: {}", gone.why), Tone::Warn);
            return;
        }
        self.ask_host_offers();
        self.ask_folders();
        self.ask_choices();
        let Some(chat) = &mut self.chat else {
            return;
        };
        if chat.view.take_draft_owed() {
            self.fleet
                .keep_draft(&chat.agent, composer_draft(&chat.view.editor));
        }
        let (news, wanted) = {
            let state = chat.session.state();
            let news = self.servers_told.look(
                &chat.agent.host,
                &state.agent_state().servers,
                &mut chat.servers_shown,
            );
            (news, chat.view.wants_changes(&state))
        };
        if let Some(words) = news {
            self.notice = Some((words, Tone::Warn, Instant::now()));
        }
        if wanted {
            let session = chat.session.clone();
            let agent_id = chat.view.agent_id.clone();
            self.spawn(async move {
                let changes = session.changes().await.ok()?;
                Some(AppEvent::Changes { agent_id, changes })
            });
        }
        self.feed_review_page();
    }

    /// While a new agent is being set up: the folders its host offers, as
    /// its entry in the inventory says them now, so a repository pinned
    /// since shows.
    fn ask_folders(&mut self) {
        let Some(setup) = self.home.open_setup() else {
            return;
        };
        let host = setup.host.clone();
        let folders: Vec<OfferedFolder> = self
            .fleet
            .state()
            .host(&host)
            .map(|entry| {
                entry
                    .folders
                    .iter()
                    .map(|folder| OfferedFolder {
                        path: folder.path.clone(),
                        last_used_ms: folder.last_used_ms,
                        repository: folder.checkout.is_some(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !setup.holds_folders(&host, &folders) {
            self.home.take_folders(&host, &folders);
        }
    }

    /// While a new agent's folder is being chosen: the folders on its
    /// device that answer what is typed.
    fn ask_choices(&mut self) {
        let Some((host, words, inside)) = self.home.choosing_folder() else {
            self.choosing = None;
            return;
        };
        let asked = Some((words.to_owned(), inside.map(str::to_owned)));
        if (self.choosing.as_ref()).is_none_or(|(files, _)| files.host() != host) {
            let files = self.fleet.files(host, None);
            let mut changed = files.changed();
            let events = self.events.clone();
            // Ends when the look goes.
            tokio::spawn(async move {
                while changed.changed().await.is_ok() {
                    if events.send(AppEvent::ChoicesMoved).is_err() {
                        break;
                    }
                }
            });
            self.choosing = Some((files, None));
        }
        if let Some((files, last)) = &mut self.choosing
            && *last != asked
        {
            files.choose(words, inside);
            *last = asked;
        }
    }

    /// While a new agent is being set up: what its host offers for each
    /// provider, asked once per version the host names, which also tells
    /// whether each is signed in there; the chosen provider's goes to the
    /// setup.
    fn ask_host_offers(&mut self) {
        let fleet = self.fleet.state();
        let Some(setup) = self.home.open_setup() else {
            return;
        };
        let host = setup.host.clone();
        setup.settle(&fleet);
        let chosen = setup.agent.clone();
        let mut asks = Vec::new();
        let listed = fleet
            .host(&host)
            .map(|entry| entry.providers.clone())
            .unwrap_or_default();
        for offer in listed {
            let provider = offer.provider.clone();
            let named = offer.catalogue.clone();
            if let Some((hash, held)) = named
                .as_ref()
                .and_then(|hash| Some((hash, self.host_offers.get(hash)?)))
            {
                if setup.offered_hash() != Some(hash.as_slice()) {
                    setup.offer(&host, &provider, hash, held);
                }
                continue;
            }
            if self
                .offers_asked
                .insert((host.clone(), provider.clone(), named.clone()))
            {
                let chosen = provider == chosen;
                asks.push((provider, offer.name().to_owned(), chosen));
            }
        }
        let host_name = fleet
            .host(&host)
            .map(|entry| entry.name().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "this device".to_owned());
        drop(fleet);
        for (provider, name, chosen) in asks {
            let desk = self.client.host(&host);
            let host = host.clone();
            let host_name = host_name.clone();
            self.spawn(async move {
                let answer = desk
                    .catalogue(&provider)
                    .await
                    .map_err(|error| error.to_string());
                let decoded = answer.and_then(|blob| {
                    wire::Catalogue::decode(blob.bytes.as_slice())
                        .map(|catalogue| (blob.hash, catalogue))
                        .map_err(|error| format!("the catalogue does not decode: {error}"))
                });
                match decoded {
                    Ok((hash, catalogue)) => Some(AppEvent::HostOffer {
                        host,
                        provider,
                        hash,
                        catalogue,
                    }),
                    // Only the agent being set up is worth a word.
                    Err(error) if chosen => Some(AppEvent::Notice(
                        format!("could not ask {host_name} what {name} offers: {error}"),
                        Tone::Warn,
                    )),
                    Err(_) => None,
                }
            });
        }
    }

    fn footer(&self, width: usize) -> Option<Line<'static>> {
        let theme = self.theme();
        if self.quit_armed.is_some() {
            let mut line = Line::from(Span::raw("  "));
            push(
                &mut line,
                "press ctrl+c again to quit",
                theme.warning(),
                width,
            );
            return Some(line);
        }
        if self.leader_pending && self.chat.is_none() {
            let mut line = Line::from(Span::raw("  "));
            push(&mut line, "leader: nothing here", theme.muted(), width);
            return Some(line);
        }
        let (words, tone, _) = self.notice.as_ref()?;
        let mut line = Line::from(Span::raw("  "));
        let style = match tone {
            Tone::Info => theme.muted(),
            Tone::Warn => theme.warning(),
        };
        push(&mut line, words.clone(), style, width);
        Some(line)
    }

    /// Paints the screen and asks for an older page when the reader is
    /// within one of the oldest held row.
    pub fn draw(&mut self, paint: &mut Paint<'_>) {
        self.keep_layout();
        let area = paint.area();
        let theme = self.theme();
        let width = usize::from(area.width);
        if !self.help && self.desk_open() {
            let footer = self.footer(width);
            self.draw_desk(paint, area, footer);
            return;
        }
        if self.usage.is_some() || self.chat.is_none() {
            self.read_usage();
        }
        if !self.help && self.usage.is_some() {
            let footer = self.footer(width);
            self.draw_usage(paint, area, footer);
            return;
        }
        if self.help {
            let lines = help_lines(self.config.leader, width, theme);
            self.help_scroll = self
                .help_scroll
                .min(lines.len().saturating_sub(usize::from(area.height)));
            paint.render_widget(
                Paragraph::new(lines.into_iter().skip(self.help_scroll).collect::<Vec<_>>()),
                area,
            );
            return;
        }
        let footer = self.footer(width);
        let now = now_ms();
        let page = match &mut self.chat {
            Some(chat) => {
                let (family, reach) = {
                    let fleet = self.fleet.state();
                    let local = &self.config.local_host;
                    (
                        family_header(&fleet, local, &chat.agent.agent),
                        ui_view::reach(&fleet, local, &chat.agent.host),
                    )
                };
                chat.view.reach = reach;
                chat.view.start_unknown = chat.session.start_unknown();
                let panel_due = self.leader_pending
                    && self
                        .leader_since
                        .is_none_or(|since| since.elapsed() >= PANEL_AFTER);
                chat.view.panel = panel_due.then(panel_entries);
                chat.view.covered = self.report.is_some();
                let page = {
                    let state = chat.session.state();
                    chat.view.agents = ui_view::chat_agents(&state, &self.fleet.state());
                    chat.view
                        .draw(paint, area, &state, family.as_ref(), footer, now, theme)
                };
                // A reload's swap takes the reader to the newest row.
                chat.tell_following();
                page
            }
            None => {
                // Each session is read on its own, before the fleet is.
                let lines = self
                    .fleet
                    .sessions()
                    .into_iter()
                    .map(|session| {
                        let state = session.state();
                        (
                            ui_state::agent_key(state.agent()),
                            ui_view::session_line(&state),
                        )
                    })
                    .collect();
                let fleet = self.fleet.state();
                self.home
                    .draw(paint, area, &fleet, &lines, footer, now, theme);
                false
            }
        };
        if std::mem::take(&mut self.report_asked) {
            let frozen = paint.buffer_mut().clone();
            self.report = Some(crate::report::Report::new(
                frozen,
                theme,
                Some(self.start_dump()),
            ));
        }
        if let Some(report) = &self.report {
            let area = paint.area();
            report.draw(paint, area, theme);
        }
        if page {
            self.chat_effect(ChatEffect::Page);
        }
        let owed = self
            .chat
            .as_mut()
            .map(|chat| chat.view.owed_reads())
            .unwrap_or_default();
        for turn in owed {
            self.chat_effect(ChatEffect::OpenTurn(turn));
        }
        let owed = self.chat.as_mut().and_then(|chat| chat.view.owed_ask());
        if let Some(ask) = owed {
            self.ask_files(ask);
        }
    }

    /// The report's dump with this client's parts and the record of every
    /// chat on screen, started as the screen freezes so it is ready by the
    /// time the note is.
    fn start_dump(&self) -> crate::report::Dump {
        let admin = self.client.admin();
        let parts = [self.fleet.dump_part()];
        let sessions = self.fleet.on_screen_records();
        tokio::spawn(async move {
            let response = admin
                .dump(wire::DumpRequest {
                    reason: "report a problem".to_owned(),
                    sessions,
                    ..wire::DumpRequest::default()
                })
                .await
                .map_err(|error| format!("amux could not dump: {error}"))?;
            if response.report_path.is_empty() {
                return Err("amux wrote its dump on another device".to_owned());
            }
            let bundle = std::path::PathBuf::from(response.report_path);
            for part in &parts {
                ui_runtime::write_part(&bundle, part)
                    .map_err(|error| format!("writing this client's part of the dump: {error}"))?;
            }
            Ok(bundle)
        })
    }

    /// Writes the report and says where.
    fn save_report(&mut self) {
        let Some(report) = self.report.take() else {
            return;
        };
        let admin = self.client.admin();
        let build = self.config.version.clone();
        self.notice("sending the report…", Tone::Info);
        self.spawn(async move {
            Some(match report.submit(admin, build).await {
                Ok(done) if done.not_sent.is_empty() => AppEvent::Notice(
                    format!("report sent; a copy is in {}", done.report_path),
                    Tone::Info,
                ),
                Ok(done) => AppEvent::Notice(
                    format!(
                        "report saved in {}, not sent: {}",
                        done.report_path, done.not_sent
                    ),
                    Tone::Warn,
                ),
                Err(error) => {
                    AppEvent::Notice(format!("could not save the report: {error}"), Tone::Warn)
                }
            })
        });
    }
}

/// The key that reports a problem: bare on home, after the leader in a
/// chat. "b" for bug: "report" and "problem" hold letters that are taken.
const REPORT_KEY: char = 'b';

/// A new agent's settings copied from a chat: its model, effort,
/// permission, mode, folder and host ([`crate::setup::Setup::sibling`] then sets the agent and
/// where the person chats). Never a name, and never a new worktree: a chat
/// already working in a worktree's folder starts its sibling there.
fn sibling_setup(
    state: &ui_state::SessionState,
    agent: Option<&wire::Agent>,
    local_host: &[u8],
) -> crate::setup::Setup {
    let view = ui_view::settings(state);
    crate::setup::Setup {
        name: None,
        agent: String::new(),
        model: view
            .models
            .iter()
            .find(|model| model.current)
            .map(|model| model.value.clone()),
        effort: view
            .efforts
            .iter()
            .find(|effort| effort.current)
            .map(|effort| effort.value.clone()),
        permission: view
            .permissions
            .iter()
            .find(|permission| permission.current && !permission.custom)
            .map(|permission| permission.value.clone()),
        mode: view
            .modes
            .iter()
            .find(|mode| mode.current && !mode.unlisted)
            .map(|mode| mode.value.clone()),
        offered: None,
        folder: agent.map(|agent| agent.folder.clone()).unwrap_or_default(),
        host: agent.map(|agent| agent.host_id.clone()).unwrap_or_default(),
        local_host: local_host.to_vec(),
        place: None,
        worktree: false,
        copied: (None, None),
        folders: None,
    }
}

/// The overview's chord after the leader: Ctrl+O, which also works on its
/// own; the leader's flyover leaves it out.
const PANE_CHORD: char = '\u{f}';

impl App {
    /// Takes in a layout change the open chat made, and keeps it.
    fn keep_layout(&mut self) {
        let Some(chat) = &self.chat else {
            return;
        };
        let changed = self.layout.set_pane(
            &chat.view.agent_id,
            chat.view.pane_open,
            &chat.view.pane_folds,
        );
        if changed {
            self.layout.save(self.config.layout.as_deref());
        }
    }
}

/// The leader's panel in a chat: every chord and what it does.
pub(crate) fn panel_entries() -> Vec<crate::chat::PanelEntry> {
    let entry =
        |group: &'static str, key: &str, label: &str, chord: char| crate::chat::PanelEntry {
            group,
            key: key.to_owned(),
            label: label.to_owned(),
            chord,
        };
    // What is about amux first, then what is about this chat.
    vec![
        entry("amux", "s", "home", 's'),
        entry("amux", "n", "new agent", 'n'),
        entry("amux", "h", "devices", 'h'),
        entry("amux", "u", "usage", 'u'),
        entry("amux", ",", "settings", ','),
        entry("amux", "d", "quit", 'd'),
        entry("amux", "b", "bug report", 'b'),
        entry("amux", "?", "all keys", '?'),
        entry("this chat", "r", "review changes", 'r'),
        entry("this chat", "f", "files", 'f'),
        entry("this chat", "x", "settle: done with this agent", 'x'),
    ]
}

pub(crate) fn help_lines(leader: char, width: usize, theme: Theme) -> Vec<Line<'static>> {
    let leader = format!("ctrl+{leader}");
    let mut rows: Vec<(&str, String)> = crate::home::help_rows();
    rows.extend([
        ("", String::new()),
        ("Chat", String::new()),
        (
            "enter",
            "send; queue while it works; resume an exited agent".into(),
        ),
        ("shift+enter / ctrl+j", "new line".into()),
        (
            "ctrl+v",
            "attach an image or file from the clipboard".into(),
        ),
        (
            "↑ in an empty composer",
            "the queued messages: enter sends one now, backspace withdraws it; with none queued, the last prompt again".into(),
        ),
        (
            "ctrl+x",
            "interrupt: end the turn; the agent stays. In a subagent's chat, stop the subagent".into(),
        ),
        ("ctrl+c", "clear the draft; twice on nothing quits".into()),
        ("ctrl+o", "the overview of what is in flight".into()),
        (
            "shift+tab",
            "the agent's next mode, or its next permission".into(),
        ),
        (
            "ctrl+s then m / e / p",
            "the agent's model, effort or permission, where it can change from here".into(),
        ),
        (
            "pgup / pgdn, wheel",
            "scroll; ctrl+end (or the ↓ button) jumps to the newest".into(),
        ),
        (
            "click",
            "hints, [Diff], [Home], the permission, a pinned message, a folded line, a subagent, a file or attachment".into(),
        ),
        (
            "shift+drag",
            "select text to copy (option+drag in iTerm2 and Ghostty)".into(),
        ),
        (
            "esc",
            "back out one level: a flyover, a field, the pane; never stops the agent".into(),
        ),
        ("", String::new()),
        ("Asks", String::new()),
        ("↑ / ↓, digits", "move, or pick at once".into()),
        (
            "enter",
            "choose; on a text field, answer and move on".into(),
        ),
        ("space", "tick a box where several can be picked".into()),
        (
            "tab / shift+tab, ← / →",
            "the next or previous question".into(),
        ),
        ("tab on No", "add a note to the refusal".into()),
        ("esc", "to the way out (No, Decline)".into()),
        ("f", "the whole diff or command, inside the box".into()),
        ("", String::new()),
        ("Leader", String::new()),
    ]);
    // The leader's chords, by their whole keys.
    let chords: [(&str, &str); 11] = [
        ("s", "home"),
        ("n", "new agent, starting from this chat's settings"),
        ("h", "devices"),
        ("u", "usage"),
        (",", "settings"),
        ("d", "quit to the shell; agents keep running"),
        ("b", "report a problem: mark the screen, write a note"),
        ("r", "review changes; comments go in the draft"),
        ("f", "the files of its folder, to find, read and refer to"),
        (
            "x",
            "settle the agent; asks before cutting work short or ending it for good",
        ),
        ("?", "these keys"),
    ];
    let mut rows: Vec<(String, String)> = rows
        .into_iter()
        .map(|(key, words)| (key.to_owned(), words))
        .collect();
    rows.extend(
        chords
            .iter()
            .map(|(key, words)| (format!("{leader} {key}"), (*words).to_owned())),
    );
    let mut lines = vec![
        Line::from(Span::styled("  Keys", theme.emphasis())),
        Line::default(),
    ];
    // Headings like home's (bold, muted, a hairline to the edge); keys read
    // first as on the hint line, their words faint.
    for (key, words) in rows {
        let mut line = Line::from(Span::raw("  "));
        if words.is_empty() && !key.is_empty() {
            push(
                &mut line,
                &key,
                theme.muted().add_modifier(ratatui::style::Modifier::BOLD),
                width,
            );
            push(&mut line, " ", theme.muted(), width);
            let rule = width.saturating_sub(text::line_width(&line) + 2);
            push(&mut line, "─".repeat(rule), theme.hairline(), width);
        } else if !words.is_empty() {
            push(&mut line, format!("{key:<24}"), theme.emphasis(), width);
            // The words wrap under their own column: cut at the edge, a
            // narrow terminal lost the end of a rule ("never stops the
            // agent").
            let room = width.saturating_sub(2 * 2 + 24).max(12);
            let mut parts = text::wrap(&words, room).into_iter();
            if let Some(first) = parts.next() {
                push(&mut line, first, theme.faint(), width);
            }
            lines.push(line);
            for part in parts {
                let mut more = Line::from(Span::raw(" ".repeat(2 + 24)));
                push(&mut more, part, theme.faint(), width);
                lines.push(more);
            }
            continue;
        }
        lines.push(line);
    }
    lines.push(Line::default());
    let mut closes = Line::from(Span::raw("  "));
    push(&mut closes, "j/k", theme.emphasis(), width);
    push(&mut closes, " scroll   ", theme.faint(), width);
    push(&mut closes, "any other key", theme.emphasis(), width);
    push(&mut closes, " closes", theme.faint(), width);
    lines.push(closes);
    lines
}

/// Opens `url` with the system's handler, detached: the browser for a web
/// link. Only web and mail links open; anything else in agent text is not
/// run.
fn open_url(url: &str) -> std::io::Result<()> {
    if !["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
    {
        return Err(std::io::Error::other("not a web link"));
    }
    // Links come from agent text. A well-formed link has no whitespace,
    // quotes or control characters, and those are what let an argument break
    // out of the opener's quoting, so such a link is refused outright.
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'')
    {
        return Err(std::io::Error::other(
            "link contains spaces, quotes or control characters",
        ));
    }
    // A person's chosen browser, as other command-line tools honour it;
    // the system's handler otherwise.
    if let Some(browser) = std::env::var_os("BROWSER").filter(|browser| !browser.is_empty()) {
        return std::process::Command::new(browser)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ());
    }
    crate::platform::system_open(url)
}

/// Saves an attachment and hands it to the system: straight to its app when
/// it only shows its content, otherwise into view in its folder.
fn open_attachment(name: &str, mime: &str, bytes: &[u8]) -> std::io::Result<()> {
    let name = ui_view::saved_file_name(name, mime);
    let path = open::save(&name, bytes)?;
    match open::opening(&name) {
        open::Opening::Open => crate::platform::system_open(&path.to_string_lossy()),
        open::Opening::Reveal => crate::platform::reveal(&path),
    }
}

fn ctrl_held(key: &KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
}

#[cfg(test)]
mod tests {
    use super::open_url;

    #[test]
    fn links_that_could_escape_the_openers_quoting_are_refused() {
        for url in [
            "https://example.com/a b",
            "https://example.com/\"&calc",
            "https://example.com/'x'",
            "https://example.com/\u{1b}]52;c;x\u{7}",
            "https://example.com/\tx",
            "file:///etc/passwd",
        ] {
            assert!(open_url(url).is_err(), "{url:?} was opened");
        }
    }
}
