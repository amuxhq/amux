//! What a feature is given each time it runs, and what is kept between.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sha2::{Digest as _, Sha256};
use ui_state::{AgentKey, FleetMsg, InputId, InputOutcome};
use wire::{ByteKey, Input as AgentInput};

use super::app::{
    Broken, CopySaid, Effect, FileBytes, Hearing, HostNews, Input, LetInWent, Ms, Output,
    ProxySaid, Seed, Zone,
};
use super::calls::{Ask, Carried, Change, Converse, Host, Installation, Listen, OfAgent, Profile};
use super::device::{
    CloudCall, CloudWent, LocalNetwork, NotificationKey, Notifying, PushDevice, StoreNews,
};
use super::failure::Failure;
use super::flight::{Address, Asked, Flight, Landing, Listening, Outcome, Owner, Talking};
use super::keys::{Keyboard, KeysTarget};
use super::session::{Depth, SessionWant};
use super::told::{Follow, Moved, Told};
use super::{ChatId, ProfileId};
use crate::accounts::AccountNews;
use crate::pane::Tool;

/// What each chat is wanted for. Four facts and not one, because they have
/// different consequences: a chat that is kept is not thereby seen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interest {
    /// Unsent words, a tab, a change on its way: forgetting it would lose
    /// something.
    pub keep: bool,
    pub session: SessionWant,
    /// Truly before the person's eyes: only this marks what it says read.
    pub in_front: bool,
    /// What of it is on screen beside its words, or over them.
    pub tools: BTreeSet<Tool>,
}

/// What the platform last said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostFacts {
    pub active: bool,
    pub locked: bool,
    pub foreground: bool,
    pub quitting: bool,
    pub zone: Zone,
    /// When the person last did anything in the app, or it came to them or
    /// went from them.
    pub touched: Ms,
    /// When the person last pressed, clicked or scrolled in it since it
    /// started.
    pub pressed: Option<Ms>,
    /// This build's.
    pub version: String,
    /// What there is to restart into.
    pub update: Option<String>,
    /// What the system lets the app see of the local network. None where the
    /// app does not look there itself, as on a computer, whose daemon does.
    pub local_network: Option<LocalNetwork>,
    /// Whether the app may notify, where the system asks the person.
    pub notifying: Option<Notifying>,
    /// Where the push service reaches the device, once said.
    pub push: Option<PushDevice>,
}

impl Default for HostFacts {
    fn default() -> Self {
        Self {
            active: true,
            locked: false,
            foreground: true,
            quitting: false,
            zone: Zone(jiff::tz::TimeZone::UTC),
            touched: 0,
            pressed: None,
            version: String::new(),
            update: None,
            local_network: None,
            notifying: None,
            push: None,
        }
    }
}

impl HostFacts {
    /// The app may be gone in a moment: nothing is put off.
    pub fn leaving(&self) -> bool {
        self.quitting || !self.foreground
    }
}

/// Everything the kit keeps between steps.
pub struct Kit {
    seed: Seed,
    ids: u64,
    flight: Flight,
    told: Told,
    facts: HostFacts,
    /// What the platform read and heard, for whoever asked to take as it
    /// settles.
    read: BTreeMap<u64, Result<FileBytes, String>>,
    kept: BTreeMap<String, Option<Vec<u8>>>,
    hearing: Vec<Hearing>,
    copied: Vec<(ByteKey, CopySaid)>,
    proxied: Vec<(u64, ProxySaid)>,
    accounts: Vec<AccountNews>,
    notification_keys: Vec<(Vec<u8>, NotificationKey)>,
    store: Vec<StoreNews>,
    cloud: Vec<(CloudCall, CloudWent)>,
    let_in: Vec<(ProfileId, Vec<u8>, LetInWent)>,
    crashed: Vec<Vec<u8>>,
    armed: Option<Ms>,
    keys: Keyboard,
    wants: Wants,
    /// What the step being settled may have changed for a chat.
    touched: Moved,
    /// What the chat being settled declares, kept to declare again while
    /// it is not settled.
    declaring: Option<Declared>,
}

/// What a chat declared the last time it settled.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Declared {
    follows: Vec<Follow>,
    wake: Option<Ms>,
}

