//! What every app holds in the same way: the profiles, the chats of each,
//! and the features in a chat. An app says only how a person gets about in
//! it, and so what each chat is wanted for.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use wire::ByteKey;

use crate::ActivityNotice;
use crate::accounts::{Accounts, Holder, Standing};
use crate::act::{Act, FieldId, Gone};
use crate::approvals::{Typed, TypedNotice, asked};
use crate::asks::{AskField, Asks, Questions, Writing};
use crate::buying::Buying;
use crate::card::{AgentSetting, Card, Cards, Overview};
use crate::composer::{Around, Composer, ComposerAct, ComposerNews};
use crate::crashes::Crashes;
use crate::devices::{Devices, DevicesAround};
use crate::feed::{Feed, FeedAct};
use crate::files::{AroundFiles, FileContent, Files, FilesAct, FilesNews, FilesOf, FilesPane};
use crate::fleet::{AgentRows, Fleet, FleetAct};
use crate::kit::{
    self, App, Broken, ChatId, Cx, Depth, Effect, Follow, Have, HostFacts, Input, Interest,
    Keyboard, KeysTarget, Kit, Ms, Output, Parts, PaywallFrom, ProfileId, Seed, Told,
};
use crate::message::MessageAct;
use crate::network::Network;
use crate::new_agent::{Manner, NewAgent, NewAgentAct, NewAgentNews};
use crate::notifications::Notifications;
use crate::pane::{ChatPane, ChatParts, Page, Pages, Screen, Tool};
use crate::previews::{Previews, PreviewsAct, PreviewsNews, Proxies};
use crate::reports::Reports;
use crate::review::{Review, ReviewAct};
use crate::sandboxes::chat::{Waking, in_sandbox, offline};
use crate::sandboxes::{Sandboxes, SandboxesAct};
use crate::secrets::Secrets;
use crate::seen::Seen;
use crate::settings::Settings;
use crate::setup::{Beside, Setup};
use crate::terminals::{Terminals, TerminalsNews};
use crate::updates::Updates;
use crate::usage::Usage;

/// How long a chat somebody left is kept as it was: going back to it soon
/// after shows it at once.
const LINGER_MS: Ms = 5 * 60 * 1000;
/// How many times one step may go round before it is called a loop. Two or
/// three is usual: what one feature says moves another.
const ROUNDS: usize = 16;

/// What differs between one kind of app and another: where the person is,
/// how they get about, and what is on screen.
pub trait Shape {
    type Config;
    type Nav;
    type Intent: From<Act>;
    /// What is on screen that no other app has: how it is laid out, and
    /// what stands around the pages.
    type Frame: Parts + Clone + Default + PartialEq;

    const QUESTIONS: Questions;

    const OVERVIEW: Overview;

    /// Whether it runs in a terminal. An update may restart that in front of
    /// the person, once they have left it alone, since it comes back in
    /// place; and it is the same program as the amux that runs, so another
    /// one running is an update as well.
    const TERMINAL: bool;

    /// Whether the app draws web pages. One that cannot opens every link in
    /// the system's browser.
    const PAGES: bool = true;

    fn new(config: Self::Config) -> Self::Nav;

    /// Where this app's accounts are held.
    fn holder(config: &Self::Config) -> Holder;

    /// How this app starts agents.
    fn manner(config: &Self::Config) -> Manner;

    /// The account service a daemon's sign-in goes to; empty is the
    /// daemon's own.
    fn service(_config: &Self::Config) -> String {
        String::new()
    }

    /// Whether this app can keep what opens the person's secrets on its
    /// device, behind their face, finger or passcode.
    fn guards_secrets(_config: &Self::Config) -> bool {
        false
    }

    /// Whether this app can take from the clipboard what the person copied
    /// elsewhere, as they come back.
    fn takes_copied(_config: &Self::Config) -> bool {
        false
    }

    /// How long the app is left untouched before an update restarts it.
    fn idle_before_restart(_config: &Self::Config) -> Ms {
        crate::updates::IDLE_MS
    }

