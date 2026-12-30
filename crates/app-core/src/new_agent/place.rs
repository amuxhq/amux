//! Where a new agent runs and what it starts from: the folder it is asked
//! for in, a new worktree of that folder's repository, or a sandbox, which
//! is of a repository and needs no device to be on.

use sandbox_core::device::Trouble;
use wire::list_start_points_request::Of;
use wire::{SandboxTrouble, start_from};

use super::folders::in_repository;
use super::needs::NeedsCard;
use super::repositories::RepositoriesView;
use super::view::{AgentChoice, act};
use super::{NewAgent, NewAgentAct};
use crate::kit::{Cx, Given, Listening, Ms, ProfileId, Told};
use crate::sandboxes::files::RepositoryFiles;
use crate::sandboxes::personal::Importing;
use crate::sandboxes::{Known, Sandboxes, SignedOut, words};
use crate::{Button, NewAgentChoices, Notice, Offer, Why};

/// How long the branches are waited for before the menu stops saying so.
/// One can always be typed.
const PATIENCE_MS: Ms = 8_000;
/// With this many branches listed there may be others that were not.
const MAY_BE_MORE: usize = 100;
/// How many branches and pull requests the menu lists of each.
const LISTED: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum RunsIn {
    /// The folder itself.
    #[default]
    Folder,
    NewWorktree,
    NewSandbox,
}

/// What new work starts from.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum StartPoint {
    /// What is checked out in the folder, for a worktree. A sandbox has no
    /// folder to look at, and starts from the default branch.
    #[default]
    Usual,
    DefaultBranch,
    Branch(String),
    PullRequest(u32),
}

impl StartPoint {
    /// None is for the daemon to say.
    pub(super) fn wire(&self) -> Option<wire::StartFrom> {
        let at = match self {
            Self::Usual => return None,
            Self::DefaultBranch => start_from::At::DefaultBranch(wire::Empty::default()),
            Self::Branch(name) => start_from::At::Branch(name.clone()),
            Self::PullRequest(number) => start_from::At::PullRequest(*number),
        };
        Some(wire::StartFrom { at: Some(at) })
    }

    pub(super) fn of(from: Option<&wire::StartFrom>) -> Self {
        match from.and_then(|from| from.at.as_ref()) {
            None => Self::Usual,
            Some(start_from::At::DefaultBranch(_)) => Self::DefaultBranch,
            Some(start_from::At::Branch(name)) => Self::Branch(name.clone()),
            Some(start_from::At::PullRequest(number)) => Self::PullRequest(*number),
        }
    }

    /// What a person means by typing it: `#482`, `482` or a branch.
    fn typed(text: &str) -> Option<Self> {
        let text = text.trim();
        let number = text.strip_prefix('#').unwrap_or(text);
        if let Ok(number) = number.parse()
            && number > 0
        {
            return Some(Self::PullRequest(number));
        }
        let branch = !text.is_empty() && !text.starts_with(['-', '#', '/']);
        let bad = |letter: char| letter.is_whitespace() || "~^:?*[\\".contains(letter);
        (branch && !text.contains(bad) && !text.contains("..") && !text.ends_with('/'))
            .then(|| Self::Branch(text.to_owned()))
    }
}

/// Where it runs, of those there are.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceChoice {
    pub place: RunsIn,
    pub name: String,
    pub detail: String,
    pub chosen: bool,
    pub pick: Offer,
}

