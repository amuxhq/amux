//! The fleet driver: the inventory stream into [`FleetState`], with the
//! same reconnect and trace as a session, one level up, and the one
//! [`Session`] each live agent has.
//!
//! Home and the chat read the same session, so an agent is subscribed to
//! once however many places show it. Off screen a session holds a few rows,
//! enough for its fleet row; a chat widens it, paging older rows in from the
//! local runtime, and narrows it again when it closes. An exited agent has
//! no session until a chat opens it, and loses it when the chat closes.

use std::collections::{BTreeSet, HashMap};
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use client::{AgentAddress, Client, Clock, EventStream, NotSent, RpcError};
use futures_util::StreamExt as _;
use tokio::sync::{OnceCell, watch};
use tokio::task::JoinHandle;
use ui_state::{AgentKey, Connection, FleetMsg, FleetState};
use wire::{
    Agent, DumpFile, DumpPart, ErrorCode, Filing, InventoryEvent, Lifecycle, inventory_event,
};

use crate::Backoff;
use crate::drafts::Drafts;
use crate::session::{Catalogues, Session};
use crate::trace::{DriverError, DriverEvent, DriverTrace, Ring, Structure as _, TraceEvent};

/// The outline entries a session holds off screen: the fleet row reads
/// the newest (the running turn's newest steps, or the last answer).
/// Measured at a median of 8 KB and at most 27 KB.
pub const HELD_ENTRIES: u32 = 8;

/// A chat's window: the outline entries it opens with and the most it
/// keeps while the reader follows the newest (never fewer than the tail).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub tail: u32,
    pub cap: u32,
}

/// The window of a session no chat shows.
pub(crate) const HELD: Window = Window {
    tail: HELD_ENTRIES,
    cap: HELD_ENTRIES,
};

/// What became of a person's close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    Closed,
    /// The agent's host could not be reached, so it never left: the fleet
    /// holds it, the row shows it with Cancel, and it goes when the host is
    /// back. Closing the client drops it.
    Held,
}

/// Whether a close's error says it never reached the agent's host, so
/// nothing happened there and it may go again when the host is back: no
/// link reached the host, or only the relay does and the plan lapsed. A
/// host that no longer trusts this one will not be back, and a close that
/// left and was lost may have landed, so neither is held.
fn never_left(error: &RpcError) -> bool {
    matches!(
        error.not_sent(),
        Some(NotSent::Unreachable | NotSent::Lapsed)
    ) || error.code() == Some(ErrorCode::Unavailable)
}

/// An agent's key as the address of its host's services: its host and its
/// id, held together.
pub(crate) struct Keyed<'a>(pub(crate) &'a AgentKey);

impl AgentAddress for Keyed<'_> {
    fn host_id(&self) -> &[u8] {
        &self.0.host
    }

    fn agent_id(&self) -> &[u8] {
        &self.0.agent
    }
}

#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("no agent {0:?} in the fleet")]
    NoAgent(AgentKey),
    #[error(transparent)]
    Rpc(#[from] RpcError),
}

/// One agent's session, or the open on its way, and how many chats show it
/// or keep its widened window warm off screen.
struct Slot {
    session: Arc<OnceCell<Arc<Session>>>,
    viewers: usize,
    /// Parked warm handles: not on screen (no change gathering, excluded from
    /// `on_screen_records()`), yet retaining their widened tail in memory so
    /// reopening avoids a backfill RPC.
    warm: usize,
    warm_window: Option<Window>,
    /// The fleet's own open of an off-screen session, stopped with the slot.
    opening: Option<JoinHandle<()>>,
}

