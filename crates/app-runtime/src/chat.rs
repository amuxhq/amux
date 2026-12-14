//! One open chat as the phone holds it: the agent's session, borrowed from
//! the fleet and widened while the chat is open, its changes gathered for
//! the host's next turn, and the views the host asks for by row key.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, Weak};

use tokio::task::JoinHandle;
use ui_runtime::{Fleet, InputError, PageError, Session};
use ui_state::{AgentKey, InputOutcome, InputState, InputWhat, Key, Refusal, SessionState};
use ui_view::{
    AskCard, Feed, FoldState, FormValue, Overview, QuestionResponse, Row, SettingChange,
    SettingsView,
};
use wire::{BlobRef, send_input_response};

use crate::coalesce::{Coalescer, WakeFn};
use crate::delta::Sent;
use crate::review::ReviewSession;
use crate::terminal::{TerminalSession, TerminalsFollow, reaching};
use crate::values::{
    ActOutcome, AskMoved, BranchView, ChatDelta, ChatFrame, CommandOutcome, Draft, LiveMoved,
    MessageCard, MessageMark, PageOutcome, ProviderLabel, ReviewChange, ReviewOutcome, SendOutcome,
};

/// The terminal open on a chat, or on its way.
#[derive(Default)]
struct OpenTerminal {
    session: Option<Arc<TerminalSession>>,
    /// Opens and closes so far: an open that finds another has come since
    /// shows nothing.
    asked: u64,
    /// What was typed while the terminal asked for is on its way, in order.
    early: Option<Vec<Typed>>,
    /// [`ChatDelta::terminal_unsent`] as the host last heard it.
    unsent: bool,
    /// The view's size and appearance, whatever is open.
    size: wire::experimental::TerminalSize,
    dark: bool,
    /// The last thing asked was to close, on purpose.
    closed: bool,
}

/// What a person types at a terminal: on the keyboard, on the phone's key
/// row, or pasted.
enum Typed {
    Press(crate::values::TerminalKeyPress),
    Row(crate::values::TerminalRowKey),
    Control { double: bool },
    Paste(String),
}

impl Typed {
    fn at(self, terminal: &TerminalSession) {
        match self {
            Typed::Press(press) => terminal.press(press),
            Typed::Row(key) => terminal.row_key(key),
            Typed::Control { double } => terminal.tap_control(double),
            Typed::Paste(text) => terminal.paste(text),
        }
    }
}

/// An open chat. The host hears what moved as [`ChatDelta`]s: the feed's
/// splices, the rows that changed, and the views around them, each only
/// when it moved.
///
/// A chat reads its agent's chat by outline entries and hands over the
/// shared feed (`ui_view::feed`): only rows that draw, finished turns
/// folded, each row placed.
pub struct Chat {
    id: u64,
    agent: AgentKey,
    session: Arc<Session>,
    /// Told when the chat closes, so the session narrows again.
    fleet: Weak<Fleet>,
    changes: Arc<Coalescer<Key>>,
    watcher: JoinHandle<()>,
    /// The reader's fold: the turns, runs and groups opened.
    fold: Mutex<FoldState>,
    /// The folded turns' rows the last feed built, which the next reuses:
    /// the feed is built again on every change while a turn streams in.
    feed_cache: Mutex<ui_view::FeedCache>,
    /// The draft this device's daemon kept for the agent, once read: it is
    /// read as the chat opens, without holding the opening up for it.
    kept: Arc<Mutex<Kept>>,
    /// What the host was last handed; None until its model opens on the
    /// chat, and no delta is computed before.
    sent: Mutex<Option<Sent>>,
    /// The review page open on the chat.
    review: Mutex<Option<Arc<ReviewSession>>>,
    /// The workspace's terminals, while a list on the chat shows them.
    terminals: Mutex<Option<Arc<TerminalsFollow>>>,
    /// The terminal open on the chat.
    terminal: Mutex<OpenTerminal>,
}

