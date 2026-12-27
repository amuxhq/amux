//! A key an agent asks for, from the card its person sees to the answer it
//! goes on with: over the apps' own cores on a computer and on a phone, each
//! with a pretend lock for what opens the person's secrets.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use app_core::asks::{AnswerOffer, AskField, AsksView};
use app_core::fleet::AgentsView;
use app_core::kit::{ChatId, Effect, Handed, Words};
use app_core::secrets::SecretLine;
use app_core::{Act, AskBody, CardState, ChatPane, FieldId};
use app_desk::{DeskConfig, DeskCore, DeskIntent};
use app_driver::{Changes, Chip, Driver, GuardFailed, Plain, Runner, Wake, Woken};
use app_phone::{PhoneConfig, PhoneCore, PhoneIntent, PhonePage};
use client::{Installation, Surface, SystemClock};
use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use net_harness::{AgentDecl, ClockMode, HostDecl, Net, NetOptions, RouterKind, Topology, until};
use node::harness::{Website, ok};
use provider_fakes::script::{Script, Step};
use ui_state::AgentKey;
use wire::{Filing, Lifecycle};
use zeroize::Zeroizing;

use crate::spec_key_requests::{KEY, asks_saved, asks_to, asks_with, has_no_key};
use crate::spec_secrets::yours;
use crate::support::*;

const NEW: &str = "Needs an Example key";
const READS: &str = "Use your Example key?";

/// A lock that turns what it is given around.
#[derive(Default)]
struct Pretend {
    /// How often the person was asked.
    asked: AtomicU32,
    /// How often the screen lock was taken off and set again. What was locked
    /// before then opens no more.
    set_again: AtomicU32,
}

impl Chip for Pretend {
    fn opens(&self, locked: &[u8]) -> bool {
        locked.ends_with(&self.set_again.load(Ordering::SeqCst).to_be_bytes())
    }

    fn lock(&self, plain: Plain) -> BoxFuture<'static, Result<Vec<u8>, GuardFailed>> {
        let set = self.set_again.load(Ordering::SeqCst).to_be_bytes();
        let locked = plain.iter().rev().copied().chain(set).collect();
        async { Ok(locked) }.boxed()
    }

    fn open(
        &self,
        locked: Vec<Vec<u8>>,
        _: &str,
    ) -> BoxFuture<'static, Result<Vec<Plain>, GuardFailed>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let plain = |one: &Vec<u8>| Zeroizing::new(one.iter().rev().skip(4).copied().collect());
        let opened = locked.iter().map(plain).collect();
        async { Ok(opened) }.boxed()
    }
}

/// What a story looks at of either app's screen.
#[derive(Debug)]
struct Seen {
    /// The chat is open.
    open: bool,
    asks: Option<AsksView>,
    /// Whether the app says that an agent needs the person.
    needs: bool,
}

impl Seen {
    fn of(pane: Option<&ChatPane>, agents: Option<&AgentsView>) -> Self {
        Self {
            open: pane.is_some(),
            asks: pane.and_then(|pane| pane.asks.clone()),
            needs: agents.is_some_and(|agents| agents.need_you > 0),
        }
    }

    /// Yes can be pressed.
    fn ready(&self) -> bool {
        let yes = self.asks.as_ref().and_then(yes);
        yes.is_some_and(|yes| yes.press.ready().is_some())
    }

    fn sending(&self) -> bool {
        let asks = self.asks.as_ref();
        asks.is_some_and(|asks| asks.card.state == CardState::Sending)
    }

    fn title(&self) -> Option<&str> {
        match &self.asks.as_ref()?.card.body {
            AskBody::Key { title, .. } => Some(title),
            _ => None,
        }
    }
}

/// What allows it: not what is expected where a key goes to a new site.
fn yes(card: &AsksView) -> Option<&AnswerOffer> {
    card.main.as_ref().or(card.others.first())
}

/// One of the apps, open on one device.
struct App<A: app_core::kit::App>
where
    A::Screen: Handed,
{
    profile: Vec<u8>,
    runner: Arc<Runner<A>>,
    core: std::thread::JoinHandle<()>,
    chip: Arc<Pretend>,
    look: fn(&A::Screen, &ChatId) -> Seen,
    opens: fn(ChatId) -> A::Intent,
}