impl Slot {
    fn new() -> Slot {
        Slot {
            session: Arc::new(OnceCell::new()),
            viewers: 0,
            warm: 0,
            warm_window: None,
            opening: None,
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(opening) = self.opening.take() {
            opening.abort();
        }
    }
}

pub(crate) struct Model {
    pub(crate) state: FleetState,
    trace: Ring<FleetState, FleetMsg>,
    changed: BTreeSet<AgentKey>,
    /// A host was listed, changed or removed since the last take.
    hosts_changed: bool,
    ended: Option<RpcError>,
}

pub(crate) struct Inner {
    client: Client,
    clock: Arc<dyn Clock>,
    model: Mutex<Model>,
    changed: watch::Sender<()>,
    closed: AtomicBool,
    /// Never locked while the model is, nor the model while this is.
    sessions: Mutex<HashMap<AgentKey, Slot>>,
    /// Held while a session is put on or off screen. Locked before
    /// `sessions`, never while it is held.
    screen: Mutex<()>,
    foreground: AtomicBool,
    /// Shared by every session, so a catalogue is fetched once per hash.
    catalogues: Arc<Catalogues>,
    /// Each agent's draft saves, kept here so they outlive its chat.
    drafts: Drafts,
    me: Weak<Inner>,
}

impl Inner {
    pub(crate) fn model(&self) -> MutexGuard<'_, Model> {
        self.model
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Closes the agent, stopping it when live; a close that never left,
    /// its host out of reach, is held and goes again when the host is back.
    async fn close_agent(self: &Arc<Self>, agent: AgentKey) -> Result<Close, RpcError> {
        let listing = self.model().state.listings();
        let closed = self
            .client
            .agent(&Keyed(&agent))
            .set_filing(Filing::Closed)
            .await;
        match closed {
            Ok(_) => {
                self.apply(FleetMsg::DropClose(agent));
                Ok(Close::Closed)
            }
            Err(error) if never_left(&error) => {
                self.apply(FleetMsg::HoldClose { agent, listing });
                Ok(Close::Held)
            }
            Err(error) => {
                self.apply(FleetMsg::DropClose(agent));
                Err(error)
            }
        }
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<AgentKey, Slot>> {
        self.sessions
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Puts a session a chat was just opened on on screen, at `window`.
    fn show(&self, session: &Session, window: Window) {
        let _screen = self.screen.lock().unwrap_or_else(|p| p.into_inner());
        session.set_window(window.tail, window.cap, true);
        if !self.foreground.load(Ordering::Acquire) {
            session.set_foreground(true);
        }
    }

    /// Takes the agent's session off screen, narrowed to its warm window or
    /// the fleet's few rows, unless a chat shows it. Whether one does is
    /// read with the screen held: chats close and open on different
    /// threads, and one opened since its last chat closed would otherwise
    /// be left on screen hearing of no changes.
    fn hide(&self, agent: &AgentKey) {
        let _screen = self.screen.lock().unwrap_or_else(|p| p.into_inner());
        let (session, window) = {
            let sessions = self.sessions();
            let Some(slot) = sessions.get(agent).filter(|slot| slot.viewers == 0) else {
                return;
            };
            let Some(session) = slot.session.get().cloned() else {
                return;
            };
            (session, slot.warm_window.unwrap_or(HELD))
        };
        session.set_window(window.tail, window.cap, false);
        if !self.foreground.load(Ordering::Acquire) {
            session.set_foreground(false);
        }
    }

    fn apply(&self, msg: FleetMsg) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let at_ms = self.clock.now_ms();
        let mut model = self.model();
        let Model { state, trace, .. } = &mut *model;
        trace.record(state, at_ms, TraceEvent::Msg(msg.clone()));
        let connection = matches!(msg, FleetMsg::Connection(_));
        let host = matches!(
            &msg,
            FleetMsg::Event(event) if matches!(
                event.of,
                Some(inventory_event::Of::Host(_) | inventory_event::Of::HostRemoved(_))
            )
        );
        let keys = state.update(msg);
        let released = state.take_released_closes();
        let seen = state.take_untold_seen();
        let moved = connection || host || !keys.is_empty();
        model.changed.extend(keys.iter().cloned());
        model.hosts_changed |= host;
        drop(model);
        if !keys.is_empty() || host {
            self.tend(&keys);
        }
        if moved {
            self.changed.send_replace(());
        }
        for (agent, turn) in seen {
            let client = self.client.clone();
            tokio::spawn(async move {
                // One that never reached the host goes again when the host
                // is next listed.
                let _ = client.agent(&Keyed(&agent)).mark_seen(turn).await;
            });
        }
        if !released.is_empty()
            && let Some(me) = self.me.upgrade()
        {
            for agent in released {
                let me = me.clone();
                tokio::spawn(async move {
                    // Held again if the host went before it landed; any
                    // other failure is the close's own, and it is not held.
                    let _ = me.close_agent(agent).await;
                });
            }
        }
    }

    /// Starts a session for each live agent among `keys` that has none,
    /// drops the unviewed sessions of agents that exited or left, and feeds
    /// every session its entry and host where they moved.
    fn tend(&self, keys: &[AgentKey]) {
        let entries: Vec<(AgentKey, Option<Agent>)> = {
            let model = self.model();
            keys.iter()
                .map(|key| (key.clone(), model.state.agent(key).cloned()))
                .collect()
        };
        let foreground = self.foreground.load(Ordering::Acquire);
        let mut start = Vec::new();
        {
            let mut sessions = self.sessions();
            for (key, entry) in entries {
                match entry {
                    Some(entry) if entry.lifecycle() == Lifecycle::Live => {
                        if foreground && !sessions.contains_key(&key) {
                            let slot = Slot::new();
                            start.push((key.clone(), slot.session.clone(), entry));
                            sessions.insert(key, slot);
                        }
                    }
                    _ => {
                        if sessions
                            .get(&key)
                            .is_some_and(|slot| slot.viewers == 0 && slot.warm == 0)
                        {
                            sessions.remove(&key);
                        }
                    }
                }
            }
        }
        for (key, cell, entry) in start {
            let Some(inner) = self.me.upgrade() else {
                return;
            };
            let opened = key.clone();
            let opening = tokio::spawn(async move {
                let made = cell
                    .get_or_try_init(|| inner.make(key.clone(), entry, HELD, false))
                    .await;
                if made.is_err() {
                    // The agent's next row, or a chat opening it, tries again.
                    let mut sessions = inner.sessions();
                    let same = sessions.get(&key).is_some_and(|slot| {
                        slot.viewers == 0 && slot.warm == 0 && Arc::ptr_eq(&slot.session, &cell)
                    });
                    if same {
                        sessions.remove(&key);
                    }
                }
            });
            if let Some(slot) = self.sessions().get_mut(&opened) {
                slot.opening = Some(opening);
            }
        }
        self.feed();
    }

    /// Opens an agent's session; off screen it gathers no changes and the
    /// chat that opens it sets its window.
    async fn make(
        &self,
        key: AgentKey,
        entry: Agent,
        window: Window,
        on_screen: bool,
    ) -> Result<Arc<Session>, RpcError> {
        let Window { tail, cap } = window;
        let session = Session::start(
            self.client.clone(),
            entry,
            (tail, cap),
            self.clock.clone(),
            on_screen,
            self.catalogues.clone(),
        )
        .await?;
        let session = Arc::new(session);
        if !on_screen {
            session.set_window(tail, cap, false);
        }
        self.adopt(key, &session);
        // A chat opened out of the foreground (a notification bringing it
        // current) streams; the fleet's own sessions wait for the foreground.
        if !on_screen && !self.foreground.load(Ordering::Acquire) {
            session.set_foreground(false);
        }
        Ok(session)
    }

    /// Ties a session to the fleet: its host for the header, and home woken
    /// when it moves the agent's line.
    fn adopt(&self, key: AgentKey, session: &Session) {
        let host_id = session.state().agent().host_id.clone();
        if let Some(host) = self.model().state.host(&host_id).cloned() {
            session.set_host(host);
        }
        let fleet = self.me.clone();
        session.on_home(Box::new(move || {
            if let Some(fleet) = fleet.upgrade() {
                fleet.model().changed.insert(key.clone());
                fleet.changed.send_replace(());
            }
        }));
    }

    pub(crate) fn client(&self) -> &Client {
        &self.client
    }

    pub(crate) fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
    }

