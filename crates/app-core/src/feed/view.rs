use ui_state::{AgentKey, Key};

use super::{Feed, FeedAct, Jump, NotRead, Opening, Spot};
use crate::fleet::worktree::not_copied;
use crate::kit::{ChatId, Keyed, Older, RowsMoved, SessionFollow, Shared, Told, memos_off};
use crate::{
    Act, ActivityNotice, ChatAgents, ChatProblem, FeedCache, LiveRow, NoticeReason, NoticeSeverity,
    Offer, Placement, Row, RowKind,
};

/// A chat's rows in order, oldest first.
pub type FeedRows = Shared<Vec<Shared<Row>>>;

/// How they moved.
pub type FeedMoved = RowsMoved<Row>;

/// What stands around a chat's rows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FeedView {
    /// Why the chat is not current, if it is not.
    pub problem: Option<ChatProblem>,
    pub activity: Option<ActivityNotice>,
    /// How the agents its calls opened stand now.
    pub agents: Shared<ChatAgents>,
    /// The way to each of those agents' chats, in the same order.
    pub go_to: Vec<AgentGo>,
    /// The row that shows the agent at work; nothing where the work takes a
    /// line of its own under the rows, or there is none.
    pub live: Option<LiveRow>,
    /// There are rows older than the oldest here, to read in above it.
    pub has_older: bool,
    pub older: Older,
    /// Nothing to show yet, for long enough to say so.
    pub loading: bool,
    /// The chat has caught up with its device and holds nothing at all:
    /// nothing said and nothing at work.
    pub nothing_yet: bool,
    /// The reader is kept at the newest row as rows arrive.
    pub following: bool,
    /// Rows came that a reader in the chat's history has not seen.
    pub new_activity: bool,
    /// The list goes to its newest row each time this moves.
    pub to_newest: u64,
    /// The list goes to this row each time its number moves.
    pub jump: Option<Jump>,
    /// Why the reader was not taken where they asked.
    pub not_read: Option<NotRead>,
    /// The picture or file being opened, or that could not be.
    pub opening: Option<Opening>,
    pub left_at: LeftAt,
    /// The rows whose detail is open, in order.
    pub expanded: Vec<Key>,
}

/// Where the reader left the chat, for a list made anew; nothing for one that
/// opens at its newest row.
///
/// Nothing on screen shows it, and it moves with every row a reader scrolls
/// past. So any two are equal: a screen where only this differs is the same
/// one, and is not drawn again.
#[derive(Clone, Debug, uniffi::Record)]
pub struct LeftAt {
    pub spot: Option<Spot>,
}

impl PartialEq for LeftAt {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentGo {
    pub agent: AgentKey,
    pub go: Offer,
}

impl Keyed for Row {
    type Id = Key;
    fn id(&self) -> Key {
        self.id.clone()
    }
}

/// The files the agent's worktree went without, in words, and since when.
type NotCopied = (String, Vec<String>, i64);

/// The rows as last built. Building them again costs only what changed.
#[derive(Debug, Default)]
pub(super) struct Built {
    from: Option<(u64, u64, Option<i64>, Option<NotCopied>)>,
    cache: FeedCache,
    rows: FeedRows,
}

impl Built {
    /// `ready` is a repository whose sandboxes start ready by what this
    /// chat's agent proposed, and since when.
    fn level(
        &mut self,
        feed: &Feed,
        session: &SessionFollow,
        ready: Option<(String, i64)>,
        not_copied: Option<NotCopied>,
    ) {
        let state = session.state();
        let at = ready.as_ref().map(|(_, at)| *at);
        let from = Some((state.window(), feed.folded, at, not_copied.clone()));
        if self.from == from {
            return;
        }
        // A row that reads the same is the same one, so a list that is
        // brought level need not look inside it.
        let rows = crate::feed_rows(state, &feed.fold, &mut self.cache);
        let rows = rows.into_iter().map(|row| {
            let sized = row.sized(|picture| session.picture_size(picture));
            sized.map_or_else(|| Shared::from(row), Shared::new)
        });
        let mut rows: Vec<Shared<Row>> = rows.collect();
        if let Some((repository, at_ms)) = ready {
            // It stands where it was said. Above rows not read in yet, that
            // is for when they are.
            let below = rows.iter().rposition(|row| row.at_ms <= at_ms);
            let stands = match below {
                Some(below) => Some(below + 1),
                None => (!state.transcript().has_older()).then_some(0),
            };
            if let Some(stands) = stands {
                let order = below.map_or(0, |below| rows[below].order);
                rows.insert(stands, Shared::new(ready_row(repository, at_ms, order)));
            }
        }
        // It came of making the worktree, before anything was said.
        if let Some(not_copied) = not_copied
            && !state.transcript().has_older()
        {
            rows.insert(0, Shared::new(not_copied_row(not_copied)));
        }
        self.rows = Shared::new(rows);
        self.from = from;
    }
}

fn ready_row(repository: String, at_ms: i64, order: u64) -> Row {
    own_row(
        "set-up-ready",
        RowKind::SetUpReady { repository },
        at_ms,
        order,
    )
}

fn not_copied_row((title, lines, at_ms): NotCopied) -> Row {
    let kind = RowKind::Notice {
        reason: NoticeReason::Agent,
        severity: NoticeSeverity::Warning,
        title,
        text: lines.join("\n"),
    };
    own_row("not-copied", kind, at_ms, 0)
}

/// A row amux says itself, which no item of the conversation holds.
fn own_row(id: &str, kind: RowKind, at_ms: i64, order: u64) -> Row {
    Row {
        id: id.into(),
        order,
        at_ms,
        kind,
        run: None,
        placement: Placement::Own,
        decision: None,
        attention: false,
        opens: None,
        reads: None,
        group: None,
        closing: None,
    }
}

/// How this device reaches the chat's agent's, once the fleet has said
/// anything: what the chat's problem and its composer's wait are told from.
pub(crate) fn reach(chat: &ChatId, told: &Told) -> Option<crate::Reach> {
    let fleet = told.fleet_so_far(&chat.profile)?;
    let here = fleet.here().map_or(&[][..], wire::HostEntry::host_id);
    Some(crate::reach(fleet, here, &chat.agent.host))
}

impl Feed {
    /// The same list as before while no row of it changed.
    pub fn rows(&self, chat: &ChatId, told: &Told) -> Option<FeedRows> {
        let session = told.session(chat)?;
        let ready = crate::sandboxes::proposal::ready(chat, told);
        let fleet = told.fleet_so_far(&chat.profile);
        let not_copied = fleet
            .and_then(|fleet| fleet.agent(&chat.agent))
            .and_then(|agent| {
                let (said, lines) = not_copied(agent.worktree.as_ref()?)?;
                Some((said, lines, agent.created_at_ms))
            });
        Some(if memos_off() {
            let mut anew = Built::default();
            anew.level(self, session, ready, not_copied);
            anew.rows
        } else {
            let mut built = self.built.borrow_mut();
            built.level(self, session, ready, not_copied);
            built.rows.clone()
        })
    }