impl Chat {
    pub(crate) fn start(
        id: u64,
        agent: AgentKey,
        session: Arc<Session>,
        fleet: Weak<Fleet>,
        wake: WakeFn,
    ) -> Arc<Chat> {
        // Subscribed here, the receiver has seen the opening: its rows are
        // the host's first read, not news. Anything after is, even a change
        // that lands before the watcher first runs, so the watcher must not
        // mark the channel seen itself.
        let mut changed = session.changed();
        // The fleet moving changes no row, but it moves how each agent a
        // row opens stands, which the delta carries.
        let mut fleet_changed = fleet.upgrade().map(|fleet| fleet.changed());
        let changes = Arc::new(Coalescer::new(wake));
        // The watcher holds only weak references to the coalescer and session,
        // never to `Chat` itself, so it cannot delay `Drop` (and `fleet.close`)
        // past the caller dropping its handle.
        let watched_changes = Arc::downgrade(&changes);
        let watched_session = Arc::downgrade(&session);
        let watcher = tokio::spawn(async move {
            loop {
                let fleet_moved = async {
                    match fleet_changed.as_mut() {
                        Some(fleet) => fleet.changed().await.is_ok(),
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    moved = changed.changed() => {
                        if moved.is_err() {
                            return;
                        }
                        let (Some(changes), Some(session)) =
                            (watched_changes.upgrade(), watched_session.upgrade())
                        else {
                            return;
                        };
                        let batch = session.take_changes();
                        // A feed draws a turn's line, or the running turn's
                        // earlier-work row, from its record and what is
                        // held of its work, which move without its items.
                        let lines = batch.turns.iter().flat_map(|turn| {
                            [ui_view::turn_line_id(*turn), ui_view::earlier_work_id(*turn)]
                        });
                        let keys: Vec<Key> = batch.keys.into_iter().chain(lines).collect();
                        changes.push(keys, batch.reloaded, batch.session);
                    }
                    moved = fleet_moved => {
                        if !moved {
                            fleet_changed = None;
                            continue;
                        }
                        let (Some(changes), Some(session)) =
                            (watched_changes.upgrade(), watched_session.upgrade())
                        else {
                            return;
                        };
                        if opens_agents(&session) {
                            changes.push(Vec::new(), false, true);
                        }
                    }
                }
            }
        });
        Arc::new(Chat {
            id,
            agent,
            session,
            fleet,
            changes,
            watcher,
            fold: Mutex::new(FoldState::default()),
            feed_cache: Mutex::new(ui_view::FeedCache::default()),
            kept: Arc::new(Mutex::new(Kept::Reading)),
            sent: Mutex::new(None),
            review: Mutex::new(None),
            terminals: Mutex::new(None),
            terminal: Mutex::default(),
        })
    }

    /// The id the host's wake names this chat by.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The feed's row ids, oldest first.
    pub fn keys(&self) -> Vec<Key> {
        self.feed().rows.into_iter().map(|row| row.id).collect()
    }

    /// The feed as the reader has it folded now.
    pub fn feed(&self) -> Feed {
        // The session's state is taken before the fold, everywhere.
        let state = self.session.state();
        let fold = self.fold.lock().unwrap();
        ui_view::feed_with(&state, &fold, &mut self.feed_cache.lock().unwrap())
    }

    /// The fold the reader made: the turns, runs and groups opened.
    pub fn fold_state(&self) -> FoldState {
        self.fold.lock().unwrap().clone()
    }

    /// The draft this device kept for the agent, once it has been read;
    /// None while it is being read, and when there is none.
    pub fn kept_draft(&self) -> Option<Draft> {
        match &*self.kept.lock().unwrap() {
            Kept::Read(draft) | Kept::HandedOver(draft) => draft.clone(),
            Kept::Reading => None,
        }
    }

    /// Whether the draft this device kept has been read, whatever it held.
    pub fn draft_known(&self) -> bool {
        !matches!(*self.kept.lock().unwrap(), Kept::Reading)
    }

    /// Reads the draft this device's daemon kept for the agent, after
    /// every save to it asked for before, and has the next delta hand it
    /// over. The read holds nothing of the chat but where the draft goes,
    /// so dropping the chat closes it at once. A draft that cannot be read
    /// is one the person never sees again, not a chat that cannot open.
    pub(crate) fn read_kept_draft(&self) {
        let (Some(fleet), kept, changes) = (
            self.fleet.upgrade(),
            Arc::downgrade(&self.kept),
            Arc::downgrade(&self.changes),
        ) else {
            *self.kept.lock().unwrap() = Kept::Read(None);
            return;
        };
        let agent = self.agent.clone();
        tokio::spawn(async move {
            let draft = fleet
                .kept_draft(&agent)
                .await
                .map(|draft| Draft::kept(&draft))
                .filter(|draft| !draft.parts.is_empty());
            drop(fleet);
            if let (Some(kept), Some(changes)) = (kept.upgrade(), changes.upgrade()) {
                *kept.lock().unwrap() = Kept::Read(draft);
                changes.push(Vec::new(), false, true);
            }
        });
    }

    /// The kept draft, the first time it is asked for after it was read.
    fn kept_draft_once(&self) -> Option<Draft> {
        let mut kept = self.kept.lock().unwrap();
        match std::mem::replace(&mut *kept, Kept::Reading) {
            Kept::Read(draft) => {
                *kept = Kept::HandedOver(draft.clone());
                draft
            }
            other => {
                *kept = other;
                None
            }
        }
    }

    /// Keeps the draft as it now stands with this device's daemon, so it
    /// outlives the chat and the app; an empty one is forgotten. Saves go
    /// in order, and one overtaken before it is sent is never sent.
    pub fn keep_draft(&self, draft: &Draft) {
        let (text, attachments) = draft.to_prompt();
        if let Some(fleet) = self.fleet.upgrade() {
            fleet.keep_draft(&self.agent, wire::Draft { text, attachments });
        }
    }

    /// Where the reader is: at the newest row, or in history.
    pub fn follow(&self, following: bool) {
        self.session.follow(following);
    }

    /// The feed's rows for these ids, in the feed's order, skipping ids it
    /// does not draw.
    pub fn rows_for(&self, keys: &[Key]) -> Vec<Row> {
        let keys: HashSet<&Key> = keys.iter().collect();
        self.feed()
            .rows
            .into_iter()
            .filter(|row| keys.contains(&row.id))
            .collect()
    }

    /// Opens or closes a finished turn by its id, or the running turn's
    /// earlier work: its line (or the earlier-work row) reads open at once,
    /// and if the work is not held it is read from the turn's top, its rows
    /// arriving under the line in later deltas as the pages land. Closed,
    /// its work leaves the feed; a finished turn's items stay held while
    /// the turn is in the window, and the running turn's earlier work goes
    /// until it is opened again. A turn whose read failed draws folded, so
    /// toggling it reads it again.
    pub fn toggle_turn_id(&self, turn: u64) {
        let toggled = {
            let state = self.session.state();
            ui_view::toggle_turn(&state, turn, &mut self.fold.lock().unwrap().turns)
        };
        match toggled {
            ui_view::TurnToggle::Opened => self.read_turn(turn),
            ui_view::TurnToggle::Retried => {
                self.session.close_turn(turn);
                self.read_turn(turn);
            }
            ui_view::TurnToggle::Closed => self.session.close_turn(turn),
        }
        self.changes.push(
            [ui_view::turn_line_id(turn), ui_view::earlier_work_id(turn)],
            false,
            false,
        );
    }

    /// Reads an opened turn's work behind the chat; what lands moves the
    /// chat as any change does, and a failure shows on the turn's line.
    fn read_turn(&self, turn: u64) {
        let session = Arc::downgrade(&self.session);
        tokio::spawn(async move {
            if let Some(session) = session.upgrade() {
                let _ = session.open_turn(turn).await;
            }
        });
    }

    /// How each agent the held rows open stands, and each group of them,
    /// from the fleet; empty once the fleet is gone.
    pub fn agents(&self) -> ui_view::ChatAgents {
        match self.fleet.upgrade() {
            Some(fleet) => ui_view::chat_agents(&self.session.state(), &fleet.state()),
            None => ui_view::ChatAgents::default(),
        }
    }

    /// Opens or closes the group of calls that opened agents `member`
    /// belongs to; the next delta carries the group's rows drawn so. A
    /// group is held open in the same set as runs.
    pub fn toggle_group(&self, member: &str) {
        let state = self.session.state();
        let mut fold = self.fold.lock().unwrap();
        ui_view::toggle_group(&state, &member.to_owned(), &mut fold.groups);
        drop((fold, state));
        self.changes.push([member.to_owned()], false, false);
    }

    /// Opens or closes the run `member` belongs to; the next delta carries
    /// its rows drawn so, and every row read after draws it so.
    pub fn toggle_run(&self, member: &str) {
        let state = self.session.state();
        let mut fold = self.fold.lock().unwrap();
        ui_view::toggle_run(&state, &member.to_owned(), &mut fold.runs);
        drop((fold, state));
        self.changes.push([member.to_owned()], false, false);
    }

    pub fn ask_card(&self) -> Option<AskCard> {
        ui_view::ask_card(&self.session.state())
    }

    pub fn overview(&self) -> Overview {
        ui_view::overview(&self.session.state())
    }

    /// A file a page opened from the chat asked for, by its absolute path
    /// on the agent's device, typed by its name.
    pub async fn page_file(&self, path: &str) -> Result<crate::values::PageFile, client::RpcError> {
        let (path, bytes) = self.session.page_file(path).await?;
        Ok(crate::values::PageFile {
            mime: ui_view::page_mime(&path),
            bytes,
        })
    }

    /// What the agent offers to change, with the current values marked.
    pub fn settings(&self) -> SettingsView {
        ui_view::settings(&self.session.state())
    }

    pub fn frame(&self) -> ChatFrame {
        let ended = self.session.ended().map(|error| error.to_string());
        let start_unknown = self.session.start_unknown();
        let state = self.session.state();
        ChatFrame {
            start_unknown,
            ..frame(&state, ended)
        }
    }

    /// The chat whole, for the host's model opening on it: every key, the
    /// frame and the views around it. Every delta after it says what moved
    /// since.
    pub fn opening(&self) -> ChatDelta {
        let mut sent = self.sent.lock().unwrap();
        let sent = sent.insert(Sent::default());
        self.changes.take();
        let mut opening = self.moved(sent, true, &[]);
        if let Some(review) = self.review_page() {
            match review.hand_over(true) {
                ui_view::ReviewComposed::Whole(page) => opening.review = Some(page),
                ui_view::ReviewComposed::Patch(patch) => opening.review_patch = Some(patch),
                ui_view::ReviewComposed::Unchanged => {}
            }
        }
        opening.terminals = self
            .terminals_followed()
            .and_then(|list| list.hand_over(true));
        opening.terminal = self
            .terminal()
            .and_then(|terminal| terminal.hand_over(true));
        opening.terminal_unsent = self.terminal_unsent();
        opening
    }

    /// What moved since the host last heard, or None when nothing did or
    /// its model has not opened on the chat; the next change wakes the host
    /// again.
    pub fn delta(&self) -> Option<ChatDelta> {
        let mut sent = self.sent.lock().unwrap();
        let sent = sent.as_mut()?;
        let batch = self.changes.take();
        let mut delta = self.moved(sent, batch.reloaded, &batch.keys);
        if let Some(review) = self.review_page() {
            match review.hand_over(false) {
                ui_view::ReviewComposed::Whole(page) => delta.review = Some(page),
                ui_view::ReviewComposed::Patch(patch) => delta.review_patch = Some(patch),
                ui_view::ReviewComposed::Unchanged => {}
            }
        }
        delta.terminals = self
            .terminals_followed()
            .and_then(|list| list.hand_over(false));
        delta.terminal = self
            .terminal()
            .and_then(|terminal| terminal.hand_over(false));
        delta.terminal_unsent = self.terminal_unsent();
        let moved = delta.keys.is_some()
            || !delta.rows.is_empty()
            || delta.frame.is_some()
            || delta.ask.is_some()
            || delta.live.is_some()
            || delta.overview.is_some()
            || delta.settings.is_some()
            || delta.agents.is_some()
            || delta.review.is_some()
            || delta.review_patch.is_some()
            || delta.kept_draft.is_some()
            || delta.terminals.is_some()
            || delta.terminal.is_some()
            || delta.terminal_unsent.is_some()
            || delta.marks.is_some();
        moved.then_some(delta)
    }

    /// Everything that moved against `sent`, from one read of the session;
    /// `touched` are the items the session says changed since.
    fn moved(&self, sent: &mut Sent, reloaded: bool, touched: &[Key]) -> ChatDelta {
        let ended = self.session.ended().map(|error| error.to_string());
        let state = self.session.state();
        let mut fold = self.fold.lock().unwrap();
        // Every opened turn whose work the window lacks is read; a read
        // already under way goes on alone.
        for turn in ui_view::settle_fold(&state, &mut fold) {
            self.read_turn(turn);
        }
        let feed = ui_view::feed_with(&state, &fold, &mut self.feed_cache.lock().unwrap());
        drop(fold);
        let card = ui_view::ask_card(&state);
        let agents = match self.fleet.upgrade() {
            Some(fleet) => ui_view::chat_agents(&state, &fleet.state()),
            None => ui_view::ChatAgents::default(),
        };
        let landing = !ui_view::prompts_underway(&state).is_empty();
        let newest = ui_view::newest_row(
            &feed.rows,
            card.as_ref().map(|card| card.item_key.as_str()),
            landing,
        );
        let live = ui_view::live_row(
            ui_view::composer(&state).activity.as_ref(),
            newest,
            &agents.live,
        );
        let (keys, rows) = sent.feed_moved(feed, reloaded, touched);
        let views = Views {
            ended,
            card,
            agents,
            live,
        };
        self.views(sent, &state, keys, rows, views)
    }

    /// The delta of rows that moved, with the views around them that moved
    /// against `sent`.
    fn views(
        &self,
        sent: &mut Sent,
        state: &SessionState,
        keys: Option<crate::values::KeysMoved>,
        rows: Vec<Row>,
        views: Views,
    ) -> ChatDelta {
        let frame = ChatFrame {
            start_unknown: self.session.start_unknown(),
            ..frame(state, views.ended)
        };
        ChatDelta {
            chat: self.id,
            keys,
            rows,
            frame: sent.frame(frame),
            ask: sent.ask(views.card).map(|card| AskMoved { card }),
            live: sent.live(views.live).map(|row| LiveMoved { row }),
            overview: sent.overview(ui_view::overview(state)),
            settings: sent.settings(ui_view::settings(state)),
            agents: sent.agents(views.agents),
            review: None,
            review_patch: None,
            kept_draft: self.kept_draft_once(),
            terminals: None,
            terminal: None,
            terminal_unsent: None,
            marks: sent.marks(marks(state)),
        }
    }

    pub async fn send(&self, draft: &Draft) -> SendOutcome {
        let (text, attachments) = draft.to_prompt();
        let sent = self.session.send_prompt(&text, attachments).await;
        let session = self.session.state();
        let state = match session
            .input_state(&sent.id)
            .unwrap_or_else(|| outcome_state(&sent.outcome))
        {
            InputState::Rejected(refusal) => {
                InputState::Rejected(worded(&session, &sent.id, refusal))
            }
            state => state,
        };
        SendOutcome {
            input_id: wire::ByteKey(sent.id),
            state,
        }
    }

    /// Sends `draft` with the review's drafts after its words: the review's
    /// text attachment, naming exactly the comments its text holds, each at
    /// the revision it holds, so the agent's host marks those sent when the
    /// agent takes the message and no draft written or edited meanwhile.
    /// Until then they are still drafts there. The review is read again
    /// first, without changing it, so what is sent is what the host holds;
    /// nothing is sent when it cannot be read or holds no drafts.
    pub async fn send_with_review(&self, draft: &Draft) -> Result<SendOutcome, String> {
        let review = self.reviews();
        let summary = review.read().await.map_err(|error| error.to_string())?;
        let (text, attachments) = with_review(draft, &summary)?;
        let sent = self.session.send_prompt(&text, attachments).await;
        let state = self
            .session
            .state()
            .input_state(&sent.id)
            .unwrap_or_else(|| outcome_state(&sent.outcome));
        Ok(SendOutcome {
            input_id: wire::ByteKey(sent.id),
            state,
        })
    }

    /// Opens the agent's review page on the chat, or opens the open one
    /// again: `base_branch` picks its base anew, and `refresh` takes a
    /// snapshot even with drafts, moving them onto it. The page follows
    /// the agent's row from then until it closes, and moves in the chat's
    /// deltas.
    pub async fn open_review(
        self: &Arc<Self>,
        base_branch: Option<String>,
        refresh: bool,
    ) -> ReviewOutcome {
        let page = {
            let mut open = self.review.lock().unwrap();
            open.get_or_insert_with(|| {
                let session = self.session.clone();
                let watched = Arc::downgrade(self);
                ReviewSession::start(
                    Arc::new(self.session.reviews()),
                    self.session.changed(),
                    Arc::new(move || wire::Agent {
                        review: session.state().agent().review.clone(),
                        ..wire::Agent::default()
                    }),
                    Arc::new(move || {
                        if let Some(chat) = watched.upgrade() {
                            chat.changes.push(Vec::new(), false, true);
                        }
                    }),
                )
            })
            .clone()
        };
        // What the process last loaded of the review shows while the host
        // answers.
        self.changes.push(Vec::new(), false, true);
        page.open(base_branch, refresh).await
    }

    /// The review page open on the chat.
    pub fn review_page(&self) -> Option<Arc<ReviewSession>> {
        self.review.lock().unwrap().clone()
    }

    /// Closes the review page: it stops following the agent's row, cancels any
    /// in-flight file stream immediately, and no delta carries it again.
    pub fn close_review(&self) {
        if let Some(session) = self.review.lock().unwrap().take() {
            session.close();
        }
    }

    /// A wake for something the chat holds open, which moves in its
    /// deltas.
    fn holder_wake(self: &Arc<Self>) -> crate::coalesce::WakeFn {
        let watched = Arc::downgrade(self);
        Arc::new(move || {
            if let Some(chat) = watched.upgrade() {
                chat.changes.push(Vec::new(), false, true);
            }
        })
    }

    /// Follows the workspace's terminals, for a list on the chat; the list
    /// moves in the chat's deltas until it is let go.
    pub fn follow_terminals(self: &Arc<Self>) {
        let mut terminals = self.terminals.lock().unwrap();
        if terminals.is_none() {
            *terminals = Some(TerminalsFollow::start(
                self.session.terminals(),
                self.holder_wake(),
            ));
        }
    }

    /// Stops following the workspace's terminals.
    pub fn unfollow_terminals(&self) {
        drop(self.terminals.lock().unwrap().take());
    }

    fn terminals_followed(&self) -> Option<Arc<TerminalsFollow>> {
        self.terminals.lock().unwrap().clone()
    }

    /// The terminal open on the chat.
    pub fn terminal(&self) -> Option<Arc<TerminalSession>> {
        self.terminal.lock().unwrap().session.clone()
    }

    /// Whether what was typed last at the terminal was dropped, when that
    /// moved since the host last heard.
    fn terminal_unsent(&self) -> Option<bool> {
        let mut open = self.terminal.lock().unwrap();
        // One on its way has dropped nothing, whatever the one before did.
        let unsent = open.early.is_none()
            && open
                .session
                .as_ref()
                .is_some_and(|session| session.unsent());
        let moved = unsent != open.unsent;
        open.unsent = unsent;
        moved.then_some(unsent)
    }

    /// A key typed at the open terminal, or at one on its way, which gets
    /// it once open.
    pub fn press_terminal(&self, press: crate::values::TerminalKeyPress) {
        self.type_at_terminal(Typed::Press(press));
    }

    /// A key on the phone's key row, as [`Self::press_terminal`].
    pub fn terminal_row_key(&self, key: crate::values::TerminalRowKey) {
        self.type_at_terminal(Typed::Row(key));
    }

    /// ⌃ on the key row tapped, or double-tapped, as [`Self::press_terminal`]
    /// since it is for the key after it.
    pub fn terminal_control(&self, double: bool) {
        self.type_at_terminal(Typed::Control { double });
    }

    /// Text pasted, as [`Self::press_terminal`].
    pub fn paste_terminal(&self, text: String) {
        self.type_at_terminal(Typed::Paste(text));
    }

    fn type_at_terminal(&self, typed: Typed) {
        let session = {
            let mut open = self.terminal.lock().unwrap();
            if let Some(early) = &mut open.early {
                early.push(typed);
                return;
            }
            open.session.clone()
        };
        if let Some(session) = session {
            typed.at(&session);
        }
    }

    /// The terminal's view changed size, with one open or on its way.
    pub fn resize_terminal(&self, cols: u32, rows: u32) {
        let session = {
            let mut open = self.terminal.lock().unwrap();
            open.size = wire::experimental::TerminalSize { cols, rows };
            open.session.clone()
        };
        if let Some(session) = session {
            session.resize(cols, rows);
        }
    }

    /// The app's appearance flipped, with a terminal open or on its way.
    pub fn terminal_appearance(&self, dark: bool) {
        let session = {
            let mut open = self.terminal.lock().unwrap();
            open.dark = dark;
            open.session.clone()
        };
        if let Some(session) = session {
            session.appearance(dark);
        }
    }

    /// A terminal is about to be opened: keys typed from now on are held for
    /// it, any still held for another are let go, and one on its way is
    /// overtaken, so that it cannot take them as it arrives. An app shows the
    /// terminal's last screen and gives it the keyboard as it asks, while
    /// [`Self::open_terminal`] may wait behind its other work.
    pub fn expect_terminal(&self) {
        let mut open = self.terminal.lock().unwrap();
        open.asked += 1;
        open.early = Some(Vec::new());
        open.unsent = false;
    }

    /// Opens a terminal on the chat at the view's size: `id`, or with none
    /// the one used last, or a new one when there is none or `new` asks.
    /// The terminal open before is left at once, not closed. One asked for
    /// and then left, or overtaken by another, is never shown.
    pub async fn open_terminal(
        self: &Arc<Self>,
        id: Option<String>,
        new: bool,
        cols: u32,
        rows: u32,
        dark: bool,
    ) -> crate::values::TerminalOutcome {
        use crate::values::TerminalOutcome;
        let terminals = self.session.terminals();
        let size = wire::experimental::TerminalSize { cols, rows };
        let (asked, before) = {
            let mut open = self.terminal.lock().unwrap();
            open.asked += 1;
            open.size = size;
            open.dark = dark;
            // With what was typed since `expect_terminal`.
            open.early.get_or_insert_default();
            open.unsent = false;
            open.closed = false;
            let before = open.session.take();
            (open.asked, before.map(|session| session.id().to_owned()))
        };
        let opened = self.find_terminal(&terminals, id, new, size).await;
        let mut open = self.terminal.lock().unwrap();
        if open.asked != asked {
            let Ok(id) = opened else {
                return TerminalOutcome::Done;
            };
            if open.closed {
                self.close_left(&open, id.clone());
            }
            return TerminalOutcome::Opened { id };
        }
        let early = open.early.take().unwrap_or_default();
        let (id, early, outcome) = match (opened, before) {
            (Ok(id), _) => (id.clone(), early, TerminalOutcome::Opened { id }),
            // Back to the one open before; what was typed was not for it.
            (Err(error), Some(before)) => (before, Vec::new(), crate::terminal::failure(&error)),
            (Err(error), None) => return crate::terminal::failure(&error),
        };
        let session =
            TerminalSession::open(terminals, id, open.size, open.dark, self.holder_wake());
        for typed in early {
            typed.at(&session);
        }
        open.session = Some(session);
        drop(open);
        self.changes.push(Vec::new(), false, true);
        outcome
    }

    /// Ends a terminal no view here shows any more, if it waits at its
    /// prompt and no other device views it.
    fn close_left(&self, open: &OpenTerminal, id: String) {
        tokio::spawn(crate::terminal::close_left(
            self.session.terminals(),
            id,
            open.size,
            open.dark,
        ));
    }

    /// The terminal an open is for, made when it is a new one.
    async fn find_terminal(
        &self,
        terminals: &client::terminals::AgentTerminals,
        id: Option<String>,
        new: bool,
        size: wire::experimental::TerminalSize,
    ) -> Result<String, client::RpcError> {
        let create = || {
            reaching(|| {
                let terminals = terminals.clone();
                async move { terminals.create(Some(size)).await }
            })
        };
        match (id, new) {
            (Some(id), false) => Ok(id),
            (_, true) => Ok(create().await?.id),
            (None, false) => {
                let used = match self.terminals_followed().and_then(|list| list.list()) {
                    Some(list) => list
                        .terminals
                        .iter()
                        .filter(|item| item.state != crate::values::TerminalRunState::Exited)
                        .max_by_key(|item| item.used_at_ms)
                        .map(|item| item.id.clone()),
                    None => crate::terminal::used_last(
                        &reaching(|| crate::terminal::read_list(terminals.clone())).await?,
                    ),
                };
                match used {
                    Some(id) => Ok(id),
                    None => Ok(create().await?.id),
                }
            }
        }
    }

    /// Leaves the terminal open on the chat, or on its way. `on_purpose`
    /// (its tab closed, not the app backgrounded) ends it too when it waits
    /// at its prompt and no other device views it.
    pub fn close_terminal(&self, on_purpose: bool) {
        let mut open = self.terminal.lock().unwrap();
        open.asked += 1;
        open.early = None;
        open.unsent = false;
        open.closed = on_purpose;
        if let Some(terminal) = open.session.take()
            && on_purpose
            && !terminal.close()
        {
            self.close_left(&open, terminal.id().to_owned());
        }
    }

    /// The person closed the tab of terminal `id`, left earlier as another
    /// tab was chosen: it ends as closing the one on screen would end it.
    pub fn close_left_terminal(&self, id: String) {
        self.close_left(&self.terminal.lock().unwrap(), id);
    }

    /// Ends a terminal, killing what runs in it.
    pub async fn end_terminal(&self, id: &str) -> crate::values::TerminalOutcome {
        match self.session.terminals().end(id).await {
            Ok(_) => crate::values::TerminalOutcome::Done,
            Err(error) => crate::terminal::failure(&error),
        }
    }

    /// Names a terminal; an empty name gives it back its derived one.
    pub async fn rename_terminal(&self, id: &str, name: &str) -> crate::values::TerminalOutcome {
        match self.session.terminals().rename(id, name).await {
            Ok(_) => crate::values::TerminalOutcome::Done,
            Err(error) => crate::terminal::failure(&error),
        }
    }

    /// Makes `changes` to the agent's review, all of them or none: on the
    /// open page, or with none open, as the chip's ✕ discards drafts.
    pub async fn edit_review(&self, changes: Vec<ReviewChange>) -> ReviewOutcome {
        match self.review_page() {
            Some(page) => page.edit(changes).await,
            None => crate::review::edit_closed(&self.session.reviews(), changes).await,
        }
    }

    /// The page of the round a sent review in the chat closed, named by its
    /// review and the input that sent it: its whole diff and the comments
    /// it sent. None when that input closed no round, or the agent's host
    /// no longer holds it, and the chat shows the text the agent read
    /// instead. It is read apart from the review page open on the chat, so
    /// the snapshot that page shows never moves under it.
    pub async fn review_round(
        &self,
        review_id: &[u8],
        input_id: &[u8],
    ) -> Option<ui_view::ReviewPage> {
        crate::review::round_page(&self.session.reviews(), review_id, input_id).await
    }

    /// The agent's review: the open page's, or one read for a send.
    fn reviews(&self) -> Arc<ui_runtime::review::Review> {
        match self.review_page() {
            Some(page) => page.review().clone(),
            None => Arc::new(self.session.reviews()),
        }
    }

    /// Runs a draft that is a command the client handles itself, the same
    /// on every client: `/model` and `/effort` set the setting (bare, they
    /// ask for amux's picker), `/rename` renames the agent, and a command
    /// the agent does not run is refused. Anything else comes back as
    /// `Send`, for the draft to go as typed. A draft with attachments is
    /// always a prompt.
    pub async fn command(&self, draft: &Draft) -> CommandOutcome {
        let (text, attachments) = draft.to_prompt();
        if !attachments.is_empty() {
            return CommandOutcome::Send;
        }
        let slash = ui_view::slash(&self.session.state(), &text);
        match slash {
            ui_view::Slash::Prompt => CommandOutcome::Send,
            ui_view::Slash::Pick(command) => CommandOutcome::Pick(command),
            ui_view::Slash::Rename(name) if name.is_empty() => CommandOutcome::AskName,
            ui_view::Slash::Rename(name) => {
                CommandOutcome::Acted(match self.session.rename(&name).await {
                    Ok(_) => ActOutcome::Done,
                    Err(error) => ActOutcome::Failed(error.to_string()),
                })
            }
            ui_view::Slash::Set(input) => {
                CommandOutcome::Acted(acted(self.session.answer(input).await))
            }
            ui_view::Slash::Refused {
                command,
                offered,
                hint,
            } => CommandOutcome::Refused {
                command,
                offered,
                hint,
            },
            ui_view::Slash::Unknown {
                command,
                value,
                offered,
            } => CommandOutcome::Unknown {
                command,
                value,
                offered,
            },
        }
    }

    /// Answers the head ask with its choice at `index`; `note` goes back
    /// with a choice that takes one.
    pub async fn answer_choice(&self, ask_key: &str, index: usize, note: &str) -> ActOutcome {
        let input = {
            let Some(card) = self.card_for(ask_key) else {
                return moved_on();
            };
            let Some(choice) = card.choices.get(index) else {
                return ActOutcome::Failed(format!("the ask has no choice {index}"));
            };
            ui_view::answer_input(&card, &choice.answer, note)
        };
        self.answer(input).await
    }

    /// Submits the head form ask with the person's values, one per field
    /// in the form's order, checked and encoded by the shared view. A form
    /// with a problem is not sent: the phone holds Submit back until the
    /// same check passes, so reaching here with one is a caller's mistake.
    pub async fn answer_form(&self, ask_key: &str, values: &[FormValue]) -> ActOutcome {
        let input = {
            let Some(card) = self.card_for(ask_key) else {
                return moved_on();
            };
            match ui_view::form_answer(&card, values) {
                Ok(Some(answer)) => ui_view::answer_input(&card, &answer, ""),
                Ok(None) => return ActOutcome::Failed("the ask is not a form".into()),
                Err(problems) => {
                    return ActOutcome::Failed(format!(
                        "the form's fields have problems: {problems:?}"
                    ));
                }
            }
        };
        self.answer(input).await
    }

    /// Answers the head question ask: one response per question, in
    /// order, a skip where the person left one unanswered.
    pub async fn answer_questions(&self, ask_key: &str, given: &[QuestionResponse]) -> ActOutcome {
        let input = {
            let Some(card) = self.card_for(ask_key) else {
                return moved_on();
            };
            let answer = ui_view::question_answer(&card, given);
            ui_view::answer_input(&card, &answer, "")
        };
        self.answer(input).await
    }

    /// Replies to the head question ask in the person's own words instead
    /// of answering, with what they had answered so far.
    pub async fn reply_instead(
        &self,
        ask_key: &str,
        text: &str,
        so_far: &[QuestionResponse],
    ) -> ActOutcome {
        let input = {
            let Some(card) = self.card_for(ask_key) else {
                return moved_on();
            };
            let answer = ui_view::reply_answer(&card, text, so_far);
            ui_view::answer_input(&card, &answer, "")
        };
        self.answer(input).await
    }

    fn card_for(&self, ask_key: &str) -> Option<AskCard> {
        self.ask_card().filter(|card| card.key == ask_key)
    }

    async fn answer(&self, input: Option<wire::Input>) -> ActOutcome {
        match input {
            Some(input) => acted(self.session.answer(input).await),
            None => ActOutcome::Rejected(Refusal::of(wire::Refusal::Unsupported)),
        }
    }

    /// Sends a pick from the settings view; the frame shows the new value
    /// once the agent reports it.
    pub async fn change_setting(&self, change: &SettingChange) -> ActOutcome {
        let kind = self.session.state().kind();
        match ui_view::setting_input(kind, change) {
            Some(input) => acted(self.session.answer(input).await),
            None => ActOutcome::Rejected(Refusal::of(wire::Refusal::Unsupported)),
        }
    }

    /// A queued or sent prompt as the draft it came from: its words and
    /// every attachment, whole, for a withdraw or an edit to put back.
    pub fn draft_of(&self, input_id: &[u8]) -> Option<Draft> {
        let state = self.session.state();
        if let Some(row) = state
            .queue()
            .into_iter()
            .find(|row| row.entry.input_id == input_id)
        {
            return Some(Draft::from_queued(row.entry));
        }
        state.inputs().get(input_id).and_then(Draft::from_sent)
    }

    pub async fn withdraw(&self, input_id: &[u8]) -> ActOutcome {
        acted(self.session.withdraw(input_id).await)
    }

    pub async fn send_now(&self, input_id: &[u8]) -> ActOutcome {
        acted(self.session.send_now(input_id).await)
    }

    pub async fn interrupt(&self) -> ActOutcome {
        acted(self.session.interrupt().await)
    }

    /// Stops one background job by the key its `JobStop` gives.
    pub async fn stop_job(&self, key: &str) -> ActOutcome {
        acted(self.session.stop_job(key).await)
    }

    /// Sends a not-confirmed input again under a new id, forgetting the
    /// old one.
    pub async fn resend(&self, input_id: &[u8]) -> Option<SendOutcome> {
        let sent = self.session.resend(input_id).await?;
        let state = self
            .session
            .state()
            .input_state(&sent.id)
            .unwrap_or_else(|| outcome_state(&sent.outcome));
        Some(SendOutcome {
            input_id: wire::ByteKey(sent.id),
            state,
        })
    }

    pub fn discard(&self, input_id: &[u8]) {
        self.session.discard(input_id);
    }

    /// The exited composer's one tap: the draft is the new incarnation's
    /// first prompt.
    pub async fn resume_with(&self, draft: &Draft) -> ActOutcome {
        let (text, attachments) = draft.to_prompt();
        let prompt = ui_runtime::inputs::submission(&text, attachments);
        match self.session.resume_with(prompt).await {
            Ok(_) => ActOutcome::Done,
            Err(error) if error.is_transport() => ActOutcome::NotConfirmed,
            Err(error) => ActOutcome::Failed(error.to_string()),
        }
    }

    /// Pages older outline entries in, as many as the session's page holds.
    pub async fn page_older(&self) -> PageOutcome {
        match self.session.page_older().await {
            Ok(count) => PageOutcome::Arrived(count as u32),
            Err(PageError::OriginUnreachable) => PageOutcome::OriginUnreachable,
            Err(PageError::Rpc(error)) => PageOutcome::Failed(error.to_string()),
        }
    }

    /// Pages in everything between the window and the person's message at
    /// `order`. Nothing arriving is a chat that no longer goes back to it.
    pub async fn page_to(&self, order: u64) -> PageOutcome {
        match self.session.page_to(order).await {
            Ok(reached) => PageOutcome::Arrived(reached.into()),
            Err(PageError::OriginUnreachable) => PageOutcome::OriginUnreachable,
            Err(PageError::Rpc(error)) => PageOutcome::Failed(error.to_string()),
        }
    }

    /// The person's messages at `orders` as small cards. Those nobody can
    /// give now, the agent's device being away, are missing.
    pub async fn messages(&self, orders: &[u64]) -> Vec<MessageCard> {
        let previews = self.session.message_previews(orders).await;
        previews.into_iter().map(card).collect()
    }

    /// Why an attachment would be refused before anything of it is read or
    /// stored, in words naming the file: over the size every host takes, or
    /// a picture or file the agent takes none of, which would have the
    /// whole prompt refused. None when it may go.
    pub fn attachment_refusal(&self, name: &str, mime: &str, size: u64) -> Option<String> {
        attachment_refusal(&self.session.state(), name, mime, size)
    }

    /// Stores bytes to attach to a prompt.
    pub async fn put_blob(
        &self,
        name: &str,
        mime: &str,
        bytes: Vec<u8>,
    ) -> Result<BlobRef, client::RpcError> {
        self.session.put_blob(name, mime, bytes).await
    }

    /// An attachment's bytes once fetched; asking starts the fetch, and the
    /// rows that show it change when it lands.
    pub fn blob(&self, hash: &[u8]) -> Option<Arc<[u8]>> {
        self.session.blob(hash)
    }

    /// Whether fetching an attachment's bytes failed.
    pub fn blob_failed(&self, hash: &[u8]) -> bool {
        matches!(
            self.session.state().blob(hash),
            ui_state::BlobStatus::Failed(_)
        )
    }

    /// Fetches an attachment's bytes again, after a failure.
    pub fn fetch_blob(&self, hash: &[u8]) {
        self.session.fetch_blob(hash);
    }
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.watcher.abort();
        self.close_review();
        self.unfollow_terminals();
        self.close_terminal(false);
        if let Some(fleet) = self.fleet.upgrade() {
            fleet.close(&self.agent);
        }
    }
}