    pub(crate) fn catalogues(&self) -> Arc<Catalogues> {
        self.catalogues.clone()
    }

    /// Holds a session opened at an agent's start, on its key, until its
    /// start is answered: a chat opens on it like any other, before the
    /// fleet lists the agent.
    pub(crate) fn hold_starting(&self, key: AgentKey, session: Arc<Session>) {
        self.adopt(key.clone(), &session);
        self.drafts.hold(&key);
        let agent = session.state().agent().clone();
        let slot = Slot::new();
        let _ = slot.session.set(session);
        self.sessions().insert(key, slot);
        self.apply(FleetMsg::StandIn(Box::new(agent)));
    }

    /// The host made a starting agent: its stand-in stays until the
    /// inventory lists the agent, but a relisting that leaves it out now
    /// says it is gone.
    pub(crate) fn made_start(&self, key: &AgentKey) {
        self.apply(FleetMsg::StandInMade(key.clone()));
    }

    /// Whether a chat has `session` on `key`, on screen or parked: a parked
    /// one shows what came to the session meanwhile when it is back.
    pub(crate) fn in_chat(&self, key: &AgentKey, session: &Arc<Session>) -> bool {
        self.sessions().get(key).is_some_and(|slot| {
            (slot.viewers > 0 || slot.warm > 0)
                && slot
                    .session
                    .get()
                    .is_some_and(|held| Arc::ptr_eq(held, session))
        })
    }

