//! Starting an agent: what a create settles before the core writes its row,
//! and the work the core then asks for around the agent's process.
//!
//! Which program runs, on which settings, in which folder, continuing which
//! conversation and as whose child are decided here, against what the host
//! offers now; the core has the last word on the name and the family, and
//! starts the process. [`Starts`] is what that asks of a host beyond
//! [`Host`], so that a test's host starts an agent exactly as the node does.

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use daemon_core::payload::{ClientRequest, JobResult, Response};
use daemon_core::workspaces::StartFrom;
use os::task::aside;
use store::AgentKey;
use uuid::Uuid;
use wire::create_agent_request::ContinueFrom;
use wire::{Agent, AgentRef, AgentSpec, Bootstrap, Catalogue, CreateAgentRequest, Kind};

use crate::api::{Caller, CallingAgent};
use crate::handle::{Host, Roots};
use crate::offers::CatalogueError;
use crate::runtime::{
    AgentId, Launch, ProfileRuntime, RegistryError, core_agent, name_refusal, registry_error,
};
use crate::workspaces::Workspaces;
use crate::{delegation, spec};

/// A host that starts agents.
pub trait Starts: Host {
    /// What an agent starts with as this host is configured now: its
    /// programs, the person's remembered picks, the experiments.
    fn launch(&self) -> Launch;

    /// What `provider` offers here, as it last said; none before it has.
    fn offered(&self, provider: &str) -> Option<Catalogue>;

    /// Asks `provider` what it offers here; none when it does not say.
    fn ask_offered(&self, provider: &str) -> impl Future<Output = Option<Catalogue>>;

    /// Whether `provider` can copy a chat from outside amux and show it: no
    /// only where it said it cannot.
    fn may_continue(&self, provider: &str) -> bool;

    /// The chat `provider` last used in `folder` outside amux.
    fn newest_outside_chat(
        &self,
        provider: &str,
        folder: &str,
    ) -> impl Future<Output = Result<Option<wire::OutsideChat>, CatalogueError>>;

    /// What makes and finds the workspaces agents run in.
    fn workspaces(&self) -> &Arc<Workspaces>;

    /// Keeps a person's model or effort as what this host's later agents of
    /// that provider start with. Failing to keep it costs nothing but the
    /// memory, so it is not heard of.
    fn remember(&self, picked: spec::Picked) -> impl Future<Output = ()>;
}

/// AgentService.CreateAgent: creates an agent on this host for `caller`:
/// its row, its directory and `spec.1`, its tools socket, and its process.
/// The parent is the calling agent, unless it asks for an agent with none,
/// and a person's agent has none, so no request can name another. One of
/// this host's agents that names no folder starts its child where it works
/// itself; an agent of another host has no folder here to start from, so it
/// must name one. A host that runs no agents refuses every create, and the
/// kind is this host's own word, from the provider. A create for an agent
/// that has already exited, or is gone, is refused by the family rule as
/// the row is written. Returns once the process has sent its Hello, or has
/// already exited.
pub async fn create(
    host: &impl Starts,
    caller: &Caller,
    request: CreateAgentRequest,
) -> Result<Agent, wire::Error> {
    make(host, caller, request, None)
        .await
        .map_err(|error| error.to_wire())
}

/// [`create`], for the work a sandbox was made for: what the agent that
/// started it asked was settled where that agent is
/// ([`delegation::in_sandbox`]).
pub(crate) async fn create_settled(
    host: &impl Starts,
    caller: &Caller,
    request: CreateAgentRequest,
) -> Result<Agent, wire::Error> {
    make_as(host, caller, request, None, true)
        .await
        .map_err(|error| error.to_wire())
}

/// [`create`], and the chats setup brings in, each a copy of the
/// conversation `brought_in`.
pub(crate) async fn make(
    host: &impl Starts,
    caller: &Caller,
    request: CreateAgentRequest,
    brought_in: Option<(wire::ForkFrom, Option<String>)>,
) -> Result<Agent, RegistryError> {
    make_as(host, caller, request, brought_in, false).await
}

