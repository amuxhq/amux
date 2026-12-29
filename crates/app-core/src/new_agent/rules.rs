use std::collections::BTreeMap;

use ui_state::AgentKey;
use wire::{ByteKey, HostEntry};

use super::starts::Start;
use super::{
    Agent, Device, Folder, Manner, NewAgent, NewAgentAct, NewAgentNews, Page, Place, RunsIn,
    Target, WhyNot,
};
use crate::body::Chat;
use crate::kit::{ChatId, Cx, Follow, ProfileId, Told};
use crate::message::MessageAct;
use crate::sandboxes::{Known, Sandboxes, SandboxesAct};
use crate::{NewAgentChoices, NewAgentPick, Why};

impl NewAgent {
    pub fn act(
        &mut self,
        profile: &ProfileId,
        act: NewAgentAct,
        manner: &Manner,
        chats: &mut BTreeMap<ChatId, Chat>,
        sandboxes: &mut Sandboxes,
        cx: &mut Cx<'_>,
    ) -> Vec<NewAgentNews> {
        match act {
            NewAgentAct::Write(act) => self.write(profile, act, cx),
            NewAgentAct::Name(edit) => {
                self.page.name.edit(edit);
                self.page.why = None;
            }
            NewAgentAct::OnDevice(device) => {
                if reachable(profile, &device.0, cx.told()) {
                    self.on_device(device.0);
                }
            }
            NewAgentAct::InFolder {
                device,
                path,
                in_repository,
            } => self.in_folder(device.0, path, in_repository),
            NewAgentAct::Folders(act) => self.choose(profile, act, cx),
            NewAgentAct::Agent(id) => self.pick_agent(profile, id, cx.told()),
            NewAgentAct::Pick { agent, pick } => {
                // The agent is one choice, its settings the last.
                self.page.picking = false;
                self.pick(&agent, &pick);
            }
            NewAgentAct::RunIn(place) => self.run_in(place),
            NewAgentAct::RunElsewhere => {
                self.run_in(RunsIn::NewSandbox);
                sandboxes.act(profile, SandboxesAct::AddProvider, cx);
            }
            NewAgentAct::StartFrom(from) => self.start_from(from),
            NewAgentAct::ChoosingFrom(on) => match on {
                true => self.choosing_from = true,
                false => self.close_start_from(),
            },
            NewAgentAct::StartFromTyped(edit) => self.searching.edit(edit),
            NewAgentAct::AllowOutside(number) => self.page.allowed = Some(number),
            NewAgentAct::Repository(address) => {
                if self.page.repository.as_ref() != Some(&address) {
                    self.page.repository = Some(address);
                    self.page.from = super::StartPoint::Usual;
                }
                self.choose_repository(false);
            }
            NewAgentAct::ChoosingRepository(on) => self.choose_repository(on),
            NewAgentAct::RepositoryTyped(edit) => self.look_for_repository(edit),
            NewAgentAct::RunOn(provider) => {
                self.run_in(RunsIn::NewSandbox);
                self.connected(provider.0);
            }
            NewAgentAct::LookAtFiles => self.looked = super::Looked::Again,
            NewAgentAct::TurnFile { path, on } => self.turn_file(path, on),
            NewAgentAct::TakePersonal(on) => self.page.leaves_personal = !on,
            NewAgentAct::AddFiles(paths) => {
                if let Some(files) = &mut self.files {
                    files.add(profile, paths, cx);
                }
            }
            NewAgentAct::Picking(on) => self.page.picking = on,
            NewAgentAct::Like(agent) => self.like(profile, agent, cx.told()),
            NewAgentAct::Start(target) => {
                let may = self.may_start(profile, manner, cx.told()).is_ok();
                // The page may have moved on as the person pressed: what
                // they saw is what they asked for.
                if may && self.target(profile, cx.told()).as_ref() == Some(&target) {
                    return vec![self.start(profile, manner, chats, sandboxes, cx)];
                }
            }
            NewAgentAct::PutAwayNotices => {
                self.page.unattached = None;
                self.page.gave_way = None;
                self.page.why = None;
                self.not_changed = None;
            }
            NewAgentAct::TryAgain(agent) => self.try_again(profile, &agent, cx),
            NewAgentAct::TakeBack(agent) => {
                let at = self.starts.iter().position(|start| start.agent == agent);
                if let Some(at) = at.filter(|at| self.starts[*at].unsure()) {
                    return vec![self.not_made(profile, at, WhyNot::NotKnown, chats, cx)];
                }
            }
        }
        Vec::new()
    }

