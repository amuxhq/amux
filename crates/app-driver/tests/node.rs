//! An app run against a real node, over its socket and in this process.

use std::sync::Arc;

use app_core::kit::{
    App, Broken, ChatId, Depth, Failure, Follow, Handed, Have, Input, Interest, Kit, Ms, NotSent,
    Output, ProfileId, Seed, SessionWant,
};
use app_driver::{Driver, Runner, Wake, Woken};
use client::{Client, Installation, Surface, SystemClock};
use net_harness::{AgentDecl, FakeKind, Net, Topology};
use patience::PATIENCE;
use prost::Message as _;
use provider_fakes::script::Step;
use ui_state::agent_key;

/// One chat, the first there is, and what became of the last thing the
/// app asked of its host.
struct Reader {
    kit: Kit,
    chat: Option<ChatId>,
    asking: Option<app_core::kit::Asked<wire::GetActivityResponse>>,
    asked: Option<Result<(), Failure>>,
}

#[derive(Clone)]
enum Act {
    Say(String),
    /// Asks the chat's host for something a lost link would lose.
    Ask,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Page {
    said: Vec<String>,
    asked: Option<Result<(), Failure>>,
}

impl Handed for Page {
    type Change = Page;
    type Copy = Self;

    fn since(&self, was: Option<&Self>) -> Vec<Page> {
        match was == Some(self) {
            true => Vec::new(),
            false => vec![self.clone()],
        }
    }

    fn apply(copy: Option<Self>, mut changes: Vec<Page>) -> Option<Self> {
        changes.pop().or(copy)
    }
}

impl Reader {
    fn first_chat(&self) -> Option<ChatId> {
        let told = self.kit.told();
        let profiles = told.profiles().newest()?;
        profiles.profiles.iter().find_map(|profile| {
            let agent = told.fleet(&profile.id).newest()?.agents().next()?;
            Some(ChatId {
                profile: profile.id.clone(),
                agent: agent_key(agent),
            })
        })
    }
}

impl App for Reader {
    type Config = ();
    type Intent = Act;
    type Screen = Page;

    fn new(seed: Seed, (): ()) -> Self {
        Self {
            kit: Kit::new(seed),
            chat: None,
            asking: None,
            asked: None,
        }
    }

    fn step(&mut self, now: Ms, input: Input<Act>, out: &mut Vec<Output>) {
        let act = self.kit.hear(now, input);
        if self.chat.is_none() {
            self.chat = self.first_chat();
        }
        let want = Interest {
            keep: true,
            session: SessionWant {
                depth: Depth::Wide,
                open: true,
            },
            ..Interest::default()
        };
        let interest = self.chat.iter().map(|chat| (chat.clone(), want.clone()));
        self.kit.begin_round(now, interest.collect());
        let profiles: Vec<ProfileId> = match self.kit.told().profiles() {
            Have::Have(listed) | Have::Reconnecting(listed) => {
                listed.profiles.iter().map(|p| p.id.clone()).collect()
            }
            _ => Vec::new(),
        };
        let mut cx = self.kit.cx(now);
        cx.follow(Follow::Profiles);
        for profile in profiles {
            cx.follow(Follow::Inventory(profile));
        }
        if let Some(asked) = cx.landed(&mut self.asking) {
            self.asked = Some(asked.map(drop));
        }
        match (act, &self.chat) {
            (Some(Act::Say(text)), Some(chat)) => {
                let prompt = wire::PromptInput {
                    text,
                    ..Default::default()
                };
                let input = wire::CodexInput {
                    of: Some(wire::codex_input::Of::Prompt(prompt)),
                };
                cx.send(
                    chat,
                    wire::Input {
                        kind: wire::Kind::Codex as i32,
                        body: input.encode_to_vec(),
                        ..Default::default()
                    },
                );
            }
            (Some(Act::Ask), Some(chat)) => {
                self.asked = None;
                let host = cx.host(&chat.profile, &chat.agent.host);
                self.asking = Some(host.ask(wire::GetActivityRequest {
                    edges_ms: vec![0, 900_000],
                }));
            }
            _ => {}
        }
        self.kit.finish(now, out);
    }

