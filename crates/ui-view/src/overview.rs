//! The overview: what is still in flight around a chat. Its task list,
//! the background jobs still running, the tool servers that failed, the
//! usage limits it is near, and the changed files by folder. The
//! composer's edge reads it folded; the overview reads it whole.

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::Serialize;
pub use ui_state::JobStop;
use ui_state::{Key, SessionState, Usage};
use wire::{
    BackgroundKind, GetChangesResponse, Limit, TaskListStatus, UsageMeter, UsageState,
    get_changes_request,
};

/// Everything the overview lists; each part is empty or None when there is
/// nothing to show.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Overview {
    pub tasks: Option<TasksView>,
    /// Running background jobs, in the agent's order.
    pub jobs: Vec<JobRow>,
    /// Only tool servers that failed or need signing in.
    pub failed_servers: Vec<ServerView>,
    /// Only near or at a limit.
    pub usage_near_limit: Option<UsageView>,
    /// None until the changed files are fetched.
    pub changes: Option<Changes>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct TasksView {
    pub done: u32,
    pub total: u32,
    /// The task in progress, in its active form.
    pub current: String,
    /// Every task in the agent's order.
    pub entries: Vec<TaskLine>,
}

/// One task of the list, by its subject.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct TaskLine {
    pub subject: String,
    pub mark: TaskMark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum TaskMark {
    Done,
    Current,
    Todo,
}

/// A background job the agent started that is still running.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct JobRow {
    /// The step that started it, when the provider said which.
    pub step: Option<Key>,
    pub command: String,
    pub started_at_ms: i64,
    /// What the job is, so a client can tell a command from the provider's
    /// own subagent or monitor, whose `command` is a description.
    pub kind: BackgroundKind,
    /// Whether the person can stop this one job, and how that stands.
    pub stop: JobStop,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ServerView {
    pub name: String,
    pub error: String,
    pub needs_auth: bool,
}

use crate::status::{LimitNotice, limit_notice};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct UsageView {
    pub blocked: bool,
    pub windows: Vec<UsageWindowView>,
    pub credits: Option<String>,
    /// The single reached limit window selected by canonical precedence when
    /// `blocked` is true (`None` when not blocked).
    pub limit_notice: Option<LimitNotice>,
}

/// One rate-limit window: which limit it is, how much of it is used (none
/// when the provider has not said), when it resets, and its own state.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct UsageWindowView {
    pub label: UsageLabel,
    pub used_percent: Option<f64>,
    pub resets_at_ms: Option<i64>,
    pub state: UsageState,
}

/// Which limit a usage window is, for a client to word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum UsageLabel {
    FiveHour,
    /// The weekly limit, or one model's weekly limit.
    Weekly {
        model: Option<String>,
    },
    /// A window known only by its length, as Codex gives it.
    Minutes(u32),
    /// A window known only by the provider's own name for it.
    Named(String),
}

/// The changed files of one comparison, by folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Changes {
    /// The branch the agent's host compared against, as it reported it:
    /// none for the uncommitted work alone, or when it found no base
    /// branch. It can differ from the base the agent's row names, as when
    /// an agent works on its base branch and the host counts from its
    /// upstream.
    pub base: Option<String>,
    pub totals: ChangeTotals,
    /// Files at the root first, under the folder "", then each folder by
    /// path.
    pub folders: Vec<Folder>,
}

pub use wire::ChangeTotals;

/// One folder's changed files, sorted by name. Shortening a long path is
/// the client's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Folder {
    /// With its trailing slash; empty for the root.
    pub path: String,
    pub files: Vec<ChangedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ChangedFile {
    /// From the repository's root.
    pub path: String,
    /// Where a renamed file was at the base, from the repository's root.
    pub old_path: Option<String>,
    /// Inside its folder.
    pub name: String,
    /// Lines; none for a binary file.
    pub added: u32,
    pub removed: u32,
    pub status: FileStatus,
    pub binary: bool,
    /// The language its code is highlighted as, as the agent's host named
    /// it ("rust", "tsx"); empty when none is known for it.
    pub language: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum FileStatus {
    #[default]
    Modified,
    Added,
    Deleted,
    /// Moved from its old path, with or without changes.
    Renamed,
}

/// What the changed files are counted against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum Comparison {
    /// The working tree against its last commit.
    #[default]
    Uncommitted,
    /// Everything since the branch left its base, uncommitted work included.
    OnBranch,
}

