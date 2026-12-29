//! Agents on their way, from the press until their device has made them or
//! what was written for them is back.

use std::collections::BTreeMap;

use ui_state::AgentKey;
use wire::{CreateAgentRequest, CreateAgentResponse, ErrorCode};

use super::{NewAgent, NewAgentAct, NewAgentNews, NotMade, Page, Request, RunsIn, WhyNot};
use crate::Offer;
use crate::body::Chat;
use crate::composer::{accepted, show_prompt};
use crate::kit::{ChatId, Cx, Failure, Have, Outcome, ProfileId, Told};
use crate::message::Message;

#[derive(Debug)]
pub(super) struct Start {
    pub(super) agent: AgentKey,
    /// The page it was started from, with its message, which the agent has
    /// not taken before it is at work. One with files waits in the agent's
    /// composer for somewhere to store them.
    pub(super) page: Page,
    /// The first message's id, if there is one.
    pub(super) input: Option<Vec<u8>>,
    pub(super) request: Request,
    pub(super) stage: Stage,
    /// It was asked for before, and may have been made then.
    pub(super) again: bool,
}

#[derive(Debug)]
pub(super) enum Stage {
    Asking(Outcome<CreateAgentResponse>),
    /// A sandbox is asked of this device, which answers once it is written
    /// down there.
    AskingTask(Outcome<wire::StartTaskResponse>),
    /// The answer was lost. How many links to the device this app had read
    /// come up by then; None until the app has read its fleet, after a
    /// relaunch.
    Unknown {
        links: Option<u64>,
    },
    /// The agent is there, and its first message waits for its files.
    Made,
    /// It has all it needs, and gets ready: what it starts from may still
    /// turn out not to be there.
    GettingReady,
}

/// What is to be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    InFolder,
    InWorktree,
    /// Of a repository, on a provider.
    Task {
        repository: String,
        provider: Vec<u8>,
        /// Unattended, as nobody may be there to ask. The person's own pick
        /// comes first.
        permission: Option<String>,
        /// Who wrote the pull request it starts from, where they cannot push
        /// to the repository; empty where nobody could say.
        outside_author: Option<String>,
    },
}

impl NewAgent {
    /// What a press makes as the page stands.
    pub(super) fn kind(&self, profile: &ProfileId, told: &Told) -> Kind {
        let task = || {
            Some(Kind::Task {
                repository: self.repository(profile, told)?,
                provider: self.provider(profile, told)?,
                permission: self.chosen(RunsIn::NewSandbox).permission,
                outside_author: self.outside_author(),
            })
        };
        match self.place(profile, told) {
            RunsIn::Folder => Kind::InFolder,
            RunsIn::NewWorktree => Kind::InWorktree,
            RunsIn::NewSandbox => task().unwrap_or(Kind::InFolder),
        }
    }
}

impl Request {
    pub(super) fn agent(&self) -> &CreateAgentRequest {
        static NONE: std::sync::LazyLock<CreateAgentRequest> =
            std::sync::LazyLock::new(CreateAgentRequest::default);
        match self {
            Self::Agent(agent) => agent,
            Self::Task(task) => task.agent.as_ref().unwrap_or(&NONE),
        }
    }

    /// Asks for it, of the device `on` where it is not a sandbox.
    fn ask(&self, profile: &ProfileId, on: &[u8], cx: &mut Cx<'_>) -> Stage {
        match self {
            Self::Agent(agent) => Stage::Asking(
                cx.host(profile, on)
                    .change(CreateAgentRequest::clone(agent)),
            ),
            Self::Task(task) => {
                let task = wire::StartTaskRequest::clone(task);
                Stage::AskingTask(cx.profile(profile).change(task))
            }
        }
    }
}

/// A start nobody knows the fate of, as its chat says it.
#[derive(Clone, Debug, PartialEq)]
pub struct UnsureStart {
    pub try_again: Offer,
    pub take_back: Offer,
}