/// What was declared in one round of settling.
#[derive(Default)]
struct Wants {
    follows: BTreeSet<Follow>,
    interest: BTreeMap<ChatId, Interest>,
    wake: Option<Ms>,
}

impl Kit {
    pub fn new(seed: Seed) -> Self {
        Self {
            seed,
            ids: 0,
            flight: Flight::default(),
            told: Told::default(),
            facts: HostFacts::default(),
            read: BTreeMap::new(),
            kept: BTreeMap::new(),
            hearing: Vec::new(),
            copied: Vec::new(),
            proxied: Vec::new(),
            accounts: Vec::new(),
            notification_keys: Vec::new(),
            store: Vec::new(),
            cloud: Vec::new(),
            let_in: Vec::new(),
            crashed: Vec::new(),
            armed: None,
            keys: Keyboard::default(),
            wants: Wants::default(),
            touched: Moved::everything(),
            declaring: None,
        }
    }

    pub fn told(&self) -> &Told {
        &self.told
    }

    pub fn facts(&self) -> &HostFacts {
        &self.facts
    }

    pub fn keys(&self) -> &Keyboard {
        &self.keys
    }

    /// Files what came in, and hands back what the person did for the app
    /// to act on.
    pub fn hear<I>(&mut self, now: Ms, input: Input<I>) -> Option<I> {
        let mut act = None;
        // What hears a call is whoever made it; anything else may move
        // anything.
        let mut touched = Moved::default();
        match &input {
            Input::Answer { call, .. } | Input::Event { call, .. } | Input::Ended { call, .. } => {
                match self.flight.owner_of(*call) {
                    Some(Owner::Chat(chat)) => drop(touched.chats.insert(chat.clone())),
                    Some(Owner::Anybody) => touched.all = true,
                    // A call nobody holds is heard by nobody.
                    Some(Owner::Told) | None => {}
                }
            }
            _ => touched.all = true,
        }
        match input {
            Input::Start => self.facts.touched = now,
            Input::Intent(intent) => {
                self.facts.touched = now;
                act = Some(intent);
            }
            Input::Answer { call, result } => self.flight.answered(call, result),
            Input::Event { call, event } => self.flight.said(call, event),
            Input::Ended { call, why } => self.flight.ended(call, why),
            // Cleared here, so whoever still wants a time arms it anew.
            Input::Due => self.armed = None,
            Input::Host(HostNews::Active(active)) => {
                (self.facts.active, self.facts.touched) = (active, now);
            }
            Input::Host(HostNews::Locked(locked)) => {
                (self.facts.locked, self.facts.touched) = (locked, now);
            }
            Input::Host(HostNews::Touched) => {
                (self.facts.touched, self.facts.pressed) = (now, Some(now));
            }
            Input::Host(HostNews::Keys { at, asked }) => self.keys.took(at, asked),
            Input::Host(HostNews::Version(version)) => self.facts.version = version,
            Input::Host(HostNews::Update(version)) => self.facts.update = version,
            Input::Host(HostNews::Foreground(foreground)) => self.facts.foreground = foreground,
            Input::Host(HostNews::Quitting) => self.facts.quitting = true,
            Input::Host(HostNews::Suspending) => self.told.recall(now, &mut self.flight),
            Input::Host(HostNews::Zone(zone)) => self.facts.zone = zone,
            Input::Host(HostNews::Crashed(crash)) => self.crashed.push(crash),
            Input::Host(HostNews::Hearing(hearing)) => self.hearing.push(hearing),
            Input::Host(HostNews::CopyOut { copy, said }) => self.copied.push((copy, said)),
            Input::Host(HostNews::Account(news)) => self.accounts.push(news),
            Input::Host(HostNews::LocalNetwork(seen)) => self.facts.local_network = Some(seen),
            Input::Host(HostNews::Notifying(notifying)) => self.facts.notifying = Some(notifying),
            Input::Host(HostNews::PushToken(device)) => self.facts.push = Some(device),
            Input::Host(HostNews::NotificationKey { host, key }) => {
                self.notification_keys.push((host, key));
            }
            Input::Host(HostNews::Store(news)) => self.store.push(news),
            Input::Host(HostNews::Cloud { call, went }) => self.cloud.push((call, went)),
            Input::Host(HostNews::LetIn { profile, to, went }) => {
                self.let_in.push((profile, to, went));
            }
            Input::FileRead { source, read } => {
                self.read.insert(source, read);
            }
            Input::Kept { name, bytes } => {
                self.kept.insert(name, bytes);
            }
            Input::Proxy { proxy, said } => self.proxied.push((proxy, said)),
        }
        self.told.hear(now, &mut self.flight);
        if self.facts.quitting {
            self.told.recall(now, &mut self.flight);
        }
        for (then, landed) in self.flight.take_handed_over() {
            then(landed, &mut self.cx(now));
        }
        // With what was heard, what was changed since the last step: a
        // chat changed after it settled then sees it now.
        touched.add(self.told.take_moved());
        self.touched = touched;
        act
    }