impl Comparison {
    /// What the agent's host is asked to compare with: HEAD for the
    /// uncommitted work alone; nothing on the branch, so the host's own
    /// rule picks the base. Only the host has the repository, so only it
    /// knows the branch's upstream, and a review on the same host uses the
    /// same rule, so the two never disagree about what an agent changed.
    pub fn base(self) -> Option<get_changes_request::Base> {
        match self {
            Comparison::Uncommitted => Some(get_changes_request::Base::Head(wire::Empty {})),
            Comparison::OnBranch => None,
        }
    }

    /// Whether a chat offers this comparison: everything on the branch only
    /// once the agent's row names a base branch to count it against.
    pub fn offered(self, state: &SessionState) -> bool {
        match self {
            Comparison::Uncommitted => true,
            Comparison::OnBranch => state
                .agent()
                .git()
                .is_some_and(|git| git.base_branch.is_some()),
        }
    }
}

/// Whether a chat's overview lists changed files: not for a provider
/// subagent, which has no folder of its own; what changed there is its
/// parent's to show.
pub fn lists_changes(state: &SessionState) -> bool {
    !state.native()
}

/// The overview of a session, with the changed files its agent's host
/// answered when they were fetched.
pub fn overview(state: &SessionState, changed: Option<&GetChangesResponse>) -> Overview {
    let agent = state.agent_state();
    let tasks = agent.tasks.known.then(|| {
        let total = agent.tasks.entries.len() as u32;
        let done = agent
            .tasks
            .entries
            .iter()
            .filter(|task| task.status() == TaskListStatus::Completed)
            .count() as u32;
        let current = agent
            .tasks
            .entries
            .iter()
            .find(|task| task.status() == TaskListStatus::InProgress)
            .map(|task| {
                if task.active_form.is_empty() {
                    task.subject.clone()
                } else {
                    task.active_form.clone()
                }
            })
            .unwrap_or_default();
        let entries = agent
            .tasks
            .entries
            .iter()
            .map(|task| TaskLine {
                subject: task.subject.clone(),
                mark: match task.status() {
                    TaskListStatus::Completed => TaskMark::Done,
                    TaskListStatus::InProgress => TaskMark::Current,
                    _ => TaskMark::Todo,
                },
            })
            .collect();
        TasksView {
            done,
            total,
            current,
            entries,
        }
    });
    // Claude and Codex stop one job on request; an ACP agent has no way to.
    let stops_one = state.capabilities().stops_job;
    // A provider subagent's own job is the subagent itself, which its
    // composer stops; the overview lists only what it started.
    let own_job = state
        .agent()
        .native
        .as_ref()
        .map(|native| &native.provider_child_id);
    let jobs = if agent.background.known {
        agent
            .background
            .jobs
            .iter()
            .filter(|job| !(job.kind() == BackgroundKind::Subagent && Some(&job.key) == own_job))
            .map(|job| JobRow {
                step: (!job.item_key.is_empty()).then(|| job.item_key.clone()),
                command: job.command.clone(),
                started_at_ms: job.started_at_ms,
                kind: job.kind(),
                stop: match () {
                    () if !stops_one || job.key.is_empty() => JobStop::Unavailable,
                    () if job.stopping => JobStop::Stopping,
                    () if !job.stop_error.is_empty() => JobStop::Refused {
                        key: job.key.clone(),
                        error: job.stop_error.clone(),
                    },
                    () => JobStop::Offered {
                        key: job.key.clone(),
                    },
                },
            })
            .collect()
    } else {
        Vec::new()
    };
    let failed_servers = agent
        .servers
        .iter()
        .filter(|server| {
            matches!(
                server.status(),
                wire::ToolServerStatus::Failed | wire::ToolServerStatus::NeedsAuth
            )
        })
        .map(|server| ServerView {
            name: server.name.clone(),
            error: server.error.clone(),
            needs_auth: server.status() == wire::ToolServerStatus::NeedsAuth,
        })
        .collect();
    let usage_near_limit = match agent.usage.state() {
        UsageState::NearLimit | UsageState::Blocked => {
            let blocked = agent.usage.state() == UsageState::Blocked;
            let windows = usage_windows(&agent.usage);
            let limit_notice = limit_notice(blocked, &windows);
            Some(UsageView {
                blocked,
                windows,
                credits: match &agent.usage {
                    Usage::Codex(usage) => usage.credits.clone(),
                    Usage::Claude(_) | Usage::Unknown => None,
                },
                limit_notice,
            })
        }
        UsageState::Unspecified | UsageState::Ok => None,
    };
    Overview {
        tasks: tasks.filter(|tasks| tasks.total > 0),
        jobs,
        failed_servers,
        usage_near_limit,
        changes: changed.map(changes),
    }
}

