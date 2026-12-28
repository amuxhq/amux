//! What waits for its person because it takes a key.

use app_core::approvals::{Answer, Answered, Given, GivenKey};
use app_core::kit::{Address, CallId};
use app_test::TestApp;
use app_world::{Machine, World};
use wire::approval_request::{From, Wants};
use wire::{ApprovalRequest, FromAgent, FromCommand, RunCommand, UseWebsite, WantedSecret};

use crate::agents::refused;
use crate::probe::{Probe, ask, events, follow};

fn request(id: u8, from: From, wants: Wants) -> ApprovalRequest {
    ApprovalRequest {
        request_id: vec![id; 16],
        from: Some(from),
        wants: Some(wants),
        secrets: vec![WantedSecret {
            placeholder: "key".to_owned(),
            name: "Hetzner".to_owned(),
            ..WantedSecret::default()
        }],
        ..ApprovalRequest::default()
    }
}

fn reads(id: u8) -> ApprovalRequest {
    let website = UseWebsite {
        host: "api.hetzner.cloud".to_owned(),
        method: "GET".to_owned(),
        url: "https://api.hetzner.cloud/v1/servers".to_owned(),
        effect: wire::RequestEffect::Reads as i32,
        ..UseWebsite::default()
    };
    let from = From::Agent(FromAgent { number: id.into() });
    request(id, from, Wants::Website(website))
}

fn allows(id: u8) -> Answer {
    let key = GivenKey::Typed {
        name: "Hetzner".to_owned(),
        description: String::new(),
        key: "made-up".to_owned(),
        saved: false,
    };
    Answer {
        requests: vec![Answered {
            request_id: vec![id; 16],
            allowed: Some(vec![Given {
                placeholder: "key".to_owned(),
                key,
            }]),
        }],
        ..Answer::default()
    }
}

struct Two {
    w: World,
    studio: Machine,
    app: TestApp<Probe>,
    fleet: CallId,
    to: Address,
}

/// Studio, and an app on a phone paired with it.
fn two() -> Two {
    let mut w = World::new(1);
    let (studio, phone) = (w.machine("studio"), w.phone("phone"));
    w.pair(studio, phone);
    let mut app = w.attach::<Probe>(phone);
    let here = Address::Profile(phone.profile());
    let fleet = follow(&mut w, &mut app, here, wire::SubscribeInventoryRequest {});
    let to = Address::Host(phone.profile(), studio.host_id());
    Two {
        w,
        studio,
        app,
        fleet,
        to,
    }
}

impl Two {
    fn newest<T>(&self, of: impl Fn(wire::inventory_event::Of) -> Option<T>) -> T {
        let said = events::<wire::SubscribeInventoryRequest>(&self.app, self.fleet);
        let said = said.into_iter().filter_map(|said| of(said.event?.of?));
        said.last().expect("the phone heard of it")
    }

    /// What the phone's newest row of studio's agent says.
    fn of_the_agent(&self) -> Option<wire::AgentApprovals> {
        self.newest(|of| match of {
            wire::inventory_event::Of::Agent(agent) => Some(agent.approvals),
            _ => None,
        })
    }

    fn in_terminals(&self) -> Vec<ApprovalRequest> {
        self.newest(|of| match of {
            wire::inventory_event::Of::Host(entry) if entry.host_id() == self.studio.host_id() => {
                Some(entry.approvals)
            }
            _ => None,
        })
    }

    fn answer(&mut self, answer: Answer) -> Result<(), app_core::kit::Failure> {
        ask(&mut self.w, &mut self.app, self.to.clone(), answer).map(drop)
    }
}

/// An agent's request is on its row on every device. The first answer
/// counts, what it may read then shows, and stopping leaves nothing.
#[test]
fn an_agents_request_is_answered_once_from_another_device() {
    let mut two = two();
    let agent = two.studio.agent("shop");
    two.studio
        .approvals(&agent, |asked| asked.waiting = vec![reads(1), reads(2)]);
    let waiting = two.of_the_agent().unwrap().waiting;
    assert_eq!(waiting, [reads(1), reads(2)]);

    two.answer(allows(1)).unwrap();
    let after = two.of_the_agent().unwrap();
    assert_eq!(after.waiting, [reads(2)]);
    assert_eq!(after.reading[0].host, "api.hetzner.cloud");
    let again = refused(two.answer(allows(1)));
    assert_eq!(again.code(), wire::ErrorCode::NotFound);
    assert_eq!(two.studio.answered(), [allows(1)]);

    let agent_id = agent.agent;
    let stop = wire::StopApprovalsRequest { agent_id };
    ask(&mut two.w, &mut two.app, two.to.clone(), stop).unwrap();
    assert_eq!(two.of_the_agent(), None);
}

/// One from a terminal is on its host's entry, and goes when it is refused.
#[test]
fn a_terminals_request_is_on_its_hosts_entry_until_it_is_answered() {
    let mut two = two();
    let runs = RunCommand {
        command: ["fly", "deploy"].map(str::to_owned).to_vec(),
        folder: "/srv/shop".to_owned(),
        ..RunCommand::default()
    };
    let asked = request(1, From::Command(FromCommand {}), Wants::Run(runs));
    two.studio.waits_in_terminals(vec![asked.clone()]);
    assert_eq!(two.in_terminals(), [asked]);

    let refuses = Answer {
        requests: vec![Answered {
            request_id: vec![1; 16],
            allowed: None,
        }],
        ..Answer::default()
    };
    two.answer(refuses.clone()).unwrap();
    assert_eq!(two.in_terminals(), []);
    assert_eq!(two.studio.answered(), [refuses]);
}