    /// A starting session may stream: it does at once when a chat shows it
    /// or the client is in the foreground, else when the client next is.
    pub(crate) fn begin(&self, key: &AgentKey, session: &Session) {
        let shown = self
            .sessions()
            .get(key)
            .is_some_and(|slot| slot.viewers > 0 || slot.warm > 0);
        if shown || self.foreground.load(Ordering::Acquire) {
            session.set_foreground(true);
        }
    }

    /// The host did not make the agent: its session goes from the fleet,
    /// and a chat still showing it reads it as ended.
    pub(crate) fn forget_start(&self, key: &AgentKey) {
        self.sessions().remove(key);
        self.apply(FleetMsg::DropStandIn(key.clone()));
    }

    /// Each agent's composer draft, a new agent's held until its start is
    /// over.
    pub(crate) fn drafts(&self) -> &Drafts {
        &self.drafts
    }

    /// Every session's entry and host, where the inventory moved them.
    fn feed(&self) {
        let held: Vec<(AgentKey, Arc<Session>)> = self
            .sessions()
            .iter()
            .filter_map(|(key, slot)| Some((key.clone(), slot.session.get()?.clone())))
            .collect();
        for (key, session) in held {
            let (entry, listed, host) = {
                let model = self.model();
                let entry = model.state.agent(&key).cloned();
                let listed = model.state.listed(&key).is_some();
                // By the key, so a new agent's chat names its host from the
                // press rather than once the agent is listed.
                let host = model.state.host(&key.host).cloned();
                (entry, listed, host)
            };
            let (same_entry, same_host) = {
                let state = session.state();
                (
                    entry.as_ref().is_none_or(|entry| state.agent() == entry),
                    host.as_ref().is_none_or(|host| state.host() == Some(host)),
                )
            };
            if !same_entry && let Some(entry) = entry {
                session.set_entry(entry);
            }
            if !same_host && let Some(host) = host {
                session.set_host(host);
            }
            // A new agent's session streams once its agent is listed, as
            // well as made.
            if listed && session.listed() {
                self.begin(&key, &session);
            }
        }
    }

    fn note(&self, event: DriverEvent) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let at_ms = self.clock.now_ms();
        let mut model = self.model();
        let Model { state, trace, .. } = &mut *model;
        trace.record(state, at_ms, TraceEvent::Driver(event));
    }

    fn event(&self, event: InventoryEvent) {
        let caught_up = matches!(
            event.of,
            Some(inventory_event::Of::CaughtUp(_) | inventory_event::Of::Lagged(_))
        );
        self.apply(FleetMsg::Event(Box::new(event)));
        if caught_up {
            // Being caught up, or no longer, is news even when no row moved.
            self.changed.send_replace(());
        }
    }
}

/// The fleet's state while the guard lives; never hold it across an await.
pub struct FleetGuard<'a>(MutexGuard<'a, Model>);

impl FleetGuard<'_> {
    /// The bounded trace, read under the same guard as the state it
    /// replays to.
    pub fn trace(&self) -> DriverTrace<FleetState, FleetMsg> {
        self.0.trace.trace()
    }
}

impl Deref for FleetGuard<'_> {
    type Target = FleetState;

    fn deref(&self) -> &FleetState {
        &self.0.state
    }
}

pub struct Fleet {
    pub(crate) inner: Arc<Inner>,
    pump: JoinHandle<()>,
}