/// Where the draft this device kept for the agent stands.
enum Kept {
    Reading,
    /// Read, and not yet handed to the host.
    Read(Option<Draft>),
    HandedOver(Option<Draft>),
}

/// Whether any held row opens an agent, whose state a fleet change may
/// have moved.
fn opens_agents(session: &Session) -> bool {
    session
        .state()
        .transcript()
        .iter()
        .any(|held| ui_state::opens(&held.body).is_some())
}

/// The views around the rows that one read of the session also reads the
/// feed for.
struct Views {
    ended: Option<String>,
    card: Option<ui_view::AskCard>,
    agents: ui_view::ChatAgents,
    live: Option<ui_view::LiveRow>,
}

/// Where the person's messages are, each with the row that draws it.
fn marks(state: &SessionState) -> Vec<MessageMark> {
    let transcript = state.transcript();
    let orders = transcript.marks().unwrap_or_default();
    let mark = |order: &u64| MessageMark {
        order: *order,
        row: transcript.at(*order).map(|held| held.item.key.clone()),
    };
    orders.iter().map(mark).collect()
}

/// A preview as the words its card draws, at most about what two lines hold.
fn card(preview: wire::MessagePreview) -> MessageCard {
    const MOST: usize = 200;
    let words = |text: &str| -> String {
        let start = text.chars().take(MOST * 2).collect::<String>();
        ui_view::plain_words(&start).chars().take(MOST).collect()
    };
    MessageCard {
        order: preview.order,
        at_ms: preview.at_ms,
        text: words(&preview.text),
        answer: words(&preview.answer),
    }
}