    fn run_in(&mut self, place: RunsIn) {
        if self.page.place != place {
            // A branch chosen for one is one of the other's too.
            self.page.place = place;
            self.page.why = None;
            self.close_start_from();
            self.choose_repository(false);
        }
    }

    /// This was connected just now, or picked: a sandbox is to run on it.
    pub(crate) fn connected(&mut self, provider: Vec<u8>) {
        self.page.provider = Some(provider);
    }

    fn write(&mut self, profile: &ProfileId, act: MessageAct, cx: &mut Cx<'_>) {
        let attaches = matches!(act, MessageAct::Attach { .. });
        let images = self
            .capabilities(profile, cx.told())
            .is_none_or(|can| can.images);
        let unattached = self.page.message.act(act, images, cx);
        if attaches || unattached.is_some() {
            self.page.unattached = unattached;
        }
    }

    /// What the agent can do, once its device has said.
    fn capabilities(&self, profile: &ProfileId, told: &Told) -> Option<wire::AgentCapabilities> {
        let host = self.host(profile, told)?;
        host.provider(&self.page.agent.as_ref()?.id)?.capabilities
    }

    pub(super) fn host<'a>(&self, profile: &ProfileId, told: &'a Told) -> Option<&'a HostEntry> {
        let device = self.page.device.id()?;
        let mut devices = devices(profile, told).into_iter();
        devices.find(|host| host.host_id() == device)
    }

    /// A folder is of one device, and so is what an agent there offers.
    fn on_device(&mut self, device: Vec<u8>) {
        if self.page.device.id() == Some(&device) {
            return;
        }
        self.page.device = Device::On(device);
        self.page.folder = None;
        self.page.repository = None;
        self.page.from = super::StartPoint::Usual;
        self.page.why = None;
        // One nobody picked is chosen for the new device as for the first.
        self.page.agent.take_if(|agent| !agent.picked);
        self.page.start_afresh();
    }

    pub(super) fn in_folder(&mut self, device: Vec<u8>, path: String, in_repository: Option<bool>) {
        self.on_device(device);
        // What was picked of another folder is not of this one.
        if self.page.folder.as_ref().is_none_or(|at| at.path != path) {
            self.page.repository = None;
            self.page.from = super::StartPoint::Usual;
        }
        self.page.folder = Some(Folder {
            path,
            in_repository,
        });
        self.page.why = None;
    }

    fn pick_agent(&mut self, profile: &ProfileId, id: String, told: &Told) {
        let provider = self.host(profile, told).and_then(|host| host.provider(&id));
        // A sandbox runs those no device has.
        let anywhere = (self.place(profile, told) == RunsIn::NewSandbox)
            .then(|| wire::agents::provider(&id))
            .flatten();
        let name = match (provider, anywhere) {
            (Some(provider), _) => provider.name().to_owned(),
            (None, Some(known)) => known.name.to_owned(),
            (None, None) => return,
        };
        let same = self.page.agent.as_ref().is_some_and(|agent| agent.id == id);
        self.page.agent = Some(Agent {
            name,
            id,
            picked: true,
        });
        self.page.gave_way = None;
        if !same {
            self.page.why = None;
            self.page.start_afresh();
        }
    }

    fn pick(&mut self, agent: &str, pick: &NewAgentPick) {
        let Some(device) = self.page.device.id() else {
            return;
        };
        if self.page.agent.as_ref().is_none_or(|at| at.id != agent) {
            return;
        }
        let nothing = wire::Catalogue::default();
        let catalogue = self.offers.catalogue(device, agent).unwrap_or(&nothing);
        let mut chosen = self.page.chosen.clone();
        // Where planning and the permission are one setting, a permission is
        // picked instead of planning.
        if matches!(pick, NewAgentPick::Permission(_))
            && plan_after(catalogue).is_some()
            && chosen.mode.as_deref() == Some(wire::permissions::PLAN)
        {
            chosen.mode = None;
        }
        self.page.chosen = crate::new_agent_pick(catalogue, &chosen, pick);
    }

    fn like(&mut self, profile: &ProfileId, agent: AgentKey, told: &Told) {
        let Some(row) = told
            .fleet_so_far(profile)
            .and_then(|fleet| fleet.agent(&agent))
        else {
            return;
        };
        let known = Known::of(profile, told);
        let sandbox = known.and_then(|known| known.sandbox(&agent.host));
        let gone = sandbox.filter(|at| at.power() == wire::SandboxPower::Gone);
        let branch = gone.and_then(|at| known?.pushed_branch(&at.sandbox_id));
        match sandbox {
            Some(sandbox) => {
                self.page.place = RunsIn::NewSandbox;
                self.page.repository = Some(sandbox.repository.clone());
                self.page.provider = Some(sandbox.sandbox_provider_id.clone());
            }
            None => {
                self.page.device = Device::On(agent.host);
                self.page.folder = Some(Folder {
                    path: row.folder.clone(),
                    in_repository: None,
                });
                self.page.place = RunsIn::Folder;
                self.page.repository = None;
            }
        }
        self.page.from = branch.map_or(super::StartPoint::Usual, |name| {
            super::StartPoint::Branch(name.to_owned())
        });
        self.page.agent = Some(Agent {
            id: row.provider.clone(),
            name: wire::agents::name_or_id(&row.provider).to_owned(),
            picked: true,
        });
        self.page.why = None;
        self.page.start_afresh();
        let settings = row.status().settings.clone().unwrap_or_default();
        self.page.chosen = NewAgentChoices {
            model: settings.model,
            effort: settings.effort,
            permission: settings.permission,
            mode: settings.mode,
        };
        let chosen = &self.page.chosen;
        self.page.copied = (
            chosen.model.clone(),
            chosen.effort.clone(),
            chosen.permission.clone(),
        );
    }

    // --- starting -------------------------------------------------------------

    /// What a press would start.
    pub(super) fn target(&self, profile: &ProfileId, told: &Told) -> Option<Target> {
        let place = self.place(profile, told);
        let (on, of) = match place {
            RunsIn::NewSandbox => (
                self.provider(profile, told)?,
                self.repository(profile, told)?,
            ),
            RunsIn::Folder | RunsIn::NewWorktree => (
                self.page.device.id()?.clone(),
                self.page.folder.as_ref()?.path.clone(),
            ),
        };
        Some(Target {
            place,
            on: ByteKey(on),
            of,
            from: self.page.from.clone(),
            agent: self.page.agent.as_ref()?.id.clone(),
        })
    }

    pub(super) fn may_start(
        &self,
        profile: &ProfileId,
        manner: &Manner,
        told: &Told,
    ) -> Result<(), Why> {
        let page = &self.page;
        let place = self.place(profile, told);
        let sandbox = place == RunsIn::NewSandbox;
        if !sandbox {
            let host = self.host(profile, told).ok_or(Why::NoDevice)?;
            if !host.reachable() {
                return Err(Why::OutOfReach);
            }
        }
        if page.agent.is_none() {
            return Err(Why::NoAgent);
        }
        if manner.needs_words && page.message.is_blank() {
            return Err(Why::NothingWritten);
        }
        if sandbox {
            self.may_start_sandbox(profile, told)?;
        } else if page.folder.is_none() {
            return Err(Why::NoFolder);
        }
        if place != RunsIn::Folder {
            self.may_start_from(profile, told)?;
        }
        if let Err(problem) = page.called() {
            return Err(Why::NotAName(problem));
        }
        // What is not sent with the start holds nothing up.
        if !manner.first_message {
            return Ok(());
        }
        if !page.message.attached() {
            return Err(Why::StillAttaching);
        }
        let can = self.capabilities(profile, told);
        let attachments = page.message.prompt().attachments;
        if can.is_some_and(|can| crate::untaken_by(&can, &attachments).is_some()) {
            return Err(Why::NoImages);
        }
        Ok(())
    }

    /// The page goes with the agent, and the next one takes its place.
    fn start(
        &mut self,
        profile: &ProfileId,
        manner: &Manner,
        chats: &mut BTreeMap<ChatId, Chat>,
        sandboxes: &mut Sandboxes,
        cx: &mut Cx<'_>,
    ) -> NewAgentNews {
        let told = cx.told();
        let place = self.place(profile, told);
        let kind = self.kind(profile, told);
        // Both are looked for anew for the next page, with its own choices.
        let (files, personal) = (self.files.take(), self.personal.take());
        if let RunsIn::NewSandbox = place
            && let Some(files) = files
        {
            let picked = files.picked();
            if !picked.is_empty() {
                sandboxes.share_files(profile, files.repository, picked, cx);
            }
        }
        if let RunsIn::NewSandbox = place
            && !self.page.leaves_personal
            && let Some(request) = personal.and_then(|found| found.request())
        {
            sandboxes.copy_personal(profile, request, cx);
        }
        let asked = self
            .settings(place)
            .map(|it| crate::ControlsSummary::asked(&it));
        let next = self.page.next();
        self.last = Some(next.place());
        let page = std::mem::replace(&mut self.page, next);
        let start = Start::begin(profile, page, kind, manner.first_message, chats, cx);
        let chat = start.chat(profile);
        if let (Some(at), Some(asked)) = (chats.get_mut(&chat), asked) {
            at.card.asked_to_run = asked;
        }
        self.starts.push(start);
        self.take_returned();
        NewAgentNews::Started(chat)
    }

    /// Puts the oldest start that came back on the page, when nothing else
    /// is written there.
    pub(super) fn take_returned(&mut self) {
        if self.page.message.is_blank()
            && let Some(back) = self.returned.pop_front()
        {
            self.page = back;
            self.files = None;
        }
    }

    // --- after every step -----------------------------------------------------

    pub fn settle(
        &mut self,
        profile: &ProfileId,
        shown: bool,
        manner: &Manner,
        chats: &mut BTreeMap<ChatId, Chat>,
        sandboxes: &Sandboxes,
        cx: &mut Cx<'_>,
    ) -> Vec<NewAgentNews> {
        self.read_kept(profile, chats, cx);
        let news = self.settle_starts(profile, chats, cx);
        if !self.starts.is_empty() || !self.changes.is_empty() {
            cx.follow(Follow::Inventory(profile.clone()));
        }
        if let Some(unattached) = self.page.message.store(None, cx) {
            self.page.unattached = Some(unattached);
        }
        if shown != self.shown {
            self.shown = shown;
            match shown {
                true => self.take_returned(),
                false => self.left(),
            }
        }
        if shown {
            self.settle_page(profile, manner, cx);
            self.settle_place(profile, sandboxes, cx);
        }
        self.settle_folders(profile, cx);
        self.keep(profile, chats, cx);
        news
    }

    /// The person went elsewhere. What was chosen for a message nobody
    /// wrote goes with them.
    fn left(&mut self) {
        self.choosing = None;
        self.close_start_from();
        self.choose_repository(false);
        self.files = None;
        self.personal = None;
        self.not_changed = None;
        if self.page.message.is_blank() {
            self.page = match &self.last {
                Some(place) => Page::at(place.clone()),
                None => Page::default(),
            };
        }
    }

    /// Fills in what the person has not chosen, and takes out what is no
    /// longer there to choose.
    fn settle_page(&mut self, profile: &ProfileId, manner: &Manner, cx: &mut Cx<'_>) {
        let told = cx.told();
        // Nothing is decided from a list that is not whole.
        let Some(fleet) = told.fleet(profile).newest() else {
            return;
        };
        let devices = devices(profile, told);
        let has = |id: &Vec<u8>| devices.iter().any(|host| host.host_id() == id);
        if self.page.device.id().is_some_and(|id| !has(id)) {
            // With nothing written there is nothing to send to the wrong one.
            self.page.device = match self.page.message.is_blank() {
                true => Device::Any,
                false => Device::Gone,
            };
            self.page.folder = None;
            self.page.agent.take_if(|agent| !agent.picked);
            self.page.start_afresh();
        }
        // Where the device they had is gone, the person says which instead:
        // choosing for them would send what they wrote somewhere else.
        if self.page.device == Device::Any {
            let here = devices.iter().find(|host| host.here());
            // With none of its own to run agents on, the first there is.
            let first = || devices.iter().find(|host| host.reachable());
            if let Some(host) = here.or_else(first) {
                self.page.device = Device::On(host.host_id().to_vec());
            }
        }
        if self.place(profile, told) == RunsIn::NewSandbox {
            self.settle_sandbox_agent(profile, told);
        }
        let Some(host) = self.host(profile, told).cloned() else {
            return;
        };
        if self.page.folder.is_none() {
            let app = manner.folder.clone().filter(|_| host.here());
            self.page.folder = app.or_else(|| usual_folder(&host)).map(|path| Folder {
                path,
                in_repository: None,
            });
        }
        self.settle_agent(&host, fleet, manner);
        if matches!(self.page.why, Some(WhyNot::OutOfReach(_))) && host.reachable() {
            self.page.why = None;
        }
        let links = fleet.links(host.host_id());
        self.offers.settle(profile, &host, links, cx);
    }

    /// The agent stays as it is for as long as its device offers it: what
    /// the person is about to start does not change under them.
    fn settle_agent(&mut self, host: &HostEntry, fleet: &ui_state::FleetState, manner: &Manner) {
        // A device that lists none has not said yet.
        let Some(first) = host.providers.first() else {
            return;
        };
        if let Some(agent) = &mut self.page.agent
            && let Some(provider) = host.provider(&agent.id)
        {
            agent.name = provider.name().to_owned();
            return;
        }
        let last = fleet
            .roots()
            .max_by_key(|agent| agent.status().phase_since_ms)
            .filter(|_| manner.last_at_work)
            .and_then(|agent| host.provider(&agent.provider));
        // A sandbox has an agent of its own choosing with no device's.
        let sandbox = self.page.place == RunsIn::NewSandbox;
        if sandbox && self.page.agent.is_some() {
            return;
        }
        let next = last.unwrap_or(first);
        let was = self.page.agent.replace(Agent {
            id: next.provider.clone(),
            name: next.name().to_owned(),
            picked: false,
        });
        if let Some(was) = was {
            self.page.start_afresh();
            self.page.gave_way = was.picked.then_some(was.name);
        }
    }
}