impl Fleet {
    /// Subscribes to the inventory and resolves once it has caught up, or
    /// once its stream ended first, in which case the pump reconnects.
    pub async fn connect(client: Client, clock: impl Clock) -> Result<Fleet, RpcError> {
        let state = FleetState::new();
        let (changed, _) = watch::channel(());
        let inner = Arc::new_cyclic(|me| Inner {
            client,
            clock: Arc::new(clock),
            model: Mutex::new(Model {
                trace: Ring::new(state.clone()),
                state,
                changed: BTreeSet::new(),
                hosts_changed: false,
                ended: None,
            }),
            changed,
            closed: AtomicBool::new(false),
            sessions: Mutex::new(HashMap::new()),
            screen: Mutex::new(()),
            foreground: AtomicBool::new(true),
            catalogues: Arc::default(),
            drafts: Drafts::default(),
            me: me.clone(),
        });
        let mut stream = inner.client.inventory().subscribe().await?;
        inner.note(DriverEvent::Subscribed { tail: 0 });
        inner.apply(FleetMsg::Connection(Connection::Live));
        let mut ended = None;
        loop {
            match stream.next().await {
                Some(Ok(event)) => {
                    let caught_up = matches!(event.of, Some(inventory_event::Of::CaughtUp(_)));
                    let lagged = matches!(event.of, Some(inventory_event::Of::Lagged(_)));
                    inner.event(event);
                    if lagged {
                        ended = Some(End::Lagged);
                        break;
                    }
                    if caught_up {
                        break;
                    }
                }
                Some(Err(error)) => {
                    ended = Some(End::Closed(Some(error)));
                    break;
                }
                None => {
                    ended = Some(End::Closed(None));
                    break;
                }
            }
        }
        let pump = tokio::spawn(pump(inner.clone(), stream, ended));
        Ok(Fleet { inner, pump })
    }

    pub(crate) fn clock(&self) -> &dyn Clock {
        &*self.inner.clock
    }