    /// The person did something: gets about, or hands it to the feature it
    /// is for with [`Body::act`].
    fn go(nav: &mut Self::Nav, body: &mut Body, intent: Self::Intent, cx: &mut Cx<'_>);

    /// What something that happened means for where the person is.
    fn said(nav: &mut Self::Nav, body: &mut Body, news: News, cx: &mut Cx<'_>);

    /// Where the person is, made good after everything else has settled: a
    /// chat whose agent went, a profile chosen. Says whether it moved.
    fn settle(nav: &mut Self::Nav, body: &mut Body, cx: &mut Cx<'_>) -> bool;

    /// What is on screen and what else is needed, from where the person is.
    fn wanted(nav: &Self::Nav, body: &Body, facts: &HostFacts) -> Wanted;

    fn frame(nav: &Self::Nav, body: &Body, told: &Told, keys: &Keyboard) -> Self::Frame;

    /// The app is about to start again as a newer amux: what it should come
    /// back to is kept now.
    fn leaving(_nav: &Self::Nav, _body: &Body, _cx: &mut Cx<'_>) {}

    /// What is true of where the person is after every step, as
    /// [`App::check`] says.
    fn check(_nav: &Self::Nav, _body: &Body, _kit: &Kit) -> Result<(), Broken> {
        Ok(())
    }
}

/// What an app wants of everything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    /// The pages on screen, of the profile in front where they are of one.
    pub pages: BTreeSet<Page>,
    pub chats: BTreeMap<ChatId, Interest>,
    /// The devices whose files are looked through, by profile and host, with
    /// what of them is on screen.
    pub devices: DeviceFiles,
}

/// Something that happened in a feature, for the rest of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Composer(ChatId, ComposerNews),
    NewAgent(NewAgentNews),
    /// Somebody picked this agent from a list that is not of chats.
    OpenChat(ChatId),
    /// From now on reports go by themselves.
    AlwaysReport,
    /// Somebody asked for its review, or for a round of it that was sent.
    OpenReview(ChatId),
    /// They tapped a notification about a shell of its, named by its id.
    OpenTerminal(ChatId, String),
    Terminals(ChatId, TerminalsNews),
    Previews(ChatId, PreviewsNews),
    /// Its agent was settled from here, or will be once its device is back.
    Settled(ChatId),
    /// Its agent was deleted from here.
    Deleted(ChatId),
    Files(FilesOf, FilesNews),
    /// Somebody asked to look through these files, or to read one of them.
    OpenFiles(FilesOf, Option<ui_format::FileLink>),
    /// Somebody asked to start an agent on this device.
    NewAgentOn {
        profile: ProfileId,
        host: Vec<u8>,
    },
    /// Somebody asked to start another agent like this one.
    NewAgentLike(ChatId),
    /// Words for the box of a chat, after what is in it.
    WriteTo {
        chat: ChatId,
        text: String,
    },
    /// Somebody asked for the page about sandboxes.
    OpenSandboxes,
    /// An account was connected for sandboxes from here, just
    /// now.
    SandboxesConnected {
        profile: ProfileId,
        provider: Vec<u8>,
    },
    /// A program was signed in from here, just now: on that device, or for
    /// every sandbox.
    SignedIn {
        profile: ProfileId,
        device: Option<Vec<u8>>,
        program: String,
    },
    /// Files were shared with a repository's sandboxes from here, just now,
    /// in words.
    FilesShared(String),
    /// Another profile is in front.
    Switched,
    /// A device was paired with this profile from here, just now.
    Paired {
        profile: ProfileId,
        host: Vec<u8>,
    },
    /// The person said in setting up whether to offer the account to a
    /// device just paired.
    OfferAccount {
        profile: ProfileId,
        device: Vec<u8>,
        make: bool,
    },
}

#[derive(Debug, Default)]
pub struct Body {
    pub accounts: Accounts,
    pub settings: Settings,
    pub crashes: Crashes,
    pub updates: Updates,
    pub reports: Reports,
    pub network: Network,
    pub notifications: Notifications,
    pub buying: Buying,
    pub profiles: BTreeMap<ProfileId, Profile>,
    pub chats: BTreeMap<ChatId, Chat>,
    /// The commands in terminals that wait for the person, by what stands for
    /// each.
    typed: BTreeMap<ChatId, Asks>,
    proxies: Proxies,
    pages: bool,
    questions: Questions,
    cards: Cards,
    manner: Manner,
    holder: Holder,
    guards_secrets: bool,
    takes_copied: bool,
    news: Vec<News>,
}

/// One profile's features. What is half done in a profile waits there while
/// another is in front.
#[derive(Debug, Default)]
pub struct Profile {
    pub fleet: Fleet,
    pub new_agent: NewAgent,
    pub devices: Devices,
    pub setup: Setup,
    pub usage: Usage,
    pub sandboxes: Sandboxes,
    pub secrets: Secrets,
    /// Of the devices whose files are looked through, by host.
    files: BTreeMap<Vec<u8>, Files>,
}

/// One chat's features, with what the person left in each.
#[derive(Debug, Default)]
pub struct Chat {
    pub composer: Composer,
    pub feed: Feed,
    pub asks: Asks,
    pub card: Card,
    pub review: Review,
    pub files: Files,
    pub terminals: Terminals,
    pub previews: Previews,
    seen: Seen,
    waking: Waking,
    around: Around,
    /// When the person left it.
    left: Option<Ms>,
    /// What it was wanted for when it last settled, and what it declared
    /// then; none until it first does.
    settled: Option<(Interest, kit::Declared)>,
}

impl Chat {
    pub fn gone(&self) -> Option<Gone> {
        self.around.gone
    }

    /// What in the chat is typed in: the message, also while its agent asks
    /// something, so that words meant for it are never lost; else, where
    /// there is nowhere to write one, what the agent asks.
    pub fn typed_in(&self, id: &ChatId, told: &Told) -> Option<KeysTarget> {
        // Nothing of a chat is on screen before its profile's list is.
        told.fleet_so_far(&id.profile)?;
        if self.around.gone.is_some() {
            return None;
        }
        if self.composer.takes_words(id, told) {
            return Some(KeysTarget::Field(FieldId::Message(id.clone())));
        }
        self.shows_ask(id, told)
            .then(|| KeysTarget::Ask(id.clone()))
    }

    /// Whether what its agent asks can have the keyboard.
    pub fn shows_ask(&self, id: &ChatId, told: &Told) -> bool {
        self.around.gone.is_none() && self.asks.covers(id, told)
    }

    /// Nothing written to it reaches another agent, or comes back later.
    fn lose(&mut self, gone: Gone, cx: &mut Cx<'_>) {
        self.around.gone = Some(gone);
        self.composer.let_go(cx);
        self.review.let_go(cx);
        self.files.let_go(cx);
    }
}

impl Body {
    /// The fields the person opened on what this chat's agent asks.
    pub fn opened_on(&self, chat: &ChatId, ask: &str) -> Vec<AskField> {
        let asks = self.chats.get(chat).map(|at| &at.asks);
        let asks = asks.or_else(|| self.typed.get(chat));
        asks.map_or_else(Vec::new, |asks| asks.opened(ask))
    }

    /// Hands what the person did to the feature it is for. A chat that is
    /// no longer kept has nothing it could be done to.
    pub fn act(&mut self, act: Act, cx: &mut Cx<'_>) {
        match act {
            Act::Composer(id, act) => {
                let Some(chat) = self.chats.get_mut(&id) else {
                    return;
                };
                if matches!(act, ComposerAct::Write(_)) {
                    chat.card.gone_on();
                    chat.waking.typed(cx.now);
                }
                for one in chat.composer.act(&id, act, &chat.around, cx) {
                    self.news.push(News::Composer(id.clone(), one));
                }
            }
            // A link to `localhost` means the agent's device, where its pages
            // know to look.
            Act::Feed(id, FeedAct::Link(url)) => {
                self.act(Act::Previews(id, PreviewsAct::Link { url }), cx);
            }
            Act::Feed(id, FeedAct::GoTo(agent)) => {
                let profile = id.profile;
                self.news.push(News::OpenChat(ChatId { profile, agent }));
            }
            Act::Feed(id, act) => self.in_chat(&id, |chat| chat.feed.act(&id, act, cx)),
            Act::Asks(id, act) if let Some(asks) = self.typed.get_mut(&id) => {
                asks.act(&id, act, self.questions, cx);
            }
            Act::Asks(id, act) => {
                let way = self.questions;
                self.in_chat(&id, |chat| {
                    if chat.around.gone.is_none() {
                        chat.asks.act(&id, act, way, cx);
                    }
                });
            }
            Act::Card(id, act) => {
                let chat = self.chats.get_mut(&id);
                if let Some(chat) = chat.filter(|chat| chat.around.gone.is_none()) {
                    let news = chat.card.act(&id, act, &mut self.cards, cx);
                    self.news.extend(news);
                }
            }
            Act::Review(id, act) => {
                let Some(chat) = self.chats.get_mut(&id) else {
                    return;
                };
                // Of one that is gone, what was written can still be copied.
                let typing = matches!(act, ReviewAct::Typed { .. });
                if chat.around.gone.is_none() || typing {
                    self.news.extend(chat.review.act(&id, act, cx));
                }
            }
            Act::Terminals(id, act) => {
                let others = self.shells_elsewhere(&id);
                let Some(chat) = self.chats.get_mut(&id) else {
                    return;
                };
                let news = chat.terminals.act(&id, act, &others, cx).into_iter();
                self.news
                    .extend(news.map(|news| News::Terminals(id.clone(), news)));
            }
            Act::Previews(_, PreviewsAct::Link { url }) if !self.pages => {
                if crate::feed::opens(&url) {
                    cx.effect(Effect::OpenUrl(url));
                }
            }
            Act::Previews(id, act) => {
                let Some(chat) = self.chats.get_mut(&id) else {
                    return;
                };
                let news = chat.previews.act(&id, act, &mut self.proxies, cx);
                self.news
                    .extend(news.map(|news| News::Previews(id.clone(), news)));
            }
            Act::Files(of, act) => {
                match (self.files(&of), act) {
                    (Some(files), act) => {
                        let news = files.act(&of, act, cx);
                        self.news.extend(news.map(|news| News::Files(of, news)));
                    }
                    // Nobody looks through that device yet.
                    (None, FilesAct::Open { link, .. }) if matches!(of, FilesOf::Device { .. }) => {
                        self.news.push(News::OpenFiles(of, Some(link)));
                    }
                    (None, _) => {}
                }
            }
            Act::Fleet(id, act) => {
                let news = self.profile(&id.0).fleet.act(&id.0, act, cx);
                self.news.extend(news);
            }
            Act::NewAgent(id, act) => {
                let at = self.profiles.entry(id.0.clone()).or_default();
                let news = (at.new_agent).act(
                    &id.0,
                    act,
                    &self.manner,
                    &mut self.chats,
                    &mut at.sandboxes,
                    cx,
                );
                self.news.extend(news.into_iter().map(News::NewAgent));
            }
            Act::Devices(id, act) => {
                let news = self.profile(&id.0).devices.act(&id.0, act, cx);
                self.news.extend(news);
            }
            Act::Setup(id, act) => self.profile(&id.0).setup.act(&id.0, act, cx),
            Act::Usage(id, act) => {
                let news = self.profile(&id.0).usage.act(&id.0, act, cx);
                self.news.extend(news);
            }
            Act::Secrets(id, act) => self.profile(&id.0).secrets.act(&id.0, act, cx),
            Act::Sandboxes(id, act) => {
                if let SandboxesAct::SetUpOnDevice(_) = act {
                    // Offered where adding it ended, which is done with.
                    self.profile(&id.0).devices.put_away_added();
                }
                let news = self.profile(&id.0).sandboxes.act(&id.0, act, cx);
                self.news.extend(news);
            }
            Act::Accounts(act) => self.accounts.act(act, self.holder, cx),
            Act::Settings(act) => self.settings.act(act, cx),
            Act::Crashes(act) => self.news.extend(self.crashes.act(act)),
            Act::Updates(act) => self.updates.act(act, cx),
            Act::Reports(act) => self.reports.act(act, self.accounts.current(), cx),
            Act::Network(act) => self.network.act(act, cx),
            Act::Notifications(act) => self.notifications.act(act, cx),
            Act::Buying(act) => self.buying.act(act, self.accounts.current(), cx),
        }
    }

    /// What every app does about something that happened.
    fn hear(&mut self, news: &News, cx: &mut Cx<'_>) {
        match news {
            News::Composer(chat, ComposerNews::AskName) => {
                let ask = FleetAct::Rename(chat.agent.clone());
                self.act(Act::Fleet(ByteKey(chat.profile.clone()), ask), cx);
            }
            // It has been read by now, where what is written goes.
            News::Composer(chat, ComposerNews::Sent) => {
                self.in_chat(chat, |chat| chat.card.put_away_not_done());
            }
            News::Paired { profile, host } => {
                self.accounts.paired(profile.clone(), host.clone());
            }
            News::Terminals(id, TerminalsNews::Captured(attachment)) => {
                let attachment = (**attachment).clone();
                self.in_chat(id, |chat| chat.composer.add(attachment));
            }
            News::Terminals(id, TerminalsNews::Link(url)) => {
                let url = url.clone();
                self.act(Act::Previews(id.clone(), PreviewsAct::Link { url }), cx);
            }
            News::Files(FilesOf::Agent(id), FilesNews::Page(path)) => {
                if let Some(chat) = self.chats.get_mut(id) {
                    let news = chat.previews.open_file(path.clone());
                    self.news.push(News::Previews(id.clone(), news));
                }
            }
            // A path the shell printed opens as one in the chat does.
            News::Terminals(id, TerminalsNews::OpenFile { path, line }) => {
                let link = ui_format::FileLink {
                    line: *line,
                    ..ui_format::FileLink::whole(path)
                };
                let open = FilesAct::Open { link, aside: false };
                self.act(Act::Files(FilesOf::Agent(id.clone()), open), cx);
            }
            News::OpenFiles(of @ FilesOf::Device { profile, host }, Some(link)) => {
                let files = &mut self.profile(&profile.0).files;
                files.entry(host.0.clone()).or_default();
                let open = FilesAct::Open {
                    link: link.clone(),
                    aside: false,
                };
                self.act(Act::Files(of.clone(), open), cx);
            }
            News::OfferAccount {
                profile,
                device,
                make,
            } => self.accounts.offer(profile.clone(), device, *make, cx),
            News::Composer(chat, ComposerNews::Pick(command)) => {
                if let Some(setting) = AgentSetting::named(*command) {
                    self.in_chat(chat, |chat| chat.card.pick_from(setting));
                }
            }
            News::Files(FilesOf::Agent(chat), FilesNews::File { .. }) => {
                self.in_chat(chat, |chat| chat.feed.stop_opening());
            }
            News::Files(FilesOf::Agent(chat), FilesNews::Refer { reference, at }) => {
                let (reference, at) = (reference.clone(), *at);
                let write = ComposerAct::Write(MessageAct::Refer { reference, at });
                self.act(Act::Composer(chat.clone(), write), cx);
            }
            News::Files(
                FilesOf::Device { profile, host },
                FilesNews::NewAgent {
                    path,
                    in_repository,
                },
            ) => {
                let there = NewAgentAct::InFolder {
                    device: host.clone(),
                    path: path.clone(),
                    in_repository: *in_repository,
                };
                self.act(Act::NewAgent(profile.clone(), there), cx);
            }
            News::NewAgentOn { profile, host } => {
                let on = NewAgentAct::OnDevice(ByteKey(host.clone()));
                self.act(Act::NewAgent(ByteKey(profile.clone()), on), cx);
            }
            News::WriteTo { chat, text } => {
                let after = MessageAct::After(text.clone());
                self.act(Act::Composer(chat.clone(), ComposerAct::Write(after)), cx);
            }
            News::NewAgentLike(chat) => {
                let like = NewAgentAct::Like(chat.agent.clone());
                self.act(Act::NewAgent(ByteKey(chat.profile.clone()), like), cx);
            }
            News::SandboxesConnected { profile, provider } => {
                if let Some(at) = self.profiles.get_mut(profile) {
                    at.new_agent.connected(provider.clone());
                }
            }
            News::SignedIn {
                profile,
                device,
                program,
            } => {
                for (id, chat) in &mut self.chats {
                    let there = match device {
                        Some(device) => id.agent.host == *device,
                        None => in_sandbox(id, cx.told()),
                    };
                    if id.profile == *profile && there {
                        chat.composer.signed_in(id, program, cx.told());
                    }
                }
            }
            News::Deleted(id) => {
                // Its row may still be listed for a moment.
                self.in_chat(id, |chat| chat.lose(Gone::Deleted, cx));
                forget_draft(id, cx);
                crate::review::forget(id, cx);
            }
            _ => {}
        }
    }

    /// The shells the views of the other chats of `of`'s device show.
    fn shells_elsewhere(&self, of: &ChatId) -> BTreeSet<String> {
        let others = self.chats.iter().filter(|(id, _)| {
            *id != of && id.profile == of.profile && id.agent.host == of.agent.host
        });
        let shells = others.flat_map(|(_, chat)| chat.terminals.shells());
        shells.cloned().collect()
    }

    /// The files of a chat, or of a device whose files are looked through.
    pub fn files(&mut self, of: &FilesOf) -> Option<&mut Files> {
        match of {
            FilesOf::Agent(chat) => Some(&mut self.chats.get_mut(chat)?.files),
            FilesOf::Device { profile, host } => {
                self.profiles.get_mut(&profile.0)?.files.get_mut(&host.0)
            }
        }
    }

    /// Whether a file open there has a search over it.
    pub fn searches_file(&self, of: &FilesOf, id: u64) -> bool {
        let files = match of {
            FilesOf::Agent(chat) => self.chats.get(chat).map(|chat| &chat.files),
            FilesOf::Device { profile, host } => {
                (self.profiles.get(&profile.0)).and_then(|profile| profile.files.get(&host.0))
            }
        };
        files.is_some_and(|files| files.searches(id))
    }

    fn in_chat(&mut self, id: &ChatId, act: impl FnOnce(&mut Chat)) {
        if let Some(chat) = self.chats.get_mut(id) {
            act(chat);
        }
    }

    fn profile(&mut self, id: &ProfileId) -> &mut Profile {
        self.profiles.entry(id.clone()).or_default()
    }

    /// What every chat is wanted for: what the app says, and what would be
    /// lost by letting a chat go.
    fn interest(
        &mut self,
        mut wanted: BTreeMap<ChatId, Interest>,
        told: &Told,
        now: Ms,
    ) -> BTreeMap<ChatId, Interest> {
        for chat in wanted.keys() {
            self.chats.entry(chat.clone()).or_default();
            self.profile(&chat.profile);
        }
        for (id, chat) in &mut self.chats {
            let interest = wanted.entry(id.clone()).or_default();
            chat.around.open = interest.session.open;
            interest.keep |= chat.composer.holds()
                || chat.review.holds()
                || chat.files.holds()
                || chat.terminals.holds()
                || chat.previews.holds();
            if interest.session.depth == Depth::Wide {
                chat.left = None;
                continue;
            }
            let left = *chat.left.get_or_insert(now);
            if now < left + LINGER_MS {
                interest.session.depth = Depth::Wide;
                continue;
            }
            // Where the reader was went with what they were reading.
            chat.feed = Feed::default();
            let starting = (self.profiles.get(&id.profile))
                .is_some_and(|profile| profile.new_agent.is_starting(&id.agent));
            if starting || chat.asks.half_written() || told.session(id).is_some_and(undecided) {
                // A half-written answer waits while its ask is open, and a
                // message or an answer that may not have arrived for the
                // person to decide: the chat goes on hearing of them.
                interest.session.depth = interest.session.depth.max(Depth::Narrow);
                interest.keep = true;
            }
        }
        // A settle waiting for its agent's device is called off by a message
        // the person writes to the agent meanwhile, from anywhere.
        for (profile, held) in &self.profiles {
            for agent in held.fleet.settles_waiting() {
                let chat = ChatId {
                    profile: profile.clone(),
                    agent: agent.clone(),
                };
                let depth = &mut wanted.entry(chat).or_default().session.depth;
                *depth = (*depth).max(Depth::Narrow);
            }
        }
        wanted
    }

    fn settle(&mut self, pages: &BTreeSet<Page>, devices: &DeviceFiles, cx: &mut Cx<'_>) {
        // Notifications are taken away before an account's sign-in goes,
        // as that needs it.
        self.notifications.settle(&self.accounts.leaving(), cx);
        let holds = |profile: &ProfileId| self.notifications.holds(profile);
        self.news
            .extend(self.accounts.settle(&holds, self.holder, cx));
        let current = self.accounts.current();
        let shown = pages.contains(&Page::Settings);
        let hosted = self.holder == Holder::App;
        self.settings.settle(shown, hosted, current, cx);
        self.crashes.settle(current, cx);
        self.reports.settle(current, cx);
        self.network.settle(current, cx);
        let from = if pages.contains(&Page::Settings) {
            PaywallFrom::You
        } else if pages.contains(&Page::Devices) {
            PaywallFrom::Hosts
        } else {
            PaywallFrom::Agents
        };
        self.buying
            .settle(pages.contains(&Page::Pro), from, current, cx);
        self.settle_profiles(pages, cx);
        self.settle_seen_in_front(cx);
        self.settle_chats(cx);
        self.settle_typed(cx);
        self.settle_drafts();
        self.settle_devices(devices, cx);
        self.settle_seen(cx);
    }

    /// Whether a restart now would cost the person something they have begun
    /// to write. Each feature that takes words answers for itself. What was
    /// left behind with its page or chat closed is kept, and holds nothing
    /// back.
    fn half_written(&self, pages: &BTreeSet<Page>) -> bool {
        let front = self.accounts.current();
        let front = front.and_then(|id| self.profiles.get(id));
        let mut chats = self.chats.values();
        self.settings.half_written()
            || self.reports.half_written()
            || self.typed.values().any(Asks::half_written)
            || chats.any(|chat| {
                chat.composer.half_written()
                    || chat.asks.half_written()
                    || chat.review.half_written()
            })
            || front.is_some_and(|at| {
                at.fleet.half_written()
                    || (pages.contains(&Page::NewAgent) && at.new_agent.half_written())
            })
    }

    /// Whether every chat's words are with the daemon. An agent that is gone
    /// has no place for them.
    fn saved(&self, told: &Told) -> bool {
        let mut chats = self.chats.iter();
        chats.all(|(id, chat)| chat.around.gone.is_some() || !chat.composer.unsaved(id, told))
    }

    fn settle_profiles(&mut self, pages: &BTreeSet<Page>, cx: &mut Cx<'_>) {
        let current = self.accounts.current().cloned();
        if let Some(current) = &current {
            cx.follow(Follow::Inventory(current.clone()));
            self.profile(current);
        }
        // A device may ask to pair with any profile, open here or not.
        let asks = cx.told().pairing_asks().newest();
        let asked: Vec<ProfileId> = asks
            .into_iter()
            .flat_map(|told| told.asks.iter().map(|ask| ask.profile_id.clone()))
            .collect();
        for id in &asked {
            self.profile(id);
        }
        for (id, profile) in &mut self.profiles {
            let in_front = current.as_ref() == Some(id);
            let shown = |page| in_front && pages.contains(&page);
            let open = self.chats.iter().filter(|(_, chat)| chat.around.open);
            let open = open.filter(|(chat, _)| chat.profile == *id);
            let open = open.map(|(chat, _)| chat.agent.clone()).collect();
            let news = profile.fleet.settle(id, in_front, open, cx);
            self.news.extend(news);
            let shows = shown(Page::NewAgent);
            let news = (profile.new_agent).settle(
                id,
                shows,
                &self.manner,
                &mut self.chats,
                &profile.sandboxes,
                cx,
            );
            self.news.extend(news.into_iter().map(News::NewAgent));
            let devices_shown = shown(Page::Devices) || shown(Page::DevicesPeek);
            let news = profile
                .devices
                .settle(id, devices_shown, shown(Page::Devices), cx);
            self.news.extend(news);
            let offerable = self.accounts.may_offer(id, self.holder, cx.told());
            let news = profile.setup.settle(id, shown(Page::Setup), offerable, cx);
            self.news.extend(news);
            profile.usage.settle(id, shown(Page::Usage), cx);
            let shows = shown(Page::Sandboxes);
            self.news.extend((profile.sandboxes).settle(
                id,
                in_front,
                shows,
                self.takes_copied,
                cx,
            ));
            let guards = self.guards_secrets;
            (profile.secrets).settle(id, guards, in_front, shown(Page::Secrets), cx);
        }
    }

    /// The files of the devices looked through. They are let go once they are
    /// left, but for what is on its way here.
    fn settle_devices(&mut self, shown: &DeviceFiles, cx: &mut Cx<'_>) {
        for (profile, host) in shown.keys() {
            let files = &mut self.profile(profile).files;
            files.entry(host.clone()).or_default();
        }
        for (profile, at) in &mut self.profiles {
            (at.files).retain(|host, files| {
                let of = FilesOf::device(profile, host);
                let tools = shown.get(&(profile.clone(), host.clone()));
                let news = files.settle(&of, tools, cx).into_iter();
                self.news
                    .extend(news.map(|news| News::Files(of.clone(), news)));
                tools.is_some() || files.holds()
            });
        }
    }

    /// What an account not in front is known by is what its profile listed
    /// when it was.
    fn settle_seen_in_front(&mut self, cx: &mut Cx<'_>) {
        if let Some(id) = self.accounts.current()
            && let Have::Have(fleet) = cx.told().fleet(id)
            && let Some(profile) = self.profiles.get(id)
        {
            let paired = fleet.hosts().filter(|host| host.trusted().is_some());
            // This device is among them.
            self.accounts.saw(
                paired.count().saturating_sub(1) as u32,
                profile.fleet.need_you(),
            );
        }
        self.accounts.keep(cx);
    }

    fn settle_chats(&mut self, cx: &mut Cx<'_>) {
        self.cards.settle(cx);
        self.proxies.hear(cx);
        let mut gone = Vec::new();
        for (id, chat) in &mut self.chats {
            cx.follow(Follow::Inventory(id.profile.clone()));
            let interest = cx.interest(id);
            // A chat settles when something it reads may have moved: what
            // it is wanted for, what its own calls heard, its profile's
            // list, an agent being started into it. Otherwise it would
            // come to what it came to before, and it declares the same
            // again. Every feature of every chat settling on every step
            // was most of what a step cost with several chats open.
            let starting = (self.profiles.get(&id.profile))
                .is_some_and(|profile| profile.new_agent.is_starting(&id.agent));
            if let Some((was, declared)) = &chat.settled
                && *was == interest
                && !starting
                && !cx.touched(id)
            {
                cx.declare(declared);
                continue;
            }
            cx.settling(id);
            'settle: {
                // Its device was paired again while the chat stayed open.
                if chat.around.gone == Some(Gone::Unlinked) && listed(id, cx.told()) {
                    chat.around.gone = None;
                }
                if chat.around.gone.is_none() {
                    let gone = gone_from(id, cx.told());
                    if let Some(gone) = gone {
                        chat.lose(gone, cx);
                    }
                    if gone == Some(Gone::Deleted) {
                        forget_draft(id, cx);
                    }
                }
                if chat.around.gone.is_some() {
                    // What was read and written stays up until they leave.
                    if !interest.session.open {
                        gone.push(id.clone());
                    }
                    break 'settle;
                }
                let tools = &interest.tools;
                chat.feed.settle(id, chat.around.open, cx);
                let (open, writing) = (chat.around.open, chat.composer.writing(&chat.around));
                if let Some(why) =
                    chat.asks
                        .settle(id, self.questions, open, writing, self.guards_secrets, cx)
                {
                    chat.composer.turned_away(why);
                }
                chat.card.settle(id, open, &mut self.cards, cx);
                let uses = open && (tools.iter()).any(|tool| !matches!(tool, Tool::Card));
                if chat.waking.settle(id, uses, cx) {
                    chat.review.ask_again(id, cx);
                    chat.terminals.ask_again();
                }
                chat.review.settle(id, tools, open, cx);
                let files = FilesOf::Agent(id.clone());
                let shown = chat.around.open.then_some(tools);
                for one in chat.files.settle(&files, shown, cx) {
                    self.news.push(News::Files(files.clone(), one));
                }
                // Only the chat in front shows a terminal; another chat's tab is
                // out of sight.
                let none = BTreeSet::new();
                let shown = if chat.around.open { tools } else { &none };
                for one in chat.terminals.settle(id, shown, cx) {
                    self.news.push(News::Terminals(id.clone(), one));
                }
                chat.previews.settle(id, &self.proxies, cx);
                chat.around.covered = chat.asks.covers(id, cx.told());
                chat.around.comments = chat.review.comments();
                chat.around.offline = offline(id, cx.told());
                for one in chat.composer.settle(id, &chat.around, cx) {
                    self.news.push(News::Composer(id.clone(), one));
                }
                if let Some(left) = chat.left {
                    if left + LINGER_MS > cx.now {
                        cx.wake(left + LINGER_MS);
                    } else if !interest.keep {
                        gone.push(id.clone());
                    }
                }
            }
            chat.settled = Some((interest, cx.settled()));
        }
        for id in gone {
            if let Some(mut chat) = self.chats.remove(&id) {
                chat.terminals.let_go(&id, cx);
                chat.review.let_go(cx);
            }
        }
        let pages = self.chats.iter().flat_map(|(id, chat)| {
            let workspaces = chat.previews.workspaces();
            workspaces.map(|target| (id.profile.clone(), target.workspace_id.clone()))
        });
        self.proxies.settle(&pages.collect(), cx);
        // An app that draws no pages keeps no web data of theirs.
        if self.pages {
            self.proxies.keep_data(cx);
        }
    }

    /// What waits for the person in the terminals of their devices. Return and
    /// Escape never answer it: it comes up beside whatever they are at.
    fn settle_typed(&mut self, cx: &mut Cx<'_>) {
        let all = self.accounts.current();
        let all = all.map_or_else(Vec::new, |id| asked::all_typed(id, cx.told()));
        for place in &all {
            self.typed.entry(place.clone()).or_default();
        }
        let (way, guards) = (self.questions, self.guards_secrets);
        for (place, asks) in &mut self.typed {
            asks.settle(place, way, false, Writing::default(), guards, cx);
        }
        // One that is answered is gone before the reply is here.
        self.typed
            .retain(|place, asks| all.contains(place) || asks.key_under_way());
    }

    fn typed(&self, told: &Told) -> Option<Typed> {
        let all = asked::all_typed(self.accounts.current()?, told);
        let place = all.into_iter().next()?;
        let asks = self.typed.get(&place)?.view(&place, self.questions, told)?;
        let elsewhere = asked::allowed_elsewhere(&place, told)?;
        Some(Typed {
            place,
            asks,
            elsewhere,
        })
    }

    /// Tells each list what the chats held have waiting to be sent, which it
    /// remembers once they are let go.
    fn settle_drafts(&mut self) {
        for (id, chat) in &self.chats {
            if let Some(drafted) = chat.composer.drafted()
                && let Some(profile) = self.profiles.get_mut(&id.profile)
            {
                profile.fleet.drafted(&id.agent, drafted);
            }
        }
    }

    /// Marks read the chat the person is reading, on every device.
    fn settle_seen(&mut self, cx: &mut Cx<'_>) {
        let chats = self.chats.iter_mut();
        let reading: Vec<ChatId> = chats
            .filter_map(|(id, chat)| chat.seen.settle(id, cx).then(|| id.clone()))
            .collect();
        for profile in self.profiles.keys() {
            let reading = reading.iter().find(|chat| chat.profile == *profile);
            cx.reading(profile, reading.map(|chat| &chat.agent));
            for (agent, turn) in cx.seen_here(profile) {
                let chat = ChatId {
                    profile: profile.clone(),
                    agent,
                };
                let seen = wire::MarkSeenRequest {
                    turn,
                    ..Default::default()
                };
                // One that is lost is told again once the device is next
                // linked to.
                let outcome = cx.agent(&chat).change(seen);
                cx.let_go(outcome);
            }
        }
    }

    /// The pages on screen, and what is said wherever the person is.
    fn pages(&self, wanted: &Wanted, told: &Told, facts: &HostFacts, keys: &Keyboard) -> Pages {
        let pages = &wanted.pages;
        let mut chats = wanted.chats.iter();
        let in_front = chats.find(|(_, interest)| interest.in_front);
        let reading = in_front.map(|(chat, _)| chat.clone());
        let front = self.accounts.current();
        let fleet = front.and_then(|id| told.fleet(id).newest());
        let current = front;
        let current = current.and_then(|id| Some((id, self.profiles.get(id)?)));
        let of = |page| current.filter(|_| pages.contains(&page));
        let has = |page| pages.contains(&page).then_some(());
        let profile = front.and_then(|id| crate::accounts::profile(id, told));
        let pro = profile.is_some_and(|one| Standing::of(one) == Standing::Pro);
        Pages {
            fleet: of(Page::Fleet).map(|(id, at)| at.fleet.view(id, told)),
            new_agent: of(Page::NewAgent)
                .map(|(id, at)| (at.new_agent).view(id, &self.manner, &at.sandboxes, told)),
            devices: current
                .filter(|_| pages.contains(&Page::Devices) || pages.contains(&Page::DevicesPeek))
                .map(|(id, at)| at.devices.view(id, &at.sandboxes, told)),
            setup: of(Page::Setup).map(|(id, at)| {
                let beside = Beside {
                    ask: at.devices.ask_here(id, told),
                    offer: self.accounts.offer_in_setup(id, self.holder, told),
                    signing_in: self.accounts.signing_in(),
                };
                at.setup.view(id, told, beside)
            }),
            usage: of(Page::Usage).map(|(id, at)| at.usage.view(id, told)),
            sandboxes: of(Page::Sandboxes).map(|(id, at)| at.sandboxes.page(id, told)),
            secrets: of(Page::Secrets).map(|(id, at)| at.secrets.page(id, told)),
            secrets_offered: current.is_some_and(|(id, _)| crate::secrets::offered(id, told)),
            sandboxes_around: current
                .map(|(id, at)| at.sandboxes.around(id, told))
                .unwrap_or_default(),
            notices: self.notices(told),
            typed: self.typed(told),
            accounts: has(Page::Accounts).map(|()| self.accounts.view(self.holder, told)),
            settings: has(Page::Settings).map(|()| self.settings.view()),
            appearance: self.settings.appearance(),
            account: self.accounts.around(self.holder, told).map(|mut around| {
                // Setting up asks about it on its own step.
                if current.is_some_and(|(_, at)| at.setup.running()) {
                    around.offer = None;
                }
                around
            }),
            devices_around: self.devices_around(told),
            agents: current.map(|(id, at)| at.fleet.around(id, reading, told)),
            crashes: self.crashes.view(),
            report: self.reports.view(front),
            export: has(Page::Settings).map(|()| self.reports.export(front)),
            update: self.updates.view(facts, fleet),
            network: self.network.view(facts.local_network),
            notifications: self.notifications.view(facts.notifying, pro),
            pro: has(Page::Pro).map(|()| self.buying.view(pro)),
            keys: keys.wanted(),
        }
    }

    /// What there is to say to the person wherever they are. Clients show the
    /// first, so what waits for their answer comes before what stays as it is.
    pub fn notices(&self, told: &Told) -> Vec<crate::Notice> {
        let front = self.accounts.current();
        let Some((id, at)) = front.and_then(|id| Some((id, self.profiles.get(id)?))) else {
            return Vec::new();
        };
        let questions = at.secrets.question(id, told).into_iter();
        let questions = questions.chain(at.sandboxes.questions(id, told));
        let states = at.secrets.states(id).into_iter();
        let states = states.chain(at.sandboxes.states(id, told));
        questions.chain(states).collect()
    }

    /// What a profile is called, where it is not the one in front.
    fn other_profile(&self, id: &ProfileId, told: &Told) -> Option<String> {
        if self.accounts.current() == Some(id) {
            return None;
        }
        let listed = crate::accounts::profile(id, told);
        let named = listed.map(|listed| match listed.label.is_empty() {
            true => &listed.email,
            false => &listed.label,
        });
        Some(named.cloned().unwrap_or_default())
    }

    /// The commands in terminals that wait for a key, by the profile they ask:
    /// every one whose devices are known.
    pub fn typed_notices(&self, told: &Told) -> Vec<(ProfileId, Vec<TypedNotice>)> {
        let profiles = told.profiles().newest();
        let profiles = profiles.into_iter().flat_map(|told| &told.profiles);
        let of = |profile: &wire::Profile| {
            let id = profile.id.clone();
            let other = self.other_profile(&id, told);
            let waiting = asked::typed_notices(&id, other.as_deref(), told)?;
            Some((id, waiting))
        };
        profiles.filter_map(of).collect()
    }

    /// The asks to pair waiting in every profile, each naming its profile
    /// where it is not the one in front.
    pub fn devices_around(&self, told: &Told) -> DevicesAround {
        let front = self.accounts.current();
        let mut around = DevicesAround::default();
        for (id, profile) in &self.profiles {
            let other = self.other_profile(id, told);
            profile.devices.around(id, other, told, &mut around);
        }
        around.new = front
            .and_then(|id| Some((id, self.profiles.get(id)?)))
            .is_some_and(|(id, at)| at.devices.new_on_list(id, told));
        around.all_current = front
            .and_then(|id| told.fleet(id).newest())
            .is_some_and(|fleet| {
                let mut any = false;
                for host in fleet.hosts() {
                    if host.here() || host.trusted().is_none() {
                        continue;
                    }
                    any = true;
                    if !host.current() {
                        return false;
                    }
                }
                any
            });
        around
    }

    /// The rows of the list of agents, while it is on screen.
    fn agents(&self, pages: &BTreeSet<Page>, told: &Told) -> AgentRows {
        let current = self.accounts.current();
        let current = current.filter(|_| pages.contains(&Page::Fleet));
        let current = current.and_then(|id| Some((id, self.profiles.get(id)?)));
        current.map_or_else(AgentRows::default, |(id, at)| at.fleet.rows(id, told))
    }

    /// The files on screen, of the chats that are open and of devices.
    fn files_on_screen(&self, wanted: &Wanted, told: &Told) -> BTreeMap<FilesOf, FilesPane> {
        let open = wanted.chats.iter();
        let open = open.filter(|(_, interest)| interest.session.open);
        let chats = open.filter_map(|(id, interest)| {
            let chat = self.chats.get(id)?;
            let around = AroundFiles {
                takes_words: chat.composer.takes_words(id, told),
                of_another: told
                    .session(id)
                    .is_some_and(|session| session.state().native()),
            };
            let of = FilesOf::Agent(id.clone());
            let pane = chat.files.pane(&of, &interest.tools, around, told)?;
            Some((of, pane))
        });
        let devices = wanted
            .devices
            .iter()
            .filter_map(|((profile, host), tools)| {
                let files = self.profiles.get(profile)?.files.get(host)?;
                let around = AroundFiles {
                    takes_words: false,
                    of_another: false,
                };
                let of = FilesOf::device(profile, host);
                let pane = files.pane(&of, tools, around, told)?;
                Some((of, pane))
            });
        chats.chain(devices).collect()
    }

    /// Whether the chat's card is open, where it is a pane a person opens.
    pub fn card_open(&self, chat: &ChatId) -> bool {
        self.cards.is_open(chat)
    }

    /// A chat as it is on screen: absent until its agent is known.
    pub fn pane(&self, id: &ChatId, told: &Told) -> Option<ChatPane> {
        let chat = self.chats.get(id)?;
        let mut feed = chat.feed.view(id, told)?;
        if chat.around.gone.is_some() {
            // Nothing more is heard of the agent, and no connection to it is
            // on its way back.
            (feed.problem, feed.activity, feed.live) = (None, None, None);
        }
        let profile = self.profiles.get(&id.profile)?;
        let offline = (chat.around.offline.clone()).filter(|_| chat.around.gone.is_none());
        let waits_for_it = chat.around.gone.is_none() && offline.is_none();
        let sandbox = match waits_for_it && in_sandbox(id, told) {
            true => profile.sandboxes.between(id, chat.waking.held(), told),
            false => Default::default(),
        };
        if let Some(computer) = offline {
            use crate::ChatProblem::{Exited, ExitedAway, HostAway};
            let (host, away) = (Some(computer), crate::AwayReason::Offline);
            feed.problem = Some(match feed.problem.take() {
                Some(Exited(exit) | ExitedAway { exit, .. }) => ExitedAway { exit, host, away },
                _ => HostAway { host, away },
            });
        }
        let sandbox_wait = (self.profiles.get(&id.profile))
            .filter(|_| chat.around.gone.is_none())
            .and_then(|at| at.sandboxes.instead_of_tools(id, chat.waking.tools(), told));
        feed.activity = match (&sandbox.line, feed.activity) {
            // Its agent has the message, and starts once this is done.
            (Some(ActivityNotice::StartingSandbox { .. }), _) | (_, None) => sandbox.line,
            (_, at_work) => at_work,
        };
        let at_work = feed.activity.is_some();
        let mut composer = chat
            .composer
            .view(id, &chat.around, &profile.sandboxes, told)?;
        let asks = match chat.around.gone {
            None => chat.asks.view(id, self.questions, told),
            // Nobody is left to answer.
            Some(_) => None,
        };
        let stands = asks.as_ref().filter(|_| chat.asks.covers(id, told));
        if let Some(asks) = stands {
            let keys = composer.keys;
            composer.keys = chat.composer.keys_beside(id, &chat.around, asks, keys);
        }
        Some(ChatPane {
            rows: chat.feed.rows(id, told)?,
            terminal: chat.terminals.lines(),
            review: chat.review.rows(),
            parts: Box::new(ChatParts {
                feed,
                ruler: chat.feed.ruler(id, told)?,
                agent: profile.fleet.agent(id, told)?,
                gone: chat.around.gone,
                sandbox: sandbox.notice,
                sandbox_lacks: sandbox.lacks.filter(|_| at_work),
                sandbox_wait,
                start: (self.profiles.get(&id.profile))
                    .and_then(|profile| profile.new_agent.unsure(id)),
                composer,
                asks,
                keys_in_use: match chat.around.gone {
                    None => chat.asks.keys_in_use(id, told),
                    Some(_) => None,
                },
                card: chat.card.view(id, &self.cards, told),
                review: chat.review.view(id, chat.around.gone),
                review_map: chat.review.map(),
                terminals: chat.terminals.view(id, told),
                previews: {
                    let printed = || chat.terminals.printed(id, told);
                    chat.previews.view(id, &self.proxies, printed, told)
                },
                bytes: crate::feed::bytes(id, told),
            }),
        })
    }
}

/// The devices whose files are looked through, with what is on screen.
type DeviceFiles = BTreeMap<(ProfileId, Vec<u8>), BTreeSet<Tool>>;
/// The daemon keeps what was being written to an agent until it is told
/// not to, whatever becomes of the agent.
fn forget_draft(chat: &ChatId, cx: &mut Cx<'_>) {
    let nothing = wire::UpdateDraftRequest::default();
    let outcome = cx.copy(chat).change(nothing);
    cx.let_go(outcome);
}

fn listed(chat: &ChatId, told: &Told) -> bool {
    matches!(told.fleet(&chat.profile), Have::Have(fleet) if fleet.agent(&chat.agent).is_some())
}

/// Why a chat's agent is no longer among those its profile sees, if it is
/// not. Only a current list says so.
fn gone_from(chat: &ChatId, told: &Told) -> Option<Gone> {
    let Have::Have(fleet) = told.fleet(&chat.profile) else {
        return None;
    };
    if fleet.agent(&chat.agent).is_some() {
        return None;
    }
    let host = fleet.host(&chat.agent.host);
    Some(match host.is_some_and(|host| host.trusted().is_some()) {
        true => Gone::Deleted,
        false => Gone::Unlinked,
    })
}

/// Whether the chat holds a message or an answer of this client's nobody
/// knows the fate of.
fn undecided(session: &crate::kit::SessionFollow) -> bool {
    let inputs = session.state().inputs();
    inputs.iter().any(|sent| {
        use ui_state::InputWhat::{Answer, Prompt};
        matches!(sent.what, Prompt { .. } | Answer { .. })
            && sent.state == ui_state::InputState::Uncertain
    })
}

/// The core of an app: the body every app has, in that app's shape.
pub struct Core<S: Shape> {
    nav: S::Nav,
    body: Body,
    kit: Kit,
    /// How many text fields it has made, which each new one counts past.
    fields: u64,
}

impl<S: Shape> Core<S> {
    /// Whether anything the person sent is still to be answered or to go.
    pub fn sends(&self) -> bool {
        let mut chats = self.body.chats.values();
        self.kit.sends() || chats.any(|chat| chat.composer.restarts_with_words())
    }