impl Page {
    /// What it is to be called; left empty, the device names it.
    pub(super) fn called(&self) -> Result<Option<String>, wire::AgentNameProblem> {
        match wire::agent_name(&self.name.words().text) {
            Err(wire::AgentNameProblem::Empty) => Ok(None),
            named => named.map(Some),
        }
    }

    /// The agent's settings go back to its device's own.
    pub(super) fn start_afresh(&mut self) {
        self.chosen = NewAgentChoices::default();
        self.copied = (None, None, None);
    }

    fn place(&self) -> Place {
        Place {
            device: self.device.clone(),
            folder: self.folder.clone(),
            agent: self.agent.clone(),
            place: self.place,
            repository: self.repository.clone(),
        }
    }

    fn at(place: Place) -> Self {
        Self {
            device: place.device,
            folder: place.folder,
            agent: place.agent,
            place: place.place,
            repository: place.repository,
            ..Self::default()
        }
    }

    /// The page for the agent after this one: in the same place, with
    /// settings of its own.
    fn next(&self) -> Self {
        Self::at(self.place())
    }
}

/// The devices an agent can be started on, whether or not they can be
/// reached: a phone follows agents and runs none.
pub(super) fn devices<'a>(profile: &ProfileId, told: &'a Told) -> Vec<&'a HostEntry> {
    let fleet = told.fleet(profile).newest();
    let hosts = fleet.into_iter().flat_map(|fleet| fleet.hosts());
    let mut hosts: Vec<_> = hosts
        .filter(|host| host.trusted().is_some())
        .filter(|host| !platform(host).is_phone() && !host.is_sandbox())
        .collect();
    hosts.sort_by_key(|host| (!host.here(), host.name().to_lowercase()));
    hosts
}

pub(super) fn platform(host: &HostEntry) -> wire::Platform {
    let host = host.host.as_ref();
    host.map_or(wire::Platform::Unspecified, |host| host.platform())
}

pub(super) fn links(profile: &ProfileId, host: &[u8], told: &Told) -> u64 {
    let fleet = told.fleet_so_far(profile);
    fleet.map_or(0, |fleet| fleet.links(host))
}

fn reachable(profile: &ProfileId, id: &[u8], told: &Told) -> bool {
    let mut devices = devices(profile, told).into_iter();
    devices.any(|host| host.host_id() == id && host.reachable())
}

/// The folder an agent was last started in on the device, else the first it
/// lists.
fn usual_folder(host: &HostEntry) -> Option<String> {
    let used = host.folders.iter().filter(|at| at.last_used_ms.is_some());
    let last = used.max_by_key(|at| at.last_used_ms);
    Some(last.or(host.folders.first())?.path.clone())
}

/// Where planning and the permission are one setting, the permission it
/// comes after.
pub(super) fn plan_after(catalogue: &wire::Catalogue) -> Option<&str> {
    let mut modes = catalogue.modes.iter();
    let plan = modes.find(|mode| mode.plans && mode.holds_permission)?;
    Some(&plan.after_permission)
}