    pub fn state(&self) -> FleetGuard<'_> {
        FleetGuard(self.inner.model())
    }

    /// A person's close of the agent, stopping it when live. One whose
    /// host cannot be reached never left: it is held, shown on the agent's
    /// row with Cancel, and goes when the host is back. Pin, reopen,
    /// rename and delete are never held.
    pub async fn close_agent(&self, agent: &AgentKey) -> Result<Close, RpcError> {
        self.inner.close_agent(agent.clone()).await
    }

    /// Pins the agent, or files it back as open (un-pinned, or
    /// reopened without resuming it). Never held: a host that cannot be
    /// reached fails it at once, with the reason.
    pub async fn file(&self, agent: &AgentKey, filing: Filing) -> Result<Agent, RpcError> {
        self.inner
            .client
            .agent(&Keyed(agent))
            .set_filing(filing)
            .await
    }

    /// Says which chat the person has in front of them: on screen, in the
    /// window or app they are using, and none while they look at anything
    /// else. What its agent finished, now or while it stays there, is seen:
    /// the row says so at once, and the agent's host is told, so every other
    /// client says so too.
    pub fn set_front(&self, agent: Option<AgentKey>) {
        self.inner.apply(FleetMsg::Front(agent));
    }

    /// Takes back a held close before it goes.
    pub fn cancel_close(&self, agent: &AgentKey) {
        self.inner.apply(FleetMsg::DropClose(agent.clone()));
    }

    /// The one session for a live agent, held with a small window while no
    /// chat shows it. None for an exited agent no chat has open, and while
    /// a live agent's session is still opening.
    pub fn session(&self, agent: &AgentKey) -> Option<Arc<Session>> {
        self.inner
            .sessions()
            .get(agent)
            .and_then(|slot| slot.session.get().cloned())
    }

    /// Every session the fleet holds, for a dump.
    pub fn sessions(&self) -> Vec<Arc<Session>> {
        self.inner
            .sessions()
            .values()
            .filter_map(|slot| slot.session.get().cloned())
            .collect()
    }

    /// The record of every chat a client shows, each encoded as a dump
    /// request's session: what a person's report carries of the screen.
    /// A chat is shown from its [`Fleet::open`] to its last
    /// [`Fleet::close`]; the sessions the fleet holds off screen are not.
    pub fn on_screen_records(&self) -> Vec<Vec<u8>> {
        let shown: Vec<Arc<Session>> = self
            .inner
            .sessions()
            .values()
            .filter(|slot| slot.viewers > 0)
            .filter_map(|slot| slot.session.get().cloned())
            .collect();
        shown
            .iter()
            .map(|session| prost::Message::encode_to_vec(&session.record()))
            .collect()
    }

    /// The same session, widened for a chat: older rows page in from the
    /// local runtime up to the window's tail. An exited agent's session
    /// opens here. Every open is paired with a [`Fleet::close`].
    pub async fn open(&self, agent: &AgentKey, window: Window) -> Result<Arc<Session>, OpenError> {
        let (session, wanted) = self.widen(agent, window).await?;
        if let Some(wanted) = wanted {
            // A failed page leaves the chat's own paging to say why.
            let _ = session.fill_tail(wanted).await;
        }
        Ok(session)
    }

    /// [`Fleet::open`], resolving as soon as the session is widened, with
    /// the rows this device already holds: the rest of the tail is paged in
    /// behind it, and lands as any page does. What a screen opens with, so
    /// drawing a chat never waits on the agent's host.
    pub async fn open_at_once(
        &self,
        agent: &AgentKey,
        window: Window,
    ) -> Result<Arc<Session>, OpenError> {
        let (session, wanted) = self.widen(agent, window).await?;
        if let Some(wanted) = wanted {
            let paging = Arc::downgrade(&session);
            tokio::spawn(async move {
                if let Some(session) = paging.upgrade() {
                    let _ = session.fill_tail(wanted).await;
                }
            });
        }
        Ok(session)
    }

    /// The agent's session made or found and widened to `window`, and how
    /// many older rows its tail still wants, if any.
    async fn widen(
        &self,
        agent: &AgentKey,
        window: Window,
    ) -> Result<(Arc<Session>, Option<u32>), OpenError> {
        let entry = self.state().agent(agent).cloned();
        let cell = {
            let mut sessions = self.inner.sessions();
            // A new agent's session is held before the fleet lists it.
            let held = sessions
                .get(agent)
                .is_some_and(|slot| slot.session.get().is_some());
            if entry.is_none() && !held {
                return Err(OpenError::NoAgent(agent.clone()));
            }
            let slot = sessions.entry(agent.clone()).or_insert_with(Slot::new);
            slot.viewers += 1;
            slot.session.clone()
        };
        let made = cell
            .get_or_try_init(|| async {
                let entry = entry.ok_or_else(|| OpenError::NoAgent(agent.clone()))?;
                Ok::<_, OpenError>(self.inner.make(agent.clone(), entry, window, true).await?)
            })
            .await;
        let session = match made {
            Ok(session) => session.clone(),
            Err(error) => {
                self.close(agent);
                return Err(error);
            }
        };
        self.inner.show(&session, window);
        // A session on an agent still being made opens on the tail once it
        // streams; there is nothing older to page in.
        let wanted = if !session.agent_exists() {
            0
        } else {
            session
                .state()
                .transcript()
                .tail_wanted(window.tail as usize)
        };
        let wanted = (wanted > 0).then(|| u32::try_from(wanted).unwrap_or(u32::MAX));
        Ok((session, wanted))
    }

    pub(crate) fn client(&self) -> &Client {
        &self.inner.client
    }

    /// Keeps the composer's draft for an agent with this machine's daemon,
    /// so it outlives the chat and the client; an empty one is kept too, so
    /// the chat reopens empty. Saves to one agent go in order, and one
    /// overtaken before it is sent is never sent.
    pub fn keep_draft(&self, agent: &AgentKey, draft: wire::Draft) {
        if self.native(agent) {
            return;
        }
        self.inner
            .drafts
            .keep(self.inner.client.clone(), agent, draft);
    }

    /// The draft this machine's daemon keeps for an agent, read after every
    /// save to it asked for before; None when there is none, it is empty or
    /// it cannot be read, and for a provider subagent.
    pub async fn kept_draft(&self, agent: &AgentKey) -> Option<wire::Draft> {
        if self.native(agent) {
            return None;
        }
        self.inner.drafts.kept(&self.inner.client, agent).await
    }

    /// A subagent its parent's provider runs, which takes no messages, so
    /// has no draft to keep.
    fn native(&self, agent: &AgentKey) -> bool {
        self.state()
            .agent(agent)
            .is_some_and(|agent| agent.native.is_some())
    }

    /// Resolves once every draft save asked for before has been handed to
    /// the daemon: what a client waits on as it quits.
    pub async fn drafts_kept(&self) {
        self.inner.drafts.flushed(&self.inner.client).await;
    }

    /// A chat on the agent closed: the last one to close narrows its
    /// session to the fleet's few rows (or keeps its warm window if parked),
    /// or drops it if the agent is not live.
    pub fn close(&self, agent: &AgentKey) {
        let live = self
            .state()
            .agent(agent)
            .is_some_and(|entry| entry.lifecycle() == Lifecycle::Live);
        {
            let mut sessions = self.inner.sessions();
            let Some(slot) = sessions.get_mut(agent) else {
                return;
            };
            slot.viewers = slot.viewers.saturating_sub(1);
            if slot.viewers > 0 {
                return;
            }
            // A new agent's session stays until the fleet lists the agent
            // or its host refuses it: what becomes of its first message
            // lands there.
            let starting = slot.session.get().is_some_and(|s| s.starting());
            if slot.warm == 0 && !live && !starting {
                sessions.remove(agent);
                return;
            }
        }
        self.inner.hide(agent);
    }

    /// Moves an open viewer off screen into the warm pool: stops change
    /// gathering, excludes the chat from [`Self::on_screen_records`], and
    /// switches it back to following while retaining `window` in memory so
    /// [`Self::reopen_warm`] restores it without a backfill RPC. Every `park`
    /// is paired with [`Self::reopen_warm`] or [`Self::unpark`].
    pub fn park(&self, agent: &AgentKey, window: Window) {
        {
            let mut sessions = self.inner.sessions();
            let Some(slot) = sessions.get_mut(agent) else {
                return;
            };
            slot.viewers = slot.viewers.saturating_sub(1);
            slot.warm += 1;
            slot.warm_window = Some(window);
        }
        self.inner.hide(agent);
    }

    /// Restores a parked warm chat back on screen synchronously without any
    /// RPC: resumes change gathering, catalogue checks, and foreground stream.
    pub fn reopen_warm(&self, agent: &AgentKey, window: Window) {
        let session = {
            let mut sessions = self.inner.sessions();
            let Some(slot) = sessions.get_mut(agent) else {
                return;
            };
            slot.warm = slot.warm.saturating_sub(1);
            if slot.warm == 0 {
                slot.warm_window = None;
            }
            slot.viewers += 1;
            slot.session.get().cloned()
        };
        if let Some(session) = session {
            self.inner.show(&session, window);
        }
    }

    /// Evicts a parked warm chat: once no on-screen or warm holders remain,
    /// narrows a live session back to `HELD` or drops a non-live session.
    pub fn unpark(&self, agent: &AgentKey) {
        let live = self
            .state()
            .agent(agent)
            .is_some_and(|entry| entry.lifecycle() == Lifecycle::Live);
        {
            let mut sessions = self.inner.sessions();
            let Some(slot) = sessions.get_mut(agent) else {
                return;
            };
            slot.warm = slot.warm.saturating_sub(1);
            if slot.warm == 0 {
                slot.warm_window = None;
            }
            if slot.viewers > 0 || slot.warm > 0 {
                return;
            }
            if !live {
                sessions.remove(agent);
                return;
            }
        }
        self.inner.hide(agent);
    }

    /// The phone leaving (false) or returning to (true) the foreground:
    /// drops every session's stream, or reopens each with a tail and starts
    /// the sessions of agents that went live meanwhile. Out of the
    /// foreground a chat that opens streams until it closes.
    pub fn set_foreground(&self, foreground: bool) {
        let was = self.inner.foreground.swap(foreground, Ordering::AcqRel);
        if was == foreground {
            return;
        }
        let held: Vec<Arc<Session>> = self
            .inner
            .sessions()
            .values()
            .filter_map(|slot| slot.session.get().cloned())
            .collect();
        for session in held {
            session.set_foreground(foreground);
        }
        if foreground {
            let keys: Vec<AgentKey> = self.state().agents().map(ui_state::agent_key).collect();
            self.inner.tend(&keys);
        }
    }

    /// Level-triggered, as a session's.
    pub fn changed(&self) -> watch::Receiver<()> {
        self.inner.changed.subscribe()
    }

    /// The agents whose card or family attention may have changed since the
    /// last call.
    pub fn take_changed(&self) -> Vec<AgentKey> {
        std::mem::take(&mut self.inner.model().changed)
            .into_iter()
            .collect()
    }

    /// Whether a host was listed, changed or removed since the last call.
    pub fn take_hosts_changed(&self) -> bool {
        std::mem::take(&mut self.inner.model().hosts_changed)
    }

    /// Set when the runtime refused to serve the inventory again.
    pub fn ended(&self) -> Option<RpcError> {
        self.inner.model().ended.clone()
    }

    /// The fleet's part of a dump bundle: the structure of its state and
    /// its trace, with no names, paths or status text. Each session writes
    /// its own.
    pub fn dump_part(&self) -> DumpPart {
        let (state, trace) = {
            let model = self.inner.model();
            (model.state.structure(), model.trace.trace())
        };
        DumpPart {
            dump_id: Vec::new(),
            files: vec![
                DumpFile {
                    name: "client/fleet/state.txt".into(),
                    contents: state.into_bytes(),
                },
                DumpFile {
                    name: "client/fleet/trace.txt".into(),
                    contents: trace.render().into_bytes(),
                },
            ],
        }
    }
}