/// The branch `git` is on, with its base unless that is the branch itself.
fn branch(git: &wire::Git) -> BranchView {
    BranchView {
        name: git.branch.clone(),
        base: git
            .base_branch
            .clone()
            .filter(|base| git.branch.as_ref() != Some(base)),
    }
}

pub(crate) fn frame(state: &SessionState, ended: Option<String>) -> ChatFrame {
    let agent = state.agent();
    let phase = state.phase();
    let exit = match &phase {
        ui_state::PhaseView::Exited { cause } => Some(ui_view::AgentExit::of(
            cause,
            agent.filing() == wire::Filing::Closed,
        )),
        _ => None,
    };
    ChatFrame {
        agent: ui_state::agent_key(agent),
        name: ui_state::shown_name(agent).to_owned(),
        provider: provider_label(state),
        capabilities: state.capabilities().into(),
        phase,
        exit,
        composer: ui_view::composer(state),
        controls: ui_view::controls(state),
        changes: ui_view::change_totals(state),
        git: agent.git().map(branch),
        sign_in: ui_view::sign_in(state),
        connection: state.connection(),
        caught_up: state.caught_up(),
        has_older: state.transcript().has_older(),
        arrivals_held: state.arrivals_held(),
        queue: ui_view::queue_rows(state),
        underway: ui_view::prompts_underway(state),
        refused: ui_view::refused_prompts(state)
            .into_iter()
            .map(|refused| ui_view::RefusedPrompt {
                reason: worded(state, &refused.input_id, refused.reason),
                ..refused
            })
            .collect(),
        ask_input: ui_view::ask_card(state).and_then(|card| {
            state
                .answering(&card.key)
                .map(|sent| wire::ByteKey(sent.id.clone()))
        }),
        ended,
        start_unknown: false,
        review_chip: ui_view::review_chip(agent),
    }
}