/// Everything a new sandbox can run on: picking one picks a sandbox.
#[derive(Clone, Debug, PartialEq)]
pub struct SandboxPlaces {
    /// "New Sandbox"
    pub title: String,
    /// What one is, or why there can be none of this folder.
    pub detail: String,
    pub rows: Vec<SandboxPlace>,
    /// Shows what else there is.
    pub more: SandboxPlace,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SandboxPlace {
    pub mark: PlaceMark,
    pub name: String,
    pub detail: Option<String>,
    /// What it takes first: "Set Up".
    pub first: Option<String>,
    pub chosen: bool,
    pub pick: Offer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceMark {
    Computer(wire::Platform),
    Cloud,
    Add,
}

/// What it starts from, and the menu of others.
#[derive(Clone, Debug, PartialEq)]
pub struct StartFromView {
    /// "main", "#482"
    pub name: String,
    pub open: bool,
    /// Opens the menu, or closes it.
    pub turn: Offer,
    pub search: Given,
    /// What Return does in the search: takes the one of that very name, else
    /// the first it found, else what is typed.
    pub enter: Offer,
    /// Those that hold what is searched for: the first group has no title.
    pub branches: Vec<StartRow>,
    pub pull_requests: Vec<StartRow>,
    /// What is typed, where nothing listed is called that. It comes last.
    pub typed: Option<StartRow>,
    /// Said while more may come.
    pub looking: Option<String>,
    /// Why some are not listed. One can be typed all the same.
    pub said: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StartRow {
    pub from: StartPoint,
    pub name: String,
    pub detail: Option<String>,
    pub chosen: bool,
    pub pick: Offer,
}

/// What there is to choose of a sandbox.
#[derive(Clone, Debug, PartialEq)]
pub struct NewSandboxView {
    /// The repository's name.
    pub repository: Option<String>,
    pub mark: Option<crate::Repository>,
    pub choose: RepositoriesView,
    pub needs: Option<NeedsCard>,
}

/// What was asked of the branches and pull requests there are.
#[derive(Debug, Default)]
pub(super) struct Points {
    of: Option<(Vec<u8>, Of)>,
    asked: Option<Listening<wire::ListStartPointsResponse>>,
    since: Ms,
    /// All that was said so far.
    found: Option<wire::ListStartPointsResponse>,
    /// It ended before all was said, or the device knows no such call.
    failed: bool,
    late: bool,
}

impl Points {
    /// Whether they are waited for still.
    fn looking(&self) -> bool {
        self.asked.is_some() && !self.late
    }

    /// Asks again whenever it is of something else.
    fn settle(&mut self, profile: &ProfileId, of: Option<(Vec<u8>, Of)>, cx: &mut Cx<'_>) {
        if self.of != of {
            let asked = of.as_ref().map(|(host, of)| {
                let list = wire::ListStartPointsRequest {
                    of: Some(of.clone()),
                };
                cx.host(profile, host).listen(list)
            });
            *self = Self {
                of,
                asked,
                since: cx.now,
                ..Self::default()
            };
        }
        if let Some(asked) = &mut self.asked {
            while let Some(found) = cx.next(asked) {
                self.found = Some(found);
            }
            if let Some(ended) = cx.ended(asked) {
                self.failed = ended.is_some();
                self.asked = None;
            }
        }
        let until = self.since + PATIENCE_MS;
        self.late = self.asked.is_some() && until <= cx.now;
        if self.asked.is_some() && !self.late {
            cx.wake(until);
        }
    }
}

/// Whether sandboxes run this agent: those amux can install there. One a
/// person added is a command of their own computer.
pub fn runs_in_sandboxes(provider: &str) -> bool {
    wire::agents::provider(provider).is_some()
}

/// An address a sandbox can clone: a local remote is a path.
pub fn clones(remote: &str) -> bool {
    let mut parts = remote.split('/');
    let host = parts.next().unwrap_or_default();
    host.contains('.')
        && !host.starts_with('.')
        && parts.filter(|part| !part.is_empty()).count() >= 2
}

impl NewAgent {
    /// Where it runs as the page stands: what was chosen may not be there
    /// to choose now.
    pub(super) fn place(&self, profile: &ProfileId, told: &Told) -> RunsIn {
        let worktree = || {
            let host = self.host(profile, told);
            let folder = self.page.folder.as_ref();
            folder.is_some_and(|folder| in_repository(folder, host) != Some(false))
        };
        match self.page.place {
            RunsIn::NewSandbox if Known::of(profile, told).is_some() => RunsIn::NewSandbox,
            RunsIn::NewWorktree if worktree() => RunsIn::NewWorktree,
            _ => RunsIn::Folder,
        }
    }

    /// The repository a sandbox would be of: the one picked, else that of
    /// the folder, else, with no folder, the first there is.
    pub(super) fn repository(&self, profile: &ProfileId, told: &Told) -> Option<String> {
        if let Some(picked) = &self.page.repository {
            return Some(picked.clone());
        }
        if self.page.folder.is_some() {
            let at = self.listed_folder(profile, told)?;
            let remote = at.checkout.as_ref()?.remote.clone();
            return remote.filter(|remote| clones(remote));
        }
        self.repositories(profile, told).into_iter().next()
    }

    /// What it would run on: the one picked while it is there to pick, else
    /// where the daemon would have it, else the first there is.
    pub(super) fn provider(&self, profile: &ProfileId, told: &Told) -> Option<Vec<u8>> {
        let known = Known::of(profile, told)?;
        let places = known.places();
        let picked = self.page.provider.as_ref();
        let picked = picked.filter(|id| places.contains(id));
        let connected = |id: &&Vec<u8>| known.provider(id).is_some();
        let repository = self.repository(profile, told);
        let usual = match repository.and_then(|address| known.repository(&address)) {
            Some(at) => &at.usual_sandbox_provider_id,
            None => &known.said.usual_sandbox_provider_id,
        };
        picked
            .or(Some(usual).filter(connected))
            .or_else(|| places.iter().find(connected))
            .or(places.first())
            .cloned()
    }

    /// Whether a branch is known not to be there: GitHub said which there are,
    /// or the repository has no other copy to have it. One that is only not
    /// listed may have been pushed since.
    fn lacks_branch(&self, name: &str, profile: &ProfileId, told: &Told) -> bool {
        let points = &self.points;
        let Some(found) = points.found.as_ref() else {
            return false;
        };
        if points.asked.is_some() || points.failed || found.branches.len() >= MAY_BE_MORE - 1 {
            return false;
        }
        let only_copy = || {
            let checkout = self.listed_folder(profile, told)?.checkout.as_ref()?;
            Some(self.place(profile, told) == RunsIn::NewWorktree && checkout.remote.is_none())
        };
        (found.no_pull_requests.is_none() || only_copy() == Some(true))
            && found.default_branch != name
            && !found.branches.iter().any(|at| at.name == name)
    }

    /// The branch it was to start from, where there is none of that name.
    fn missing_branch(&self, profile: &ProfileId, told: &Told) -> Option<&str> {
        match &self.page.from {
            StartPoint::Branch(name) if self.lacks_branch(name, profile, told) => Some(name),
            _ => None,
        }
    }

    /// The folder chosen, as its device lists it.
    fn listed_folder<'a>(&self, profile: &ProfileId, told: &'a Told) -> Option<&'a wire::Folder> {
        let path = &self.page.folder.as_ref()?.path;
        let mut listed = self.host(profile, told)?.folders.iter();
        listed.find(|at| at.path == *path)
    }

    /// The pull request chosen and not yet allowed, with what there is to
    /// say of it, unless its code is known to have been written inside.
    fn outside_pull(&self) -> Option<(u32, String)> {
        let StartPoint::PullRequest(number) = self.page.from else {
            return None;
        };
        let listed = self.points.found.iter();
        let mut listed = listed.flat_map(|found| &found.pull_requests);
        let listed = listed.find(|at| at.number == number);
        if listed.is_some_and(|at| !at.from_outside) {
            return None;
        }
        let sandbox = self.page.place == RunsIn::NewSandbox;
        let says = words::from_outside(number, listed.is_some(), sandbox);
        (self.page.allowed != Some(number)).then_some((number, says))
    }

    /// Who the start is told wrote its pull request.
    pub(super) fn outside_author(&self) -> Option<String> {
        let StartPoint::PullRequest(number) = self.page.from else {
            return None;
        };
        let listed = self.points.found.iter();
        let mut listed = listed.flat_map(|found| &found.pull_requests);
        match listed.find(|at| at.number == number) {
            Some(at) => at.from_outside.then(|| at.author.clone()),
            None => Some(String::new()),
        }
    }

    /// Whether a sandbox can be started as the page stands.
    pub(super) fn may_start_sandbox(&self, profile: &ProfileId, told: &Told) -> Result<(), Why> {
        let known = Known::of(profile, told).ok_or(Why::NoProvider)?;
        if self.repository(profile, told).is_none() {
            return Err(Why::NoRepository);
        }
        let provider = self.provider(profile, told).ok_or(Why::NoProvider)?;
        let trouble = known.provider(&provider).map(|at| at.trouble());
        let trouble = trouble.and_then(words::known);
        if trouble == Some(Trouble::DeviceOffline) {
            return Err(Why::OutOfReach);
        }
        // What passes by itself holds nothing up: the chat says it waits.
        if trouble.is_some_and(Trouble::only_the_person_can_fix_it) {
            return Err(Why::ProviderInTrouble);
        }
        let agent = self.page.agent.as_ref();
        if agent.is_some_and(|agent| {
            !words::works_signed_out(&agent.id) && Self::signed_in(known, &agent.id) != Some(true)
        }) {
            return Err(Why::ProviderInTrouble);
        }
        let mut listed = self.points.found.iter().flat_map(|found| &found.branches);
        let chosen = |name: &str| self.page.from == StartPoint::Branch(name.to_owned());
        if listed.any(|at| at.only_here && chosen(&at.name)) {
            return Err(Why::NotPushed);
        }
        // Started before they are known, it would go without them.
        let files = self.files.as_ref().is_none_or(RepositoryFiles::settled);
        let personal = self.personal.as_ref();
        let personal = personal.filter(|_| !self.page.leaves_personal);
        match files && !personal.is_some_and(Importing::looking) {
            true => Ok(()),
            false => Err(Why::StillLooking),
        }
    }

    /// Whether what it starts from is there and its code may run: that of a
    /// pull request from outside waits for the person's word, in a worktree
    /// as in a sandbox.
    pub(super) fn may_start_from(&self, profile: &ProfileId, told: &Told) -> Result<(), Why> {
        if self.missing_branch(profile, told).is_some() {
            return Err(Why::NoSuchBranch);
        }
        match self.outside_pull() {
            Some(_) => Err(Why::NotConfirmed),
            None => Ok(()),
        }
    }

    /// The settings chosen, and in a sandbox the permission that works
    /// unattended where the person picked none: nobody may be there to ask,
    /// and what the agent can reach is the sandbox's.
    pub(super) fn chosen(&self, place: RunsIn) -> NewAgentChoices {
        let mut chosen = self.page.chosen.clone();
        if place == RunsIn::NewSandbox
            && chosen.permission.is_none()
            && let (Some(device), Some(agent)) = (self.page.device.id(), &self.page.agent)
            && let Some(catalogue) = self.offers.catalogue(device, &agent.id)
        {
            chosen.permission = wire::permissions::unattended(catalogue, chosen.model.as_deref());
        }
        chosen
    }

    /// Those the device picked doesn't have, or all with no device: amux
    /// installs them in a sandbox, and they start on what is usual there.
    pub(super) fn agents_of_sandboxes(
        &self,
        profile: &ProfileId,
        on_device: &[AgentChoice],
    ) -> Vec<AgentChoice> {
        let known = wire::agents::PROVIDERS.iter();
        let agents = known.filter(|known| !on_device.iter().any(|it| it.agent == known.id));
        let chosen = self.page.agent.as_ref().map(|agent| agent.id.as_str());
        agents
            .map(|known| AgentChoice {
                agent: known.id.to_owned(),
                name: known.name.to_owned(),
                chosen: chosen == Some(known.id),
                signed_out: None,
                offered: super::Offered::Unavailable,
                settings: None,
                pick: Offer::Ready(act(profile, NewAgentAct::Agent(known.id.to_owned()))),
            })
            .collect()
    }

    /// An agent sandboxes run, where the one there is runs only on a device.
    pub(super) fn settle_sandbox_agent(&mut self, profile: &ProfileId, told: &Told) {
        let agent = self.page.agent.as_ref();
        if agent.is_some_and(|agent| runs_in_sandboxes(&agent.id)) {
            return;
        }
        let gave_way = agent.filter(|agent| agent.picked);
        let gave_way = gave_way.map(|agent| agent.name.clone());
        let Some(first) = self.agent_choices(profile, told).into_iter().next() else {
            return;
        };
        self.page.agent = Some(super::Agent {
            id: first.agent,
            name: first.name,
            picked: false,
        });
        self.page.start_afresh();
        self.page.gave_way = gave_way;
    }

    /// Whether sandboxes have a sign-in for this program that works; none
    /// where they never had one.
    pub(super) fn signed_in(known: Known<'_>, program: &str) -> Option<bool> {
        let mut sign_ins = known.said.sign_ins.iter();
        Some(sign_ins.find(|at| at.program == program)?.works)
    }

    /// The agent picked is signed out on the device picked.
    fn signed_out(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<Notice> {
        let host = self.host(profile, told)?;
        let agent = self.page.agent.as_ref()?;
        let provider = host.provider(&agent.id)?;
        if provider.signed_in != Some(false) {
            return None;
        }
        let descriptor = provider.descriptor.as_ref();
        let out = SignedOut {
            profile,
            program: &agent.id,
            name: provider.name(),
            on: Some(host),
            fleet: told.fleet_so_far(profile),
            said: &[],
            hint: descriptor.map_or("", |at| &at.sign_in_hint),
            then: "start it",
        };
        Some(out.notice(sandboxes))
    }

    pub(super) fn turn_file(&mut self, path: String, on: bool) {
        if let Some(files) = &mut self.files {
            files.turn(path, on);
        }
    }

    pub(super) fn start_from(&mut self, from: StartPoint) {
        self.page.from = from;
        // A number is another pull request in another repository.
        self.page.allowed = None;
        self.page.why = None;
        self.close_start_from();
    }

    pub(super) fn close_start_from(&mut self) {
        self.choosing_from = false;
        self.searching.clear();
    }

    /// Reads what the page needs for where it runs.
    pub(super) fn settle_place(
        &mut self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        cx: &mut Cx<'_>,
    ) {
        let told = cx.told();
        let place = self.place(profile, told);
        let repository = self.repository(profile, told);
        let here = told.fleet_so_far(profile).and_then(|fleet| fleet.here());
        let host = self.host(profile, told).filter(|host| host.reachable());
        let of_folder = || {
            let path = self.page.folder.as_ref()?.path.clone();
            Some((host?.host_id().to_vec(), Of::Folder(path)))
        };
        let of = match place {
            // A folder its device doesn't list is one it knows nothing of
            // until it is asked about it.
            RunsIn::Folder | RunsIn::NewSandbox
                if self.page.repository.is_none()
                    && self.listed_folder(profile, told).is_none() =>
            {
                of_folder()
            }
            RunsIn::Folder => None,
            RunsIn::NewWorktree => of_folder(),
            RunsIn::NewSandbox => here
                .zip(repository.clone())
                .map(|(here, repository)| (here.host_id().to_vec(), Of::Repository(repository))),
        };
        // What the first one does is said before it, with its files.
        let first = repository.filter(|repository| {
            place == RunsIn::NewSandbox
                && Known::of(profile, told).is_some_and(|known| {
                    let at = known.repository(repository);
                    at.is_none_or(|at| at.sets_up_first)
                })
        });
        self.points.settle(profile, of, cx);
        self.settle_repositories(profile, cx);
        if first.as_ref() != self.files.as_ref().map(|files| &files.repository) {
            self.files = first.map(|repository| {
                let turned = self.page.turned.get(&repository).cloned();
                RepositoryFiles::find(profile, repository, turned.unwrap_or_default(), cx)
            });
        }
        if let Some(files) = &mut self.files {
            files.settle(cx);
            if !files.turned.is_empty() {
                let of = files.repository.clone();
                self.page.turned.insert(of, files.turned.clone());
            }
        }
        let offers = self.files.is_some()
            && Known::of(profile, cx.told()).is_some_and(|known| {
                let here = known.fleet.and_then(|fleet| fleet.here());
                let is_computer = here.is_some_and(|here| here.platform().this().is_some());
                is_computer && super::needs::is_first_of_all(known) && !known.has_personal()
            });
        match &mut self.personal {
            _ if !offers => self.personal = None,
            Some(found) => drop(found.settle(cx)),
            None => self.personal = Some(Importing::find(profile, cx)),
        }
        self.settle_needs(profile, sandboxes, cx.told());
        if place == RunsIn::Folder {
            self.close_start_from();
        }
    }

    pub(super) fn place_choices(&self, profile: &ProfileId, told: &Told) -> Vec<PlaceChoice> {
        let host = self.host(profile, told);
        let folder = self.page.folder.as_ref();
        let there = match host {
            Some(host) if !host.here() => format!("on {}", host.name()),
            _ => "on this device".to_owned(),
        };
        let place = self.place(profile, told);
        let choice = |at: RunsIn, name: &str, detail: String| PlaceChoice {
            place: at,
            name: name.to_owned(),
            detail,
            chosen: place == at,
            pick: Offer::Ready(act(profile, NewAgentAct::RunIn(at))),
        };
        let mut choices = vec![choice(
            RunsIn::Folder,
            "This Folder",
            format!("Works in it as it is, {there}"),
        )];
        if folder.is_some_and(|folder| in_repository(folder, host) != Some(false)) {
            let there = match host {
                Some(host) if host.here() && host.platform() == wire::Platform::Macos => {
                    "on this Mac"
                }
                _ => &there,
            };
            let detail = format!("Its own folder and branch, {there}");
            choices.push(choice(RunsIn::NewWorktree, "New Worktree", detail));
        }
        choices
    }

    /// None where this daemon runs no sandboxes.
    pub(super) fn sandbox_places(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<SandboxPlaces> {
        let known = Known::of(profile, told)?;
        let there = known.places();
        let chosen = (self.place(profile, told) == RunsIn::NewSandbox)
            .then(|| self.provider(profile, told))
            .flatten();
        let rows = sandboxes.providers(profile, known).into_iter();
        let rows = rows.flat_map(|group| group.rows);
        let rows: Vec<_> = rows
            .filter(|row| there.contains(&row.provider.0))
            .map(|row| {
                let connected = known.provider(&row.provider.0).is_some();
                let first = row.button.as_ref().filter(|_| !connected);
                let is_off = connected && known.is_offline(&row.provider.0);
                SandboxPlace {
                    mark: row.computer.map_or(PlaceMark::Cloud, PlaceMark::Computer),
                    name: row.name,
                    detail: None,
                    first: first.map(|button| button.label.clone()),
                    chosen: chosen.as_ref() == Some(&row.provider.0),
                    pick: match first.map(|button| &button.act) {
                        // It can't be set up from here now.
                        Some(Offer::Disabled(why)) => Offer::Disabled(why.clone()),
                        _ if is_off => Offer::Disabled(Why::OutOfReach),
                        _ => Offer::Ready(act(profile, NewAgentAct::RunOn(row.provider))),
                    },
                }
            })
            .collect();
        let in_the_cloud = rows.iter().any(|row| row.mark == PlaceMark::Cloud);
        let (mark, name, detail) = match in_the_cloud {
            true => (PlaceMark::Add, "Add a Provider…", None),
            false => {
                let keeps_running = "Keeps running when your devices are off".to_owned();
                (PlaceMark::Cloud, "In the Cloud…", Some(keeps_running))
            }
        };
        let of_a_folder = self.page.folder.is_some() && self.page.repository.is_none();
        // Not of one that is still being looked at.
        let known = self.listed_folder(profile, told).is_some() || !self.points.looking();
        let has_none = of_a_folder && known && self.repository(profile, told).is_none();
        let detail_of = match has_none {
            true => "This folder has no repository to clone",
            false => "A machine of its own",
        };
        Some(SandboxPlaces {
            title: "New Sandbox".to_owned(),
            detail: detail_of.to_owned(),
            rows,
            more: SandboxPlace {
                mark,
                name: name.to_owned(),
                detail,
                first: None,
                chosen: false,
                pick: Offer::Ready(act(profile, NewAgentAct::RunElsewhere)),
            },
        })
    }

    /// Where it runs, as it stands beside what it is of: "New Sandbox on this
    /// Mac".
    pub(super) fn runs_in(&self, profile: &ProfileId, told: &Told) -> String {
        match self.place(profile, told) {
            RunsIn::Folder => "This Folder".to_owned(),
            RunsIn::NewWorktree => "New Worktree".to_owned(),
            RunsIn::NewSandbox => {
                let known = Known::of(profile, told).zip(self.provider(profile, told));
                match known {
                    Some((known, id)) => format!("New Sandbox on {}", known.computer(&id, false)),
                    None => "New Sandbox".to_owned(),
                }
            }
        }
    }

    pub(super) fn start_from_view(
        &self,
        profile: &ProfileId,
        told: &Told,
    ) -> Option<StartFromView> {
        let place = self.place(profile, told);
        // One is chosen of a repository.
        let of_none = || self.repository(profile, told).is_none();
        if place == RunsIn::Folder || (place == RunsIn::NewSandbox && of_none()) {
            return None;
        }
        let nothing = wire::ListStartPointsResponse::default();
        let found = self.points.found.as_ref().unwrap_or(&nothing);
        let default = match found.default_branch.as_str() {
            "" => "Default Branch",
            branch => branch,
        };
        let from = match &self.page.from {
            StartPoint::Usual if place == RunsIn::NewSandbox => &StartPoint::DefaultBranch,
            from => from,
        };
        let sandbox = place == RunsIn::NewSandbox;
        let row = |at: StartPoint, name: String, detail: Option<String>| StartRow {
            chosen: *from == at,
            pick: Offer::Ready(act(profile, NewAgentAct::StartFrom(at.clone()))),
            from: at,
            name,
            detail,
        };
        let typed = self.searching.words().text.trim().to_lowercase();
        let holds = |text: &str| text.to_lowercase().contains(typed.trim_start_matches('#'));
        let mut branches = Vec::new();
        if place == RunsIn::NewWorktree && typed.is_empty() {
            branches.push(row(
                StartPoint::Usual,
                "What’s Checked Out".to_owned(),
                Some("A new branch from this folder’s last commit".to_owned()),
            ));
        }
        if holds(default) {
            let detail = match found.default_branch.is_empty() {
                true => "A new branch from the latest of it".to_owned(),
                false => format!("A new branch from the latest {default}"),
            };
            branches.push(row(
                StartPoint::DefaultBranch,
                default.to_owned(),
                Some(detail),
            ));
        }
        let listed = found.branches.iter().filter(|at| holds(&at.name));
        branches.extend(listed.take(LISTED).map(|at| {
            let commits = match at.unpushed_commits {
                1 => "1 commit".to_owned(),
                count => format!("{count} commits"),
            };
            if sandbox && at.only_here {
                let from = StartPoint::Branch(at.name.clone());
                let detail = "Only on this device. Push it to start from it".to_owned();
                return StartRow {
                    pick: Offer::Disabled(Why::NotPushed),
                    ..row(from, at.name.clone(), Some(detail))
                };
            }
            let detail = match (at.checked_out, at.unpushed_commits) {
                // A sandbox clones what was pushed.
                (true, 1..) if sandbox => Some(format!(
                    "Checked out here. Push {commits} first to include them"
                )),
                (false, 1..) if sandbox => Some(format!("Push {commits} first to include them")),
                (true, _) => Some("Checked out here".to_owned()),
                (false, _) => None,
            };
            row(StartPoint::Branch(at.name.clone()), at.name.clone(), detail)
        }));
        let pulls = found
            .pull_requests
            .iter()
            .filter(|at| holds(&at.title) || holds(&at.branch) || holds(&at.number.to_string()));
        let pull_requests: Vec<StartRow> = pulls
            .take(LISTED)
            .map(|at| {
                let comments = match at.comments {
                    0 => None,
                    1 => Some("1 comment".to_owned()),
                    count => Some(format!("{count} comments")),
                };
                let failing = at.checks_failing.then(|| "checks failing".to_owned());
                let outside = at.from_outside.then(|| "from outside".to_owned());
                let parts = [Some(at.branch.clone()), comments, failing, outside];
                let parts: Vec<String> = parts.into_iter().flatten().collect();
                row(
                    StartPoint::PullRequest(at.number),
                    format!("#{} {}", at.number, at.title),
                    Some(parts.join(" · ")),
                )
            })
            .collect();
        // One that is not listed can be named all the same.
        let named = StartPoint::typed(&self.searching.words().text);
        let mut rows = branches.iter().chain(&pull_requests);
        let called = rows.find(|row| {
            Some(&row.from) == named.as_ref() || row.name == self.searching.words().text.trim()
        });
        let named = named.filter(|_| called.is_none()).map(|named| {
            let (name, detail) = match &named {
                StartPoint::PullRequest(number) => {
                    (format!("#{number}"), "Continue this pull request")
                }
                _ => {
                    let name = self.searching.words().text.trim().to_owned();
                    (name, "A new branch from this one")
                }
            };
            if let StartPoint::Branch(branch) = &named
                && self.lacks_branch(branch, profile, told)
            {
                return StartRow {
                    pick: Offer::Disabled(Why::NoSuchBranch),
                    ..row(named, name, Some("There is no such branch".to_owned()))
                };
            }
            row(named, name, Some(detail.to_owned()))
        });
        let looking = self.points.looking().then(|| match self.points.found {
            Some(_) => "Looking for pull requests…".to_owned(),
            None => "Looking for branches…".to_owned(),
        });
        let said = match self.points.failed || self.points.late {
            true => Some("Type a branch, or a pull request’s number.".to_owned()),
            false => found.no_pull_requests.clone(),
        };
        Some(StartFromView {
            name: match from {
                StartPoint::Usual => "What’s Checked Out".to_owned(),
                StartPoint::DefaultBranch => default.to_owned(),
                StartPoint::Branch(name) => name.clone(),
                StartPoint::PullRequest(number) => format!("#{number}"),
            },
            open: self.choosing_from,
            turn: Offer::Ready(act(profile, NewAgentAct::ChoosingFrom(!self.choosing_from))),
            enter: match typed.is_empty() {
                true => Offer::Hidden,
                false => {
                    let mut found = branches.iter().chain(&pull_requests).chain(&named);
                    let takes = called.or_else(|| found.next());
                    takes.map_or(Offer::Hidden, |row| row.pick.clone())
                }
            },
            search: self.searching.given(),
            branches,
            pull_requests,
            typed: named,
            looking,
            said,
        })
    }

    /// Why it did not start, where that may be what it was to start from.
    pub(super) fn did_not_start_from(&self) -> Option<String> {
        match (&self.page.why, &self.page.from) {
            (
                Some(super::WhyNot::Refused(words)),
                StartPoint::Branch(_) | StartPoint::PullRequest(_),
            ) => Some(words.clone()),
            _ => None,
        }
    }

    /// What keeps it from starting, or will hold it up.
    pub(super) fn notice(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<Notice> {
        let of = |does| Offer::Ready(act(profile, does));
        // Who wrote it may still be on its way.
        let outside = self.outside_pull().filter(|_| !self.points.looking());
        let asks = outside.map(|(number, title)| Notice {
            title,
            buttons: vec![
                Button {
                    label: "Use It".to_owned(),
                    act: of(NewAgentAct::AllowOutside(number)),
                },
                Button {
                    label: "Choose Another".to_owned(),
                    act: of(NewAgentAct::ChoosingFrom(true)),
                },
            ],
            ..Notice::default()
        });
        let missing = self.missing_branch(profile, told).map(|name| {
            let of = self.repository(profile, told);
            let of = of.map(|address| format!(" in {}", words::repository(&address)));
            format!("There is no branch {name}{}.", of.unwrap_or_default())
        });
        let asks = missing
            .or_else(|| self.did_not_start_from())
            .map_or(asks, |title| {
                Some(Notice {
                    title,
                    buttons: vec![Button {
                        label: "Choose Another".to_owned(),
                        act: of(NewAgentAct::ChoosingFrom(true)),
                    }],
                    ..Notice::default()
                })
            });
        match self.place(profile, told) {
            RunsIn::Folder => self.signed_out(profile, sandboxes, told),
            RunsIn::NewWorktree => self.signed_out(profile, sandboxes, told).or(asks),
            RunsIn::NewSandbox => {
                let known = Known::of(profile, told)?;
                let provider = self.provider(profile, told)?;
                // How far one is that gets ready stands with what is needed.
                let trouble = known.provider(&provider).map(|at| at.trouble());
                let trouble = trouble
                    .filter(|trouble| *trouble != SandboxTrouble::DeviceGettingReady)
                    .and_then(|_| known.provider_notice(profile, &provider, sandboxes));
                trouble.or(asks)
            }
        }
    }

    pub(super) fn sandbox_view(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<NewSandboxView> {
        if self.place(profile, told) != RunsIn::NewSandbox {
            return None;
        }
        let repository = self.repository(profile, told);
        Some(NewSandboxView {
            mark: repository.and_then(|address| crate::Repository::of(Some(&address), "")),
            repository: self.repository_name(profile, told),
            choose: self.repositories_view(profile, sandboxes, told),
            needs: self.needs(profile, sandboxes, told),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_names_a_branch_or_a_pull_request() {
        let branch = |name: &str| Some(StartPoint::Branch(name.into()));
        for (typed, meant) in [
            ("482", Some(StartPoint::PullRequest(482))),
            (" #482 ", Some(StartPoint::PullRequest(482))),
            ("rails-8-1", branch("rails-8-1")),
            ("ada/fix.totals", branch("ada/fix.totals")),
            ("0", branch("0")),
            ("", None),
            ("#totals", None),
            ("two words", None),
            ("--upload-pack=x", None),
            ("a..b", None),
        ] {
            assert_eq!(StartPoint::typed(typed), meant, "{typed:?}");
        }
    }

    #[test]
    fn only_a_remote_somebody_serves_can_be_cloned() {
        assert!(clones("github.com/acme/shop"));
        assert!(clones("git.example.com/a/b/c"));
        for local in ["/Users/ada/shop.git", "../shop", "shop", "github.com/acme"] {
            assert!(!clones(local), "{local}");
        }
    }
}
