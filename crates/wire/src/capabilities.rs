//! What each kind of agent can do, for the kinds whose every agent can do
//! the same: Claude and Codex. An ACP agent's depend on what its
//! program says at `initialize` and on its known ways, so its interpreter
//! and its host's catalogue helper fill them ([`AgentCapabilities::acp`]).
//!
//! These live beside the wire rather than in each interpreter because a
//! host's daemon says them for the providers it offers, and the daemon
//! links no interpreter.

use crate::AgentCapabilities;

impl AgentCapabilities {
    /// Claude Code behind amux's chat: it stops one job by its
    /// id and takes a message into its running turn.
    pub fn claude() -> Self {
        Self {
            stops_job: true,
            resumable: true,
            sends_now: true,
            images: true,
            passes_unknown_commands: true,
            forks: true,
            // Claude holds plan in its permission mode.
            permission_ends_plan: true,
        }
    }

    /// Codex's app server. It steers a running turn and stops one job, and
    /// refuses a slash command it does not list.
    pub fn codex() -> Self {
        Self {
            stops_job: true,
            resumable: true,
            sends_now: true,
            images: true,
            passes_unknown_commands: false,
            forks: true,
            // Codex's collaboration mode is apart from its sandbox.
            permission_ends_plan: false,
        }
    }

    /// What every agent of `kind` can do, for the kinds whose agents are
    /// all alike: Claude and Codex. None for an ACP agent, whose
    /// interpreter says it from its program's handshake.
    pub fn fixed(kind: crate::Kind) -> Option<Self> {
        match kind {
            crate::Kind::Claude => Some(Self::claude()),
            crate::Kind::Codex => Some(Self::codex()),
            crate::Kind::Acp | crate::Kind::Unspecified => None,
        }
    }

    /// An ACP agent: `resumable` when its `initialize` answer offered to
    /// resume or load a session (unknown counts as no), `images` when its
    /// prompt capabilities take them, and `sends_now` only for an agent
    /// known to fold a prompt into its running turn. ACP has no input that stops one job, and a prompt's slash
    /// command is the agent's to read. It forks only where its `initialize` answer offered
    /// `session/fork`, which the caller says by setting `forks`.
    pub fn acp(resumable: bool, images: bool, sends_now: bool) -> Self {
        Self {
            stops_job: false,
            resumable,
            sends_now,
            images,
            passes_unknown_commands: true,
            forks: false,
            // Where plan shares the agent's one ACP mode with its
            // permission, its interpreter says so.
            permission_ends_plan: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;

    /// An ACP agent whose program has said nothing can do only what every
    /// ACP agent can.
    #[test]
    fn an_acp_agent_that_said_nothing_can_do_the_least() {
        let unknown = AgentCapabilities::acp(false, false, false);
        assert!(!unknown.resumable && !unknown.images && !unknown.sends_now && !unknown.forks);
        assert!(unknown.passes_unknown_commands);
    }

    /// Every platform amux is tested on names itself.
    #[test]
    fn here_is_named_where_tests_run() {
        assert_ne!(Platform::here(), Platform::Unspecified);
    }
}
