use std::collections::BTreeSet;

use ui_state::{AgentKey, DeleteWarning, FleetState, shown_name};
use wire::{Agent, Filing, Kind, Lifecycle};

use super::{
    Asking, Change, Doing, Fleet, FleetAct, Later, NotDone, SandboxGoing, Sent, Stood, Trouble,
    Walk, Word,
};
use crate::News;
use crate::approvals::asked;
use crate::kit::{
    ChatId, Cx, Effect, Failure, Field, Follow, Have, NotSent, ProfileId, Told, Words,
};
use crate::sandboxes::Known;

/// An agent its profile lists: one being started is not there to be asked
/// anything of yet.
pub(super) fn listed<'a>(
    told: &'a Told,
    profile: &ProfileId,
    agent: &AgentKey,
) -> Option<&'a Agent> {
    told.fleet_so_far(profile)?.listed(agent)
}

fn chat(profile: &ProfileId, agent: &AgentKey) -> ChatId {
    ChatId {
        profile: profile.clone(),
        agent: agent.clone(),
    }
}

impl Change {
    fn filing(self) -> Option<Filing> {
        match self {
            Change::Pin => Some(Filing::Pinned),
            Change::Unpin | Change::PutBack => Some(Filing::Open),
            Change::Settle => Some(Filing::Closed),
            Change::Rename | Change::Delete => None,
        }
    }

    /// Whether it can be asked of the agent as it stands.
    pub(super) fn suits(self, agent: &Agent) -> bool {
        let closed = agent.filing() == Filing::Closed;
        match self {
            Change::Pin => agent.parent.is_none() && !closed && agent.filing() != Filing::Pinned,
            Change::Unpin => agent.filing() == Filing::Pinned,
            Change::Settle => !closed,
            Change::PutBack => closed,
            Change::Rename => true,
            // A provider's own subagent goes with the agent that started it.
            Change::Delete => closed && agent.native.is_none(),
        }
    }
}

impl Word {
    fn of(fleet: &FleetState, host: &[u8]) -> Self {
        Self {
            listings: fleet.listings(),
            links: fleet.links(host),
        }
    }
}

impl Stood {
    fn now(told: &Told, chat: &ChatId, agent: &Agent) -> Self {
        let state = told.session(chat).map(|session| session.state());
        let written = state.and_then(|state| {
            // One that waits for the turn to end is counted among those
            // waiting, and among the messages after.
            let waiting = state.agent_state().queue.len();
            Some(state.transcript().marks()?.len() + waiting)
        });
        Self {
            filed_at_ms: agent.filed_at_ms,
            incarnation: agent.incarnation,
            written,
        }
    }

    /// Whether the person has wanted something else of the agent since.
    fn chosen_since(&self, was: &Stood) -> bool {
        let written = was.written.zip(self.written);
        self.filed_at_ms != was.filed_at_ms
            || self.incarnation != was.incarnation
            || written.is_some_and(|(was, now)| now > was)
    }
}

/// Whether a settle never left for the agent's device, which may be back.
fn never_left(why: &Failure) -> bool {
    match why {
        Failure::NotSent(NotSent::Unreachable | NotSent::Lapsed(_)) => true,
        Failure::Refused(error) => error.code() == wire::ErrorCode::Unavailable,
        Failure::NotSent(NotSent::Revoked(_)) | Failure::Unsure(_) => false,
    }
}

/// Where an agent works, as its list says.
fn fleet_folder(profile: &ProfileId, agent: &AgentKey, told: &Told) -> Option<String> {
    let fleet = told.fleet_so_far(profile)?;
    Some(fleet.agent(agent)?.folder.clone())
}

/// What goes with the agent, when it is the last of a sandbox: a sandbox is
/// for its chats, and with none it is only something to pay for.
fn sandbox_going(profile: &ProfileId, agent: &AgentKey, cx: &mut Cx<'_>) -> Option<SandboxGoing> {
    let known = Known::of(profile, cx.told())?;
    let sandbox = known.sandbox(&agent.host)?;
    let mut roots = known.fleet?.roots();
    if roots.any(|at| at.host_id == agent.host && at.agent_id != agent.agent) {
        return None;
    }
    let power = sandbox.power();
    drop(roots);
    Some(SandboxGoing::begin(profile, power, &agent.host, cx))
}