    pub fn view(&self, chat: &ChatId, told: &Told) -> Option<FeedView> {
        let session = told.session(chat)?;
        let state = session.state();
        let fleet = told.fleet_so_far(&chat.profile)?;
        let reach = reach(chat, told)?;
        let host = state.host().map(|host| fleet.device_name(host));
        let agents = self
            .agents
            .get((state.window(), told.fleet_revision(&chat.profile)), || {
                crate::chat_agents(state, fleet)
            });
        let rows = self.rows(chat, told)?;
        let asked = crate::ask_card(state).map(|card| card.item_key);
        let landing = !crate::prompts_underway(state).is_empty();
        let newest = crate::newest_row(&rows, asked.as_deref(), landing);
        // As the composer has it: none while the device is out of reach, as
        // the last phase heard may be over. The activity line reads it too, so
        // a device out of reach shows neither the live mark nor a line.
        let composer = crate::composer(state);
        let working = composer.activity;
        let live = crate::live_row(working.as_ref(), newest, &agents.live);
        let queued = !state.queue().is_empty();
        Some(FeedView {
            problem: crate::chat_problem(state, reach, host.as_deref()),
            nothing_yet: state.caught_up()
                && rows.is_empty()
                && !landing
                && !queued
                && working.is_none()
                && live.is_none()
                && matches!(composer.mode, ui_state::Composer::Send),
            live,
            activity: working
                .as_ref()
                .map(|activity| crate::activity_notice(activity, &agents.live)),
            go_to: (agents.agents.iter())
                .map(|opened| AgentGo {
                    agent: opened.agent.clone(),
                    go: Offer::Ready(Act::Feed(chat.clone(), FeedAct::GoTo(opened.agent.clone()))),
                })
                .collect(),
            agents,
            has_older: state.transcript().has_older(),
            older: session.older(),
            loading: self.slow,
            following: state.following(),
            new_activity: state.arrivals_held(),
            to_newest: self.to_newest,
            jump: self.messages.jump.clone(),
            not_read: self.messages.not_read.clone(),
            opening: self.opening.clone(),
            left_at: LeftAt {
                spot: self.at.clone().filter(|_| !state.following()),
            },
            expanded: {
                let mut expanded: Vec<Key> = self.fold.expanded.iter().cloned().collect();
                expanded.sort();
                expanded
            },
        })
    }
}

/// The bytes of a picture or file asked for in a chat, by its hash. They
/// stand beside the rows, so a picture arriving redraws where it is shown
/// without its row being handed over again.
#[derive(Clone, Debug, PartialEq)]
pub struct BytesView {
    pub key: wire::ByteKey,
    pub status: ui_state::BlobStatus,
}

/// Every attachment's bytes asked for in a chat, while it is followed.
pub fn bytes(chat: &ChatId, told: &Told) -> Vec<BytesView> {
    let Some(session) = told.session(chat) else {
        return Vec::new();
    };
    let blobs = session.blobs();
    let blobs = blobs.map(|(hash, status)| BytesView {
        key: wire::ByteKey(hash.to_vec()),
        status,
    });
    blobs.collect()
}