impl Drop for Fleet {
    fn drop(&mut self) {
        self.inner.closed.store(true, Ordering::Release);
        self.pump.abort();
        self.inner.sessions().clear();
    }
}

impl DriverTrace<FleetState, FleetMsg> {
    pub fn replay(&self) -> FleetState {
        let mut state = self.start.clone();
        for msg in self.msgs() {
            state.update(msg.clone());
        }
        state
    }
}

/// How one inventory stream ended.
enum End {
    /// The runtime fell behind and said so before closing: resubscribe at
    /// once, since nothing is wrong with the connection.
    Lagged,
    /// The stream closed or the transport failed: reconnect with backoff.
    Closed(Option<RpcError>),
}

/// Reads one inventory stream until it ends.
async fn read(
    inner: &Inner,
    stream: &mut EventStream<InventoryEvent>,
    backoff: &mut Backoff,
) -> End {
    loop {
        match stream.next().await {
            Some(Ok(event)) => {
                let lagged = matches!(event.of, Some(inventory_event::Of::Lagged(_)));
                if matches!(event.of, Some(inventory_event::Of::CaughtUp(_))) {
                    backoff.reset();
                }
                inner.event(event);
                if lagged {
                    return End::Lagged;
                }
            }
            Some(Err(error)) => return End::Closed(Some(error)),
            None => return End::Closed(None),
        }
    }
}