    /// A picture's or a file's bytes, once they are here: too large to be
    /// on the screen, which names them by their hash. Checks chat session
    /// blobs as well as unsent attachments in New Agent and Composer drafts.
    pub fn blob(&self, hash: &[u8]) -> Option<Arc<[u8]>> {
        self.kit
            .told()
            .blob(hash)
            .or_else(|| {
                self.body
                    .profiles
                    .values()
                    .find_map(|profile| profile.new_agent.blob(hash))
            })
            .or_else(|| {
                self.body
                    .chats
                    .values()
                    .find_map(|chat| chat.composer.blob(hash))
            })
    }

    /// The pages open in every chat, on screen or not.
    pub fn pages(&self) -> impl Iterator<Item = (&ChatId, u64)> {
        let chats = self.body.chats.iter();
        chats.flat_map(|(id, chat)| chat.previews.ids().map(move |page| (id, page)))
    }

    /// What was read of a file, as a screen names it.
    pub fn file(&self, content: &ByteKey) -> Option<Arc<FileContent>> {
        let chats = self.body.chats.values().map(|chat| &chat.files);
        let profiles = self.body.profiles.values();
        let devices = profiles.flat_map(|profile| profile.files.values());
        let mut files = chats.chain(devices);
        files.find_map(|files| files.content(content))
    }
}

impl<S: Shape> Core<S> {
    /// One step, with the fields it makes counted by [`kit::making`].
    fn stepped(&mut self, now: Ms, input: Input<S::Intent>, out: &mut Vec<Output>) {
        let Self { nav, body, kit, .. } = self;
        if let Some(intent) = kit.hear(now, input) {
            S::go(nav, body, intent, &mut kit.cx(now));
        }
        for round in 0.. {
            assert!(round < ROUNDS, "the app never settles: {:?}", body.news);
            let Wanted {
                pages,
                chats,
                devices,
            } = S::wanted(nav, body, kit.facts());
            let interest = body.interest(chats, kit.told(), now);
            kit.begin_round(now, interest);
            let mut cx = kit.cx(now);
            body.settle(&pages, &devices, &mut cx);
            let half_written = body.half_written(&pages);
            body.updates.settle(half_written, &mut cx);
            let moved = S::settle(nav, body, &mut cx);
            let news = std::mem::take(&mut body.news);
            if news.is_empty() && !moved {
                break;
            }
            // What features say to each other, and the app's own moves,
            // may reach any chat.
            kit.touch_all();
            let mut cx = kit.cx(now);
            for one in news {
                body.hear(&one, &mut cx);
                S::said(nav, body, one, &mut cx);
            }
        }
        if let Some(quietly) = body.updates.due() {
            let mut cx = kit.cx(now);
            S::leaving(nav, body, &mut cx);
            cx.effect(Effect::Restart { quietly });
        }
        kit.finish(now, out);
    }
}

impl<S: Shape> App for Core<S> {
    type Config = S::Config;
    type Intent = S::Intent;
    type Screen = Screen<S::Frame>;