impl<A> App<A>
where
    A: app_core::kit::App + Send + 'static,
    A::Intent: From<Act> + Send + 'static,
    A::Screen: Handed + Send + Sync,
    <A::Screen as Handed>::Change: Send,
{
    async fn open(
        net: &Net,
        host: &str,
        config: A::Config,
        look: fn(&A::Screen, &ChatId) -> Seen,
        opens: fn(ChatId) -> A::Intent,
    ) -> Self {
        let info = net.host(host).unwrap();
        let installation = Installation::connect(&info.front_door, Surface::Ios);
        let driver = Driver::new(
            installation.await.unwrap(),
            tokio::runtime::Handle::current(),
            Arc::new(SystemClock),
            Wake::new(),
        );
        let chip = Arc::new(Pretend::default());
        let vaults = net.root().join(format!("{host}-vaults"));
        let driver = driver.guarding(chip.clone(), vaults);
        let runner = Arc::new(Runner::<A>::start([0; 32], config, driver));
        let steps = runner.clone();
        let core = std::thread::spawn(move || {
            while steps.wait_wake(-1) != Woken::Stopped {
                steps.pump();
            }
        });
        Self {
            profile: info.profile.as_bytes().to_vec(),
            runner,
            core,
            chip,
            look,
            opens,
        }
    }

    fn chat(&self, agent: &AgentKey) -> ChatId {
        ChatId {
            profile: self.profile.clone(),
            agent: agent.clone(),
        }
    }

    fn hears(&self, changes: Changes<<A::Screen as Handed>::Change>) {
        for effect in changes.effects {
            if let Effect::ReadKept { name } = effect {
                self.runner.kept(name, None);
            }
        }
    }

    fn does(&self, intent: impl Into<A::Intent>) {
        self.hears(self.runner.send(intent.into()));
    }

    /// What it shows now of the chat of `agent`.
    fn sees(&self, agent: &AgentKey) -> Option<Seen> {
        self.hears(self.runner.take());
        let screen = self.runner.shown()?;
        Some((self.look)(&screen, &self.chat(agent)))
    }

    /// Until this app shows that, with the chat of `agent` open.
    async fn until(&self, what: &str, agent: &AgentKey, is: impl Fn(&Seen) -> bool) -> Seen {
        let chat = self.chat(agent);
        let seen = until(what, || async {
            self.hears(self.runner.take());
            let screen = self.runner.shown().ok_or("there is no screen")?;
            let seen = (self.look)(&screen, &chat);
            if !seen.open {
                self.does((self.opens)(chat.clone()));
            }
            match seen.open && is(&seen) {
                true => Ok(seen),
                false => Err(format!("{seen:?}")),
            }
        });
        seen.await.unwrap()
    }

    /// Until it asks for the key, and says that an agent needs the person.
    async fn asks(&self, agent: &AgentKey, title: &str) -> AsksView {
        let seen = self.until("the card", agent, |seen| {
            seen.title() == Some(title) && seen.needs
        });
        seen.await.asks.unwrap()
    }

    async fn asks_no_more(&self, agent: &AgentKey) {
        let gone = |seen: &Seen| seen.asks.is_none() && !seen.needs;
        self.until("the card to be gone", agent, gone).await;
    }

    /// The person pastes the key on `card`.
    async fn pastes(&self, agent: &AgentKey, card: &AsksView) -> AsksView {
        let key = card.key.as_ref().expect("it is about a key");
        assert!(key.tick.as_ref().expect("it can be kept").on);
        let empty = &key.slots[0].lines.first().expect("a key is pasted").given;
        let field = FieldId::Ask(
            self.chat(agent),
            card.card.key.clone(),
            AskField::Key(0, SecretLine::Key),
        );
        self.does(field.typed(empty.edit(&Words::plain(KEY))));
        let seen = self.until("the key to be there", agent, Seen::ready);
        seen.await.asks.unwrap()
    }

    /// The answer is on its way, and still is after it was tried a few times.
    async fn stays_sending(&self, agent: &AgentKey) {
        self.until("the answer to be on its way", agent, Seen::sending)
            .await;
        tokio::time::sleep(Duration::from_millis(600)).await;
        let waits = self.sees(agent).unwrap();
        assert!(waits.sending(), "{waits:?}");
    }

    fn ends(self) {
        self.runner.stop();
        self.core.join().unwrap();
    }

    fn allows(&self, card: &AsksView) {
        let yes = yes(card).expect("it can be allowed");
        self.does(yes.press.ready().expect("it can be pressed").clone());
    }
}