impl Start {
    pub(super) fn begin(
        profile: &ProfileId,
        mut page: Page,
        kind: Kind,
        sends: bool,
        chats: &mut BTreeMap<ChatId, Chat>,
        cx: &mut Cx<'_>,
    ) -> Self {
        page.why = None;
        page.unattached = None;
        page.gave_way = None;
        let message = (!page.message.is_blank()).then(|| page.message.take(cx));
        let sent = message.as_ref().filter(|_| sends);
        let with_files = sent.is_some_and(Message::holds_files);
        let before = page.again.take();
        let ask = |sandbox: Vec<u8>, agent: Vec<u8>, input: &Option<Vec<u8>>| {
            let prompt = sent.filter(|_| !with_files);
            page.request(sandbox, agent, &kind, prompt.zip(input.clone()))
        };
        // Asked for just as it was when nobody knew whether it was made, it
        // is the same agent, and its device makes it once.
        let same = before.filter(|before| {
            let agent = before.agent();
            let first = agent.initial_prompt.as_ref();
            let input = first.map(|first| first.input_id.clone());
            let sandbox = match before {
                Request::Agent(_) => Vec::new(),
                Request::Task(task) => task.sandbox_id.clone(),
            };
            *before == ask(sandbox, agent.agent_id.clone(), &input)
        });
        let again = same.is_some();
        let fresh = |cx: &mut Cx<'_>| {
            let agent = cx.new_id();
            let input = sent.map(|_| cx.new_id());
            let sandbox = match kind {
                Kind::Task { .. } => cx.new_id(),
                Kind::InFolder | Kind::InWorktree => Vec::new(),
            };
            (ask(sandbox, agent, &input), input)
        };
        let (request, input) = match same {
            Some(before) => {
                let first = before.agent().initial_prompt.as_ref();
                let input = first.map(|first| first.input_id.clone());
                let input = input.or_else(|| sent.map(|_| cx.new_id()));
                (before, input)
            }
            None => fresh(cx),
        };
        let agent = page.agent_of(&request);
        let stage = request.ask(profile, &agent.host, cx);
        let mut start = Self {
            agent,
            page,
            input,
            request,
            stage,
            again,
        };
        start.open(profile, message.unwrap_or_default(), chats, cx);
        start
    }

    /// Its row and its chat are there, the first message drawn as on its
    /// way.
    pub(super) fn open(
        &mut self,
        profile: &ProfileId,
        message: Message,
        chats: &mut BTreeMap<ChatId, Chat>,
        cx: &mut Cx<'_>,
    ) {
        let chat = self.chat(profile);
        let row = asked(&self.agent.host, self.request.agent(), cx.now);
        cx.begin_agent(&chat, row);
        let at = chats.entry(chat.clone()).or_default();
        match &self.input {
            Some(input) if message.holds_files() => {
                self.page.message = message.copied();
                at.composer.first(&chat, input.clone(), message, cx);
            }
            Some(input) => {
                show_prompt(&chat, input, message.prompt(), cx);
                self.page.message = message;
            }
            None if !message.is_blank() => at.composer.put_back(message),
            None => {}
        }
    }

    pub(super) fn chat(&self, profile: &ProfileId) -> ChatId {
        ChatId {
            profile: profile.clone(),
            agent: self.agent.clone(),
        }
    }

    pub(super) fn unsure(&self) -> bool {
        matches!(self.stage, Stage::Unknown { .. })
    }

    fn lost(&mut self, profile: &ProfileId, told: &Told) {
        self.stage = Stage::Unknown {
            links: self.links_now(profile, told),
        };
    }

    /// How many links to its device this app has read come up, once it has
    /// read its fleet.
    fn links_now(&self, profile: &ProfileId, told: &Told) -> Option<u64> {
        let Have::Have(fleet) = told.fleet(profile) else {
            return None;
        };
        Some(match self.request {
            Request::Agent(_) => fleet.links(&self.agent.host),
            // What was asked of this device is lost with the app's own link
            // to it, which lists everything afresh.
            Request::Task(_) => fleet.listings(),
        })
    }

    /// Whether its device lists the agent.
    fn listed(&self, profile: &ProfileId, told: &Told) -> bool {
        told.fleet_so_far(profile)
            .is_some_and(|fleet| fleet.listed(&self.agent).is_some())
    }

    /// Whether it has yet to be at work, for all this app knows.
    fn gets_ready(&self, profile: &ProfileId, told: &Told) -> bool {
        let Have::Have(fleet) = told.fleet(profile) else {
            return true;
        };
        fleet.agent(&self.agent).is_some_and(|row| {
            row.lifecycle() == wire::Lifecycle::Live && row.phase() == wire::Phase::Starting
        })
    }

    /// Why it was certainly not made, once a link to its device that came
    /// up since has listed everything the device has. The link it was
    /// asked on says nothing: what the device made may still be on its way
    /// on it, behind a list that read as caught up, and a fresh app's list
    /// of the agents is still the computer's copy of that link's. A new
    /// link begins with the device's whole list, and nothing from the old
    /// one comes after it.
    fn came_to_nothing(&self, profile: &ProfileId, told: &Told) -> Option<WhyNot> {
        let Stage::Unknown { links: Some(links) } = self.stage else {
            return None;
        };
        let Have::Have(fleet) = told.fleet(profile) else {
            return None;
        };
        let host = fleet.host(&self.agent.host);
        let Some(host) = host.filter(|host| host.trusted().is_some()) else {
            // No longer paired: nothing more will be heard of it.
            return Some(WhyNot::NotKnown);
        };
        let since = fleet.links(&self.agent.host) > links;
        (since && host.current() && !self.listed(profile, told)).then_some(WhyNot::Lost)
    }
}