impl SandboxGoing {
    /// Asks the sandbox, which wakes it.
    pub(crate) fn begin(
        profile: &ProfileId,
        power: wire::SandboxPower,
        sandbox: &[u8],
        cx: &mut Cx<'_>,
    ) -> Self {
        if power == wire::SandboxPower::Gone {
            return Self::Gone;
        }
        let look = wire::PreviewDeleteSandboxRequest {
            sandbox_id: sandbox.to_vec(),
        };
        Self::Looking(cx.profile(profile).ask(look))
    }

    pub(crate) fn is_looking(&self) -> bool {
        matches!(self, Self::Looking(_))
    }

    pub(crate) fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown(_))
    }

    pub(crate) fn settle(&mut self, cx: &mut Cx<'_>) {
        if let Self::Looking(looking) = self
            && let Some(found) = cx.heard(looking)
        {
            *self = match found {
                Ok(found) => match found.unreachable {
                    Some(words) => Self::Unknown(words),
                    None => Self::Holds(found.unpushed),
                },
                Err(why) => Self::Unknown(why.to_string()),
            };
        }
    }
}

impl Fleet {
    pub fn act(&mut self, profile: &ProfileId, act: FleetAct, cx: &mut Cx<'_>) -> Option<News> {
        match act {
            FleetAct::Open(agent) => {
                let fleet = cx.told().fleet_so_far(profile)?;
                let opens = fleet.agent(&agent)?.kind() != Kind::Unspecified;
                return opens.then(|| News::OpenChat(chat(profile, &agent)));
            }
            FleetAct::Notice { agent, terminal } => {
                let chat = chat(profile, &agent);
                // Its card is over whatever is on screen.
                if asked::typed(&chat, cx.told()).is_some() {
                    return None;
                }
                return Some(match terminal {
                    Some(terminal) => News::OpenTerminal(chat, terminal),
                    None => News::OpenChat(chat),
                });
            }
            FleetAct::OpenFolder(agent) => {
                let folder = fleet_folder(profile, &agent, cx.told())?;
                cx.effect(Effect::EditFile(folder));
            }
            FleetAct::RevealFolder(agent) => {
                let folder = fleet_folder(profile, &agent, cx.told())?;
                cx.effect(Effect::RevealFile(folder));
            }
            FleetAct::Pin(agent) => self.file(profile, agent, Change::Pin, cx),
            FleetAct::Unpin(agent) => self.file(profile, agent, Change::Unpin, cx),
            FleetAct::PutBack(agent) => self.file(profile, agent, Change::PutBack, cx),
            FleetAct::Settle(agent) => {
                let fleet = cx.told().fleet_so_far(profile)?;
                if !self.may(profile, &agent, Change::Settle, cx.told()) {
                    return None;
                }
                match crate::settle_warning(fleet, &agent)?.asks() {
                    true => self.asking = Some(Asking::Settle(agent)),
                    false => self.file(profile, agent, Change::Settle, cx),
                }
            }
            FleetAct::SettleNow(agent) => {
                if matches!(&self.asking, Some(Asking::Settle(asked)) if *asked == agent) {
                    self.asking = None;
                    self.file(profile, agent, Change::Settle, cx);
                }
            }
            FleetAct::CancelSettle(agent) => {
                self.later.remove(&agent);
            }
            FleetAct::Rename(agent) => {
                if self.may(profile, &agent, Change::Rename, cx.told()) {
                    let mut name = Field::default();
                    // What its title makes: nobody need have seen the name its
                    // device chose.
                    let now = listed(cx.told(), profile, &agent)?;
                    let made = now.title().and_then(|title| wire::agent_name(title).ok());
                    name.give(Words::plain(made.unwrap_or_else(|| now.name.clone())));
                    self.asking = Some(Asking::Rename {
                        agent,
                        name,
                        refused: None,
                    });
                }
            }
            FleetAct::Name(edit) => {
                if let Some(Asking::Rename { name, .. }) = &mut self.asking {
                    name.edit(edit);
                }
            }
            FleetAct::RenameNow(agent) => self.rename(profile, agent, cx),
            FleetAct::Delete(agent) => {
                if self.may(profile, &agent, Change::Delete, cx.told()) {
                    let sandbox = sandbox_going(profile, &agent, cx);
                    // What goes with a sandbox is all of it.
                    let looking = sandbox.is_none().then(|| {
                        let look = wire::PreviewDeleteRequest::default();
                        cx.agent(&chat(profile, &agent)).ask(look)
                    });
                    self.asking = Some(Asking::Delete {
                        warning: looking.as_ref().map(|_| DeleteWarning::Checking),
                        agent,
                        looking,
                        sandbox,
                    });
                }
            }
            FleetAct::DeleteNow { agent, discard } => self.delete(profile, agent, discard, cx),
            FleetAct::Cancel => self.asking = None,
            FleetAct::PutAwayTrouble => {
                self.troubles.pop_front();
            }
            FleetAct::Search(edit) => {
                self.search.edit(edit);
                self.highlight = None;
            }
            FleetAct::Narrow(only) => self.only = only,
            FleetAct::ShowAll => self.show_all(),
            FleetAct::Fold { section, folded } => {
                self.folds.insert(section, folded);
            }
            FleetAct::Highlight(agent) => self.highlight = agent.map(|agent| (agent, 0)),
            FleetAct::Walk(way) => self.walk(profile, way, cx.told()),
        }
        None
    }