    fn new(seed: Seed, config: S::Config) -> Self {
        let mut fields = 0;
        let (body, nav) = kit::making(&mut fields, || {
            let body = Body {
                manner: S::manner(&config),
                holder: S::holder(&config),
                guards_secrets: S::guards_secrets(&config),
                takes_copied: S::takes_copied(&config),
                accounts: Accounts::at(S::service(&config)),
                questions: S::QUESTIONS,
                pages: S::PAGES,
                cards: Cards::new(S::OVERVIEW),
                updates: Updates::new(S::idle_before_restart(&config), S::TERMINAL),
                ..Body::default()
            };
            (body, S::new(config))
        });
        Self {
            body,
            nav,
            kit: Kit::new(seed),
            fields,
        }
    }

    fn step(&mut self, now: Ms, input: Input<S::Intent>, out: &mut Vec<Output>) {
        let mut fields = self.fields;
        kit::making(&mut fields, || self.stepped(now, input, out));
        self.fields = fields;
    }

    fn screen(&self) -> Screen<S::Frame> {
        let Self { nav, body, kit, .. } = self;
        let told = kit.told();
        let wanted = S::wanted(nav, body, kit.facts());
        let open = wanted
            .chats
            .iter()
            .filter(|(_, interest)| interest.session.open);
        let panes = open.filter_map(|(id, _)| Some((id.clone(), body.pane(id, told)?)));
        Screen {
            frame: S::frame(nav, body, told, kit.keys()),
            pages: body.pages(&wanted, told, kit.facts(), kit.keys()),
            agents: body.agents(&wanted.pages, told),
            chats: panes.collect(),
            files: body.files_on_screen(&wanted, told),
        }
    }

    fn saved(&self) -> bool {
        !self.kit.changing() && self.body.saved(self.kit.told())
    }

    fn check(&self) -> Result<(), Broken> {
        self.kit.check()?;
        for chat in self.body.chats.values() {
            chat.terminals.check()?;
        }
        S::check(&self.nav, &self.body, &self.kit)
    }
}