enum Became {
    Made(Option<Box<wire::Agent>>),
    NotMade(WhyNot),
}

impl NewAgent {
    pub(super) fn settle_starts(
        &mut self,
        profile: &ProfileId,
        chats: &mut BTreeMap<ChatId, Chat>,
        cx: &mut Cx<'_>,
    ) -> Vec<NewAgentNews> {
        let mut news = Vec::new();
        let mut at = 0;
        while at < self.starts.len() {
            match self.starts[at].became(profile, cx) {
                Some(Became::Made(agent)) => self.made(profile, at, agent, cx),
                Some(Became::NotMade(why)) => {
                    news.push(self.not_made(profile, at, why, chats, cx));
                    continue;
                }
                None => {}
            }
            let start = &mut self.starts[at];
            if matches!(start.stage, Stage::Made) {
                let of = start.chat(profile);
                let waits = || chats.get(&of)?.composer.parcel(start.input.as_ref()?);
                if waits().is_some() {
                    at += 1;
                    continue;
                }
                let sent = |input: &Vec<u8>| {
                    let session = cx.told().session(&of);
                    session.is_some_and(|it| it.state().input_state(input).is_some())
                };
                // One whose files could not be stored is back in its chat.
                if !start.input.as_ref().is_some_and(sent) {
                    start.page.message = Message::default();
                }
                start.stage = Stage::GettingReady;
                continue;
            }
            if matches!(start.stage, Stage::GettingReady) && !start.gets_ready(profile, cx.told()) {
                self.starts.remove(at);
            } else {
                at += 1;
            }
        }
        news
    }

    fn made(
        &mut self,
        profile: &ProfileId,
        at: usize,
        agent: Option<Box<wire::Agent>>,
        cx: &mut Cx<'_>,
    ) {
        let start = &mut self.starts[at];
        let chat = start.chat(profile);
        cx.agent_made(&chat);
        if let Some(agent) = agent {
            cx.agent_is(&chat, *agent);
        }
        // Words alone went with the request, which took them.
        if let Some(first) = &start.request.agent().initial_prompt {
            cx.sent(&chat, first.input_id.clone(), accepted());
        }
        start.stage = Stage::Made;
    }