/// `settled`: what an agent asked is taken as it is.
async fn make_as(
    host: &impl Starts,
    caller: &Caller,
    mut request: CreateAgentRequest,
    brought_in: Option<(wire::ForkFrom, Option<String>)>,
    settled: bool,
) -> Result<Agent, RegistryError> {
    let id = match request.agent_id.len() {
        0 => host.new_id(),
        16 => Uuid::from_slice(&request.agent_id).expect("sixteen bytes"),
        n => return Err(RegistryError::BadId(n)),
    };
    let by = match caller {
        Caller::Person { .. } => None,
        Caller::Agent { agent, .. } => Some(*agent),
    };
    let works_here = match by {
        None => None,
        Some(agent) if agent.host == host.id() => Some(agent.agent),
        Some(_) => {
            if request.folder.is_empty() {
                return Err(RegistryError::NoFarFolder(host.name_of(host.id())));
            }
            None
        }
    };
    // What an agent may not name is refused as its own, before whether
    // this host runs what it named.
    if matches!(caller, Caller::Agent { .. }) && !settled {
        delegation::only_picks(&request)?;
    }
    let kind = provider_kind(host, &request.provider)?;
    // An ACP agent's model as its session names it, a person's start
    // and an agent's alike.
    delegation::name_acp_model(host, kind, &mut request).await?;
    // What an agent asked for the agent it starts, settled against its own
    // row and this host's offers ([`delegation`]).
    let delegated = match caller {
        Caller::Agent {
            agent,
            provider,
            permission,
            ..
        } if !settled => {
            let parent = delegation::Parent {
                provider,
                permission: permission.as_deref(),
            };
            Some(delegation::delegate(host, &mut request, *agent, parent).await?)
        }
        Caller::Agent { .. } => None,
        Caller::Person { .. } => {
            person_picks(&request)?;
            None
        }
    };
    if let Some(reserved) = wire::agents::reserved_provider_arg(&request.provider, &request.args) {
        return Err(RegistryError::Continue(reserved.words()));
    }
    if !request.args.is_empty() && kind == Kind::Acp {
        return Err(RegistryError::ForAgents(
            "an ACP agent takes no arguments here: its command and arguments are in the \
             host's config, under [agents.<id>]",
        ));
    }
    let provider = request.provider.clone();
    let asked = request.settings().clone();
    // The model and effort an agent picks for one it starts are never
    // kept as the person's.
    let picked = match delegated {
        Some(_) => None,
        None => spec::picked_at_creation(
            kind,
            &provider,
            &asked,
            request.remember_model,
            request.remember_effort,
            request.remember_permission,
        ),
    };
    let launch = host.launch();
    // The host's copy of what the provider offers, which says which
    // efforts a remembered model takes.
    let offered = host.offered(&provider);
    let mut filled = spec::with_remembered(
        &provider,
        &asked,
        &request.args,
        &launch.new_agent,
        offered.as_ref(),
    );
    // A subagent's permission is settled by `delegation::fit` against its
    // parent's reach and must never inherit the person's remembered pick.
    if delegated.is_some() {
        filled.permission.clone_from(&asked.permission);
    }
    let resolved = spec::resolve(kind, &provider, &filled, &request.args);
    let bootstrap = request
        .initial_prompt
        .map(|prompt| spec::prompt_bootstrap(prompt, caller.sender()))
        .transpose()?;
    let mut folder = request.folder;
    if folder.is_empty()
        && let Some(caller) = works_here
    {
        // One of this host's agents starting another here starts it
        // where it works itself.
        let key = own_key(host, caller);
        folder = host
            .read(move |store| store.agent(&key))
            .await
            .ok()
            .flatten()
            .map(|parent| parent.folder)
            .unwrap_or_default();
    }
    let folder = this_hosts_folder(&folder, host.roots().home.as_deref())?;
    let continued = match request.continue_from.take() {
        Some(chat) => Some(continued(host, &provider, &folder, chat).await?),
        None => brought_in,
    };
    let (continued, continued_title) = match continued {
        Some((fork, title)) => (Some(fork), title),
        None => (None, None),
    };
    let (parent, started_by) = match by {
        Some(agent) if request.top_level => (None, Some(agent)),
        parent => (parent, None),
    };
    // The calling agent is the parent: the incarnation its host stated
    // is the one the child first hears from.
    let parent_incarnation = match parent {
        Some(_) => caller.incarnation().unwrap_or(0),
        None => 0,
    };
    let named = |agent: CallingAgent| AgentRef {
        host_id: agent.host.as_bytes().to_vec(),
        agent_id: agent.agent.as_bytes().to_vec(),
    };
    let parent = parent.map(named);

    let given = request.name.filter(|name| !name.is_empty());
    if let Some(name) = given.as_deref() {
        name_refusal(name)?;
    }
    let new_worktree = request.new_worktree.map(start_from);
    // A new workspace's name, given or not, is no branch the repository
    // has; the plan checks the rest.
    let branches = match given {
        Some(_) if new_worktree.is_none() => Default::default(),
        _ => crate::names::branch_names(Path::new(&folder)).await,
    };
    // The workspace an agent in an existing folder joins.
    let workspace = if new_worktree.is_none() {
        let backends = host.workspaces().clone();
        let folder = folder.clone();
        aside(move || backends.resolve(&folder)).await.ok()
    } else {
        None
    };

    let mut spec = spec::build(
        &launch,
        spec::Incarnation {
            agent_id: id.as_bytes(),
            kind,
            folder: &folder,
            name: "",
            parent,
            resolved: &resolved,
            created_at_ms: 0,
            incarnation: 1,
            bootstrap,
            base_branch: None,
            fork: delegated
                .as_ref()
                .and_then(|(_, fork)| fork.clone())
                .or(continued),
            title: continued_title,
        },
    )?;
    let recent = crate::plain_paths::canonical(Path::new(&folder))
        .ok()
        .and_then(|path| path.to_str().map(str::to_owned));
    spec.checkout = {
        let folder = PathBuf::from(&folder);
        aside(move || git_facts::checkout(&folder))
            .await
            .ok()
            .flatten()
            .map(crate::repositories::to_wire)
    };
    let create = daemon_core::Create {
        agent: core_agent(id),
        folder,
        given,
        branches: branches.into_iter().collect(),
        new_worktree,
        workspace,
        recent,
        spec,
        parent_incarnation,
        started_by: started_by.map(named),
    };
    let create = ClientRequest::CreateAgent(Box::new(create));
    let mut created = match host.ask(create).await {
        Ok(Some(Response::Agent(agent))) => *agent,
        Ok(other) => {
            return Err(RegistryError::Core(format!(
                "a create was answered with {other:?}"
            )));
        }
        Err(error) => return Err(registry_error(id, error)),
    };
    if let Some(picked) = picked {
        host.remember(picked).await;
    }
    // The provider has not said how it runs yet, so the answer says
    // what the start resolved to; the row takes the provider's own
    // word from its first snapshot.
    if let Some((fitted, _)) = delegated
        && created.status().settings.is_none()
    {
        let mut settings = fitted.settings;
        settings.model = filled.model.clone().or(settings.model);
        settings.effort = filled.effort.clone().or(settings.effort);
        created.status_mut().settings = Some(settings);
    }
    Ok(created)
}

