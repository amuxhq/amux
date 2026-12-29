//! Where a new agent runs and what it starts from: the folder it is asked
//! for in, a new worktree of that folder's repository, or a sandbox, which
//! is of a repository and needs no device to be on.

use std::collections::BTreeMap;

use wire::list_start_points_request::Of;
use wire::{ByteKey, SandboxTrouble, start_from};

use super::folders::in_repository;
use super::view::{AgentChoice, act};
use super::{NewAgent, NewAgentAct};
use crate::kit::{Cx, Given, Listening, Ms, ProfileId, Told};
use crate::sandboxes::files::RepositoryFiles;
use crate::sandboxes::{
    AddsFile, FileTick, Known, ProviderOffer, SandboxButton, SandboxNotice, Sandboxes,
    SandboxesAct, SignedOut, words,
};
use crate::{NewAgentChoices, Offer, Why};

/// How long the branches are waited for before the menu stops saying so.
/// One can always be typed.
const PATIENCE_MS: Ms = 8_000;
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
    pub repositories: Vec<RepositoryChoice>,
    /// What it runs on.
    pub runs_on: Option<String>,
    /// Asked over the offers, while nothing is connected.
    pub asks: Option<String>,
    pub providers: Vec<ProviderChoice>,
    /// What else could be connected. With no provider these are what the
    /// page asks for.
    pub offers: Vec<ProviderOffer>,
    pub first: Option<FirstSandbox>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepositoryChoice {
    pub address: String,
    pub name: String,
    pub mark: Option<crate::Repository>,
    pub chosen: bool,
    pub pick: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderChoice {
    pub provider: ByteKey,
    pub name: String,
    pub chosen: bool,
    pub pick: Offer,
}

/// The repository has had no sandbox: what happens first, and the files
/// it can be given.
#[derive(Clone, Debug, PartialEq)]
pub struct FirstSandbox {
    pub title: String,
    /// What comes before the task there.
    pub words: String,
    pub files: Vec<FileTick>,
    /// Said over the files; absent with none, and none that can be added.
    pub files_title: Option<String>,
    pub files_words: Option<String>,
    pub adds: Option<AddsFile>,
    /// Why they could not be looked for, or one could not be added.
    pub problem: Option<String>,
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
        let host = self.host(profile, told);
        if let Some(folder) = &self.page.folder {
            let mut listed = host?.folders.iter();
            let at = listed.find(|at| at.path == folder.path)?;
            let remote = at.checkout.as_ref()?.remote.clone();
            return remote.filter(|remote| clones(remote));
        }
        self.repositories(profile, told).into_iter().next()
    }

    /// Every repository there is to start a sandbox of: those that had one,
    /// and those the person's devices have checked out.
    fn repositories(&self, profile: &ProfileId, told: &Told) -> Vec<String> {
        let had = Known::of(profile, told).into_iter();
        let had = had.flat_map(|known| known.said.repositories.iter().map(|at| &at.address));
        let devices = super::rules::devices(profile, told).into_iter();
        let folders = devices.flat_map(|host| &host.folders);
        let remotes = folders.filter_map(|at| at.checkout.as_ref()?.remote.as_ref());
        let mut all: Vec<String> = had
            .chain(remotes.filter(|at| clones(at)))
            .cloned()
            .collect();
        all.sort_by_key(|at| (words::repository(at).to_lowercase(), at.clone()));
        all.dedup();
        all
    }

    /// What it would run on: the one picked while it is still connected,
    /// else the first.
    pub(super) fn provider(&self, known: Known<'_>) -> Option<Vec<u8>> {
        let picked = self.page.provider.as_ref();
        let picked = picked.filter(|id| known.provider(id).is_some());
        let first = || known.said.providers.first().map(|at| &at.provider_id);
        picked.or_else(first).cloned()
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
        let provider = self.provider(known).ok_or(Why::NoProvider)?;
        let trouble = known.provider(&provider).map(|at| at.trouble());
        // What passes by itself holds nothing up: the chat says it waits.
        if let Some(SandboxTrouble::SignIn | SandboxTrouble::Plan | SandboxTrouble::NeedsPro) =
            trouble
        {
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
        match listed.any(|at| at.only_here && chosen(&at.name)) {
            true => Err(Why::NotPushed),
            false => Ok(()),
        }
    }

    /// Whether the code it starts from may run: that of a pull request from
    /// outside waits for the person's word, in a worktree as in a sandbox.
    pub(super) fn may_run_its_code(&self) -> Result<(), Why> {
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
    fn signed_in(known: Known<'_>, program: &str) -> Option<bool> {
        let mut sign_ins = known.said.sign_ins.iter();
        Some(sign_ins.find(|at| at.program == program)?.works)
    }

    /// What is said where sandboxes are not signed in to this program.
    fn unsigned(
        profile: &ProfileId,
        known: Known<'_>,
        program: &str,
        sandboxes: &Sandboxes,
    ) -> Option<SandboxNotice> {
        let title = match Self::signed_in(known, program) {
            Some(true) => return None,
            // It works without, and a key found here makes it work better.
            None if words::works_signed_out(program) && known.key_here(program).is_none() => {
                return None;
            }
            Some(false) => words::signed_out(program),
            None => words::not_signed_in(program),
        };
        let mut buttons = Vec::new();
        if words::signs_in(program) {
            let sign_in = SandboxesAct::SignIn(program.to_owned());
            buttons.push(sandboxes.button(profile, "Sign In", sign_in));
        }
        if known.key_here(program).is_some() {
            let share = SandboxesAct::ShareKey(program.to_owned());
            buttons.push(sandboxes.button(profile, words::USE_KEY, share));
        }
        Some(SandboxNotice {
            title,
            detail: (program == words::GITHUB).then(|| words::PRIVATE_NEEDS_GITHUB.to_owned()),
            waits: false,
            starts_from_ms: None,
            buttons,
        })
    }

    /// The agent picked is signed out on the device picked.
    fn signed_out(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<SandboxNotice> {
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
        let notice = out.notice(sandboxes);
        Some(SandboxNotice {
            title: notice.title,
            detail: Some(notice.detail).filter(|detail| !detail.is_empty()),
            waits: false,
            starts_from_ms: None,
            buttons: notice.button.into_iter().collect(),
        })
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
    pub(super) fn settle_place(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let told = cx.told();
        let place = self.place(profile, told);
        let repository = self.repository(profile, told);
        let here = told.fleet_so_far(profile).and_then(|fleet| fleet.here());
        let of = match place {
            RunsIn::Folder => None,
            RunsIn::NewWorktree => {
                let host = self.host(profile, told).filter(|host| host.reachable());
                let folder = self.page.folder.as_ref();
                host.zip(folder)
                    .map(|(host, at)| (host.host_id().to_vec(), Of::Folder(at.path.clone())))
            }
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
        if first.as_ref() != self.files.as_ref().map(|files| &files.repository) {
            self.files = first.map(|repository| RepositoryFiles::find(profile, repository, cx));
        }
        if let Some(files) = &mut self.files {
            files.settle(cx);
        }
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
        let known = Known::of(profile, told);
        let runs_on = known.and_then(|known| Some(known.provider_name(&self.provider(known)?)));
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
            let detail = format!("Its own branch, {there}");
            choices.push(choice(RunsIn::NewWorktree, "New Worktree", detail));
        }
        if known.is_some() {
            let detail = match runs_on {
                Some(name) => {
                    format!("A machine of its own on {name}. Goes on with your devices off")
                }
                None => "A machine of its own. Goes on with your devices off".to_owned(),
            };
            choices.push(choice(RunsIn::NewSandbox, "New Sandbox", detail));
        }
        choices
    }

    pub(super) fn start_from_view(
        &self,
        profile: &ProfileId,
        told: &Told,
    ) -> Option<StartFromView> {
        let place = self.place(profile, told);
        if place == RunsIn::Folder {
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
                    (format!("#{number}"), "Carry on with this pull request")
                }
                _ => {
                    let name = self.searching.words().text.trim().to_owned();
                    (name, "A new branch from this one")
                }
            };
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

    /// What keeps it from starting, or will hold it up.
    pub(super) fn notice(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<SandboxNotice> {
        let of = |does| Offer::Ready(act(profile, does));
        // Who wrote it may still be on its way.
        let outside = self.outside_pull().filter(|_| !self.points.looking());
        let asks = outside.map(|(number, title)| SandboxNotice {
            title,
            detail: None,
            waits: false,
            starts_from_ms: None,
            buttons: vec![
                SandboxButton {
                    label: "Use It".to_owned(),
                    act: of(NewAgentAct::AllowOutside(number)),
                },
                SandboxButton {
                    label: "Choose Another".to_owned(),
                    act: of(NewAgentAct::ChoosingFrom(true)),
                },
            ],
        });
        match self.place(profile, told) {
            RunsIn::Folder => self.signed_out(profile, sandboxes, told),
            RunsIn::NewWorktree => self.signed_out(profile, sandboxes, told).or(asks),
            RunsIn::NewSandbox => {
                let known = Known::of(profile, told)?;
                let provider = self.provider(known)?;
                let agent = self.page.agent.iter().map(|agent| agent.id.as_str());
                let unsigned = |of| Self::unsigned(profile, known, of, sandboxes);
                let agent = agent.filter_map(unsigned).next();
                let trouble = known.provider_notice(profile, &provider, sandboxes);
                let said = trouble.or(agent).or(asks);
                said.or_else(|| unsigned(words::GITHUB))
            }
        }
    }

    pub(super) fn sandbox_view(
        &self,
        profile: &ProfileId,
        sandboxes: &Sandboxes,
        told: &Told,
    ) -> Option<NewSandboxView> {
        let known = Known::of(profile, told)?;
        if self.place(profile, told) != RunsIn::NewSandbox {
            return None;
        }
        let of = |does| Offer::Ready(act(profile, does));
        let repository = self.repository(profile, told);
        let provider = self.provider(known);
        let all = self.repositories(profile, told);
        let mut names: BTreeMap<&str, usize> = BTreeMap::new();
        for address in &all {
            *names.entry(words::repository(address)).or_default() += 1;
        }
        // Two of one name are told apart by whose they are.
        let named = |address: &str| {
            let name = words::repository(address);
            match names.get(name) {
                Some(2..) => address.split_once('/').map_or(address, |(_, rest)| rest),
                _ => name,
            }
            .to_owned()
        };
        let first = self.files.as_ref().filter(|files| !files.looking());
        let first = first.map(|files| {
            let ticks = files.ticks(|path, on| of(NewAgentAct::TurnFile { path, on }));
            let adds = files.adds();
            let has_files = adds.is_some() || !ticks.is_empty();
            FirstSandbox {
                title: words::first_sandbox(words::repository(&files.repository)),
                words: words::sets_up_first(
                    words::repository(&files.repository),
                    files.has_script(),
                ),
                files_title: has_files.then(|| words::GIT_HAS_NOT.to_owned()),
                files_words: has_files.then(|| {
                    "Sandboxes get those you tick. Agents will be able to read them.".to_owned()
                }),
                adds,
                problem: files.failed(),
                files: ticks,
            }
        });
        Some(NewSandboxView {
            repositories: (all.iter())
                .map(|address| RepositoryChoice {
                    name: named(address),
                    mark: crate::Repository::of(Some(address), ""),
                    chosen: repository.as_ref() == Some(address),
                    pick: of(NewAgentAct::Repository(address.clone())),
                    address: address.clone(),
                })
                .collect(),
            repository: repository.map(|address| named(&address)),
            asks: (provider.is_none()).then(|| words::WHERE.to_owned()),
            runs_on: provider.as_ref().map(|id| known.provider_name(id)),
            providers: (known.said.providers.iter())
                .map(|at| ProviderChoice {
                    provider: ByteKey(at.provider_id.clone()),
                    name: known.provider_name(&at.provider_id),
                    chosen: provider.as_ref() == Some(&at.provider_id),
                    pick: of(NewAgentAct::RunOn(ByteKey(at.provider_id.clone()))),
                })
                .collect(),
            offers: sandboxes.offers(profile, known),
            first,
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