async fn on_desk(net: &Net) -> App<DeskCore> {
    let config = DeskConfig {
        guards_secrets: true,
        ..DeskConfig::default()
    };
    let look = |screen: &<DeskCore as app_core::kit::App>::Screen, chat: &ChatId| {
        Seen::of(screen.chats.get(chat), screen.pages.agents.as_ref())
    };
    App::open(net, "desk", config, look, DeskIntent::OpenChat).await
}

async fn on_phone(net: &Net) -> App<PhoneCore> {
    let config = PhoneConfig {
        guards_secrets: true,
        ..PhoneConfig::iphone()
    };
    let look = |screen: &<PhoneCore as app_core::kit::App>::Screen, chat: &ChatId| {
        Seen::of(screen.chats.get(chat), screen.pages.agents.as_ref())
    };
    let opens = |chat| PhoneIntent::Open(PhonePage::Chat(chat));
    App::open(net, "phone", config, look, opens).await
}

fn lead_of(net: &Net) -> AgentKey {
    let lead = net.agent("lead").unwrap();
    AgentKey {
        host: lead.host_id.as_bytes().to_vec(),
        agent: lead.id.as_bytes().to_vec(),
    }
}

/// The first key is pasted on the phone and saved. The second is the one that
/// was saved.
/// The computer, which opens none, shows the same cards. Then a subagent asks:
/// it is over, but its person is still needed, and it settles with their
/// answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_pasted_saved_and_used_again_from_the_phone() {
    let site = Website::new(|request| match request.starts_with("GET") {
        true => ok("", "The disk is full."),
        false => ok("", "It starts again."),
    })
    .await;
    let client = site.client();
    let options = NetOptions {
        clock: ClockMode::Wall,
        launch: Some(Arc::new(move |_, launch| launch.websites = client.clone())),
        ..NetOptions::default()
    };
    let mut steps = vec![
        asks_to("GET", &site.url("/graphs")),
        text("I asked for it."),
        Step::TurnEnd,
        asks_saved("POST", &site.url("/restart")),
        text("I asked to restart it."),
        Step::TurnEnd,
    ];
    for _ in 0..3 {
        steps.extend([text("Noted."), Step::TurnEnd]);
    }
    let lead = AgentDecl::new("lead", "desk")
        .prompt("Why is it slow?")
        .steps(steps);
    let topology = Topology::new()
        .host("desk")
        .host("phone")
        .link("desk", "phone");
    let mut net = Net::start_with(topology.agent(lead), options)
        .await
        .unwrap();
    yours(&net, "desk", "phone");
    let desk = on_desk(&net).await;
    let phone = on_phone(&net).await;

    let lead = lead_of(&net);
    desk.asks(&lead, NEW).await;
    let card = phone.asks(&lead, NEW).await;
    assert!(site.asked().is_empty());
    let pasted = phone.pastes(&lead, &card).await;
    phone.allows(&pasted);

    // The answer started the agent again, which asks for the next thing.
    until("the restart to be asked for", || async {
        let id = lead.agent.clone();
        let runtime = net.runtime("phone").unwrap();
        let row = runtime.read_store(move |store| store.agent_by_id(&id).unwrap());
        let asked = row.await.unwrap().and_then(|row| row.approvals);
        let waiting = asked.unwrap_or_default().waiting;
        let changes = waiting.iter().any(|one| match &one.wants {
            Some(wire::approval_request::Wants::Website(website)) => website.method == "POST",
            _ => false,
        });
        changes.then_some(()).ok_or_else(|| {
            let here = phone.sees(&lead);
            format!("{waiting:?}, and the phone shows {here:#?}")
        })
    })
    .await
    .unwrap();
    assert_eq!(site.lines(), ["GET /graphs"]);
    let saved = net.person("desk").await.unwrap().secrets();
    assert_eq!(saved.now().await.unwrap().secrets.len(), 1);
    assert_eq!(phone.chip.asked.load(Ordering::SeqCst), 0);

    let restart = site.url("/restart");
    let at = restart.split('/').nth(2).unwrap();
    let changes = format!("Change something at {at}?");
    desk.asks(&lead, &changes).await;
    let has_it = |seen: &Seen| {
        let key = seen.asks.as_ref().and_then(|asks| asks.key.as_ref());
        Seen::ready(seen)
            && key.is_some_and(|key| key.slots.iter().all(|slot| slot.lines.is_empty()))
    };
    let card = phone.until("the saved key", &lead, has_it).await;
    phone.allows(&card.asks.unwrap());
    phone.asks_no_more(&lead).await;
    desk.asks_no_more(&lead).await;
    assert_eq!(phone.chip.asked.load(Ordering::SeqCst), 1);
    assert_eq!(site.lines(), ["GET /graphs", "POST /restart"]);

    let helper = AgentDecl::new("helper", "desk")
        .prompt("Look at the memory.")
        .steps(vec![
            asks_saved("GET", &site.url("/memory")),
            text("I asked for it."),
            Step::TurnEnd,
        ]);
    let helper = net.spawn_child("lead", helper).await.unwrap();
    let id = uuid::Uuid::from_slice(&helper.agent_id).unwrap();
    let helper = AgentKey {
        host: helper.host_id,
        agent: helper.agent_id,
    };
    let runtime = net.runtime("desk").unwrap();
    let is = |filing: Filing| {
        let runtime = runtime.clone();
        async move {
            let row = runtime.agent(id).await.unwrap();
            let is = (row.lifecycle(), row.filing());
            (is == (Lifecycle::Exited, filing))
                .then_some(())
                .ok_or(format!("{is:?}"))
        }
    };
    until("the helper's turn to be over", || is(Filing::Open))
        .await
        .unwrap();
    let goes_on = Script {
        steps: vec![text("The memory is fine."), Step::TurnEnd],
        ..Script::default()
    };
    net.next_start("helper", goes_on).unwrap();
    desk.asks(&helper, READS).await;
    phone.asks(&helper, READS).await;
    let card = phone.until("the saved key", &helper, has_it).await;
    phone.allows(&card.asks.unwrap());
    until("the helper to be settled", || is(Filing::Closed))
        .await
        .unwrap();
    phone.asks_no_more(&helper).await;
    desk.asks_no_more(&helper).await;
    let sent = site.asked();
    assert_eq!(sent.len(), 3);
    assert!(sent.iter().all(|sent| sent.contains(KEY)));

    phone.ends();
    desk.ends();
    has_no_key(net.root(), "/restart");
    drop(runtime);
    net.shutdown().await.unwrap();
}