/// Where a new worktree's branch starts, as asked.
fn start_from(new: wire::NewWorktree) -> StartFrom {
    use wire::start_from::At;
    match new.start_from.and_then(|from| from.at) {
        None => StartFrom::Checkout,
        Some(At::DefaultBranch(_)) => StartFrom::DefaultBranch,
        Some(At::Branch(name)) => StartFrom::Branch(name),
        Some(At::PullRequest(number)) => StartFrom::PullRequest(number),
    }
}

/// The conversation a person's continued agent copies. Claude and Codex
/// copy any chat and show it; an ACP agent only where it offers both
/// `session/fork` and `session/load`. One the host has not asked yet is
/// let through, and its process refuses.
async fn continued(
    host: &impl Starts,
    provider: &str,
    folder: &str,
    chat: ContinueFrom,
) -> Result<(wire::ForkFrom, Option<String>), RegistryError> {
    let name = wire::agents::name_or_id(provider);
    if !host.may_continue(provider) {
        return Err(RegistryError::Continue(format!(
            "{name} cannot both copy a chat and show it, so amux cannot continue one"
        )));
    }
    match chat {
        ContinueFrom::Session(session) if session.trim().is_empty() => Err(
            RegistryError::Continue("continuing a chat names its session".to_owned()),
        ),
        ContinueFrom::Session(session) => Ok((
            wire::ForkFrom {
                session,
                outside: true,
                ..Default::default()
            },
            None,
        )),
        ContinueFrom::NewestSession(_) => host
            .newest_outside_chat(provider, folder)
            .await
            .map_err(|error| {
                RegistryError::Continue(format!("listing {name}'s chats failed: {error}"))
            })?
            .map(|chat| crate::outside::copy_of(&chat))
            .ok_or_else(|| {
                RegistryError::Continue(format!(
                    "no {name} chat from outside amux to continue in {folder}"
                ))
            }),
    }
}