    /// Every chat settles again from here on in this step: something was
    /// said between features, which may reach any chat.
    pub fn touch_all(&mut self) {
        self.touched = Moved::everything();
    }

    /// Starts a round of settling. What the last one declared is forgotten:
    /// a feature says each time what it still needs.
    pub fn begin_round(&mut self, now: Ms, interest: BTreeMap<ChatId, Interest>) {
        let wanted = interest.iter();
        let wanted = wanted.filter(|(_, interest)| interest.session.depth > Depth::Off);
        let chats = wanted.map(|(chat, _)| chat);
        self.told.hold(now, &mut self.flight, chats);
        self.wants = Wants {
            interest,
            ..Wants::default()
        };
    }

    pub fn cx(&mut self, now: Ms) -> Cx<'_> {
        Cx { now, kit: self }
    }

    /// Opens, closes and arms what the last round declared, and hands over
    /// everything asked for.
    pub fn finish(&mut self, now: Ms, out: &mut Vec<Output>) {
        let sessions = self
            .wants
            .interest
            .iter()
            .map(|(chat, interest)| (chat.clone(), interest.session))
            .collect();
        let tended = self.told.tend(
            now,
            &mut self.flight,
            &self.wants.follows,
            &sessions,
            self.facts.foreground,
        );
        self.flight.sweep();
        let wake = match (self.wants.wake, tended) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if wake != self.armed {
            self.armed = wake;
            self.flight.push(Output::Wake(wake));
        }
        // What nobody took was for something that is gone.
        self.read.clear();
        self.kept.clear();
        self.hearing.clear();
        self.copied.clear();
        self.proxied.clear();
        out.extend(self.flight.drain());
    }

    /// Whether anything the person sent is still to be answered or to go.
    pub fn sends(&self) -> bool {
        self.told.sends()
    }

    /// Whether anything that may change a host is still on its way.
    pub fn changing(&self) -> bool {
        self.flight.changing()
    }

    pub fn check(&self) -> Result<(), Broken> {
        match self.flight.unheld() {
            Some(kind) => Err(Broken(format!(
                "{kind:?} was sent and then dropped with nobody to hear what became of it"
            ))),
            None => Ok(()),
        }
    }
}

/// What a feature can do while it runs.
pub struct Cx<'a> {
    pub now: Ms,
    kit: &'a mut Kit,
}

/// Calls made at one place.
pub struct AtPlace<'a, Place> {
    flight: &'a mut Flight,
    to: Address,
    place: std::marker::PhantomData<Place>,
}

/// Calls about one agent, made at one place.
pub struct AtAgent<'a, Place> {
    at: AtPlace<'a, Place>,
    agent_id: Vec<u8>,
}

