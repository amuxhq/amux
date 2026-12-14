//! A device in a world, as a test uses it: what is on it, and what its
//! agents do.

use app_core::kit::ChatId;
use daemon_core::AgentId;
use models::net::Step;
use node::handle::Host as _;
use node::{Caller, Surface, create, own_agents, relay};
use store::{AgentRow, Sqlite};
use ui_state::AgentKey;

use crate::Place;
use crate::here::Here;

/// How far back a test looks for what an agent was told.
const MOST_ITEMS: u32 = 10_000;

/// A device. Small to pass about: it says which one, and the world holds it.
#[derive(Clone, Copy, Debug)]
pub struct Machine {
    place: Place,
    pub(crate) at: usize,
}

impl Machine {
    pub(crate) fn new(place: Place, at: usize) -> Self {
        Self { place, at }
    }

    fn here(&self) -> Here {
        Here::new(self.place, self.at)
    }

    /// The one profile the device has.
    pub fn profile(&self) -> Vec<u8> {
        self.place.with(|inside| inside.devices[self.at].profile())
    }

    /// The agent's chat as an app on this device names it.
    pub fn chat(&self, agent: &AgentKey) -> ChatId {
        ChatId {
            profile: self.profile(),
            agent: agent.clone(),
        }
    }

    /// Starts an agent called `name`, with nothing said to it yet.
    pub fn agent(&self, name: &str) -> AgentKey {
        self.agent_in(name, "~")
    }

    /// The same, working in `folder`.
    pub fn agent_in(&self, name: &str, folder: &str) -> AgentKey {
        self.start_agent(wire::CreateAgentRequest {
            name: Some(name.to_owned()),
            folder: folder.to_owned(),
            provider: "claude".to_owned(),
            ..wire::CreateAgentRequest::default()
        })
    }

    /// Somebody at this device starts the agent `request` asks for.
    pub fn start_agent(&self, request: wire::CreateAgentRequest) -> AgentKey {
        let here = self.here();
        let made = self.place.finish(create::create(&here, &person(), request));
        let made = made.unwrap_or_else(|error| panic!("the agent starts: {}", error.message));
        self.place.settle();
        AgentKey {
            host: made.host_id,
            agent: made.agent_id,
        }
    }

    /// Somebody at this device says this to the agent, with no app open.
    pub fn say(&self, agent: &AgentKey, text: &str) {
        let here = self.here();
        let id = here.new_id().as_bytes().to_vec();
        let request = wire::SendInputRequest {
            agent_id: agent.agent.clone(),
            input: Some(models::net::prompt(&id, text)),
        };
        let verdict = self.place.finish(relay::send_input(&here, &person(), &request));
        let verdict = verdict.unwrap_or_else(|error| panic!("it is said: {}", error.message));
        assert!(
            matches!(verdict.result, Some(wire::send_input_response::Result::Accepted(_))),
            "{verdict:?}"
        );
    }

    /// Somebody at this device deletes the agent.
    pub fn delete(&self, agent: &AgentKey) {
        let here = self.here();
        let request = wire::DeleteAgentRequest {
            agent_id: agent.agent.clone(),
            ..wire::DeleteAgentRequest::default()
        };
        let gone = self.place.finish(own_agents::delete(&here, &person(), request));
        gone.unwrap_or_else(|error| panic!("the agent is deleted: {}", error.message));
        self.place.settle();
    }

    /// What the agent is called on this device.
    pub fn name_of(&self, agent: &AgentKey) -> String {
        let rows = self.store(|store| store.agents().expect("the store reads"));
        let mut rows = rows.into_iter();
        let row = rows.find(|row| row.agent.agent == agent.agent);
        row.expect("the agent is there").name
    }

    /// The agent says this and ends its turn: the one under way, or one it
    /// starts by itself.
    pub fn agent_says(&self, agent: &AgentKey, text: &str) {
        let chunks = vec![text.to_owned()];
        self.agent_does(agent, &[Step::Text { chunks }, Step::TurnEnd]);
    }

    /// The agent's provider goes on to `steps`.
    pub fn agent_does(&self, agent: &AgentKey, steps: &[Step]) {
        self.place.with(|inside| {
            assert_eq!(
                agent.host, inside.devices[self.at].shell.id.0,
                "the agent runs on another device"
            );
            let id = AgentId::from_slice(&agent.agent).expect("an agent's id");
            inside.net.go_on(id, steps);
        });
    }

    /// Reads what the device's store holds.
    pub fn store<R>(&self, read: impl FnOnce(&Sqlite) -> R) -> R {
        self.place
            .with(|inside| inside.net.read_held(self.at, read))
    }

    /// The agents that run or ran on this device, oldest first.
    pub fn agents(&self) -> Vec<AgentKey> {
        let own = self.place.with(|inside| inside.devices[self.at].shell.id.0);
        let mut rows: Vec<AgentRow> = self.store(|store| store.agents().expect("the store reads"));
        rows.retain(|row| row.agent.host == own);
        rows.sort_by_key(|row| row.created_at_ms);
        rows.into_iter()
            .map(|row| AgentKey {
                host: row.agent.host,
                agent: row.agent.agent,
            })
            .collect()
    }

    /// What people have said to the agent, oldest first, as its device
    /// holds it.
    pub fn prompts_of(&self, agent: &AgentKey) -> Vec<String> {
        let key = store::AgentKey::new(agent.host.clone(), agent.agent.clone());
        let items = self.store(|store| store.last_n(&key, MOST_ITEMS).expect("the store reads"));
        items
            .into_iter()
            .filter(|item| item.from_person)
            .map(|item| item.text)
            .collect()
    }
}

/// Who uses every app here: the person whose devices these are.
pub(crate) fn person() -> Caller {
    Caller::person_here(Surface::Mac)
}