/// The kind a new agent of `provider` runs as on this host: Claude
/// as Claude, Codex as Codex, and an ACP agent the config names as ACP.
/// Refused, in words naming this host, by a host that runs no agents,
/// and for a provider this host does not know.
pub(crate) fn provider_kind(host: &impl Starts, provider: &str) -> Result<Kind, RegistryError> {
    if !host.runs_agents() {
        return Err(RegistryError::RunsNoAgents(host.name_of(host.id())));
    }
    if let Some(own) = wire::agents::own_provider(provider) {
        return Ok(own.kind);
    }
    match provider {
        "" => Err(RegistryError::NoProvider),
        agent
            if host
                .launch()
                .agents
                .iter()
                .any(|program| program.id == agent) =>
        {
            Ok(Kind::Acp)
        }
        agent => Err(RegistryError::UnknownAgent(agent.to_owned())),
    }
}

/// Refuses what only an agent starting a subagent asks: a person has no
/// conversation to fork.
fn person_picks(request: &wire::CreateAgentRequest) -> Result<(), RegistryError> {
    if request.fork {
        return Err(RegistryError::ForAgents(
            "fork copies the calling agent's conversation, and a person's create has none; \
             leave fork unset",
        ));
    }
    Ok(())
}

/// The folder `typed` names on this host. Clients send a folder as the person
/// typed it, because only the host knows its own home: `~` is the home, and a
/// path that does not start at the root starts there too, as in a new shell
/// (the daemon's own working directory means nothing to the person). The
/// answer is canonical, so one folder has one spelling wherever the fleet
/// shows or compares it.
pub(crate) fn this_hosts_folder(typed: &str, home: Option<&Path>) -> Result<String, RegistryError> {
    let refused = |path: &Path| RegistryError::BadFolder(path.display().to_string());
    if typed.is_empty() {
        return Err(RegistryError::BadFolder(String::new()));
    }
    let homed = match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(std::path::is_separator) => {
            home.map(|home| home.join(rest.trim_start_matches(std::path::is_separator)))
        }
        _ if Path::new(typed).is_absolute() => Some(PathBuf::from(typed)),
        _ => home.map(|home| home.join(typed)),
    };
    let Some(path) = homed else {
        return Err(refused(Path::new(typed)));
    };
    match path.canonicalize() {
        Ok(folder) if folder.is_dir() => crate::plain_paths::plain(folder)
            .into_os_string()
            .into_string()
            .map_err(|_| refused(&path)),
        _ => Err(refused(&path)),
    }
}

/// The key this host's own agent `id` is kept under.
fn own_key(host: &impl Host, id: AgentId) -> AgentKey {
    AgentKey::new(host.id().as_bytes().to_vec(), id.as_bytes().to_vec())
}

/// The job an exited agent's resume begins with: what its next process
/// starts from.
pub fn respecify(
    launch: &Launch,
    roots: &Roots,
    agent: AgentId,
    bootstrap: Option<Bootstrap>,
    snapshot: Option<&wire::Snapshot>,
) -> JobResult {
    match next_spec(launch, roots, agent, bootstrap, snapshot) {
        Ok(spec) => JobResult::Spec(spec.map(Box::new)),
        // What the caller is told as it is: the agent cannot start as it is
        // configured now, or cannot start again at all.
        Err(
            error @ (RegistryError::UnknownAgent(_)
            | RegistryError::AgentNotInstalled { .. }
            | RegistryError::Unresumable(_)),
        ) => JobResult::Refused(error.to_wire()),
        Err(error) => JobResult::Failed(error.to_string()),
    }
}

