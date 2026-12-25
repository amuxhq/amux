use ui_state::{JobStop, Key, PhaseView, Refusal, SessionState};
use wire::{BackgroundKind, ChangeTotals, HostEntry};

use super::rules::{offers, runs};
use super::{AgentSetting, AskedOfAgent, Card, CardAct, Cards, Overview, Section};
use crate::card::overview::Overview as UnderWay;
use crate::feed::FeedAct;
use crate::kit::{ChatId, Memo, Shared, Told};
use crate::review::ReviewAct;
use crate::{
    Act, ChildStanding, ControlsSummary, EffortChoice, FamilyHeader, FleetCard, JobRow, ModeChoice,
    ModelChoice, Offer, PermissionChoice, ServerView, SettingChange, TasksView, Why,
};

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CardView {
    /// Whether it is open, where it is opened.
    pub open: bool,
    /// Opens it, or closes it.
    pub turn: Offer,
    pub works_in: WorksIn,
    pub runs_on: Shared<RunsOn>,
    /// The list of settings that is open to pick from.
    pub picking: Option<AgentSetting>,
    /// Puts that list away.
    pub stop_picking: Offer,
    /// The agent that started this one.
    pub parent: Option<RelatedAgent>,
    pub tasks: Option<TasksView>,
    /// Tool servers the agent is without: those that failed, then those that
    /// only wait to be signed in to.
    pub servers: Vec<ServerView>,
    pub jobs: Vec<JobLine>,
    /// The agents it started that are worth a line, those waiting on the
    /// person first.
    pub subagents: Vec<RelatedAgent>,
    /// Those that are over, which are one line between them.
    pub over: Vec<RelatedAgent>,
    /// The parts with something in them, in the card's order.
    pub sections: Vec<SectionLine>,
    /// It says something the chat's own title does not: a repository, a
    /// folder to open here, the agent that started this one, or a part with
    /// something in it. A card that would only name a folder is not.
    pub worth_showing: bool,
    /// The one thing most worth knowing of what is under way: what the edge
    /// of a card that is pulled in says.
    pub live: Option<LiveWork>,
    /// Just now that went live, or the person's turn came: the edge says it
    /// in words, for a moment or until they go on with something.
    pub speaks: bool,
    /// The card leans in while the edge speaks, to show what it is the edge
    /// of.
    pub teaches: bool,
    pub stopping: Option<StopQuestion>,
    /// Stops the agent itself, where it runs inside another.
    pub stop_agent: Offer,
    /// The last thing asked of the agent that was not done.
    pub not_done: Option<NotDoneView>,
}

/// Where the agent works.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WorksIn {
    /// Whole; empty while it is not known.
    pub folder: String,
    /// That folder is on this device.
    pub here: bool,
    /// The folder is in a repository, on this branch unless it is detached.
    /// Said once the folder has been read: an agent just started has only
    /// where its folder is.
    pub repository: bool,
    pub branch: Option<String>,
    /// The branch its own was made from.
    pub base: Option<String>,
    /// There are changes of its own to review, or will be. What an agent
    /// inside another changes is the other's.
    pub reviews: bool,
    pub changes: Option<ChangeTotals>,
    /// Brings up the review, where there is one.
    pub review: Offer,
}

/// What it runs on, as it says itself, and what can be picked.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RunsOn {
    pub models: Vec<ModelLine>,
    pub efforts: Vec<EffortLine>,
    pub permissions: Vec<PermissionLine>,
    pub modes: Vec<ModeLine>,
    /// What runs now, in the few words beside a composer.
    pub controls: ControlsSummary,
    /// For a single key.
    pub next: Offer,
    /// Opens the first of the lists with anything in it, or closes it.
    pub settings: Offer,
}

