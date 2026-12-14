//! What the agent process tells an interpreter about the provider it has
//! just started, beyond the spec.

use serde::{Deserialize, Serialize};

use crate::{Channel, Fact};

/// What the agent process knows of this incarnation's provider that the
/// spec does not say and the interpreter needs to open the provider's
/// conversation: what is on disk in the agent's folder, and where that
/// folder is. It reaches the interpreter as a fact on the agent channel,
/// before anything the provider says, so a replay of the facts opens the
/// conversation the same way.
///
/// The interpreter opens Codex's thread and an ACP agent's session itself,
/// after the `initialize` the agent process sends. Claude's session is
/// named on its command line, so Claude's is told only `earlier_turns`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch {
    /// The provider's id for the conversation, as the last incarnation
    /// saved it; None in a first incarnation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    /// Folders beyond its working one the conversation may read: the
    /// agent's blob folder, where the files a person attaches are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    /// amux's tool server as the provider starts it, command and
    /// arguments, for a provider that is given it with its conversation;
    /// None without an install path to run it from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_server: Option<(String, Vec<String>)>,
    /// The turns of the chat from outside amux this first incarnation
    /// continues as a copy, oldest first, for Claude, which shows a program
    /// none of a conversation it reopens: what its chat opens with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_turns: Vec<PastTurn>,
}

/// A turn of a chat a person had in Claude Code: what they wrote and the
/// answer that ended it. Its steps, thinking and tool calls are not shown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastTurn {
    pub prompt: String,
    pub reply: String,
    pub started_at_ms: i64,
    pub ended_at_ms: i64,
}

#[derive(Serialize, Deserialize)]
struct Payload {
    launch: Launch,
}

impl Launch {
    /// The fact that tells the interpreter.
    pub fn fact(&self) -> Fact {
        Fact {
            channel: Channel::Agent,
            payload: serde_json::to_vec(&Payload {
                launch: self.clone(),
            })
            .expect("a launch serializes"),
        }
    }

    /// The launch a fact tells, if it tells one.
    pub(crate) fn of(fact: &Fact) -> Option<Self> {
        if fact.channel != Channel::Agent {
            return None;
        }
        serde_json::from_slice::<Payload>(&fact.payload)
            .ok()
            .map(|payload| payload.launch)
    }
}