impl Cx<'_> {
    pub fn told(&self) -> &Told {
        &self.kit.told
    }

    pub fn facts(&self) -> &HostFacts {
        &self.kit.facts
    }

    pub fn keys(&self) -> &Keyboard {
        &self.kit.keys
    }

    /// Asks the platform to give `target` the keyboard once it is on
    /// screen, in place of whatever was asked before.
    pub fn give_keys(&mut self, target: KeysTarget) {
        self.kit.keys.ask(target);
    }

    /// What was asked to take the keyboard is no longer on screen.
    pub fn withdraw_keys(&mut self) {
        self.kit.keys.withdraw();
    }

    /// What had the keyboard is no longer on screen, as the platform is
    /// about to say.
    pub fn keys_lost(&mut self) {
        self.kit.keys.lost();
    }

    fn at<Place>(&mut self, to: Address) -> AtPlace<'_, Place> {
        AtPlace {
            flight: &mut self.kit.flight,
            to,
            place: std::marker::PhantomData,
        }
    }

    /// The daemon's front door: profiles, settings, signing in.
    pub fn installation(&mut self) -> AtPlace<'_, Installation> {
        self.at(Address::Installation)
    }

    /// The profile's own daemon, on this device.
    pub fn profile(&mut self, profile: &ProfileId) -> AtPlace<'_, Profile> {
        self.at(Address::Profile(profile.clone()))
    }

    /// A host, as this profile reaches it.
    pub fn host(&mut self, profile: &ProfileId, host: &[u8]) -> AtPlace<'_, Host> {
        self.at(Address::Host(profile.clone(), host.to_vec()))
    }

    /// The host the chat's agent lives on, about that agent.
    pub fn agent(&mut self, chat: &ChatId) -> AtAgent<'_, Host> {
        let to = Address::Host(chat.profile.clone(), chat.agent.host.clone());
        AtAgent {
            at: self.at(to),
            agent_id: chat.agent.agent.clone(),
        }
    }

    /// This device's own copy of the chat, and what this device keeps with
    /// it.
    pub fn copy(&mut self, chat: &ChatId) -> AtAgent<'_, Profile> {
        AtAgent {
            at: self.at(Address::Profile(chat.profile.clone())),
            agent_id: chat.agent.agent.clone(),
        }
    }

    /// Goes on being told this, for as long as it is asked for each time the
    /// feature settles.
    pub fn follow(&mut self, follow: Follow) {
        if let Some(declaring) = &mut self.kit.declaring {
            declaring.follows.push(follow.clone());
        }
        self.kit.wants.follows.insert(follow);
    }

    /// Run again at this time, unless the feature asks for something else
    /// the next time it settles.
    pub fn wake(&mut self, at: Ms) {
        if let Some(declaring) = &mut self.kit.declaring {
            declaring.wake = Some(declaring.wake.map_or(at, |soonest| soonest.min(at)));
        }
        let wake = &mut self.kit.wants.wake;
        *wake = Some(wake.map_or(at, |soonest| soonest.min(at)));
    }

    /// Whether anything in this step may read differently for the chat:
    /// one of its own calls heard something, its profile's list moved, it
    /// was changed by hand, or something reached every chat.
    pub fn touched(&self, chat: &ChatId) -> bool {
        self.kit.touched.has(chat)
    }

    /// The chat settles now: the calls made until [`Cx::settled`] are its
    /// own, and what it declares is kept.
    pub fn settling(&mut self, chat: &ChatId) {
        self.kit.flight.owned_by(Owner::Chat(chat.clone()));
        self.kit.declaring = Some(Declared::default());
    }

    /// What the chat declared since [`Cx::settling`].
    pub fn settled(&mut self) -> Declared {
        self.kit.flight.owned_by(Owner::Anybody);
        self.kit.declaring.take().unwrap_or_default()
    }

    /// Declares again what a chat that does not settle this time declared
    /// when it last did.
    pub fn declare(&mut self, declared: &Declared) {
        for follow in &declared.follows {
            self.kit.wants.follows.insert(follow.clone());
        }
        if let Some(at) = declared.wake {
            self.wake(at);
        }
    }

    /// What the app wants of this chat, as it stands this round.
    pub fn interest(&self, chat: &ChatId) -> Interest {
        self.kit
            .wants
            .interest
            .get(chat)
            .cloned()
            .unwrap_or_default()
    }

    /// What became of the call in `slot`, once: the slot is empty after.
    pub fn landed<T, L: Landing<T>>(&mut self, slot: &mut Option<L>) -> Option<Result<T, Failure>> {
        let landed = slot.as_mut()?.take(&mut self.kit.flight)?;
        *slot = None;
        Some(landed)
    }

    /// What became of a call, once.
    pub fn heard<T>(&mut self, call: &mut impl Landing<T>) -> Option<Result<T, Failure>> {
        call.take(&mut self.kit.flight)
    }

    /// The next message of a stream.
    pub fn next<T>(&mut self, stream: &mut Listening<T>) -> Option<T> {
        stream.next(&mut self.kit.flight)
    }

    /// How a stream ended, once it has and all it said was taken.
    pub fn ended<T>(&self, stream: &Listening<T>) -> Option<Option<Failure>> {
        stream.ended(&self.kit.flight)
    }

    pub fn say<R: Carried>(&mut self, stream: &mut Talking<R>, message: R) {
        stream.say(&mut self.kit.flight, message);
    }

    pub fn next_of<R: Carried>(&mut self, stream: &mut Talking<R>) -> Option<R::Answer> {
        stream.from().next(&mut self.kit.flight)
    }

    pub fn ended_of<R: Carried>(&mut self, stream: &mut Talking<R>) -> Option<Option<Failure>> {
        stream.from().ended(&self.kit.flight)
    }

    /// Whoever sent this is going away: `then` runs when it lands.
    pub fn hand_over<T: 'static>(
        &mut self,
        outcome: Outcome<T>,
        then: impl FnOnce(Result<T, Failure>, &mut Cx<'_>) + Send + 'static,
    ) {
        outcome.hand_over(&mut self.kit.flight, then);
    }

    /// Nothing follows from how this one lands.
    pub fn let_go<T: 'static>(&mut self, outcome: Outcome<T>) {
        self.hand_over(outcome, |_, _| {});
    }

    /// The chat of this profile the person is reading, if they are reading
    /// one: what its agent has finished counts as seen.
    pub fn reading(&mut self, profile: &ProfileId, agent: Option<&AgentKey>) {
        self.kit.told.reading(self.now, profile, agent);
    }

    /// What was seen here that the agents' hosts have yet to be told.
    pub fn seen_here(&mut self, profile: &ProfileId) -> Vec<(AgentKey, u64)> {
        self.kit.told.seen_here(profile)
    }

    /// The file the platform was asked to read as `source`, once it has.
    pub fn file_read(&mut self, source: u64) -> Option<Result<FileBytes, String>> {
        self.kit.read.remove(&source)
    }

    /// What [`Effect::ReadKept`] found under this name, once it has looked.
    pub fn kept(&mut self, name: &str) -> Option<Option<Vec<u8>>> {
        self.kit.kept.remove(name)
    }

    /// What the platform said of listening since this was last asked: for
    /// the one who is being listened to.
    pub fn hearing(&mut self) -> Vec<Hearing> {
        std::mem::take(&mut self.kit.hearing)
    }

    /// What the platform said of a file being brought here since this was
    /// last asked.
    pub fn copied(&mut self, copy: &ByteKey) -> Option<CopySaid> {
        let copied = &mut self.kit.copied;
        let at = copied.iter().position(|(one, _)| one == copy)?;
        Some(copied.remove(at).1)
    }

    /// What a preview's proxy said since this was last asked, oldest first.
    pub fn proxied(&mut self, proxy: u64) -> Option<ProxySaid> {
        let proxied = &mut self.kit.proxied;
        let at = proxied.iter().position(|(one, _)| *one == proxy)?;
        Some(proxied.remove(at).1)
    }

    /// What the platform said of signing in and of deleting an account since
    /// this was last asked.
    pub fn account_news(&mut self) -> Vec<AccountNews> {
        std::mem::take(&mut self.kit.accounts)
    }

    /// What the platform said of notification keys since this was last
    /// asked, by host.
    pub fn notification_keys(&mut self) -> Vec<(Vec<u8>, NotificationKey)> {
        std::mem::take(&mut self.kit.notification_keys)
    }

    /// What the store said since this was last asked.
    pub fn store_news(&mut self) -> Vec<StoreNews> {
        std::mem::take(&mut self.kit.store)
    }

    /// How the account service calls `of` picks went, since this was last
    /// asked; the others wait for whoever made them.
    pub fn cloud_news(&mut self, of: impl Fn(&CloudCall) -> bool) -> Vec<(CloudCall, CloudWent)> {
        let (taken, left) = std::mem::take(&mut self.kit.cloud)
            .into_iter()
            .partition(|(call, _)| of(call));
        self.kit.cloud = left;
        taken
    }

    /// How letting devices open this profile's secrets went, since this was
    /// last asked.
    pub fn let_in(&mut self, profile: &ProfileId) -> Vec<(Vec<u8>, LetInWent)> {
        let went = self.kit.let_in.extract_if(.., |(of, ..)| of == profile);
        went.map(|(_, to, went)| (to, went)).collect()
    }

    /// The crashes of this app's the platform has just told of.
    pub fn crashed(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.kit.crashed)
    }

    pub fn effect(&mut self, effect: Effect) {
        self.kit.flight.push(Output::Effect(effect));
    }

    pub fn record(&mut self, profile: Option<ProfileId>, event: super::UsageEvent) {
        self.kit.flight.push(Output::Record { profile, event });
    }

    /// Sixteen bytes nobody else has, in the form of a random UUID.
    pub fn new_id(&mut self) -> Vec<u8> {
        self.kit.ids += 1;
        let mut hash = Sha256::new();
        hash.update(self.kit.seed);
        hash.update(self.kit.ids.to_le_bytes());
        let mut id = hash.finalize()[..16].to_vec();
        id[6] = (id[6] & 0x0f) | 0x40;
        id[8] = (id[8] & 0x3f) | 0x80;
        id
    }

    // --- one chat ---------------------------------------------------------
    //
    // Each does nothing for a chat that is not followed: there is nothing
    // on screen it could be about.

    /// Sends the agent an input, drawn as on its way from now. What becomes
    /// of it is in the chat's state by the id this answers.
    pub fn send(&mut self, chat: &ChatId, mut input: AgentInput) -> Option<InputId> {
        if input.input_id.is_empty() {
            input.input_id = self.new_id();
        }
        let id = input.input_id.clone();
        let Kit { told, flight, .. } = &mut *self.kit;
        told.session_mut(chat)?.send(self.now, flight, input);
        Some(id)
    }

    /// Draws an input as on its way that something else carries, such as the
    /// create of its agent.
    pub fn show_sending(&mut self, chat: &ChatId, input: AgentInput) {
        self.on_session(chat, |session, now, flight| {
            session.show_sending(now, flight, input);
        });
    }

    /// Sends an input already drawn as on its way.
    pub fn carry(&mut self, chat: &ChatId, input: AgentInput) {
        self.on_session(chat, |session, _, flight| session.carry(flight, input));
    }

    /// Whether messages and settings to the agent wait in this app, as its
    /// sandbox is not up. What waited goes once it is.
    pub fn hold(&mut self, chat: &ChatId, held: bool) {
        self.on_session(chat, |session, _, flight| session.hold(flight, held));
    }

    /// The agent as a call just answered, ahead of its row saying so.
    pub fn agent_is(&mut self, chat: &ChatId, agent: wire::Agent) {
        self.on_session(chat, |session, now, flight| {
            session.set_entry(now, flight, &agent);
        });
    }

    /// What became of an input something else carried.
    pub fn sent(&mut self, chat: &ChatId, id: InputId, outcome: InputOutcome) {
        self.on_session(chat, |session, now, flight| {
            session.sent(now, flight, id, outcome);
        });
    }

    /// Forgets an input: it was not confirmed, or its words went back.
    pub fn discard(&mut self, chat: &ChatId, id: InputId) {
        self.on_session(chat, |session, now, flight| {
            session.discard(now, flight, id);
        });
    }

    /// The messages that waited their turn and will not go, oldest first.
    /// Each is answered once.
    pub fn unsent(&mut self, chat: &ChatId) -> Vec<wire::PromptInput> {
        let session = self.kit.told.session_mut(chat);
        session.map(|it| it.take_unsent()).unwrap_or_default()
    }

    /// Whether the reader is at the newest of the chat or in its history.
    pub fn reader_at_newest(&mut self, chat: &ChatId, newest: bool) {
        self.on_session(chat, |session, now, flight| {
            session.following(now, flight, newest);
        });
    }

    pub fn read_older(&mut self, chat: &ChatId) {
        self.on_session(chat, |session, now, flight| session.read_older(now, flight));
    }

    /// Reads back until a message of the person's, however old, is held.
    pub fn read_back_to(&mut self, chat: &ChatId, order: u64) {
        self.on_session(chat, |session, now, flight| {
            session.read_back_to(now, flight, order);
        });
    }

    pub fn open_turn(&mut self, chat: &ChatId, turn: u64) {
        self.on_session(chat, |session, _, _| session.open_turn(turn));
    }

    pub fn close_turn(&mut self, chat: &ChatId, turn: u64) {
        self.on_session(chat, |session, now, flight| {
            session.close_turn(now, flight, turn);
        });
    }

    /// Reads an attachment's bytes, unless they are here or on their way.
    pub fn fetch_blob(&mut self, chat: &ChatId, hash: &[u8]) {
        self.on_session(chat, |session, now, flight| {
            session.fetch(now, flight, hash);
        });
    }

    /// Draws an attachment from bytes this app already holds.
    pub fn keep_blob(&mut self, chat: &ChatId, hash: Vec<u8>, bytes: Arc<[u8]>) {
        self.on_session(chat, |session, now, flight| {
            session.keep(now, flight, hash, bytes);
        });
    }

    fn on_session(
        &mut self,
        chat: &ChatId,
        act: impl FnOnce(&mut super::SessionFollow, Ms, &mut Flight),
    ) {
        let now = self.now;
        let Kit { told, flight, .. } = &mut *self.kit;
        if let Some(session) = told.session_mut(chat) {
            act(session, now, flight);
        }
    }

    /// An agent being started: its row and its chat exist from now, as it
    /// was asked for, and become the real ones when the daemon lists it.
    pub fn begin_agent(&mut self, chat: &ChatId, agent: wire::Agent) {
        let now = self.now;
        let Kit {
            told,
            flight,
            wants,
            ..
        } = &mut *self.kit;
        told.begin(now, flight, chat.clone(), agent);
        // Wanted from now, though this round began before there was a chat.
        let wanted = wants.interest.entry(chat.clone()).or_default();
        wanted.session.depth = wanted.session.depth.max(Depth::Narrow);
    }

    /// Its host made it: a listing that leaves it out now says it is gone.
    pub fn agent_made(&mut self, chat: &ChatId) {
        let msg = FleetMsg::StandInMade(chat.agent.clone());
        self.kit.told.tell_fleet(self.now, &chat.profile, msg);
    }

    /// Its host did not make it.
    pub fn agent_not_made(&mut self, profile: &ProfileId, agent: &AgentKey) {
        let Kit { told, flight, .. } = &mut *self.kit;
        told.forget(self.now, flight, profile, agent);
    }
}