/// The phone's screen lock is taken off and set again after a first key was
/// saved, and nothing opens that one any more. The next is saved to a vault
/// the phone opens, and its devices read which that is.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_saved_after_the_screen_lock_was_set_again_can_be_opened() {
    let site = Website::new(|_| ok("", "All is well.")).await;
    let client = site.client();
    let options = NetOptions {
        clock: ClockMode::Wall,
        launch: Some(Arc::new(move |_, launch| launch.websites = client.clone())),
        ..NetOptions::default()
    };
    let another =
        serde_json::json!({ "new": { "name": "Sentry", "description": "Reads the errors" } });
    let lead = AgentDecl::new("lead", "desk")
        .prompt("Is it well?")
        .steps(vec![
            asks_to("GET", &site.url("/first")),
            text("I asked for it."),
            Step::TurnEnd,
            asks_with(another, "GET", &site.url("/second")),
            text("I asked the other."),
            Step::TurnEnd,
            text("Noted."),
            Step::TurnEnd,
        ]);
    let topology = Topology::new()
        .host("desk")
        .host("phone")
        .link("desk", "phone")
        .agent(lead);
    let net = Net::start_with(topology, options).await.unwrap();
    yours(&net, "desk", "phone");
    let phone = on_phone(&net).await;
    let lead = lead_of(&net);
    let card = phone.asks(&lead, NEW).await;
    phone.allows(&phone.pastes(&lead, &card).await);
    let card = phone.asks(&lead, "Needs a Sentry key").await;
    phone.chip.set_again.fetch_add(1, Ordering::SeqCst);
    phone.allows(&phone.pastes(&lead, &card).await);
    phone.asks_no_more(&lead).await;

    let desk = net.person("desk").await.unwrap().secrets();
    let opens = until("who opens the two", || async {
        let now = desk.now().await.unwrap();
        let opened = |saved: &wire::SavedSecret| {
            let vault = &saved.secret.as_ref().unwrap().vault;
            now.devices.iter().any(|it| it.opens_vaults.contains(vault))
        };
        let mut opened: Vec<_> = now.secrets.iter().map(opened).collect();
        opened.sort_unstable();
        (opened == [false, true])
            .then_some(())
            .ok_or_else(|| format!("{now:?}"))
    });
    opens.await.unwrap();

    phone.ends();
    net.shutdown().await.unwrap();
}