/// A prompt's refusal with words where it carries none of its own: one
/// refused for an attachment the agent takes none of says which, by the
/// agent's name, so the draft that comes back says why.
fn worded(state: &SessionState, input_id: &[u8], refusal: Refusal) -> Refusal {
    if refusal.reason != ui_state::RefusalReason::Unsupported || refusal.detail.is_some() {
        return refusal;
    }
    let untaken = state
        .inputs()
        .iter()
        .find(|sent| sent.id.as_slice() == input_id)
        .and_then(|sent| match &sent.what {
            InputWhat::Prompt { attachments, .. } => ui_view::untaken(state, attachments),
            _ => None,
        });
    match untaken {
        Some(what) => Refusal {
            detail: Some(cannot_take(state, what)),
            ..refusal
        },
        None => refusal,
    }
}

/// "OpenCode can’t take images".
fn cannot_take(state: &SessionState, what: ui_view::Untaken) -> String {
    let what = match what {
        ui_view::Untaken::Images => "images",
    };
    format!("{} can’t take {what}", state.provider_name())
}

fn attachment_refusal(state: &SessionState, name: &str, mime: &str, size: u64) -> Option<String> {
    let limit = ui_view::ATTACHMENT_SIZE_LIMIT as u64;
    if size > limit {
        let megabytes = limit / (1024 * 1024);
        return Some(format!(
            "{name} is not attached because it is over the {megabytes} MB limit for attachments."
        ));
    }
    let what = ui_view::untaken_file(state, mime)?;
    Some(format!(
        "{name} is not attached: {}.",
        cannot_take(state, what)
    ))
}