    fn show_all(&mut self) {
        self.search.clear();
        self.only = None;
    }

    /// Whether the person may ask this of the agent now.
    fn may(&self, profile: &ProfileId, agent: &AgentKey, what: Change, told: &Told) -> bool {
        let waits = what == Change::Settle && self.later.contains_key(agent);
        let free = !self.doing.contains_key(agent) && !waits;
        free && listed(told, profile, agent).is_some_and(|row| what.suits(row))
    }

    fn file(&mut self, profile: &ProfileId, agent: AgentKey, what: Change, cx: &mut Cx<'_>) {
        if self.may(profile, &agent, what, cx.told())
            && let Some(filing) = what.filing()
        {
            let file = wire::SetFilingRequest {
                filing: filing as i32,
                ..Default::default()
            };
            let outcome = cx.agent(&chat(profile, &agent)).change(file);
            // It is the person's later word on a settle still waiting.
            self.later.remove(&agent);
            self.goes(profile, agent, what, Sent::Filed(outcome), cx.told());
        }
    }

    fn rename(&mut self, profile: &ProfileId, agent: AgentKey, cx: &mut Cx<'_>) {
        let may = self.may(profile, &agent, Change::Rename, cx.told());
        let Some(Asking::Rename {
            agent: asked,
            name,
            refused,
        }) = &mut self.asking
        else {
            return;
        };
        let Ok(name) = wire::agent_name(&name.words().text) else {
            return;
        };
        if *asked != agent || !may {
            return;
        }
        *refused = None;
        let rename = wire::RenameAgentRequest {
            name,
            ..Default::default()
        };
        let outcome = cx.agent(&chat(profile, &agent)).change(rename);
        let sent = Sent::Renamed(outcome);
        self.goes(profile, agent, Change::Rename, sent, cx.told());
    }