impl<Place> AtPlace<'_, Place> {
    /// A read. Dropping what it answers cancels it.
    pub fn ask<R: Ask<Place>>(self, request: R) -> Asked<R::Answer> {
        self.flight.ask(self.to, request)
    }

    /// A call that may change the host.
    pub fn change<R: Change<Place>>(self, request: R) -> Outcome<R::Answer> {
        self.flight.change(self.to, request)
    }

    pub fn listen<R: Listen<Place>>(self, request: R) -> Listening<R::Answer> {
        self.flight.listen(self.to, request)
    }

    pub fn converse<R: Converse<Place>>(self, first: R) -> Talking<R> {
        self.flight.converse(self.to, first)
    }
}

impl<Place> AtAgent<'_, Place> {
    pub fn ask<R: Ask<Place> + OfAgent>(self, mut request: R) -> Asked<R::Answer> {
        request.of_agent(self.agent_id);
        self.at.ask(request)
    }

    pub fn change<R: Change<Place> + OfAgent>(self, mut request: R) -> Outcome<R::Answer> {
        request.of_agent(self.agent_id);
        self.at.change(request)
    }

    pub fn listen<R: Listen<Place> + OfAgent>(self, mut request: R) -> Listening<R::Answer> {
        request.of_agent(self.agent_id);
        self.at.listen(request)
    }

    pub fn converse<R: Converse<Place> + OfAgent>(self, mut first: R) -> Talking<R> {
        first.of_agent(self.agent_id);
        self.at.converse(first)
    }
}
