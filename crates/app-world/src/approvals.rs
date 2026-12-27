//! What waits for its person because it takes a key: a test says what does,
//! on an agent's row or in a terminal of the device, and an answer changes
//! that as a real host's would. Nothing is asked of any website and nothing
//! is run.

use app_core::approvals::Answer;
use daemon_core::payload::ClientRequest;
use node::handle::Host as _;
use node::{Caller, approvals};
use wire::approval_request::Wants;
use wire::{
    AgentApprovals, AnswerApprovalResponse, ApprovalRequest, OpenWebsite, StopApprovalsRequest,
    StopApprovalsResponse,
};

use crate::here::Here;

/// What waits on one device, but for what its agents' rows say.
#[derive(Default)]
pub struct Approvals {
    pub in_terminals: Vec<ApprovalRequest>,
    pub answered: Vec<Answer>,
}

fn nothing_waits() -> wire::Error {
    let words = "it was answered or taken back already";
    wire::Error::new(wire::ErrorCode::NotFound, words)
}

/// Writes what the agent asked for on its row.
pub(crate) async fn write(
    here: &Here,
    agent: &[u8],
    approvals: AgentApprovals,
) -> Result<(), wire::Error> {
    let agent = daemon_core::AgentId::from_slice(agent).expect("an agent's id");
    let request = ClientRequest::SetApprovals { agent, approvals };
    let written = here.ask(request).await;
    let failed = |error| wire::Error::new(wire::ErrorCode::Internal, format!("{error:?}"));
    written.map(drop).map_err(failed)
}

/// What this device's own agents asked for, by agent.
fn asked(here: &Here) -> Vec<(Vec<u8>, AgentApprovals)> {
    let rows = here.look(|inside| inside.net.read_held(here.at, |store| store.agents()));
    let rows = rows.expect("the store reads").into_iter();
    let own = rows.filter(|row| row.agent.host == here.shell.id.0);
    own.filter_map(|row| Some((row.agent.agent, row.approvals?)))
        .collect()
}

pub(crate) async fn answer(
    here: &Here,
    who: &Caller,
    answer: Answer,
) -> Result<AnswerApprovalResponse, wire::Error> {
    approvals::decides(who)?;
    let is_it = |one: &ApprovalRequest| one.request_id == answer.request_id;
    let in_terminal = {
        let mut kept = here.shell.approvals.borrow_mut();
        let before = kept.in_terminals.len();
        kept.in_terminals.retain(|one| !is_it(one));
        kept.in_terminals.len() < before
    };
    if in_terminal {
        here.shell.moved.set(true);
        here.act(|inside| inside.say_entries());
    } else {
        let mut asked = asked(here).into_iter();
        let found = asked.find(|(_, asked)| asked.waiting.iter().any(is_it));
        let (agent, mut asked) = found.ok_or_else(nothing_waits)?;
        let at = asked.waiting.iter().position(is_it);
        let request = asked.waiting.remove(at.expect("it was just found"));
        if answer.allowed.is_some()
            && let Some(Wants::Website(website)) = request.wants
        {
            asked.reading.retain(|open| open.host != website.host);
            asked.reading.push(OpenWebsite {
                host: website.host,
                secrets: request.secrets.into_iter().map(|one| one.name).collect(),
            });
        }
        write(here, &agent, asked).await?;
    }
    here.shell.approvals.borrow_mut().answered.push(answer);
    Ok(AnswerApprovalResponse {})
}

pub(crate) async fn stop(
    here: &Here,
    who: &Caller,
    request: StopApprovalsRequest,
) -> Result<StopApprovalsResponse, wire::Error> {
    approvals::decides(who)?;
    let mut all = asked(here).into_iter();
    if let Some((agent, asked)) = all.find(|(agent, _)| *agent == request.agent_id) {
        let doing = asked.doing;
        let left = AgentApprovals {
            doing,
            ..AgentApprovals::default()
        };
        write(here, &agent, left).await?;
    }
    Ok(StopApprovalsResponse {})
}
