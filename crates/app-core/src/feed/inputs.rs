//! A person's acts on a chat in each kind's own arm. The acts are the same
//! on every kind; which message carries them is the kind's. Pure, so every
//! client builds them the same way, the browser extension's too; the
//! caller gives each its id.

use wire::{
    ClaudeInput, CodexInput, CreateAgentRequest, Interrupt, Kind, KindInput, PromptInput,
    SendQueuedNow, StopJob, WithdrawQueued, claude_input, codex_input,
};

/// One act, before it is put in a kind's arm.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Prompt(PromptInput),
    Withdraw(WithdrawQueued),
    SendNow(SendQueuedNow),
    Interrupt,
    StopJob(StopJob),
}

/// The act in the kind's arm; None for an agent of no kind.
/// Whether an act is offered at all is the agent's capabilities' to say,
/// never the kind's.
pub fn act_input(kind: Kind, act: Act) -> Option<KindInput> {
    let of = match kind {
        Kind::Claude => KindInput::Claude(ClaudeInput {
            of: Some(match act {
                Act::Prompt(prompt) => claude_input::Of::Prompt(prompt),
                Act::Withdraw(withdraw) => claude_input::Of::Withdraw(withdraw),
                Act::SendNow(now) => claude_input::Of::SendNow(now),
                Act::Interrupt => claude_input::Of::Interrupt(Interrupt {}),
                Act::StopJob(stop) => claude_input::Of::StopJob(stop),
            }),
        }),
        Kind::Codex => KindInput::Codex(CodexInput {
            of: Some(match act {
                Act::Prompt(prompt) => codex_input::Of::Prompt(prompt),
                Act::Withdraw(withdraw) => codex_input::Of::Withdraw(withdraw),
                Act::SendNow(now) => codex_input::Of::SendNow(now),
                Act::Interrupt => codex_input::Of::Interrupt(Interrupt {}),
                Act::StopJob(stop) => codex_input::Of::StopJob(stop),
            }),
        }),
        Kind::Acp => KindInput::Acp(wire::AcpInput {
            of: Some(match act {
                Act::Prompt(prompt) => wire::acp_input::Of::Prompt(prompt),
                Act::Withdraw(withdraw) => wire::acp_input::Of::Withdraw(withdraw),
                Act::SendNow(now) => wire::acp_input::Of::SendNow(now),
                Act::Interrupt => wire::acp_input::Of::Interrupt(Interrupt {}),
                Act::StopJob(stop) => wire::acp_input::Of::StopJob(stop),
            }),
        }),
        Kind::Unspecified => return None,
    };
    Some(of)
}

/// A new agent's create request: its provider and what was chosen for it;
/// its host picks the kind from the provider. The caller fills in where
/// and what else.
pub fn create_request(
    provider: &str,
    chosen: &crate::settings::choices::NewAgentChoices,
) -> CreateAgentRequest {
    CreateAgentRequest {
        provider: provider.to_owned(),
        settings: Some(wire::AgentSettings {
            model: chosen.model.clone(),
            effort: chosen.effort.clone(),
            permission: chosen.permission.clone(),
            mode: chosen.mode.clone(),
        }),
        ..CreateAgentRequest::default()
    }
}