/// `pick` is there for what would change something.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ModelLine {
    pub choice: ModelChoice,
    pub pick: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EffortLine {
    pub choice: EffortChoice,
    pub pick: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PermissionLine {
    pub choice: PermissionChoice,
    pub pick: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ModeLine {
    pub choice: ModeChoice,
    pub pick: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RelatedAgent {
    pub card: FleetCard,
    /// How it stands to the one that started it; nothing of the one that
    /// started this one.
    pub standing: Option<ChildStanding>,
    pub go: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct JobLine {
    pub words: String,
    pub kind: BackgroundKind,
    pub started_at_ms: i64,
    /// AskedOfAgent to end, and not over yet.
    pub stopping: bool,
    /// Why the provider did not stop it, in its own words.
    pub refused: Option<String>,
    pub stop: Offer,
    /// Goes to the step that started it.
    pub show: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SectionLine {
    pub section: Section,
    /// How many lines it has, but for servers. Of tasks, how many are done.
    pub count: u32,
    pub folded: bool,
    /// What its heading says even when it is folded.
    pub urgent: Option<Urgent>,
    pub fold: Offer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Urgent {
    /// An agent waits on the person.
    Waiting,
    /// An agent failed.
    Failed,
    /// A tool server failed.
    Server,
}

/// What is going on around a chat, in the few words there is room for.
/// Changed files and a server that failed are on the card too, but neither
/// is under way.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LiveWork {
    /// Agents wait on the person: how many, and the name of a single one.
    Waiting {
        name: Option<String>,
        count: u32,
    },
    Tasks {
        done: u32,
        total: u32,
    },
    Subagents(u32),
    Background(u32),
}

impl LiveWork {
    pub fn needs_you(&self) -> bool {
        matches!(self, Self::Waiting { .. })
    }
}

/// Whether to stop a job or the agent itself, which cannot be had back.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StopQuestion {
    /// The job, as its line names it; absent when it is the agent itself.
    pub job: Option<String>,
    pub stop: Offer,
    pub keep: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NotDoneView {
    pub asked: AskedOfAgent,
    /// Absent when nobody knows whether it was done.
    pub why: Option<Refusal>,
    pub put_away: Offer,
}

/// What is built again only when the agent or the list says something.
#[derive(Debug, Default)]
pub(super) struct Built {
    under_way: Memo<u64, UnderWay>,
    runs_on: Memo<u64, RunsOn>,
    family: Memo<u64, Option<FamilyHeader>>,
}

/// What the card's parts have in them.
struct Shown<'a> {
    tasks: Option<&'a TasksView>,
    servers: &'a [ServerView],
    jobs: &'a [JobLine],
    subagents: &'a [RelatedAgent],
}

impl Card {
    /// Absent until the chat's own agent is known.
    pub fn view(&self, chat: &ChatId, cards: &Cards, told: &Told) -> Option<CardView> {
        let state = told.session(chat)?.state();
        let of = |act| Act::Card(chat.clone(), act);
        let under_way = self.under_way(state);
        let open = match cards.way {
            Overview::Beside => true,
            Overview::Pane => cards.is_open(chat),
            Overview::PulledIn => self.open,
        };
        let family = self.family(chat, told);
        let line = |card: &FleetCard, standing| RelatedAgent {
            go: Offer::Ready(of(CardAct::GoTo(card.agent.clone()))),
            card: card.clone(),
            standing,
        };
        let children = family.iter().flat_map(|family| &family.children);
        let (over, subagents): (Vec<_>, Vec<_>) = children
            .map(|child| line(&child.card, Some(child.standing)))
            .partition(|child| child.standing == Some(ChildStanding::Over));
        let (mut servers, sign_in): (Vec<_>, Vec<_>) =
            (under_way.failed_servers.iter().cloned()).partition(|server| !server.needs_auth);
        servers.extend(sign_in);
        let jobs: Vec<JobLine> = jobs(&under_way).map(|job| job_line(chat, job)).collect();
        let shown = Shown {
            tasks: under_way.tasks.as_ref(),
            servers: &servers,
            jobs: &jobs,
            subagents: &subagents,
        };
        let works_in = works_in(chat, state, told);
        let parent = (family.as_ref())
            .and_then(|family| family.parent.as_ref())
            .map(|parent| line(parent, None));
        let sections = self.sections(chat, cards, &shown);
        let opens_here = works_in.here && !works_in.folder.is_empty();
        Some(CardView {
            // Known to be in a repository, though its branch is still to be
            // read: a card that came with that would push the chat aside.
            worth_showing: state.agent().git().is_some()
                || opens_here
                || parent.is_some()
                || !sections.is_empty(),
            open,
            turn: match cards.way {
                Overview::Beside => Offer::Hidden,
                _ if open => Offer::Ready(of(CardAct::Close)),
                _ => Offer::Ready(of(CardAct::Open)),
            },
            works_in,
            runs_on: self.runs_on(chat, state),
            picking: self.picking,
            stop_picking: match self.picking {
                Some(_) => Offer::Ready(of(CardAct::StopPicking)),
                None => Offer::Hidden,
            },
            parent,
            sections,
            live: self.live_work(chat, told),
            speaks: self.speaking.is_some(),
            teaches: self.speaking.is_some_and(|speaking| speaking.teaches),
            stopping: self.stop_question(chat, &under_way),
            stop_agent: stop_agent(chat, state),
            not_done: self.not_done(chat, state),
            tasks: under_way.tasks.clone(),
            servers,
            jobs,
            subagents,
            over,
        })
    }
}

/// Stops the agent itself, where it runs inside another. It asks first: what
/// ends a turn in any other chat would end this agent for good.
pub(crate) fn stop_agent(chat: &ChatId, state: &SessionState) -> Offer {
    match state.native_stop() {
        JobStop::Offered { key } | JobStop::Refused { key, .. } => {
            Offer::Ready(Act::Card(chat.clone(), CardAct::AskToStop(key)))
        }
        JobStop::Stopping => Offer::Disabled(Why::Working),
        JobStop::Unavailable => Offer::Hidden,
    }
}

impl Card {
    fn under_way(&self, state: &SessionState) -> Shared<UnderWay> {
        let built = &self.built.under_way;
        built.get(state.revision(), || crate::overview(state))
    }

    fn family(&self, chat: &ChatId, told: &Told) -> Shared<Option<FamilyHeader>> {
        let key = told.fleet_revision(&chat.profile);
        self.built.family.get(key, || {
            let fleet = told.fleet_so_far(&chat.profile)?;
            let here = fleet.here().map_or(&[][..], HostEntry::host_id);
            crate::family_header(fleet, here, &chat.agent.agent)
        })
    }

    fn runs_on(&self, chat: &ChatId, state: &SessionState) -> Shared<RunsOn> {
        self.built.runs_on.get(state.revision(), || {
            let view = crate::settings(state);
            let running = runs(state);
            let pick = |change: SettingChange| match running && offers(state, &view, &change) {
                true => Offer::Ready(Act::Card(chat.clone(), CardAct::Set(change))),
                false => Offer::Hidden,
            };
            let model = |choice: &ModelChoice| ModelLine {
                pick: pick(SettingChange::Model(choice.value.clone())),
                choice: choice.clone(),
            };
            let effort = |choice: &EffortChoice| EffortLine {
                pick: pick(SettingChange::Effort(choice.value.clone())),
                choice: choice.clone(),
            };
            let permission = |choice: &PermissionChoice| PermissionLine {
                pick: pick(SettingChange::Permission(choice.value.clone())),
                choice: choice.clone(),
            };
            let mode = |choice: &ModeChoice| ModeLine {
                pick: pick(SettingChange::Mode(choice.value.clone())),
                choice: choice.clone(),
            };
            // One the model does not take is not there to be picked.
            let permissions = view.permissions.iter();
            let permissions = permissions.filter(|one| one.settable || one.current);
            let next = crate::next_setting(state).filter(|_| running);
            let models: Vec<_> = view.models.iter().map(model).collect();
            let efforts: Vec<_> = view.efforts.iter().map(effort).collect();
            let permissions: Vec<_> = permissions.map(permission).collect();
            let modes: Vec<_> = view.modes.iter().map(mode).collect();
            let lists = [
                (AgentSetting::Model, models.is_empty()),
                (AgentSetting::Effort, efforts.is_empty()),
                (AgentSetting::Permission, permissions.is_empty()),
                (AgentSetting::Mode, modes.is_empty()),
            ];
            let first = lists.into_iter().find(|(_, empty)| !empty);
            let mut controls = crate::controls(state);
            if controls.model.is_none() {
                let asked = &self.asked_to_run;
                controls.model.clone_from(&asked.model);
                controls.effort = controls.effort.or_else(|| asked.effort.clone());
            }
            RunsOn {
                models,
                efforts,
                permissions,
                modes,
                controls,
                next: match next {
                    Some(_) => Offer::Ready(Act::Card(chat.clone(), CardAct::NextSetting)),
                    None => Offer::Hidden,
                },
                settings: match first {
                    Some((setting, _)) => {
                        Offer::Ready(Act::Card(chat.clone(), CardAct::PickFrom(setting)))
                    }
                    None => Offer::Hidden,
                },
            }
        })
    }

    fn sections(&self, chat: &ChatId, cards: &Cards, shown: &Shown<'_>) -> Vec<SectionLine> {
        let folded = cards.folded(chat);
        let folds = cards.way != Overview::PulledIn && cards.known();
        let there = |section: &Section| match section {
            Section::Tasks => shown.tasks.is_some(),
            Section::Background => !shown.servers.is_empty() || !shown.jobs.is_empty(),
            Section::Subagents => !shown.subagents.is_empty(),
        };
        let line = |section: Section| SectionLine {
            section,
            count: match section {
                Section::Tasks => shown.tasks.map_or(0, |tasks| tasks.done),
                Section::Background => shown.jobs.len() as u32,
                Section::Subagents => shown.subagents.len() as u32,
            },
            folded: folded.contains(&section),
            urgent: urgent(section, shown),
            fold: match folds {
                true => Offer::Ready(Act::Card(chat.clone(), CardAct::Fold(section))),
                false => Offer::Hidden,
            },
        };
        Section::ALL.into_iter().filter(there).map(line).collect()
    }

    pub(super) fn live_work(&self, chat: &ChatId, told: &Told) -> Option<LiveWork> {
        let state = told.session(chat)?.state();
        let under_way = self.under_way(state);
        let family = self.family(chat, told);
        let children = || family.iter().flat_map(|family| &family.children);
        let stand = |standing| children().filter(move |child| child.standing == standing);
        let waiting = stand(ChildStanding::Waiting).count() as u32;
        let running = stand(ChildStanding::Running).count() as u32;
        let jobs = jobs(&under_way).count() as u32;
        // A list it left unfinished is under way only while it works.
        let at_work = matches!(state.phase(), PhaseView::Working | PhaseView::NeedsYou);
        let tasks = under_way.tasks.as_ref();
        let tasks = tasks.filter(|tasks| at_work && tasks.done < tasks.total);
        if waiting > 0 {
            let one = stand(ChildStanding::Waiting)
                .next()
                .filter(|_| waiting == 1);
            return Some(LiveWork::Waiting {
                name: one.map(|child| child.card.name.clone()),
                count: waiting,
            });
        }
        if let Some(tasks) = tasks {
            return Some(LiveWork::Tasks {
                done: tasks.done,
                total: tasks.total,
            });
        }
        match (running, jobs) {
            (0, 0) => None,
            (0, jobs) => Some(LiveWork::Background(jobs)),
            (running, _) => Some(LiveWork::Subagents(running)),
        }
    }

    fn stop_question(&self, chat: &ChatId, under_way: &UnderWay) -> Option<StopQuestion> {
        let key = self.stopping.as_ref()?;
        let of = |act| Offer::Ready(Act::Card(chat.clone(), act));
        let job = jobs(under_way).find(|job| job.stop.key() == Some(key));
        Some(StopQuestion {
            job: job.map(|job| job.command.clone()),
            stop: of(CardAct::Stop(key.clone())),
            keep: of(CardAct::KeepRunning),
        })
    }

    fn not_done(&self, chat: &ChatId, state: &SessionState) -> Option<NotDoneView> {
        let not_done = self.not_done.as_ref()?;
        // It took after all, or somebody else has set it.
        if let AskedOfAgent::Set(change) = &not_done.asked
            && in_force(state, change)
        {
            return None;
        }
        Some(NotDoneView {
            asked: not_done.asked.clone(),
            why: not_done.why.clone(),
            put_away: Offer::Ready(Act::Card(chat.clone(), CardAct::PutAwayNotice)),
        })
    }
}

fn in_force(state: &SessionState, change: &SettingChange) -> bool {
    let view = crate::settings(state);
    match change {
        SettingChange::Model(value) => {
            (view.models.iter()).any(|one| one.current && one.value == *value)
        }
        SettingChange::Effort(value) => {
            (view.efforts.iter()).any(|one| one.current && one.value == *value)
        }
        SettingChange::Permission(value) => {
            (view.permissions.iter()).any(|one| one.current && one.value == *value)
        }
        SettingChange::Mode(value) => {
            (view.modes.iter()).any(|one| one.current && one.value == *value)
        }
    }
}

/// What it runs in the background. The agents its provider runs inside it
/// are listed among its agents.
fn jobs(under_way: &UnderWay) -> impl Iterator<Item = &JobRow> {
    let jobs = under_way.jobs.iter();
    jobs.filter(|job| job.kind != BackgroundKind::Subagent)
}

fn job_line(chat: &ChatId, job: &JobRow) -> JobLine {
    let show = |key: &Key| Act::Feed(chat.clone(), FeedAct::Step(key.clone()));
    let ask = |key: &str| Act::Card(chat.clone(), CardAct::AskToStop(key.to_owned()));
    JobLine {
        words: job.command.clone(),
        kind: job.kind,
        started_at_ms: job.started_at_ms,
        stopping: job.stop == JobStop::Stopping,
        refused: match &job.stop {
            JobStop::Refused { error, .. } => Some(error.clone()),
            _ => None,
        },
        stop: job
            .stop
            .key()
            .map_or(Offer::Hidden, |key| Offer::Ready(ask(key))),
        show: (job.step.as_ref()).map_or(Offer::Hidden, |key| Offer::Ready(show(key))),
    }
}

/// What a heading says for what is under it, so that a fold never hides
/// something that needs the person. A server waiting to be signed in to is
/// no trouble until the agent wants it.
fn urgent(section: Section, shown: &Shown<'_>) -> Option<Urgent> {
    let stands = |standing| {
        let mut subagents = shown.subagents.iter();
        subagents.any(|child| child.standing == Some(standing))
    };
    match section {
        Section::Tasks => None,
        Section::Background => {
            let failed = shown.servers.iter().any(|server| !server.needs_auth);
            failed.then_some(Urgent::Server)
        }
        Section::Subagents if stands(ChildStanding::Waiting) => Some(Urgent::Waiting),
        Section::Subagents if stands(ChildStanding::Failed) => Some(Urgent::Failed),
        Section::Subagents => None,
    }
}

fn works_in(chat: &ChatId, state: &SessionState, told: &Told) -> WorksIn {
    let agent = state.agent();
    let git = agent.git();
    let branch = git.and_then(|git| git.branch.clone());
    let fleet = told.fleet_so_far(&chat.profile);
    let here = fleet.and_then(|fleet| fleet.here());
    let reviews = git.is_some() && !state.native();
    WorksIn {
        folder: agent.folder.clone(),
        here: here.is_some_and(|here| here.host_id() == chat.agent.host),
        repository: git.is_some_and(|git| git.branch.is_some() || git.uncommitted.is_some()),
        base: git
            .and_then(|git| git.base_branch.clone())
            .filter(|base| Some(base) != branch.as_ref()),
        branch,
        reviews,
        changes: crate::change_totals(state).filter(|_| crate::lists_changes(state)),
        review: match reviews {
            true => Offer::Ready(Act::Review(chat.clone(), ReviewAct::Open(None))),
            false => Offer::Hidden,
        },
    }
}