    fn delete(&mut self, profile: &ProfileId, agent: AgentKey, discard: bool, cx: &mut Cx<'_>) {
        let Some(Asking::Delete {
            agent: asked,
            sandbox,
            ..
        }) = &self.asking
        else {
            return;
        };
        let sandbox = sandbox.is_some();
        // One somebody started again meanwhile is not the one that was
        // asked about.
        if *asked != agent || !self.may(profile, &agent, Change::Delete, cx.told()) {
            return;
        }
        self.asking = None;
        if sandbox {
            let delete = wire::DeleteSandboxRequest {
                sandbox_id: agent.host.clone(),
            };
            let sent = Sent::SandboxDeleted(cx.profile(profile).change(delete));
            self.goes(profile, agent, Change::Delete, sent, cx.told());
            return;
        }
        let delete = wire::DeleteAgentRequest {
            discard_changes: discard,
            ..Default::default()
        };
        let outcome = cx.agent(&chat(profile, &agent)).change(delete);
        let sent = Sent::Deleted(outcome);
        self.goes(profile, agent, Change::Delete, sent, cx.told());
    }

    fn goes(
        &mut self,
        profile: &ProfileId,
        agent: AgentKey,
        what: Change,
        sent: Sent,
        told: &Told,
    ) {
        let Some(fleet) = told.fleet_so_far(profile) else {
            unreachable!("an agent is asked something only while it is listed");
        };
        let name = fleet.agent(&agent).map(shown_name).unwrap_or_default();
        let doing = Doing {
            what,
            name: name.to_owned(),
            sent,
            word: Word::of(fleet, &agent.host),
        };
        self.doing.insert(agent, doing);
    }

    /// `current` is whether this is the profile in front, and `open` its
    /// agents whose chats are.
    pub fn settle(
        &mut self,
        profile: &ProfileId,
        current: bool,
        open: BTreeSet<AgentKey>,
        cx: &mut Cx<'_>,
    ) -> Vec<News> {
        if !self.doing.is_empty() || !self.later.is_empty() {
            cx.follow(Follow::Inventory(profile.clone()));
        }
        let news = self.hear(profile, cx);
        self.settle_later(profile, cx);
        self.settle_question(profile, cx);
        if !current {
            // A list they come back to with their mind elsewhere is whole.
            self.show_all();
        }
        self.open = open;
        self.drafts.settle(profile, current, cx);
        self.follow_highlight(profile, cx.told());
        if let Have::Have(fleet) = cx.told().fleet(profile) {
            self.need_you = crate::need_you(fleet, super::view::here(fleet));
        }
        news
    }