/// Somebody back from the page where they made the key presses Allow before
/// the phone has a link again, and so does somebody who gives a saved key to a
/// site it isn't for yet: each answer goes once there is one, and their face
/// is asked for once.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_pressed_before_the_phone_is_linked_again_goes_once_it_is() {
    let site = Website::new(|_| ok("", "All is well.")).await;
    let client = site.client();
    let options = NetOptions {
        clock: ClockMode::Wall,
        launch: Some(Arc::new(move |_, launch| launch.websites = client.clone())),
        ..NetOptions::default()
    };
    let other = site.url("/other").replace(Website::HOST, Website::OTHER);
    let lead = AgentDecl::new("lead", "desk")
        .prompt("Is it well?")
        .steps(vec![
            asks_to("GET", &site.url("/first")),
            text("I asked for it."),
            Step::TurnEnd,
            asks_saved("GET", &other),
            text("I asked the other."),
            Step::TurnEnd,
            text("Noted."),
            Step::TurnEnd,
        ]);
    // The relay is how the phone finds its way back by itself.
    let on_relay = |name: &str| HostDecl {
        name: name.to_owned(),
        account: Some("ada".to_owned()),
        router: Some(RouterKind::Strict),
        ..HostDecl::default()
    };
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(on_relay("desk"))
        .host_decl(on_relay("phone"))
        .agent(lead);
    let mut net = Net::start_with(topology, options).await.unwrap();
    net.trust("desk", "phone").await.unwrap();
    net.trust("phone", "desk").await.unwrap();
    yours(&net, "desk", "phone");
    let phone = on_phone(&net).await;
    let lead = lead_of(&net);
    let edge = net.runtime("phone").unwrap().edge().unwrap();

    let card = phone.asks(&lead, NEW).await;
    let pasted = phone.pastes(&lead, &card).await;
    edge.suspend().await;
    phone.allows(&pasted);
    phone.stays_sending(&lead).await;
    assert!(site.asked().is_empty());
    edge.resume().await;

    let at_other = |seen: &Seen| {
        let key = seen.asks.as_ref().and_then(|asks| asks.key.as_ref());
        let tick = key.and_then(|key| key.tick.as_ref());
        seen.ready() && tick.is_some_and(|tick| !tick.on)
    };
    let card = phone.until("the other site's card", &lead, at_other).await;
    let key = card.asks.unwrap().key.unwrap();
    let tick = key.tick.unwrap().turn.ready().unwrap().clone();
    phone.does(tick);
    let kept = |seen: &Seen| {
        let key = seen.asks.as_ref().and_then(|asks| asks.key.as_ref());
        key.is_some_and(|key| key.tick.as_ref().is_some_and(|tick| tick.on))
    };
    let card = phone.until("the site to be kept", &lead, kept).await;
    assert_eq!(phone.chip.asked.load(Ordering::SeqCst), 0);
    edge.suspend().await;
    phone.allows(&card.asks.unwrap());
    phone.stays_sending(&lead).await;
    edge.resume().await;
    phone.asks_no_more(&lead).await;
    assert_eq!(phone.chip.asked.load(Ordering::SeqCst), 1);
    until("both sites to be asked", || async {
        let lines = site.lines();
        (lines == ["GET /first", "GET /other"])
            .then_some(())
            .ok_or(format!("{lines:?}"))
    })
    .await
    .unwrap();
    let saved = net.person("phone").await.unwrap().secrets();
    let saved = saved.now().await.unwrap().secrets;
    assert_eq!(saved.len(), 1);

    phone.ends();
    has_no_key(net.root(), "/other");
    net.shutdown().await.unwrap();
}
