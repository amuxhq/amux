//! What an agent's provider says of itself between the steps of its script,
//! and what it has been told.

use daemon_core::AgentId;
use prost::Message;
use serde_json::{Value, json};
use ui_state::AgentKey;

use crate::Machine;

impl Machine {
    /// The agent asks this, and waits. `key` is what an answer names.
    pub fn agent_asks(&self, agent: &AgentKey, key: &str, ask: wire::claude_ask::Body) {
        let ask = wire::ClaudeAsk {
            body: Some(ask),
            ..Default::default()
        };
        self.says(
            agent,
            json!({ "type": "ask", "id": key, "body": hex(&ask) }),
        );
    }

    /// The same of a Codex agent.
    pub fn codex_asks(&self, agent: &AgentKey, key: &str, ask: wire::codex_ask::Body) {
        let ask = wire::CodexAsk {
            body: Some(ask),
            ..Default::default()
        };
        self.says(
            agent,
            json!({ "type": "ask", "id": key, "codex": hex(&ask) }),
        );
    }

    /// The agent asks something this version has no word for.
    pub fn agent_asks_the_unknown(&self, agent: &AgentKey, key: &str) {
        let ask = wire::ClaudeAsk::default();
        self.says(
            agent,
            json!({ "type": "ask", "id": key, "body": hex(&ask) }),
        );
    }

    /// The agent called a tool, and this is all there is to say of it.
    pub fn agent_called(&self, agent: &AgentKey, key: &str, call: &wire::ClaudeToolCall) {
        self.says(
            agent,
            json!({ "type": "tool", "id": key, "name": call.name }),
        );
        let body = hex(call);
        self.says(
            agent,
            json!({ "type": "tool_result", "id": key, "body": body }),
        );
    }

    /// The agent no longer asks it, whatever anybody answered.
    pub fn agent_stops_asking(&self, agent: &AgentKey, key: &str) {
        self.says(agent, json!({ "type": "ask_closed", "id": key }));
    }

    /// How the agent is set up, what it runs in the background, its tool
    /// servers and its tasks: all of it, each time.
    pub fn agent_stands(&self, agent: &AgentKey, stands: &wire::Snapshot) {
        self.says(agent, json!({ "type": "stands", "snapshot": hex(stands) }));
    }

    /// The same of a subagent that runs inside it, by the agent's own name
    /// for it.
    pub fn stands_inside(&self, agent: &AgentKey, child: &str, stands: &wire::Snapshot) {
        self.says(
            agent,
            json!({ "type": "stands", "child": child, "snapshot": hex(stands) }),
        );
    }

    /// What the agent offers to be set to.
    pub fn agent_offers(&self, agent: &AgentKey, offers: &wire::Catalogue) {
        self.says(agent, json!({ "type": "offers", "catalogue": hex(offers) }));
    }

    /// The agent runs on this model from here on.
    pub fn agent_runs_on(&self, agent: &AgentKey, model: &str) {
        self.says(agent, json!({ "type": "model", "model": model }));
    }

    /// The agent's provider names the conversation, which is what shows of
    /// an agent nobody named.
    pub fn agent_titles(&self, agent: &AgentKey, title: &str) {
        self.says(agent, json!({ "type": "title", "title": title }));
    }

    /// The agent starts a subagent that runs inside it, with a chat of its
    /// own. `child` is the agent's own name for it.
    pub fn starts_inside(&self, agent: &AgentKey, child: &str) -> AgentKey {
        let before = self.agents();
        self.says(
            agent,
            json!({ "type": "sub_start", "child": child, "title": child }),
        );
        let mut now = self.agents().into_iter();
        now.find(|one| !before.contains(one))
            .expect("it has a chat of its own")
    }

    /// The same, started by a call of the agent's that stays in its chat
    /// and leads to the one inside.
    pub fn calls_inside(&self, agent: &AgentKey, child: &str) -> AgentKey {
        let call = json!({ "type": "tool", "id": child, "name": "Agent", "child": child });
        self.says(agent, call);
        self.starts_inside(agent, child)
    }

    /// The one inside asks leave to run something, and waits.
    pub fn asks_inside(&self, agent: &AgentKey, child: &str, key: &str) {
        self.says(
            agent,
            json!({ "type": "sub_ask", "child": child, "id": key, "tool_name": "Bash" }),
        );
    }

    /// The one inside is done.
    pub fn ends_inside(&self, agent: &AgentKey, child: &str) {
        self.says(agent, json!({ "type": "sub_end", "child": child }));
    }

    /// The agent's provider says `fact`, as `interpret::testkind` lists
    /// them.
    pub fn says(&self, agent: &AgentKey, fact: Value) {
        self.with(|inside| inside.net.provider_says(id(agent), &fact));
        self.place.settle();
    }

    /// What people have had the agent do besides read a message, oldest
    /// first: their answers, their settings and the jobs they stopped.
    pub fn asked_of(&self, agent: &AgentKey) -> Vec<wire::claude_input::Of> {
        let written = self.with(|inside| {
            let new = inside.net.take_written();
            inside.written.extend(new);
            inside.written.clone()
        });
        let theirs = written.iter().filter(|(to, _)| *to == id(agent));
        theirs
            .filter_map(|(_, bytes)| {
                let written: Value = serde_json::from_slice(bytes).ok()?;
                let input = interpret::from_hex(written["input"].as_str()?).ok()?;
                wire::ClaudeInput::decode(input.as_slice()).ok()?.of
            })
            .collect()
    }
}

fn id(agent: &AgentKey) -> AgentId {
    AgentId::from_slice(&agent.agent).expect("an agent's id")
}

pub(crate) fn hex(message: &impl Message) -> String {
    interpret::to_hex(&message.encode_to_vec())
}