    fn hear(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> Vec<News> {
        let mut landed = Vec::new();
        for (agent, doing) in &mut self.doing {
            let heard = match &mut doing.sent {
                Sent::Filed(outcome) => cx.heard(outcome).map(|result| result.map(drop)),
                Sent::Renamed(outcome) => cx.heard(outcome).map(|result| result.map(drop)),
                Sent::Deleted(outcome) => cx.heard(outcome).map(|result| result.map(drop)),
                Sent::SandboxDeleted(outcome) => cx.heard(outcome).map(|result| result.map(drop)),
            };
            landed.extend(heard.map(|result| (agent.clone(), result)));
        }
        let mut news = Vec::new();
        for (agent, result) in landed {
            let Some(Doing {
                what, name, word, ..
            }) = self.doing.remove(&agent)
            else {
                continue;
            };
            match (what, result) {
                (Change::Settle, Ok(())) => news.push(News::Settled(chat(profile, &agent))),
                (Change::Delete, Ok(())) => news.push(News::Deleted(chat(profile, &agent))),
                (Change::Rename, Ok(())) => {
                    if let Some(Asking::Rename { agent: asked, .. }) = &self.asking
                        && *asked == agent
                    {
                        self.asking = None;
                    }
                }
                (Change::Pin | Change::Unpin | Change::PutBack, Ok(())) => {}
                (Change::Settle, Err(why)) if never_left(&why) => {
                    let told = cx.told();
                    if let Some(row) = listed(told, profile, &agent) {
                        let at = chat(profile, &agent);
                        let stood = Stood::now(told, &at, row);
                        self.later.insert(agent, Later { word, stood });
                        news.push(News::Settled(at));
                    }
                }
                (_, Err(why)) => {
                    let why = NotDone::of(why);
                    match &mut self.asking {
                        // Where they are still writing it.
                        Some(Asking::Rename {
                            agent: asked,
                            refused,
                            ..
                        }) if *asked == agent && what == Change::Rename => *refused = Some(why),
                        _ => self.troubles.push_back(Trouble {
                            agent,
                            name,
                            what,
                            why,
                        }),
                    }
                }
            }
        }
        news
    }

    /// The agents whose settles wait for their devices.
    pub fn settles_waiting(&self) -> impl Iterator<Item = &AgentKey> {
        self.later.keys()
    }

    /// Sends the settles whose devices are back.
    fn settle_later(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let Have::Have(fleet) = cx.told().fleet(profile) else {
            return;
        };
        let mut back = Vec::new();
        self.later.retain(|agent, later| {
            let Some(row) = fleet.listed(agent) else {
                return false;
            };
            if row.filing() == Filing::Closed {
                return false;
            }
            let at = chat(profile, agent);
            // Its chat is followed from when the settle began to wait.
            if later.stood.written.is_none() {
                later.stood.written = Stood::now(cx.told(), &at, row).written;
            }
            let host = fleet.host(&agent.host);
            // Its agents as the device lists them now, not as they were
            // remembered: what the person chose elsewhere comes first.
            let newer = later.word != Word::of(fleet, &agent.host);
            if !newer || !host.is_some_and(wire::HostEntry::current) {
                return true;
            }
            let session = cx.told().session(&at);
            if session.is_some_and(|session| {
                session.refused().is_none()
                    && row.lifecycle() != Lifecycle::Exited
                    && !session.state().can_send()
            }) {
                return true;
            }
            if !Stood::now(cx.told(), &at, row).chosen_since(&later.stood) {
                back.push(agent.clone());
            }
            false
        });
        for agent in back {
            self.file(profile, agent, Change::Settle, cx);
        }
    }

    fn settle_question(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if let Some(asking) = &self.asking
            && let Have::Have(fleet) = cx.told().fleet(profile)
            && fleet.agent(asking.agent()).is_none()
        {
            self.asking = None;
        }
        if let Some(Asking::Settle(agent)) = &self.asking
            && listed(cx.told(), profile, agent).is_some_and(|row| !Change::Settle.suits(row))
        {
            self.asking = None;
        }
        if let Some(Asking::Delete {
            sandbox: Some(going),
            ..
        }) = &mut self.asking
        {
            going.settle(cx);
        }
        if let Some(Asking::Delete {
            warning, looking, ..
        }) = &mut self.asking
            && let Some(found) = cx.landed(looking)
        {
            // A device that knows no such call removes no folder with an
            // agent.
            let found = match &found {
                Ok(found) => Ok(Some(found)),
                Err(why) if why.unknown_there() => Ok(None),
                Err(why) => Err(why),
            };
            *warning = DeleteWarning::previewed(found);
        }
    }

    fn walk(&mut self, profile: &ProfileId, way: Walk, told: &Told) {
        let rows = self.rows(profile, told);
        let at = self
            .highlight
            .as_ref()
            .and_then(|(agent, _)| rows.iter().position(|row| row.row.card.agent == *agent));
        let last = rows.len().saturating_sub(1);
        let to = match (way, at) {
            (Walk::Down, None) => 0,
            (Walk::Down, Some(at)) => (at + 1).min(last),
            (Walk::Up, None) => last,
            (Walk::Up, Some(at)) => at.saturating_sub(1),
        };
        self.highlight = rows.get(to).map(|row| (row.row.card.agent.clone(), to));
    }

    /// The highlight stays on its agent wherever its row goes. When the row
    /// leaves, it goes to the one that took its place, or the last.
    fn follow_highlight(&mut self, profile: &ProfileId, told: &Told) {
        let Some((agent, at)) = &self.highlight else {
            return;
        };
        let rows = self.rows(profile, told);
        let now = rows.iter().position(|row| row.row.card.agent == *agent);
        let at = now.unwrap_or_else(|| (*at).min(rows.len().saturating_sub(1)));
        self.highlight = rows.get(at).map(|row| (row.row.card.agent.clone(), at));
    }
}