/// The agent's program as its host names it; by its id while the host has
/// not said, which is what the host would name it by.
fn provider_label(state: &SessionState) -> ProviderLabel {
    ProviderLabel {
        provider: state.agent().provider.as_str().to_owned(),
        name: state.provider_name(),
    }
}

/// The prompt that sends `draft` with the drafts of `summary` after its
/// words, as the review's text attachment.
fn with_review(
    draft: &Draft,
    summary: &wire::ReviewSummary,
) -> Result<(String, Vec<wire::Attachment>), String> {
    let review = crate::review::sent_review(summary)
        .ok_or_else(|| "the review holds no drafts to send".to_owned())?;
    let (mut text, mut attachments) = draft.to_prompt();
    text.push(ui_view::PLACEHOLDER);
    attachments.push(review);
    Ok((text, attachments))
}

fn outcome_state(outcome: &InputOutcome) -> InputState {
    match outcome {
        InputOutcome::Lost => InputState::Uncertain,
        InputOutcome::NotSent { detail } => InputState::Rejected(ui_state::Refusal {
            reason: ui_state::RefusalReason::HostUnreachable,
            detail: detail.clone(),
        }),
        InputOutcome::Reply(reply) => match &reply.of {
            Some(send_input_response::Of::Accepted(accepted)) if accepted.queued => {
                InputState::Queued
            }
            Some(send_input_response::Of::Accepted(_)) => InputState::Settled,
            Some(send_input_response::Of::Rejected(rejected)) => {
                InputState::Rejected(ui_state::refusal(rejected))
            }
            None => InputState::Uncertain,
        },
    }
}

