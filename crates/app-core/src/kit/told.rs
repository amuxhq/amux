//! What the daemon told this app: one place, never edited by what the
//! person did. An answer that arrives late lands here under its own key and
//! does nothing by itself; whether anything shows it is decided from the
//! state at that moment.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use prost::Message as _;
use ui_state::{AgentKey, Connection, FleetMsg, FleetState};
use wire::inventory_event;

use super::app::Ms;
use super::calls::{Request, Response};
use super::failure::Failure;
use super::flight::{Address, Flight, Owner};
use super::line::{Line, Stopped};
use super::session::{Blob, Catalogues, Depth, SessionFollow, SessionWant};
use super::trace::{Trace, Traced};
use super::{ChatId, ProfileId};

/// What a feature can ask to go on being told. Only what cannot change the
/// host by being read.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Follow {
    Profiles,
    PairingAsks,
    Setup(ProfileId),
    SignInOffers(ProfileId),
    Inventory(ProfileId),
    Sandboxes(ProfileId),
    Secrets(ProfileId),
    Terminals(ChatId),
}

impl Follow {
    fn open(&self) -> (Address, Request) {
        match self {
            Follow::Profiles => (Address::Installation, Request::Profiles(Default::default())),
            Follow::PairingAsks => (
                Address::Installation,
                Request::PairingAsks(Default::default()),
            ),
            Follow::Setup(profile) => (
                Address::Installation,
                Request::Setup(Box::new(wire::SubscribeOnboardingRequest {
                    profile_id: profile.clone(),
                })),
            ),
            Follow::SignInOffers(profile) => (
                Address::Profile(profile.clone()),
                Request::SignInOffers(Default::default()),
            ),
            Follow::Sandboxes(profile) => (
                Address::Profile(profile.clone()),
                Request::Sandboxes(Default::default()),
            ),
            Follow::Secrets(profile) => (
                Address::Profile(profile.clone()),
                Request::Secrets(Default::default()),
            ),
            Follow::Inventory(profile) => (
                Address::Profile(profile.clone()),
                Request::Inventory(Default::default()),
            ),
            Follow::Terminals(chat) => (
                Address::Host(chat.profile.clone(), chat.agent.host.clone()),
                Request::Terminals(Box::default()),
            ),
        }
    }
}

/// What is known of something followed.
#[derive(Clone, Debug, PartialEq)]
pub enum Have<T> {
    /// Nobody asked.
    Off,
    /// Asked for, and nothing said yet.
    Loading,
    Have(T),
    /// As it was last told; the stream broke and is being opened again.
    Reconnecting(T),
    Failed(Failure),
}

impl<T> Have<T> {
    /// The newest there is, however old.
    pub fn newest(self) -> Option<T> {
        match self {
            Have::Have(told) | Have::Reconnecting(told) => Some(told),
            Have::Off | Have::Loading | Have::Failed(_) => None,
        }
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Have<U> {
        match self {
            Have::Off => Have::Off,
            Have::Loading => Have::Loading,
            Have::Have(told) => Have::Have(f(told)),
            Have::Reconnecting(told) => Have::Reconnecting(f(told)),
            Have::Failed(why) => Have::Failed(why),
        }
    }
}

/// A stream whose every message is the whole of what it tells.
#[derive(Default)]
struct Whole {
    line: Line<Response>,
    newest: Option<Response>,
}

struct Fleet {
    line: Line<wire::SubscribeInventoryResponse>,
    state: FleetState,
    trace: Trace<FleetState, FleetMsg>,
    /// Moves with every change, so the sessions are handed their rows only
    /// when some row moved.
    moved: bool,
    revision: u64,
    /// The agent whose chat the person is reading.
    reading: Option<AgentKey>,
    /// Whether it changed since [`Told::take_moved`] last looked.
    touched: bool,
}

impl Fleet {
    fn new() -> Self {
        let state = FleetState::new();
        Self {
            line: Line::default(),
            trace: Trace::new(state.clone()),
            state,
            moved: false,
            revision: 0,
            reading: None,
            touched: false,
        }
    }

    fn apply(&mut self, now: Ms, msg: FleetMsg) {
        self.trace
            .record(&self.state, now, Traced::Msg(msg.clone()));
        self.state.update(msg);
        self.moved = true;
        self.touched = true;
        self.revision += 1;
    }

