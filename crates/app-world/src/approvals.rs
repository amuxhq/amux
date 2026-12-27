//! What waits for its person because it takes a key: a test says what does,
//! on an agent's row or in a terminal of the device, and an answer changes
//! that as a real host's would. Nothing is asked of any website and nothing
//! is run.

use app_core::approvals::{Answer, Answered};
use daemon_core::payload::ClientRequest;
use node::handle::Host as _;
use node::{Caller, approvals};
use wire::approval_request::Wants;
use wire::{
    AgentApprovals, AnswerApprovalResponse, ApprovalRequest, OpenWebsite, StopApprovalsRequest,
    StopApprovalsResponse,
};

use crate::here::Here;

/// Requests of the made-up kind, for an agent that looks into why a shop is
/// slow.
pub mod shown {
    use wire::approval_request::{From, Wants};
    use wire::{ApprovalRequest, FromAgent, HttpHeader, RequestEffect, UseWebsite, WantedSecret};

    /// What the agent was asked to do, and what it says before it asks.
    pub const TASK: &str = "The shop has been slow since this morning. Find out why.";
    pub const SAYS: &str = "Nothing in the code changed since Thursday, and the slow pages are all \
                            on one server. I’ll look at how busy it is.";

    fn asks(number: u8, method: &str, url: &str, effect: RequestEffect) -> ApprovalRequest {
        let host = url.trim_start_matches("https://").split(['/', ':']).next();
        ApprovalRequest {
            request_id: vec![number; 16],
            from: Some(From::Agent(FromAgent {
                number: number.into(),
            })),
            wants: Some(Wants::Website(UseWebsite {
                host: host.unwrap_or_default().to_owned(),
                method: method.to_owned(),
                url: url.to_owned(),
                headers: vec![HttpHeader {
                    name: "Authorization".to_owned(),
                    value: "Bearer {{key}}".to_owned(),
                }],
                effect: effect as i32,
                ..UseWebsite::default()
            })),
            secrets: vec![WantedSecret {
                placeholder: "key".to_owned(),
                name: "Hetzner".to_owned(),
                get_it_at: "https://console.hetzner.cloud/projects".to_owned(),
                advice: "Security, API tokens. Read is enough".to_owned(),
            }],
            why: "To see why the server has been slow since 9:00".to_owned(),
            asked_at_ms: 1,
        }
    }

    pub fn reads(number: u8, url: &str) -> ApprovalRequest {
        asks(number, "GET", url, RequestEffect::Reads)
    }

    pub fn servers(number: u8) -> ApprovalRequest {
        reads(number, "https://api.hetzner.cloud/v1/servers")
    }

    pub fn restarts(number: u8) -> ApprovalRequest {
        let url = "https://api.hetzner.cloud/v1/servers/4711/actions/reboot";
        ApprovalRequest {
            why: "To clear the stuck backup".to_owned(),
            ..asks(number, "POST", url, RequestEffect::Changes)
        }
    }

    /// A change that says what it changes in its body.
    pub fn resizes(number: u8) -> ApprovalRequest {
        let url = "https://api.hetzner.cloud/v1/servers/4711/actions/change_type";
        let mut asks = asks(number, "POST", url, RequestEffect::Changes);
        if let Some(Wants::Website(website)) = &mut asks.wants {
            website.body =
                "{\n  \"server_type\": \"cpx31\",\n  \"upgrade_disk\": false\n}".to_owned();
        }
        ApprovalRequest {
            why: "To give the shop twice the memory".to_owned(),
            ..asks
        }
    }

    /// The key of one site, for another that only sounds like it.
    pub fn elsewhere(number: u8) -> ApprovalRequest {
        reads(number, "https://api.hetzner-metrics.com/v1/servers")
    }

    /// One that takes two keys, neither of which is saved.
    pub fn takes_two(number: u8) -> ApprovalRequest {
        let secret = |placeholder: &str, name: &str| WantedSecret {
            placeholder: placeholder.to_owned(),
            name: name.to_owned(),
            get_it_at: "https://app.datadoghq.eu/organization-settings".to_owned(),
            ..WantedSecret::default()
        };
        ApprovalRequest {
            secrets: vec![
                secret("api", "Datadog API key"),
                secret("app", "Datadog application key"),
            ],
            ..reads(
                number,
                "https://api.datadoghq.eu/api/v1/query?query=avg:system.load.1",
            )
        }
    }
}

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
    let (mut taken, mut gone) = (false, None);
    for one in &answer.requests {
        match answer_one(here, one).await {
            Ok(()) => taken = true,
            Err(why) if why.code() == wire::ErrorCode::NotFound => gone = Some(why),
            Err(why) => return Err(why),
        }
    }
    if let Some(why) = gone.filter(|_| !taken) {
        return Err(why);
    }
    here.shell.approvals.borrow_mut().answered.push(answer);
    Ok(AnswerApprovalResponse {})
}

async fn answer_one(here: &Here, answer: &Answered) -> Result<(), wire::Error> {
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
        return Ok(());
    }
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
    write(here, &agent, asked).await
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
