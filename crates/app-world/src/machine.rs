//! A device in a world, as a test uses it: what is on it, and what its
//! agents do.

use app_core::kit::ChatId;
use daemon_core::AgentId;
use daemon_core::payload::{ClientRequest, Status};
use models::net::{Step, agent_spec, create};
use store::{AgentRow, Sqlite};
use ui_state::AgentKey;

use crate::Place;

/// How long an agent outlives its daemon.
const GRACE_MS: u32 = 60_000;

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

    /// The one profile the device has.
    pub fn profile(&self) -> Vec<u8> {
        self.place.with(|inside| inside.devices[self.at].profile())
    }

    /// The device as others know it.
    pub fn host_id(&self) -> Vec<u8> {
        self.place
            .with(|inside| inside.devices[self.at].id.0.to_vec())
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
        let (key, call) = self.place.with(|inside| {
            let device = &inside.devices[self.at];
            let folder = device.home().display().to_string();
            let host = device.id.0.to_vec();
            let agent = AgentId(inside.rng.bytes());
            inside.net.add_agent(agent, name, &[]);
            let now = inside.net.now_ms();
            let spec = agent_spec(agent, &folder, None, None, GRACE_MS, now);
            let call = inside.net.client_call(self.at, create(name, spec));
            inside.heard_net();
            let agent = agent.0.to_vec();
            (AgentKey { host, agent }, call)
        });
        self.place.settle();
        let client = self
            .place
            .with(|inside| inside.net.take_client(self.at, call));
        let client = client.expect("the call is there");
        assert_eq!(client.ended(), Some(&Status::Ok), "{name} starts");
        key
    }

    /// Somebody at this device deletes the agent.
    pub fn delete(&self, agent: &AgentKey) {
        let call = self.place.with(|inside| {
            let delete = ClientRequest::DeleteAgent {
                agent: AgentId::from_slice(&agent.agent).expect("an agent's id"),
                discard: true,
            };
            let call = inside.net.client_call(self.at, delete);
            inside.heard_net();
            call
        });
        self.place.settle();
        let client = self
            .place
            .with(|inside| inside.net.take_client(self.at, call));
        let client = client.expect("the call is there");
        assert_eq!(client.ended(), Some(&Status::Ok), "the agent is deleted");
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
                agent.host, inside.devices[self.at].id.0,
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
        let own = self.place.with(|inside| inside.devices[self.at].id.0);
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
