//! What every app holds in the same way: the profiles, the chats of each,
//! and the features in a chat. An app says only how a person gets about in
//! it, and so what each chat is wanted for.

use std::collections::BTreeMap;

use crate::act::{Act, Gone};
use crate::composer::{Around, Composer, ComposerNews, ComposerView};
use crate::feed::{Feed, FeedRows, FeedView, RulerView};
use crate::kit::{
    App, Broken, ChatId, Cx, Depth, Follow, Have, HostFacts, Input, Interest, Kit, Ms, Output,
    ProfileId, Seed, Told,
};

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
    type Screen: PartialEq;

    fn new(config: Self::Config) -> Self::Nav;

    /// The person did something: gets about, or hands it to the feature it
    /// is for with [`Body::act`].
    fn go(nav: &mut Self::Nav, body: &mut Body, intent: Self::Intent, cx: &mut Cx<'_>);

    /// What something that happened means for where the person is.
    fn said(nav: &mut Self::Nav, body: &mut Body, news: News, cx: &mut Cx<'_>);

    /// Where the person is, made good after everything else has settled: a
    /// chat whose agent went, a profile chosen. Says whether it moved.
    fn settle(nav: &mut Self::Nav, body: &mut Body, cx: &mut Cx<'_>) -> bool;

    /// What each chat is wanted for, from where the person is and nothing
    /// else.
    fn interest(nav: &Self::Nav, facts: &HostFacts) -> BTreeMap<ChatId, Interest>;

    fn screen(nav: &Self::Nav, body: &Body, told: &Told) -> Self::Screen;
}

/// Something that happened in a feature, for the rest of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Composer(ChatId, ComposerNews),
}

#[derive(Debug, Default)]
pub struct Body {
    pub chats: BTreeMap<ChatId, Chat>,
    news: Vec<News>,
}

/// One chat's features, with what the person left in each.
#[derive(Debug, Default)]
pub struct Chat {
    pub composer: Composer,
    pub feed: Feed,
    around: Around,
    /// When the person left it.
    left: Option<Ms>,
}

impl Chat {
    pub fn gone(&self) -> Option<Gone> {
        self.around.gone
    }
}

impl Body {
    /// Hands what the person did to the feature it is for.
    pub fn act(&mut self, act: Act, cx: &mut Cx<'_>) {
        let (Act::Composer(id, _) | Act::Feed(id, _)) = &act;
        let id = id.clone();
        let Some(chat) = self.chats.get_mut(&id) else {
            return;
        };
        match act {
            Act::Composer(_, act) => {
                for one in chat.composer.act(&id, act, &chat.around, cx) {
                    self.news.push(News::Composer(id.clone(), one));
                }
            }
            Act::Feed(_, act) => {
                chat.feed.act(&id, act, cx);
            }
        }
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
        }
        for (id, chat) in &mut self.chats {
            let interest = wanted.entry(id.clone()).or_default();
            chat.around.open = interest.session.open;
            interest.keep |= chat.composer.holds();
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
            if told.session(id).is_some_and(undecided) {
                // A message that may not have arrived waits for the person
                // to decide, and the chat for news of it.
                interest.session.depth = interest.session.depth.max(Depth::Narrow);
                interest.keep = true;
            }
        }
        wanted
    }

    fn settle(&mut self, cx: &mut Cx<'_>) {
        let mut gone = Vec::new();
        for (id, chat) in &mut self.chats {
            cx.follow(Follow::Inventory(id.profile.clone()));
            let interest = cx.interest(id);
            if chat.around.gone.is_none() {
                chat.around.gone = gone_from(id, cx.told());
                if chat.around.gone.is_some() {
                    // Nothing written to it reaches another agent, or comes
                    // back later.
                    chat.composer.let_go(cx);
                }
            }
            if chat.around.gone.is_some() {
                // What was read and written stays up until they leave.
                if !interest.session.open {
                    gone.push(id.clone());
                }
                continue;
            }
            chat.feed.settle(id, chat.around.open, cx);
            for one in chat.composer.settle(id, &chat.around, cx) {
                self.news.push(News::Composer(id.clone(), one));
            }
            if interest.session.depth == Depth::Off && !interest.keep {
                gone.push(id.clone());
            } else if let Some(left) = chat.left
                && left + LINGER_MS > cx.now
            {
                cx.wake(left + LINGER_MS);
            }
        }
        for id in gone {
            self.chats.remove(&id);
        }
    }

    pub fn composer(&self, chat: &ChatId, told: &Told) -> Option<ComposerView> {
        let at = self.chats.get(chat)?;
        at.composer.view(chat, &at.around, told)
    }

    pub fn rows(&self, chat: &ChatId, told: &Told) -> Option<FeedRows> {
        self.chats.get(chat)?.feed.rows(chat, told)
    }

    pub fn ruler(&self, chat: &ChatId, told: &Told) -> Option<RulerView> {
        self.chats.get(chat)?.feed.ruler(chat, told)
    }

    pub fn feed(&self, chat: &ChatId, told: &Told) -> Option<FeedView> {
        self.chats.get(chat)?.feed.view(chat, told)
    }

    /// The profiles whose fleets the chats here belong to.
    pub fn profiles(&self) -> impl Iterator<Item = &ProfileId> {
        self.chats.keys().map(|chat| &chat.profile)
    }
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

/// Whether the chat holds a message of this client's nobody knows the fate
/// of.
fn undecided(session: &crate::kit::SessionFollow) -> bool {
    let inputs = session.state().inputs();
    inputs.iter().any(|sent| {
        matches!(sent.what, ui_state::InputWhat::Prompt { .. })
            && sent.state == ui_state::InputState::Uncertain
    })
}

/// The core of an app: the body every app has, in that app's shape.
pub struct Core<S: Shape> {
    nav: S::Nav,
    body: Body,
    kit: Kit,
}

impl<S: Shape> App for Core<S> {
    type Config = S::Config;
    type Intent = S::Intent;
    type Screen = S::Screen;

    fn new(seed: Seed, config: S::Config) -> Self {
        Self {
            nav: S::new(config),
            body: Body::default(),
            kit: Kit::new(seed),
        }
    }

    fn step(&mut self, now: Ms, input: Input<S::Intent>, out: &mut Vec<Output>) {
        let Self { nav, body, kit } = self;
        if let Some(intent) = kit.hear(now, input) {
            S::go(nav, body, intent, &mut kit.cx(now));
        }
        for round in 0.. {
            assert!(round < ROUNDS, "the app never settles: {:?}", body.news);
            let wanted = S::interest(nav, kit.facts());
            let interest = body.interest(wanted, kit.told(), now);
            kit.begin_round(interest);
            let mut cx = kit.cx(now);
            body.settle(&mut cx);
            let moved = S::settle(nav, body, &mut cx);
            let news = std::mem::take(&mut body.news);
            if news.is_empty() && !moved {
                break;
            }
            for one in news {
                S::said(nav, body, one, &mut cx);
            }
        }
        kit.finish(now, out);
    }

    fn screen(&self) -> S::Screen {
        S::screen(&self.nav, &self.body, self.kit.told())
    }

    fn check(&self) -> Result<(), Broken> {
        self.kit.check()
    }
}
