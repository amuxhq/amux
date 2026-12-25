//! Agents on their way, from the press until their device has made them or
//! what was written for them is back.

use std::collections::BTreeMap;

use ui_state::AgentKey;
use wire::{CreateAgentRequest, CreateAgentResponse, ErrorCode};

use super::{NewAgent, NewAgentAct, NewAgentNews, NotMade, Page, WhyNot};
use crate::Offer;
use crate::body::Chat;
use crate::composer::{accepted, show_prompt};
use crate::kit::{ChatId, Cx, Failure, Have, Outcome, ProfileId, Told};
use crate::message::Message;

#[derive(Debug)]
pub(super) struct Start {
    pub(super) agent: AgentKey,
    /// The page it was started from, with its message while that travels
    /// with the request. One with files waits in the agent's composer for
    /// somewhere to store them.
    pub(super) page: Page,
    /// The first message's id, if there is one.
    pub(super) input: Option<Vec<u8>>,
    pub(super) request: CreateAgentRequest,
    pub(super) stage: Stage,
    /// It was asked for before, and may have been made then.
    pub(super) again: bool,
}

#[derive(Debug)]
pub(super) enum Stage {
    Asking(Outcome<CreateAgentResponse>),
    /// The answer was lost. How many links to the device this app had read
    /// come up by then; None until the app has read its fleet, after a
    /// relaunch.
    Unknown {
        links: Option<u64>,
    },
    /// The agent is there, and its first message waits for its files.
    Made,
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
        workspaces: bool,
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
        let ask = |agent: Vec<u8>, input: &Option<Vec<u8>>| {
            let prompt = sent.filter(|_| !with_files);
            page.request(agent, workspaces, prompt.zip(input.clone()))
        };
        // Asked for just as it was when nobody knew whether it was made, it
        // is the same agent, and its device makes it once.
        let same = before.filter(|before| {
            let first = before.initial_prompt.as_ref();
            let input = first.map(|first| first.input_id.clone());
            *before == ask(before.agent_id.clone(), &input)
        });
        let again = same.is_some();
        let fresh = |cx: &mut Cx<'_>| {
            let agent = cx.new_id();
            let input = sent.map(|_| cx.new_id());
            (ask(agent, &input), input)
        };
        let (request, input) = match same {
            Some(before) => {
                let first = before.initial_prompt.as_ref();
                let input = first.map(|first| first.input_id.clone());
                let input = input.or_else(|| sent.map(|_| cx.new_id()));
                (before, input)
            }
            None => fresh(cx),
        };
        let host = page.device.id().cloned().unwrap_or_default();
        let outcome = cx.host(profile, &host).change(request.clone());
        let mut start = Self {
            agent: AgentKey {
                host,
                agent: request.agent_id.clone(),
            },
            page,
            input,
            request,
            stage: Stage::Asking(outcome),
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
        let row = asked(&self.agent.host, &self.request, cx.now);
        cx.begin_agent(&chat, row);
        let at = chats.entry(chat.clone()).or_default();
        match &self.input {
            Some(input) if message.holds_files() => {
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
        Some(fleet.links(&self.agent.host))
    }

    /// Whether its device lists the agent.
    fn listed(&self, profile: &ProfileId, told: &Told) -> bool {
        told.fleet_so_far(profile)
            .is_some_and(|fleet| fleet.listed(&self.agent).is_some())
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
            let start = &self.starts[at];
            let waits = || {
                let chat = chats.get(&start.chat(profile))?;
                chat.composer.parcel(start.input.as_ref()?)
            };
            if matches!(start.stage, Stage::Made) && waits().is_none() {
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
        if let Some(first) = &start.request.initial_prompt {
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
            ..
        } = self.starts.remove(at);
        if let Stage::Asking(outcome) = stage {
            cx.let_go(outcome);
        }
        let chat = ChatId {
            profile: profile.clone(),
            agent,
        };
        let mut written = match chats.remove(&chat) {
            Some(mut chat) => chat.composer.give_up(cx),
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
        let outcome = cx.host(profile, &agent.host).change(start.request.clone());
        start.stage = Stage::Asking(outcome);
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
                    if self.request.new_worktree.is_none() {
                        return Some(Became::Made(None));
                    }
                    self.lost(profile, cx.told());
                }
                // It says nothing of the time before.
                Err(Failure::NotSent(_)) if self.again => self.lost(profile, cx.told()),
                Err(Failure::Unsure(_)) => self.lost(profile, cx.told()),
                Err(why) => return Some(Became::NotMade(WhyNot::from(&why))),
            },
            Stage::Unknown { links: None } => {
                let links = self.links_now(profile, cx.told());
                self.stage = Stage::Unknown { links };
            }
            Stage::Unknown { .. } => {}
            Stage::Made => return None,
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
        agent_id: Vec<u8>,
        workspaces: bool,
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
            new_worktree: (self.new_worktree && workspaces).then(Default::default),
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
