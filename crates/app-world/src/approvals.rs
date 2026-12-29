//! What waits for its person because it takes a key: a test says what does,
//! on an agent's row or in a terminal of the device, and an answer changes
//! that as a real host's would. Nothing is asked of any website and nothing
//! is run.

use app_core::approvals::{Answer, Answered};
use daemon_core::payload::ClientRequest;
use node::handle::Host as _;
use node::{Caller, approvals};
use serde_json::json;
use ui_state::AgentKey;
use wire::approval_request::Wants;
use wire::{
    AgentApprovals, AnswerApprovalResponse, ApprovalRequest, OpenWebsite, StopApprovalsRequest,
    StopApprovalsResponse,
};

use crate::Machine;
use crate::here::Here;

/// Requests of the made-up kind, for an agent that looks into why a shop is
/// slow.
pub mod shown {
    use ui_state::AgentKey;
    use wire::approval_request::{From, Wants};
    use wire::{
        ApprovalEnd, ApprovalRequest, FromAgent, GiveSecret, HttpHeader, NewSecret, RequestEffect,
        RunCommand, UseWebsite, WantedSecret,
    };

    use crate::{Machine, Step};

    /// What the agent was asked to do, and what it says before it asks.
    pub const TASK: &str = "The shop has been slow since this morning. Find out why.";
    pub const SAYS: &str = "Nothing in the code changed since Thursday, and the slow pages are all \
                            on one server. I’ll look at how busy it is.";

    /// The person allowed reading there, and the agent is at it.
    pub fn reads_there(at: Machine, agent: &AgentKey) {
        let first = servers(1);
        at.tells_what_came(agent, &first, ApprovalEnd::Allowed, true, &allowed(1));
        let says = |words: &str| {
            let chunks = vec![words.to_owned()];
            at.agent_does(agent, &[Step::Text { chunks }]);
        };
        says(LOOKS);
        for request in more() {
            at.asks_with_a_key(agent, &request, ANSWER);
        }
        says(SEES);
    }

    /// It is done with it.
    pub fn is_done(at: Machine, agent: &AgentKey) {
        at.agent_says(agent, FOUND);
        at.approvals(agent, |asked| asked.reading.clear());
    }

    const LOOKS: &str = "I can see the server now. I’ll read how busy it has been.";
    const SEES: &str = "The processor is idle, but the disk has been at its limit since 9:02. I’m \
                        checking what it was copying.";