fn acted(result: Result<(), InputError>) -> ActOutcome {
    match result {
        Ok(()) => ActOutcome::Done,
        Err(InputError::Rejected(reason)) => ActOutcome::Rejected(reason),
        Err(InputError::Uncertain) => ActOutcome::NotConfirmed,
    }
}

/// The ask the person answered is no longer the one waiting: it closed.
fn moved_on() -> ActOutcome {
    ActOutcome::Rejected(Refusal::of(wire::Refusal::ClosedAsk))
}

#[cfg(test)]
mod tests {
    use wire::{AgentReview, ReviewComment, ReviewSummary};

    use super::*;
    use crate::values::{DraftAttachment, DraftPart};

    /// A base is said only where it is another branch than the agent's own.
    #[test]
    fn a_branch_names_its_base_unless_it_is_the_base() {
        let on = |name: Option<&str>, base: Option<&str>| {
            let view = branch(&wire::Git {
                branch: name.map(str::to_owned),
                base_branch: base.map(str::to_owned),
                ..wire::Git::default()
            });
            (view.name, view.base)
        };
        let some = |name: &str| Some(name.to_owned());
        assert_eq!(on(Some("fix"), Some("main")), (some("fix"), some("main")));
        assert_eq!(on(Some("main"), Some("main")), (some("main"), None));
        assert_eq!(on(None, Some("main")), (None, some("main")));
    }