/// The agent's next spec, from its newest: the current configuration,
/// the settings its newest `snapshot` says it last ran with, and
/// `bootstrap` to seed its queue. None when it has no spec.
fn next_spec(
    launch: &Launch,
    roots: &Roots,
    id: AgentId,
    bootstrap: Option<Bootstrap>,
    snapshot: Option<&wire::Snapshot>,
) -> Result<Option<AgentSpec>, RegistryError> {
    let previous = match spec::newest(&roots.agent(id)) {
        Ok(previous) => previous,
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let Some(previous) = previous else {
        return Ok(None);
    };
    if !reopens(snapshot) {
        return Err(RegistryError::Unresumable(id));
    }
    let latest = last_settings(snapshot, previous.kind());
    let resolved = spec::carry(&previous, &latest);
    spec::build(
        launch,
        spec::Incarnation {
            agent_id: id.as_bytes(),
            kind: previous.kind(),
            folder: &previous.folder,
            name: "",
            parent: previous.parent.clone(),
            resolved: &resolved,
            created_at_ms: 0,
            incarnation: previous.incarnation + 1,
            bootstrap,
            base_branch: previous.base_branch.clone(),
            // A later incarnation reopens the agent's own conversation;
            // Claude's copy of a chat from outside amux is made only at
            // its first message, so one never written to still has it
            // to make.
            fork: match snapshot.and_then(|snapshot| snapshot.conversation.as_deref()) {
                Some(conversation) if !conversation.is_empty() => None,
                _ => previous.fork.clone().map(|fork| wire::ForkFrom {
                    // Woken to be written to, it is used now.
                    last_used_at_ms: None,
                    ..fork
                }),
            },
            title: None,
        },
    )
    .map(Some)
}

/// Whether an agent's next process may start, as its newest `snapshot`
/// says. One with no snapshot or no conversation yet has nothing to lose
/// and starts its first. One with a conversation starts only when its
/// capabilities say a new process reopens it, so a fresh conversation is
/// never started in place of the old one.
fn reopens(snapshot: Option<&wire::Snapshot>) -> bool {
    let Some(snapshot) = snapshot else {
        return true;
    };
    snapshot.conversation.as_deref().is_none_or(str::is_empty)
        || snapshot
            .capabilities
            .as_ref()
            .is_some_and(|capabilities| capabilities.resumable)
}

/// The model, permission, mode and effort an agent last ran with, as its
/// newest snapshot says them; nothing for a setting it never said. An ACP
/// agent's permission and mode default from the agent's own settings and
/// are never carried over.
fn last_settings(snapshot: Option<&wire::Snapshot>, kind: Kind) -> wire::AgentSettings {
    let mut settings = snapshot
        .map(|snapshot| snapshot.settings().clone())
        .unwrap_or_default();
    if kind == Kind::Acp {
        settings.permission = None;
        settings.mode = None;
    }
    settings
}

impl Starts for ProfileRuntime {
    fn launch(&self) -> Launch {
        ProfileRuntime::launch(self)
    }

    fn offered(&self, provider: &str) -> Option<Catalogue> {
        self.offers().offered(provider)
    }

    async fn ask_offered(&self, provider: &str) -> Option<Catalogue> {
        let offered = self.host_catalogue(provider).await.ok()?;
        Some(offered.catalogue)
    }

    fn may_continue(&self, provider: &str) -> bool {
        self.offers().may_continue(provider)
    }

    async fn newest_outside_chat(
        &self,
        provider: &str,
        folder: &str,
    ) -> Result<Option<wire::OutsideChat>, CatalogueError> {
        ProfileRuntime::newest_outside_chat(self, provider, folder).await
    }

    fn workspaces(&self) -> &Arc<Workspaces> {
        ProfileRuntime::workspaces(self)
    }

    async fn remember(&self, picked: spec::Picked) {
        self.remember_pick(picked).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_folder_is_read_from_the_hosts_home_and_kept_canonical() {
        let temp = tempfile::tempdir().unwrap();
        let home = crate::plain_paths::canonical(temp.path()).unwrap();
        std::fs::create_dir_all(home.join("src/amux")).unwrap();
        let folder = |typed: &str| this_hosts_folder(typed, Some(&home));
        let amux = home
            .join("src")
            .join("amux")
            .into_os_string()
            .into_string()
            .unwrap();
        let home_text = home.to_str().unwrap().to_owned();

        assert_eq!(folder("~").unwrap(), home_text);
        assert_eq!(folder("~/").unwrap(), home_text);
        assert_eq!(folder("~/src/amux").unwrap(), amux);
        assert_eq!(
            folder("src/amux").unwrap(),
            amux,
            "relative is from the home"
        );
        assert_eq!(
            folder("src/amux/").unwrap(),
            amux,
            "one spelling per folder"
        );
        assert_eq!(folder("~/src/../src/amux").unwrap(), amux);
        assert_eq!(
            folder(&format!("{amux}{}", std::path::MAIN_SEPARATOR)).unwrap(),
            amux
        );

        // `~name` is somebody's home in a shell; here it is just a name.
        std::fs::create_dir(home.join("~work")).unwrap();
        assert_eq!(
            folder("~work").unwrap(),
            home.join("~work").into_os_string().into_string().unwrap()
        );

        let missing = folder("~/nowhere").unwrap_err();
        assert!(
            matches!(&missing, RegistryError::BadFolder(path) if *path == home.join("nowhere").display().to_string()),
            "the refusal names the folder that was looked for: {missing}"
        );
        std::fs::write(home.join("file"), "").unwrap();
        assert!(matches!(folder("file"), Err(RegistryError::BadFolder(_))));
        assert!(matches!(folder(""), Err(RegistryError::BadFolder(_))));
        assert!(
            !folder("~").unwrap().starts_with(r"\\?\"),
            "a drive path is never verbatim"
        );
        assert!(matches!(
            this_hosts_folder("~/src", None),
            Err(RegistryError::BadFolder(_))
        ));
    }
}