/// The host's changed files by folder: files at the root first, then each
/// folder by path, each folder's files by name.
pub fn changes(changed: &GetChangesResponse) -> Changes {
    let mut files: Vec<ChangedFile> = changed
        .files
        .iter()
        .map(|file| {
            let cut = file.path.rfind('/').map_or(0, |at| at + 1);
            ChangedFile {
                path: file.path.clone(),
                old_path: file.old_path.clone(),
                name: file.path[cut..].to_owned(),
                added: file.added,
                removed: file.removed,
                status: match file.status() {
                    wire::FileStatus::Changed | wire::FileStatus::Unspecified => {
                        FileStatus::Modified
                    }
                    wire::FileStatus::Created => FileStatus::Added,
                    wire::FileStatus::Deleted => FileStatus::Deleted,
                    wire::FileStatus::Renamed => FileStatus::Renamed,
                },
                binary: file.binary,
                language: file.language.clone(),
            }
        })
        .collect();
    let folder = |file: &ChangedFile| file.path[..file.path.len() - file.name.len()].to_owned();
    files.sort_by(|a, b| {
        let (a_dir, b_dir) = (folder(a), folder(b));
        (!a_dir.is_empty(), a_dir, &a.name).cmp(&(!b_dir.is_empty(), b_dir, &b.name))
    });
    let totals = ChangeTotals {
        files: files.len() as u32,
        added: files.iter().map(|file| file.added).sum(),
        removed: files.iter().map(|file| file.removed).sum(),
    };
    let mut folders: Vec<Folder> = Vec::new();
    for file in files {
        let path = folder(&file);
        match folders.last_mut() {
            Some(last) if last.path == path => last.files.push(file),
            _ => folders.push(Folder {
                path,
                files: vec![file],
            }),
        }
    }
    Changes {
        base: Some(changed.base_branch.clone()).filter(|base| !base.is_empty()),
        totals,
        folders,
    }
}

/// Every usage window the provider reported, in its order.
pub fn usage_windows(usage: &Usage) -> Vec<UsageWindowView> {
    let view = |label, meter: Option<UsageMeter>| {
        let meter = meter.unwrap_or_default();
        UsageWindowView {
            label,
            used_percent: (!meter.used_unknown).then_some(meter.used_percent),
            resets_at_ms: meter.resets_at_ms,
            state: meter.state(),
        }
    };
    match usage {
        // An ACP agent names no limit windows.
        Usage::Unknown => Vec::new(),
        Usage::Claude(usage) => usage
            .windows
            .iter()
            .map(|window| {
                let label = window_label(window.limit(), window.model.clone(), || {
                    UsageLabel::Named(window.provider_name.clone())
                });
                view(label, window.meter)
            })
            .collect(),
        Usage::Codex(usage) => usage
            .windows
            .iter()
            .map(|window| {
                let label = window_label(window.limit(), None, || {
                    UsageLabel::Minutes(window.window_minutes)
                });
                view(label, window.meter)
            })
            .collect(),
    }
}

/// A window's label from its length. `model` is the one model a weekly
/// window belongs to, when it belongs to one; `unnamed` labels a length
/// this build has no word for, from what the provider said of it.
fn window_label(
    limit: Limit,
    model: Option<String>,
    unnamed: impl FnOnce() -> UsageLabel,
) -> UsageLabel {
    match limit {
        Limit::FiveHour => UsageLabel::FiveHour,
        Limit::Weekly => UsageLabel::Weekly { model },
        Limit::Unspecified => unnamed(),
    }
}