    fn hear(&mut self, now: Ms, flight: &mut Flight) {
        while let Some(said) = self.line.next(flight) {
            let Some(event) = said.event else { continue };
            if self.state.connection() != Connection::Live {
                self.apply(now, FleetMsg::Connection(Connection::Live));
            }
            let caught_up = matches!(event.of, Some(inventory_event::Of::CaughtUp(_)));
            let lagged = matches!(event.of, Some(inventory_event::Of::Lagged(_)));
            self.apply(now, FleetMsg::Event(Box::new(event)));
            if caught_up {
                self.line.steady();
            }
            if lagged {
                // The daemon closes it and lists everything afresh at once.
                self.line.drop_stream();
            }
        }
        if self.line.stopped(now, flight) == Some(Stopped::Broke) {
            self.apply(now, FleetMsg::Connection(Connection::Reconnecting));
        }
    }
}

#[derive(Default)]
pub struct Told {
    whole: BTreeMap<Follow, Whole>,
    fleets: BTreeMap<ProfileId, Fleet>,
    sessions: BTreeMap<ChatId, SessionFollow>,
    catalogues: Catalogues,
    /// The chats changed by hand since [`Told::take_moved`] last looked.
    changed: BTreeSet<ChatId>,
    /// A catalogue came, which any chat may show.
    catalogued: bool,
}

/// What may read differently since a chat last settled: chats that heard
/// something, every chat of a profile whose list moved, or every chat.
#[derive(Debug, Default)]
pub(super) struct Moved {
    pub(super) all: bool,
    pub(super) chats: BTreeSet<ChatId>,
    pub(super) profiles: BTreeSet<ProfileId>,
}

impl Moved {
    pub(super) fn everything() -> Self {
        Self {
            all: true,
            ..Self::default()
        }
    }

    pub(super) fn has(&self, chat: &ChatId) -> bool {
        self.all || self.chats.contains(chat) || self.profiles.contains(&chat.profile)
    }