    /// A send with the review puts its attachment after the draft's words
    /// and attachments, each in its place; with no drafts there is nothing
    /// to send.
    #[test]
    fn a_send_with_the_review_puts_it_after_the_draft() {
        let draft = Draft {
            parts: vec![
                DraftPart::Text("look at ".into()),
                DraftPart::Attachment(DraftAttachment::Text {
                    name: "log".into(),
                    text: "failed".into(),
                }),
                DraftPart::Text(" and the review".into()),
            ],
        };
        let mut summary = ReviewSummary {
            id: b"review".to_vec(),
            snapshot: "5".repeat(40),
            ..ReviewSummary::default()
        };
        assert!(with_review(&draft, &summary).is_err());
        summary.comments.push(ReviewComment {
            id: b"one".to_vec(),
            text: "Keep it.".into(),
            ..ReviewComment::default()
        });
        let (text, attachments) = with_review(&draft, &summary).unwrap();
        let placeholder = ui_view::PLACEHOLDER;
        assert_eq!(
            text,
            format!("look at {placeholder} and the review{placeholder}")
        );
        assert_eq!(attachments.len(), 2);
        let entry = ui_view::sent_review::entry(&attachments[1]).expect("the review last");
        assert_eq!(
            entry
                .comments
                .iter()
                .map(|comment| comment.id.clone())
                .collect::<Vec<_>>(),
            vec![b"one".to_vec()]
        );
    }

    /// The composer's chip comes from the review's entry on the agent's
    /// row, with the frame: there while drafts wait, gone with them.
    #[test]
    fn the_chip_comes_with_the_frame_from_the_agents_row() {
        let mut agent = wire::Agent {
            agent_id: b"agent".to_vec(),
            kind: wire::Kind::Codex as i32,
            ..wire::Agent::default()
        };
        let entry = |drafts| AgentReview {
            drafts,
            counter: 4,
            moved: true,
            review_id: b"review".to_vec(),
        };
        agent.review = Some(entry(3));
        let chip = frame(&SessionState::new(agent.clone(), 3), None).review_chip;
        assert_eq!(
            chip,
            Some(ui_view::ReviewChip {
                comments: 3,
                moved: true
            })
        );
        agent.review = Some(entry(0));
        assert_eq!(frame(&SessionState::new(agent, 3), None).review_chip, None);
    }
}