    /// What it makes of what it read.
    pub const FOUND: &str = "The nightly backup overran, and holds the disk at its limit.";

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
                description: "Read-only key for the shop’s servers".to_owned(),
                new: None,
                ..WantedSecret::default()
            }],
            why: "To see why the server has been slow since 9:00".to_owned(),
            asked_at_ms: 1,
        }
    }

    /// The same request with a key that nobody saved.
    pub fn with_a_new_key(mut request: ApprovalRequest) -> ApprovalRequest {
        request.secrets[0].new = Some(NewSecret {
            get_it_at: "https://console.hetzner.cloud/projects".to_owned(),
            advice: "Security, API tokens. Read is enough".to_owned(),
        });
        request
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

    /// A command that takes the key of the same service, run as it always is.
    pub fn deploys(number: u8) -> ApprovalRequest {
        let words = ["hcloud", "server", "change-type", "shop-1", "cpx31"];
        ApprovalRequest {
            wants: Some(Wants::Run(RunCommand {
                command: words.map(str::to_owned).to_vec(),
                folder: "/home/jo/shop".to_owned(),
                ..RunCommand::default()
            })),
            secrets: vec![WantedSecret {
                placeholder: "HCLOUD_TOKEN".to_owned(),
                give: GiveSecret::Variable.into(),
                ..servers(number).secrets.remove(0)
            }],
            why: "To give the shop twice the memory".to_owned(),
            ..servers(number)
        }
    }

    /// The command run in `shop`, a folder that is there.
    pub fn in_shop(mut request: ApprovalRequest, shop: &std::path::Path) -> ApprovalRequest {
        if let Some(Wants::Run(run)) = &mut request.wants {
            let script = run.script.iter_mut().map(|script| &mut script.path);
            for path in [&mut run.folder, &mut run.program]
                .into_iter()
                .chain(script)
            {
                *path = path.replace("/home/jo/shop", &shop.to_string_lossy());
            }
        }
        request
    }

    /// The project's own file that a command names, as it stands there.
    pub fn script(standing: wire::ScriptStanding) -> wire::ProjectScript {
        wire::ProjectScript {
            path: "/home/jo/shop/scripts/deploy.sh".to_owned(),
            standing: standing.into(),
        }
    }

    /// One with something to look at in its every line: it runs a script of the
    /// project's, which was changed there.
    pub fn runs_a_script(number: u8) -> ApprovalRequest {
        let mut asks = deploys(number);
        if let Some(Wants::Run(run)) = &mut asks.wants {
            run.command = ["./scripts/deploy.sh", "--note", "It's quicker"]
                .map(str::to_owned)
                .to_vec();
            run.env = [("REGION".to_owned(), "fsn1".to_owned())].into();
            run.program = "/home/jo/shop/scripts/deploy.sh".to_owned();
            run.script = Some(script(wire::ScriptStanding::Changed));
        }
        asks.secrets[0].give = GiveSecret::File.into();
        asks.why = "To put the backup fix on the server".to_owned();
        asks
    }

    /// How that command ended, as its agent is told it.
    pub const RAN: &str =
        "It ended with exit code 0, after 41 s.\n\nServer 4711 changed to type cpx31";

    /// The same with what comes before it.
    pub fn ran(number: u8) -> String {
        format!("Your person allowed request {number}. amux ran it once:\n\n{RAN}")
    }

    /// What such a host says.
    pub const ANSWER: &str = "HTTP 200 OK\ncontent-type: application/json\n\n{\n  \"servers\": [\n    \
                              { \"id\": 4711, \"name\": \"shop-1\", \"status\": \"running\" }\n  ]\n}";

    /// The same as the agent is told it, once its person said yes.
    pub fn allowed(number: u8) -> String {
        format!("Your person allowed request {number}. amux made it once:\n\n{ANSWER}")
    }

    /// What the agent reads there next.
    pub fn more() -> [ApprovalRequest; 3] {
        let metrics = "https://api.hetzner.cloud/v1/servers/4711/metrics?type=";
        [
            servers(2),
            reads(3, &format!("{metrics}cpu")),
            reads(4, &format!("{metrics}disk")),
        ]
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
            description: "For the shop’s metrics".to_owned(),
            new: Some(NewSecret {
                get_it_at: "https://app.datadoghq.eu/organization-settings".to_owned(),
                ..NewSecret::default()
            }),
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
    /// The next answer is refused with these words.
    pub refuses: Option<String>,
}

fn nothing_waits() -> wire::Error {
    let words = "it was answered or taken back already";
    wire::Error::new(wire::ErrorCode::NotFound, words)
}

/// Has the agent say that this is what it asked for.
fn says(here: &Here, agent: &[u8], approvals: &AgentApprovals) {
    let agent = daemon_core::AgentId::from_slice(agent).expect("an agent's id");
    let fact = json!({ "type": "approvals", "approvals": crate::says::hex(approvals) });
    here.act(|inside| inside.net.provider_says(agent, &fact));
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
    if let Some(words) = here.shell.approvals.borrow_mut().refuses.take() {
        return Err(wire::Error::new(wire::ErrorCode::Unavailable, words));
    }
    let (mut taken, mut gone) = (false, None);
    let mut asked = asked(here);
    let before = asked.clone();
    for one in &answer.requests {
        match answer_one(here, &mut asked, one) {
            Ok(()) => taken = true,
            Err(why) if why.code() == wire::ErrorCode::NotFound => gone = Some(why),
            Err(why) => return Err(why),
        }
    }
    for ((agent, asked), (_, before)) in asked.iter().zip(&before) {
        if asked != before {
            says(here, agent, asked);
        }
    }
    if let Some(why) = gone.filter(|_| !taken) {
        return Err(why);
    }
    here.shell.approvals.borrow_mut().answered.push(answer);
    Ok(AnswerApprovalResponse {})
}

fn answer_one(
    here: &Here,
    asked: &mut [(Vec<u8>, AgentApprovals)],
    answer: &Answered,
) -> Result<(), wire::Error> {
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
    let mut asked = asked.iter_mut().map(|(_, asked)| asked);
    let found = asked.find(|asked| asked.waiting.iter().any(is_it));
    let asked = found.ok_or_else(nothing_waits)?;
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
    Ok(())
}

pub(crate) async fn stop(
    here: &Here,
    who: &Caller,
    request: StopApprovalsRequest,
) -> Result<StopApprovalsResponse, wire::Error> {
    approvals::decides(who)?;
    let mut all = asked(here).into_iter();
    if let Some((agent, asked)) = all.find(|(agent, _)| *agent == request.agent_id) {
        let left = AgentApprovals {
            waiting: Vec::new(),
            reading: Vec::new(),
            ..asked
        };
        says(here, &agent, &left);
    }
    Ok(StopApprovalsResponse {})
}

/// A secret as the agent names it to its tool.
fn named(one: &wire::WantedSecret) -> serde_json::Value {
    match &one.new {
        None => json!({ "saved": one.name }),
        Some(_) => json!({ "new": { "name": one.name, "description": one.description } }),
    }
}

impl Machine {
    /// The agent makes `request`, which takes a key, and its tool answers
    /// this.
    pub fn asks_with_a_key(&self, agent: &AgentKey, request: &ApprovalRequest, answer: &str) {
        let secrets = request.secrets.iter();
        let secrets = secrets.map(|one| (one.placeholder.clone(), named(one)));
        let mut secrets: serde_json::Map<_, _> = secrets.collect();
        let (tool, input) = match request.wants.as_ref().expect("it wants something") {
            Wants::Website(website) => {
                let headers = website.headers.iter();
                let headers = headers.map(|one| (one.name.clone(), json!(one.value)));
                let input = json!({
                    "secrets": secrets,
                    "method": website.method,
                    "url": website.url,
                    "headers": headers.collect::<serde_json::Map<_, _>>(),
                    "why": request.why,
                });
                (wire::REQUEST_WITH_SECRET_TOOL, input)
            }
            Wants::Run(run) => {
                for (variable, secret) in &mut secrets {
                    secret["env"] = json!(variable);
                }
                let input = json!({
                    "secrets": secrets,
                    "command": run.command,
                    "env": run.env,
                    "why": request.why,
                });
                (wire::RUN_WITH_SECRET_TOOL, input)
            }
        };
        let other = wire::OtherToolInput {
            json: input.to_string().into_bytes(),
        };
        let call = wire::ClaudeToolCall {
            server: wire::AMUX_TOOL_SERVER.to_owned(),
            name: tool.to_owned(),
            state: wire::ToolState::Succeeded as i32,
            input: Some(wire::ClaudeToolInput {
                of: Some(wire::claude_tool_input::Of::Other(other)),
                ..Default::default()
            }),
            outcome_text: answer.to_owned(),
            ..Default::default()
        };
        let key = format!("key-{}", crate::says::hex(request));
        self.agent_called(agent, &key, &call);
    }

    /// amux tells the agent what came of a request that waited. One that
    /// `opens` its website lets the agent read there from now on.
    pub fn tells_what_came(
        &self,
        agent: &AgentKey,
        request: &ApprovalRequest,
        end: wire::ApprovalEnd,
        opens: bool,
        text: &str,
    ) {
        let website = match &request.wants {
            Some(Wants::Website(website)) if opens => Some(website),
            _ => None,
        };
        let opened = website.map(|website| OpenWebsite {
            host: website.host.clone(),
            secrets: request.secrets.iter().map(|one| one.name.clone()).collect(),
        });
        self.approvals(agent, |asked| {
            asked
                .waiting
                .retain(|one| one.request_id != request.request_id);
            asked.reading.clear();
            asked.reading.extend(opened.clone());
        });
        let outcome = wire::ApprovalOutcome {
            text: text.to_owned(),
            request: Some(request.clone()),
            end: end as i32,
            opened,
        };
        let envelope = wire::Envelope {
            id: request.request_id.clone(),
            from: Some(wire::Sender {
                value: Some(wire::sender::Value::Agent(wire::AgentSender {
                    agent: None,
                    name: "amux".to_owned(),
                })),
            }),
            to: Some(wire::AgentRef {
                host_id: agent.host.clone(),
                agent_id: agent.agent.clone(),
            }),
            body: Some(wire::envelope::Body::Outcome(Box::new(outcome))),
        };
        let here = self.here();
        let told = here.ask(ClientRequest::SendMessage {
            envelope: Box::new(envelope),
        });
        let told = self.place.finish(told);
        told.unwrap_or_else(|error| panic!("the agent is told: {error:?}"));
        self.place.settle();
    }
}