    pub(super) fn add(&mut self, other: Moved) {
        self.all |= other.all;
        self.chats.extend(other.chats);
        self.profiles.extend(other.profiles);
    }
}

macro_rules! whole {
    ($(#[$doc:meta])* $name:ident($($arg:ident: $ty:ty),*) -> $answer:ty, $follow:expr, $response:ident) => {
        $(#[$doc])*
        pub fn $name(&self $(, $arg: $ty)*) -> Have<&$answer> {
            self.whole(&$follow).map(|told| match told {
                Response::$response(told) => &**told,
                other => unreachable!("a stream of {:?} said this", other.kind()),
            })
        }
    };
}

impl Told {
    whole!(
        /// The profiles on this device.
        profiles() -> wire::SubscribeProfilesResponse, Follow::Profiles, Profiles
    );
    whole!(
        /// The asks to pair waiting in any profile.
        pairing_asks() -> wire::SubscribeAsksResponse, Follow::PairingAsks, PairingAsks
    );
    whole!(
        /// How far a profile's setup is.
        setup(profile: &ProfileId) -> wire::SubscribeOnboardingResponse,
        Follow::Setup(profile.clone()), Setup
    );
    whole!(
        /// The accounts paired hosts offered this profile.
        sign_in_offers(profile: &ProfileId) -> wire::SubscribeSignInOffersResponse,
        Follow::SignInOffers(profile.clone()), SignInOffers
    );
    whole!(
        /// Everything about a profile's sandboxes; refused where its daemon
        /// runs none.
        sandboxes(profile: &ProfileId) -> wire::SubscribeSandboxesResponse,
        Follow::Sandboxes(profile.clone()), Sandboxes
    );
    whole!(
        /// A profile's secrets; refused where its daemon keeps none.
        secrets(profile: &ProfileId) -> wire::SubscribeSecretsResponse,
        Follow::Secrets(profile.clone()), Secrets
    );
    whole!(
        /// The terminals of an agent's folder.
        terminals(chat: &ChatId) -> wire::FollowTerminalsResponse,
        Follow::Terminals(chat.clone()), Terminals
    );

    fn whole(&self, follow: &Follow) -> Have<&Response> {
        let Some(whole) = self.whole.get(follow) else {
            return Have::Off;
        };
        match (&whole.newest, whole.line.refused()) {
            (_, Some(why)) => Have::Failed(why.clone()),
            (Some(newest), _) if whole.line.is_open() => Have::Have(newest),
            (Some(newest), _) => Have::Reconnecting(newest),
            (None, _) => Have::Loading,
        }
    }

    /// The hosts and agents a profile sees.
    /// The profiles whose fleets are followed.
    pub fn fleets(&self) -> impl Iterator<Item = &ProfileId> {
        self.fleets.keys()
    }

    /// The folder whose terminals `chat` shows: its own row's folder, or its
    /// parent's folder for a provider subagent without one of its own.
    pub fn terminal_folder(&self, chat: &ChatId) -> Option<String> {
        let fleet = &self.fleets.get(&chat.profile)?.state;
        let row = fleet.agent(&chat.agent)?;
        if !row.folder.is_empty() {
            return Some(row.folder.clone());
        }
        let parent = row.parent.as_ref()?;
        let parent_row = fleet.agent(&AgentKey {
            host: parent.host_id.clone(),
            agent: parent.agent_id.clone(),
        })?;
        (!parent_row.folder.is_empty()).then(|| parent_row.folder.clone())
    }

    pub fn fleet(&self, profile: &ProfileId) -> Have<&FleetState> {
        let Some(fleet) = self.fleets.get(profile) else {
            return Have::Off;
        };
        match (fleet.line.refused(), fleet.state.connection()) {
            (Some(why), _) => Have::Failed(why.clone()),
            (None, _) if fleet.state.listings() == 0 => Have::Loading,
            (None, Connection::Live) => Have::Have(&fleet.state),
            (None, _) => Have::Reconnecting(&fleet.state),
        }
    }

    /// The fleet as it stands, whether or not its first listing is in: an
    /// agent this app is starting is in it at once.
    pub fn fleet_so_far(&self, profile: &ProfileId) -> Option<&FleetState> {
        self.fleets.get(profile).map(|fleet| &fleet.state)
    }

    /// Moves with every change to a profile's fleet, for what is built from
    /// it.
    pub fn fleet_revision(&self, profile: &ProfileId) -> u64 {
        self.fleets.get(profile).map_or(0, |fleet| fleet.revision)
    }

    /// A chat, while it is followed.
    pub fn session(&self, chat: &ChatId) -> Option<&SessionFollow> {
        self.sessions.get(chat)
    }

    /// An attachment's bytes, whichever chat they came with.
    pub fn blob(&self, hash: &[u8]) -> Option<Arc<[u8]>> {
        self.sessions
            .values()
            .find_map(|session| match session.blob(hash) {
                Some(Blob::Ready(bytes)) => Some(bytes.clone()),
                _ => None,
            })
    }

    pub fn sessions(&self) -> impl Iterator<Item = (&ChatId, &SessionFollow)> {
        self.sessions.iter()
    }

    /// What the chats of this profile that are followed were told, as a
    /// report carries them.
    pub fn records(&self, profile: &ProfileId) -> Vec<Vec<u8>> {
        let chats = self.sessions.iter();
        let chats = chats.filter(|(chat, _)| chat.profile == *profile);
        let records = chats.map(|(_, session)| session.record().encode_to_vec());
        records.collect()
    }

    pub(super) fn session_mut(&mut self, chat: &ChatId) -> Option<&mut SessionFollow> {
        self.changed.insert(chat.clone());
        self.sessions.get_mut(chat)
    }

    /// What changed since this was last asked, by what was heard and by
    /// hand: the fleets that moved, the chats changed, a catalogue that
    /// came.
    pub(super) fn take_moved(&mut self) -> Moved {
        let mut profiles = BTreeSet::new();
        for (profile, fleet) in &mut self.fleets {
            if std::mem::take(&mut fleet.touched) {
                profiles.insert(profile.clone());
            }
        }
        Moved {
            all: std::mem::take(&mut self.catalogued),
            chats: std::mem::take(&mut self.changed),
            profiles,
        }
    }

    pub(super) fn tell_fleet(&mut self, now: Ms, profile: &ProfileId, msg: FleetMsg) {
        self.fleets
            .entry(profile.clone())
            .or_insert_with(Fleet::new)
            .apply(now, msg);
    }

    pub(super) fn reading(&mut self, now: Ms, profile: &ProfileId, agent: Option<&AgentKey>) {
        if let Some(fleet) = self.fleets.get_mut(profile)
            && fleet.reading.as_ref() != agent
        {
            fleet.reading = agent.cloned();
            fleet.apply(now, FleetMsg::Front(agent.cloned()));
        }
    }

    pub(super) fn seen_here(&mut self, profile: &ProfileId) -> Vec<(AgentKey, u64)> {
        let fleet = self.fleets.get_mut(profile);
        fleet.map_or_else(Vec::new, |fleet| fleet.state.take_untold_seen())
    }

    /// Files everything that came back, before any feature looks.
    pub(super) fn hear(&mut self, now: Ms, flight: &mut Flight) {
        let mut of_sandboxes = Vec::new();
        for (follow, whole) in &mut self.whole {
            while let Some(said) = whole.line.next(flight) {
                if let (Follow::Sandboxes(profile), Response::Sandboxes(said)) = (follow, &said) {
                    let fleet = self.fleets.get(profile).map(|fleet| &fleet.state);
                    let known = crate::sandboxes::Known { said, fleet };
                    let proposed = crate::sandboxes::proposed(known);
                    let (stopped, run_on) = (known.stopped(), known.run_on());
                    of_sandboxes.push((profile.clone(), FleetMsg::SetUps(proposed)));
                    of_sandboxes.push((profile.clone(), FleetMsg::RunOn(run_on)));
                    of_sandboxes.push((profile.clone(), FleetMsg::Stopped(stopped)));
                }
                whole.newest = Some(said);
                whole.line.steady();
            }
            whole.line.stopped(now, flight);
        }
        for (profile, said) in of_sandboxes {
            self.tell_fleet(now, &profile, said);
        }
        for fleet in self.fleets.values_mut() {
            fleet.hear(now, flight);
        }
        let catalogues = self.catalogues.len();
        for (chat, session) in &mut self.sessions {
            let was = flight.owned_by(Owner::Chat(chat.clone()));
            session.hear(now, flight, &mut self.catalogues);
            flight.owned_by(was);
        }
        self.catalogued |= self.catalogues.len() != catalogues;
        self.hand_rows_over(now, flight);
    }

    /// Whether anything the person sent is still to be answered or to go.
    pub(super) fn sends(&self) -> bool {
        self.sessions.values().any(SessionFollow::sends)
    }

    /// Lets no message go that still waits its turn in any chat.
    pub(super) fn recall(&mut self, now: Ms, flight: &mut Flight) {
        for session in self.sessions.values_mut() {
            session.recall(now, flight);
        }
    }

    /// Hands each chat its agent's row and host, where the fleet moved.
    fn hand_rows_over(&mut self, now: Ms, flight: &mut Flight) {
        for (chat, session) in &mut self.sessions {
            let Some(fleet) = self.fleets.get(&chat.profile).filter(|fleet| fleet.moved) else {
                continue;
            };
            let was = flight.owned_by(Owner::Chat(chat.clone()));
            if let Some(agent) = fleet.state.agent(&chat.agent) {
                session.set_entry(now, flight, agent);
            }
            if let Some(host) = fleet.state.host(&chat.agent.host) {
                session.set_host(now, flight, host);
            }
            flight.owned_by(was);
        }
        for fleet in self.fleets.values_mut() {
            fleet.moved = false;
        }
    }

    /// Opens and closes streams until what is open is what is wanted. Says
    /// when it next has something to do.
    pub(super) fn tend(
        &mut self,
        now: Ms,
        flight: &mut Flight,
        follows: &BTreeSet<Follow>,
        sessions: &BTreeMap<ChatId, SessionWant>,
        foreground: bool,
    ) -> Option<Ms> {
        let mut wake: Option<Ms> = None;
        let mut soonest = |at: Option<Ms>| {
            wake = match (wake, at) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
        };
        self.whole.retain(|follow, _| follows.contains(follow));
        self.fleets
            .retain(|profile, _| follows.contains(&Follow::Inventory(profile.clone())));
        for follow in follows {
            let (to, request) = follow.open();
            if let Follow::Inventory(profile) = follow {
                let fleet = self
                    .fleets
                    .entry(profile.clone())
                    .or_insert_with(Fleet::new);
                // What it says moves the fleet, which says itself which
                // chats it moved.
                let was = flight.owned_by(Owner::Told);
                soonest(fleet.line.tend(now, || {
                    flight.listen(to, wire::SubscribeInventoryRequest {})
                }));
                flight.owned_by(was);
            } else {
                // An agent being started has no folder to follow until the
                // daemon lists it; once listed, follow its folder (or its
                // parent's folder for a provider subagent).
                let (to, request) = if let Follow::Terminals(chat) = follow {
                    let Some(folder) = self.terminal_folder(chat) else {
                        continue;
                    };
                    (
                        Address::Host(chat.profile.clone(), chat.agent.host.clone()),
                        Request::Terminals(Box::new(wire::FollowTerminalsRequest { folder })),
                    )
                } else {
                    (to, request)
                };
                let owner = match follow {
                    Follow::Terminals(chat) => Owner::Chat(chat.clone()),
                    _ => Owner::Anybody,
                };
                let was = flight.owned_by(owner);
                let whole = self.whole.entry(follow.clone()).or_default();
                soonest(whole.line.tend(now, || flight.listen_to_any(to, request)));
                flight.owned_by(was);
            }
        }
        self.sessions.retain(|chat, session| {
            session.busy()
                || sessions
                    .get(chat)
                    .is_some_and(|want| want.depth > Depth::Off)
        });
        for (chat, session) in &mut self.sessions {
            let was = flight.owned_by(Owner::Chat(chat.clone()));
            let want = sessions.get(chat).copied().unwrap_or_default();
            session.set_want(now, flight, want);
            // Until the daemon lists the agent there is nothing there to
            // follow, though its chat may be open: it is being started.
            let listed = self
                .fleets
                .get(&chat.profile)
                .is_some_and(|fleet| fleet.state.listed(&chat.agent).is_some());
            let may = listed && foreground && want.depth > Depth::Off;
            soonest(session.tend(now, flight, may, &self.catalogues));
            flight.owned_by(was);
        }
        wake
    }

    /// The chats wanted from now, each made in the step that wants it, so
    /// one just opened can be written in at once.
    pub(super) fn hold<'a>(
        &mut self,
        now: Ms,
        flight: &mut Flight,
        chats: impl Iterator<Item = &'a ChatId>,
    ) {
        for chat in chats {
            if self.sessions.contains_key(chat) {
                continue;
            }
            let fleet = self.fleets.get(&chat.profile).map(|fleet| &fleet.state);
            let Some(agent) = fleet.and_then(|fleet| fleet.agent(&chat.agent)) else {
                continue;
            };
            let mut session = SessionFollow::new(chat.clone(), agent.clone());
            let was = flight.owned_by(Owner::Chat(chat.clone()));
            if let Some(host) = fleet.and_then(|fleet| fleet.host(&chat.agent.host)) {
                session.set_host(now, flight, host);
            }
            flight.owned_by(was);
            self.changed.insert(chat.clone());
            self.sessions.insert(chat.clone(), session);
        }
    }

    /// The agent's chat made now, before the agent is: what this app sends
    /// it draws at once. It streams once the daemon lists the agent.
    pub(super) fn begin(&mut self, now: Ms, flight: &mut Flight, chat: ChatId, agent: wire::Agent) {
        self.tell_fleet(
            now,
            &chat.profile,
            FleetMsg::StandIn(Box::new(agent.clone())),
        );
        let mut session = SessionFollow::new(chat.clone(), agent);
        let was = flight.owned_by(Owner::Chat(chat.clone()));
        if let Some(host) = self
            .fleets
            .get(&chat.profile)
            .and_then(|fleet| fleet.state.host(&chat.agent.host))
        {
            session.set_host(now, flight, host);
        }
        flight.owned_by(was);
        self.changed.insert(chat.clone());
        self.sessions.insert(chat, session);
    }

    /// The agent was not made: its chat goes, with what was drawn in it.
    pub(super) fn forget(
        &mut self,
        now: Ms,
        flight: &mut Flight,
        profile: &ProfileId,
        agent: &AgentKey,
    ) {
        self.tell_fleet(now, profile, FleetMsg::DropStandIn(agent.clone()));
        let chat = ChatId {
            profile: profile.clone(),
            agent: agent.clone(),
        };
        if let Some(session) = self.sessions.remove(&chat) {
            session.let_go(flight);
        }
        self.changed.insert(chat);
    }
}
