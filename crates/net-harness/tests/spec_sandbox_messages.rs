//! What becomes of a message to a sleeping sandbox when the phone it is
//! written on is put away before the sandbox is up: over the phone app's own
//! core, on the phone's own amux.

use app_core::kit::{HostNews, Words};
use app_core::{ChatPane, FieldId};
use app_phone::{PhoneConfig, PhoneCore, PhoneIntent, PhonePage};
use sandbox_core::provider::{Power, ProviderError};
use ui_state::AgentKey;

use crate::spec_sandboxes::{PHONE, World, many_turns, quick};
use crate::support::app::Running;
use crate::support::edge;
use crate::support::ground::Ground;

/// The phone app, with the chat of an agent open whose sandbox sleeps.
struct Pocket {
    world: World,
    app: Running<PhoneCore>,
    agent: AgentKey,
}

impl Pocket {
    async fn new() -> Self {
        let world = World::new(&["desk", PHONE], quick(), many_turns()).await;
        world.start("desk").await;
        world.until_says(PHONE, "Reply 1.").await;
        world.until_power(Power::Asleep).await;
        let app = Running::open(&world.net, PHONE, PhoneConfig::iphone(), |driver| driver).await;
        let agent = AgentKey {
            host: world.sandbox.as_bytes().to_vec(),
            agent: world.agent.as_bytes().to_vec(),
        };
        app.runner.host(HostNews::Foreground(true));
        app.does(PhoneIntent::Open(PhonePage::Chat(app.chat(&agent))));
        Self { world, app, agent }
    }

    /// Until the chat is so.
    async fn until(&self, what: &str, is: impl Fn(&ChatPane) -> bool) {
        let chat = self.app.chat(&self.agent);
        let seen = self.world.until(what, || async {
            let screen = self.app.screen().ok_or("there is no screen")?;
            let pane = screen.chats.get(&chat).ok_or("the chat is not open")?;
            match is(pane) {
                true => Ok(()),
                false => Err(format!("{:?}, {:?}", pane.composer, pane.sandbox)),
            }
        });
        seen.await.unwrap();
    }

    async fn until_written(&self, words: &str) {
        self.until("the words to be in the box", |pane| {
            let field = pane.composer.field.as_ref();
            field.is_some_and(|field| field.words.text == words)
        })
        .await;
    }

    async fn presses_send(&self) {
        self.until("it to be sendable", |pane| {
            pane.composer.send.ready().is_some()
        })
        .await;
        let screen = self.app.screen().unwrap();
        let pane = &screen.chats[&self.app.chat(&self.agent)];
        let send = pane.composer.send.ready().unwrap().clone();
        self.app.does(send);
    }

    async fn writes(&self, words: &str) {
        self.until("the box to be there", |pane| pane.composer.field.is_some())
            .await;
        let chat = self.app.chat(&self.agent);
        let screen = self.app.screen().unwrap();
        let field = screen.chats[&chat].composer.field.clone().unwrap();
        let typed = field.edit(&Words::plain(words));
        self.app.does(FieldId::Message(chat).typed(typed));
        self.presses_send().await;
        assert!(self.sends(), "it waits, or is on its way");
    }

    /// What has the phone go on once it is put away.
    fn sends(&self) -> bool {
        self.app.runner.with(PhoneCore::sends)
    }

    fn put_away(&self) {
        self.app.runner.host(HostNews::Foreground(false));
    }

    /// The phone's system suspends the app: what it wrote is kept, and its
    /// links close.
    async fn suspended(&self) {
        let runner = self.app.runner.clone();
        tokio::task::spawn_blocking(move || runner.suspend())
            .await
            .unwrap();
        assert!(!self.sends());
        edge(&self.world.net, PHONE).suspend().await;
        let phone = self.world.net.runtime(PHONE).unwrap();
        phone.checkpoint().await.unwrap();
    }

    async fn ends(self) {
        self.app.ends();
        self.world.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_put_away_mid_wake_goes_on_until_its_message_is_taken() {
    let phone = Pocket::new().await;
    phone.writes("Again.").await;
    phone.put_away();
    let gone = phone.world.until("the message to be taken", || async {
        (!phone.sends()).then_some(()).ok_or("it is not yet")
    });
    gone.await.unwrap();
    phone.suspended().await;
    phone.world.until_says("desk", "Reply 2.").await;
    phone.ends().await;
}

/// The sandbox takes longer than a phone may go on for. Nothing is sent once
/// its person is gone, and what they wrote is in the box for them, even when
/// the system ends the app.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_suspended_before_the_sandbox_is_up_has_the_words_in_its_box() {
    let mut phone = Pocket::new().await;
    let Ground::Pretend(machines) = phone.world.ground.clone() else {
        panic!("it is told to be full");
    };
    let full = ProviderError::TooManyAwake {
        said: "two are awake".into(),
    };
    machines.rules().refuse(Some(full));
    phone.writes("Again.").await;
    phone
        .until("it to wait for its sandbox", |pane| pane.sandbox.is_some())
        .await;
    phone.put_away();
    assert!(phone.sends(), "it goes on for as long as it may");
    phone.suspended().await;
    phone.until_written("Again.").await;

    phone.app.ends();
    phone.world.net.kill_daemon(PHONE).await.unwrap();
    phone.world.net.restart_daemon(PHONE).await.unwrap();
    machines.rules().refuse(None);
    let config = PhoneConfig::iphone();
    phone.app = Running::open(&phone.world.net, PHONE, config, |driver| driver).await;
    phone.app.runner.host(HostNews::Foreground(true));
    let chat = phone.app.chat(&phone.agent);
    phone.app.does(PhoneIntent::Open(PhonePage::Chat(chat)));
    phone.until_written("Again.").await;
    assert!(!phone.sends());
    phone.presses_send().await;
    phone.world.until_says("desk", "Reply 2.").await;
    phone.ends().await;
}