    /// Its chat and its row go, and everything written for it comes back:
    /// the first message, and what followed it.
    pub(super) fn not_made(
        &mut self,
        profile: &ProfileId,
        at: usize,
        why: WhyNot,
        chats: &mut BTreeMap<ChatId, Chat>,
        cx: &mut Cx<'_>,
    ) -> NewAgentNews {
        let Start {
            agent,
            mut page,
            request,
            stage,
            input,
            ..
        } = self.starts.remove(at);
        match stage {
            Stage::Asking(outcome) => cx.let_go(outcome),
            Stage::AskingTask(outcome) => cx.let_go(outcome),
            Stage::Unknown { .. } | Stage::Made => {}
            Stage::GettingReady => {
                // What there is of it holds nothing.
                match &request {
                    Request::Agent(_) => {
                        let delete = wire::DeleteAgentRequest {
                            agent_id: agent.agent.clone(),
                            ..wire::DeleteAgentRequest::default()
                        };
                        let outcome = cx.host(profile, &agent.host).change(delete);
                        cx.let_go(outcome);
                    }
                    Request::Task(task) => {
                        let delete = wire::DeleteSandboxRequest {
                            sandbox_id: task.sandbox_id.clone(),
                        };
                        let outcome = cx.profile(profile).change(delete);
                        cx.let_go(outcome);
                    }
                }
            }
        }
        let chat = ChatId {
            profile: profile.clone(),
            agent,
        };
        let mut written = match chats.remove(&chat) {
            Some(mut at) => at.composer.give_up(&chat, input.as_deref(), cx),
            None => Message::default(),
        };
        cx.agent_not_made(profile, &chat.agent);
        written.put_back_message(std::mem::take(&mut page.message));
        page.message = written;
        page.why = Some(why.clone());
        if matches!(why, WhyNot::NotKnown | WhyNot::Lost) {
            page.again = Some(request);
        }
        let begins = page.message.begins();
        let on_page = self.page.message.is_blank() && self.returned.is_empty();
        self.returned.push_back(page);
        self.take_returned();
        NewAgentNews::NotMade(NotMade {
            chat,
            begins,
            why,
            on_page,
        })
    }

    pub(super) fn try_again(&mut self, profile: &ProfileId, agent: &AgentKey, cx: &mut Cx<'_>) {
        let mut starts = self.starts.iter_mut();
        let Some(start) = starts.find(|start| start.agent == *agent && start.unsure()) else {
            return;
        };
        start.stage = start.request.ask(profile, &agent.host, cx);
        start.again = true;
    }

    /// What the chat of an agent says while nobody knows whether it was
    /// made.
    pub fn unsure(&self, chat: &ChatId) -> Option<UnsureStart> {
        let mut starts = self.starts.iter();
        starts.find(|start| start.agent == chat.agent && start.unsure())?;
        let of = |act: NewAgentAct| Offer::Ready(super::view::act(&chat.profile, act));
        Some(UnsureStart {
            try_again: of(NewAgentAct::TryAgain(chat.agent.clone())),
            take_back: of(NewAgentAct::TakeBack(chat.agent.clone())),
        })
    }
}

impl Start {
    fn became(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> Option<Became> {
        match &mut self.stage {
            Stage::Asking(outcome) => match cx.heard(outcome)? {
                Ok(answer) => return Some(Became::Made(answer.agent.map(Box::new))),
                Err(Failure::Refused(error))
                    if self.again && error.code() == ErrorCode::AlreadyExists =>
                {
                    // The first time worked. With a workspace the device
                    // says the same of a folder in its way, so there the
                    // list of agents decides.
                    if self.request.agent().new_worktree.is_none() {
                        return Some(Became::Made(None));
                    }
                    self.lost(profile, cx.told());
                }
                // It says nothing of the time before.
                Err(Failure::NotSent(_)) if self.again => self.lost(profile, cx.told()),
                Err(Failure::Unsure(_)) => self.lost(profile, cx.told()),
                Err(why) => return Some(Became::NotMade(WhyNot::from(&why))),
            },
            Stage::AskingTask(outcome) => match cx.heard(outcome)? {
                Ok(_) => return Some(Became::Made(None)),
                Err(Failure::Refused(error))
                    if self.again && error.code() == ErrorCode::AlreadyExists =>
                {
                    return Some(Became::Made(None));
                }
                Err(Failure::NotSent(_)) if self.again => self.lost(profile, cx.told()),
                Err(Failure::Unsure(_)) => self.lost(profile, cx.told()),
                Err(why) => return Some(Became::NotMade(WhyNot::from(&why))),
            },
            // Asking twice for a sandbox makes one.
            Stage::Unknown { links } if matches!(self.request, Request::Task(_)) => {
                let links = *links;
                let now = self.links_now(profile, cx.told())?;
                if links.is_none_or(|links| now > links) {
                    self.stage = self.request.ask(profile, &self.agent.host, cx);
                    self.again = true;
                }
                return None;
            }
            Stage::Unknown { links: None } => {
                let links = self.links_now(profile, cx.told());
                self.stage = Stage::Unknown { links };
            }
            Stage::Unknown { .. } => {}
            Stage::Made => return None,
            Stage::GettingReady => {
                let fleet = cx.told().fleet_so_far(profile)?;
                let row = fleet.agent(&self.agent)?;
                let failed = row.lifecycle() == wire::Lifecycle::Exited
                    && row.incarnation <= 1
                    && row.exit_cause() == wire::ExitCause::CouldNotStart;
                let words = || row.exit_words().unwrap_or_default();
                return failed.then(|| Became::NotMade(WhyNot::Refused(words())));
            }
        }
        if self.listed(profile, cx.told()) {
            return Some(Became::Made(None));
        }
        let why = self.came_to_nothing(profile, cx.told());
        why.map(Became::NotMade)
    }
}

impl Page {
    /// What the device is asked for. Only what the person picked is in it:
    /// the rest is what the device remembers, or the agent's own.
    fn request(
        &self,
        sandbox_id: Vec<u8>,
        agent_id: Vec<u8>,
        kind: &Kind,
        first: Option<(&Message, Vec<u8>)>,
    ) -> Request {
        let mut agent = self.agent_request(agent_id, first);
        match kind {
            Kind::InFolder => {}
            Kind::InWorktree => {
                let start_from = self.from.wire();
                agent.new_worktree = Some(wire::NewWorktree { start_from });
            }
            Kind::Task {
                repository,
                provider,
                permission,
                outside_author,
            } => {
                // Where it works there is the sandbox's to say.
                agent.folder.clear();
                let settings = agent.settings.get_or_insert_default();
                settings.permission.clone_from(permission);
                return Request::Task(Box::new(wire::StartTaskRequest {
                    sandbox_id,
                    sandbox_provider_id: provider.clone(),
                    repository: repository.clone(),
                    start_from: self.from.wire(),
                    agent: Some(agent),
                    outside_author: outside_author.clone(),
                    ..wire::StartTaskRequest::default()
                }));
            }
        }
        Request::Agent(Box::new(agent))
    }