    fn screen(&self) -> Page {
        let session = self
            .chat
            .as_ref()
            .and_then(|chat| self.kit.told().session(chat));
        Page {
            said: session
                .iter()
                .flat_map(|session| session.state().transcript().iter())
                .map(|held| held.item.text.clone())
                .collect(),
            asked: self.asked.clone(),
        }
    }

    fn check(&self) -> Result<(), Broken> {
        self.kit.check()
    }
}

/// What a native app does: keeps a copy of the screen level with the core.
struct Shown {
    runner: Runner<Reader>,
    copy: Option<Page>,
}

impl Shown {
    fn act(&mut self, act: Act) {
        let changes = self.runner.send(act);
        self.copy = Page::apply(self.copy.take(), changes.screen);
    }

    fn until(&mut self, what: &str, shows: impl Fn(&Page) -> bool) {
        let deadline = std::time::Instant::now() + PATIENCE;
        while !self.copy.as_ref().is_some_and(&shows) {
            assert!(
                std::time::Instant::now() < deadline,
                "{what}: {:?}",
                self.copy
            );
            if self.runner.wait_wake(1_000) == Woken::Rung && self.runner.pump() {
                let changes = self.runner.take();
                self.copy = Page::apply(self.copy.take(), changes.screen);
            }
        }
    }
}

#[test]
fn an_app_follows_a_chat_and_writes_in_it_over_the_socket_and_in_memory() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let reply = |text: &str| {
        vec![
            Step::Text {
                chunks: vec![text.to_owned()],
            },
            Step::TurnEnd,
        ]
    };
    let steps = [reply("hello"), reply("and again"), reply("once more")].concat();
    let net = runtime
        .block_on(Net::start(
            Topology::new().host("desk").agent(
                AgentDecl::new("worker", "desk")
                    .kind(FakeKind::Codex)
                    .steps(steps)
                    .prompt("go"),
            ),
        ))
        .unwrap();
    let door = net.host("desk").unwrap().front_door.clone();
    let entrance = net.entrance("desk").unwrap();
    let (socket, memory) = runtime.block_on(async {
        // The front door has no entrance in this process, so the second
        // reaches that over the socket and the profile behind it in memory.
        let channel = client::local_channel(&door).await.unwrap();
        let entrance = std::sync::Mutex::new(entrance);
        (
            Installation::connect(&door, Surface::Terminal)
                .await
                .unwrap(),
            Installation::in_memory(channel, Surface::Ios, move |_| {
                let entrance = entrance.lock().unwrap().clone();
                Ok(Client::in_memory(entrance, Surface::Ios))
            }),
        )
    });
    // Each app names what it sends by its own seed.
    let shown = [(1, socket), (2, memory)].map(|(seed, installation)| {
        let driver = Driver::new(
            installation,
            runtime.handle().clone(),
            Arc::new(SystemClock),
            Wake::new(),
        );
        Shown {
            runner: Runner::start([seed; 32], (), driver),
            copy: None,
        }
    });
    let mut said = vec!["hello"];
    let mut apps = shown;
    for (app, answer) in apps.iter_mut().zip(["and again", "once more"]) {
        app.until("the chat so far", |page| {
            said.iter()
                .all(|words| page.said.iter().any(|s| s.contains(words)))
        });
        app.act(Act::Say("more".to_owned()));
        app.until("the answer", |page| {
            page.said.iter().any(|said| said.contains(answer))
        });
        app.act(Act::Ask);
        app.until("the host to answer", |page| page.asked == Some(Ok(())));
        said.push(answer);
    }

    // With the daemon gone, what is asked of it never leaves this device.
    runtime.block_on(net.shutdown()).unwrap();
    let [app, _] = &mut apps;
    let unsent = Some(Err(Failure::NotSent(NotSent::Unreachable)));
    while app.copy.as_ref().unwrap().asked != unsent {
        // The connection that broke may have carried the first.
        app.act(Act::Ask);
        app.until("the call to fail", |page| page.asked.is_some());
    }
}