/// Reads the inventory until it ends. After Lagged it resubscribes at
/// once; after any other end it reconnects with backoff. Either way the
/// state re-lists and drops what the new stream no longer names at its
/// CaughtUp.
async fn pump(inner: Arc<Inner>, stream: EventStream<InventoryEvent>, ended: Option<End>) {
    let mut backoff = Backoff::default();
    let mut stream = Some(stream);
    let mut ended = ended;
    loop {
        let end = match ended.take() {
            Some(end) => end,
            None => {
                let Some(open) = stream.as_mut() else { return };
                read(&inner, open, &mut backoff).await
            }
        };
        stream = None;
        let mut wait = match end {
            End::Lagged => {
                inner.note(DriverEvent::Retail);
                false
            }
            End::Closed(error) => {
                inner.note(DriverEvent::StreamEnded {
                    error: error.as_ref().map(DriverError::from),
                });
                inner.apply(FleetMsg::Connection(Connection::Reconnecting));
                true
            }
        };
        while stream.is_none() {
            if wait {
                let until_ms = inner.clock.now_ms() + backoff.next_ms();
                inner.note(DriverEvent::Backoff { until_ms });
                inner.clock.sleep_until(until_ms).await;
            }
            match inner.client.inventory().subscribe().await {
                Ok(opened) => {
                    inner.note(DriverEvent::Subscribed { tail: 0 });
                    inner.apply(FleetMsg::Connection(Connection::Live));
                    stream = Some(opened);
                }
                Err(error) if error.is_transport() => {
                    inner.note(DriverEvent::SubscribeFailed);
                    if !wait {
                        inner.apply(FleetMsg::Connection(Connection::Reconnecting));
                    }
                    wait = true;
                }
                Err(error) => {
                    inner.note(DriverEvent::Ended {
                        error: DriverError::from(&error),
                    });
                    inner.model().ended = Some(error);
                    inner.changed.send_replace(());
                    return;
                }
            }
        }
    }
}