    /// The agent a request makes, by the host it is to be one of.
    pub(super) fn agent_of(&self, request: &Request) -> AgentKey {
        AgentKey {
            host: match request {
                Request::Agent(_) => self.device.id().cloned().unwrap_or_default(),
                Request::Task(task) => task.sandbox_id.clone(),
            },
            agent: request.agent().agent_id.clone(),
        }
    }

    fn agent_request(
        &self,
        agent_id: Vec<u8>,
        first: Option<(&Message, Vec<u8>)>,
    ) -> CreateAgentRequest {
        let agent = self.agent.as_ref().map_or("", |agent| &agent.id);
        let folder = self.folder.as_ref();
        let picked =
            |chosen: &Option<String>, copied: &Option<String>| chosen.is_some() && chosen != copied;
        CreateAgentRequest {
            agent_id,
            name: self.called().ok().flatten(),
            folder: folder.map_or_else(String::new, |folder| folder.path.clone()),
            initial_prompt: first.map(|(message, input_id)| wire::PromptSubmission {
                input_id,
                prompt: Some(message.prompt()),
                ..Default::default()
            }),
            remember_model: picked(&self.chosen.model, &self.copied.0),
            remember_effort: picked(&self.chosen.effort, &self.copied.1),
            remember_permission: picked(&self.chosen.permission, &self.copied.2),
            ..crate::create_request(agent, &self.chosen)
        }
    }
}

/// The agent as it was asked for, standing in for its row until its device
/// lists it.
fn asked(host: &[u8], request: &CreateAgentRequest, now: crate::kit::Ms) -> wire::Agent {
    let mut agent = wire::Agent {
        agent_id: request.agent_id.clone(),
        host_id: host.to_vec(),
        kind: wire::agents::kind_of(&request.provider) as i32,
        provider: request.provider.clone(),
        name: request.name.clone().unwrap_or_default(),
        folder: request.folder.clone(),
        lifecycle: wire::Lifecycle::Live as i32,
        incarnation: 1,
        status: wire::AgentStatus::in_phase(wire::Phase::Starting),
        created_at_ms: now,
        ..wire::Agent::default()
    };
    let status = agent.status_mut();
    status.settings = request.settings.clone();
    status.phase_since_ms = now;
    agent
}
