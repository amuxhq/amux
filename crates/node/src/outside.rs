//! Chats a person had outside amux, with any agent installed here: setup
//! brings in the most recent once, the repositories they ran in are offered
//! as places to start an agent, and `amux new --continue` takes the newest
//! in a folder. A chat is continued as a copy.
//!
//! The agent itself says which there are, asked by a short-lived helper
//! (`amux internal chats`) as it is asked what it offers. That starts every
//! installed agent, so all of them are asked only as the daemon starts and
//! as setup opens, and what they said is held until the next time.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::join_all;

use crate::offers::CatalogueError;
use crate::runtime::ProfileRuntime;

/// Setup brings in this many of the most recent chats, at most.
const IMPORT_LIMIT: usize = wire::RECENT_CHATS_BROUGHT_IN as usize;

/// The most repositories offered for the chats that ran in them.
const MOST_REPOSITORIES: usize = 8;

/// The most folders an agent that lists by folder is asked of.
const MOST_FOLDERS_ASKED: usize = 50;

/// Asked again within this, the agents would say the same.
pub(crate) const FRESH: Duration = Duration::from_secs(60);

/// One chat a person had outside amux.
#[derive(Clone, Debug)]
struct Chat {
    provider: String,
    said: wire::OutsideChat,
    /// The repository a person means by the chat's folder: a linked
    /// worktree's is its main clone. None for a folder in no repository.
    repository: Option<PathBuf>,
}

/// Which chats an agent is asked for.
enum Asked {
    /// Every one in this folder, however old.
    In(String),
    /// The recent ones, naming these folders to an agent that lists only
    /// the folder it is asked of.
    All(Vec<String>),
}

/// What the agents said when they were last asked.
struct Listing {
    at: Instant,
    /// The recent chats, the last used first.
    chats: Vec<Chat>,
    /// The folders an agent that lists only the folder it is asked of was
    /// asked about.
    asked: HashSet<PathBuf>,
}

/// The recent chats as the agents last listed them.
#[derive(Default)]
pub(crate) struct Outside {
    held: Mutex<Option<Arc<Listing>>>,
    /// One listing at a time.
    run: tokio::sync::Mutex<()>,
}

impl Outside {
    fn listing(&self) -> Option<Arc<Listing>> {
        self.held.lock().unwrap().clone()
    }

    /// The listing, if it was made within `age`.
    fn within(&self, age: Duration) -> Option<Arc<Listing>> {
        self.listing().filter(|listing| listing.at.elapsed() < age)
    }

    /// The repositories the chats ran in, the last used first, as setup and
    /// a new agent's folders offer them. Reads the file system: call it off
    /// the async workers.
    pub(crate) fn repositories(&self, home: Option<&Path>) -> Vec<wire::Folder> {
        let Some(listing) = self.listing() else {
            return Vec::new();
        };
        offered(&listing.chats, home, &temporary_dirs())
            .into_iter()
            .filter_map(|root| {
                crate::repositories::folder(root, wire::FolderKind::History, git_facts::checkout)
            })
            .collect()
    }
}

impl ProfileRuntime {
    /// Lists the recent chats in the background, unless they were within
    /// `age`: setup's "Bring in 7 recent chats" and the repositories
    /// offered.
    pub(crate) fn look_for_outside_chats(self: &Arc<Self>, age: Duration) {
        let runtime = Arc::downgrade(self);
        tokio::spawn(async move {
            if let Some(runtime) = runtime.upgrade() {
                runtime.outside_chats(age).await;
            }
        });
    }

    /// The recent chats as listed within `age`, listed now if they were
    /// not.
    async fn outside_chats(self: &Arc<Self>, age: Duration) -> Arc<Listing> {
        // One recent enough answers though another is being made.
        if let Some(listing) = self.outside.within(age) {
            return listing;
        }
        let _run = self.outside.run.lock().await;
        if let Some(listing) = self.outside.within(age) {
            return listing;
        }
        let at = Instant::now();
        let launch = self.launch();
        let own = wire::agents::own().map(|own| own.id.to_owned());
        let mut chats = self.chats_of(own, &Asked::All(Vec::new())).await;
        // An agent that lists only the folder it is asked of is asked of
        // those the person is known to work in: their repositories, where
        // their agents ran, and where they talked to Claude and Codex.
        let asked: Vec<PathBuf> = {
            let pinned = launch.repositories.iter().map(|folder| {
                crate::plain_paths::canonical(folder).unwrap_or_else(|_| folder.clone())
            });
            let ran_in = self.folders().into_iter().map(|folder| folder.path.into());
            let talked = chats.iter().flat_map(|chat| {
                [
                    chat.kept_with().to_owned(),
                    PathBuf::from(&chat.said.folder),
                ]
            });
            let mut seen = HashSet::new();
            pinned
                .chain(ran_in)
                .chain(talked)
                .filter(|folder| seen.insert(folder.clone()))
                .take(MOST_FOLDERS_ASKED)
                .collect()
        };
        let folders = asked
            .iter()
            .filter_map(|folder| folder.to_str().map(str::to_owned))
            .collect();
        let others = launch.agents.iter().map(|agent| agent.id.clone());
        chats.extend(self.chats_of(others, &Asked::All(folders)).await);
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.said.last_used_at_ms));
        let listing = Arc::new(Listing {
            at,
            chats,
            asked: asked.into_iter().collect(),
        });
        *self.outside.held.lock().unwrap() = Some(listing.clone());
        self.onboarding
            .found(self.profile(), by_repository(&listing.chats));
        self.refresh_folders();
        listing
    }

    /// The recent chats of each of `providers`, asked at once. One that
    /// fails to list has none.
    async fn chats_of(&self, providers: impl Iterator<Item = String>, asked: &Asked) -> Vec<Chat> {
        let listed = join_all(providers.map(|provider| async move {
            let chats = self.chats_with(&provider, asked).await;
            let chats = chats.unwrap_or_else(|error| {
                tracing::warn!(provider, %error, "listing an agent's recent chats failed");
                Vec::new()
            });
            (provider, chats)
        }))
        .await;
        tokio::task::spawn_blocking(move || in_repositories(listed))
            .await
            .unwrap_or_default()
    }

    /// The chats `provider` lists on this host, the last used first. None
    /// for an agent that is not installed or not signed in, and none of
    /// amux's own agents' chats.
    async fn chats_with(
        &self,
        provider: &str,
        asked: &Asked,
    ) -> Result<Vec<wire::OutsideChat>, CatalogueError> {
        let launch = self.launch();
        let (command, args, env) = match wire::agents::own_provider(provider) {
            Some(own) => (
                launch.own_command(own.kind).to_owned(),
                Vec::new(),
                launch.provider_env.clone(),
            ),
            None => {
                let agent = launch
                    .agents
                    .iter()
                    .find(|agent| agent.id == provider)
                    .ok_or_else(|| CatalogueError::NoAgent(provider.to_owned()))?;
                let Some(path) = agent.find(&launch.provider_env) else {
                    return Ok(Vec::new());
                };
                (
                    path.to_string_lossy().into_owned(),
                    agent.args.clone(),
                    agent.environment(&launch.provider_env),
                )
            }
        };
        // Codex lists its chats signed out as well. A provider that says
        // nothing of itself is not installed, or logged why.
        match self.host_catalogue(provider).await {
            Ok(offer) if offer.signed_in => {}
            Ok(_) if self.signed_in_since(provider).await => {}
            _ => return Ok(Vec::new()),
        }
        if !self.offers().may_continue(provider) {
            return Ok(Vec::new());
        }
        let mut ask = vec![
            "chats".to_owned(),
            provider.to_owned(),
            format!("--command={command}"),
        ];
        ask.extend(args.iter().map(|arg| format!("--arg={arg}")));
        match asked {
            Asked::In(folder) => ask.push(format!("--folder={folder}")),
            Asked::All(also) => ask.extend(also.iter().map(|folder| format!("--also={folder}"))),
        }
        // Asked for a folder, it can run beside the listing.
        let out = format!("{provider}.{}.chats", uuid::Uuid::new_v4());
        let listed: wire::OutsideChats = self
            .run_internal(
                &ask,
                &out,
                &env,
                &launch,
                &self.dir().join(crate::offers::PROVIDERS),
            )
            .await?;
        let ours = self.own_conversations().await;
        let mut chats = listed.chats;
        chats.retain(|chat| !ours.contains(&chat.session));
        Ok(chats)
    }

    /// The conversations this profile's agents hold, by their providers'
    /// ids.
    async fn own_conversations(&self) -> HashSet<String> {
        self.driver()
            .read(|store| store.agents())
            .await
            .and_then(Result::ok)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|agent| agent.snapshot?.conversation)
            .collect()
    }

    /// `provider`'s newest chat in `folder`, to continue.
    pub(crate) async fn newest_outside_chat(
        &self,
        provider: &str,
        folder: &str,
    ) -> Result<Option<wire::OutsideChat>, CatalogueError> {
        let chats = self
            .chats_with(provider, &Asked::In(folder.to_owned()))
            .await?;
        Ok(chats.into_iter().next())
    }

    /// Brings in the most recent chats in the repositories the person kept,
    /// each as an agent that continues a copy: it starts, draws the chat and
    /// sleeps until written to. Run once, when setup's Repositories step is
    /// confirmed with the box ticked; one that fails is logged and skipped.
    pub(crate) async fn bring_in_recent_chats(self: Arc<Self>) {
        let mut listing = self.outside_chats(Duration::MAX).await;
        let kept: HashSet<PathBuf> = self
            .launch()
            .repositories
            .iter()
            .filter_map(|folder| crate::plain_paths::canonical(folder).ok())
            .collect();
        // One the person added themselves may hold chats nobody asked about.
        if !kept.is_subset(&listing.asked) {
            listing = self.outside_chats(Duration::ZERO).await;
        }
        let person = crate::api::Caller::person_here(analytics::Client::Other);
        let brought = listing
            .chats
            .iter()
            .filter(|chat| kept.contains(chat.kept_with()))
            .take(IMPORT_LIMIT)
            .map(|chat| async {
                let request = wire::CreateAgentRequest {
                    provider: chat.provider.clone(),
                    folder: chat.said.folder.clone(),
                    ..Default::default()
                };
                let (mut copied, title) = copy_of(&chat.said);
                copied.last_used_at_ms = Some(chat.said.last_used_at_ms);
                let started =
                    crate::create::make(&*self, &person, request, Some((copied, title))).await;
                if let Err(error) = started {
                    let session = &chat.said.session;
                    tracing::warn!(%error, session, "bringing in a recent chat");
                }
            });
        join_all(brought).await;
    }
}

/// What an agent that continues `chat` copies, and its title when it has one.
pub(crate) fn copy_of(chat: &wire::OutsideChat) -> (wire::ForkFrom, Option<String>) {
    (
        wire::ForkFrom {
            session: chat.session.clone(),
            outside: true,
            last_used_at_ms: None,
        },
        (!chat.title.is_empty()).then(|| chat.title.clone()),
    )
}

impl Chat {
    /// The folder a person keeps to have the chat brought in: its
    /// repository, or itself where it is in none.
    fn kept_with(&self) -> &Path {
        self.repository
            .as_deref()
            .unwrap_or(Path::new(&self.said.folder))
    }
}

/// Each agent's chats, with the repositories they ran in.
fn in_repositories(listed: Vec<(String, Vec<wire::OutsideChat>)>) -> Vec<Chat> {
    let mut repositories: HashMap<String, Option<PathBuf>> = HashMap::new();
    listed
        .into_iter()
        .flat_map(|(provider, chats)| chats.into_iter().map(move |said| (provider.clone(), said)))
        .map(|(provider, said)| Chat {
            provider,
            repository: repositories
                .entry(said.folder.clone())
                .or_insert_with(|| repository(Path::new(&said.folder)))
                .clone(),
            said,
        })
        .collect()
}

/// How many of `chats` each repository has, by its path.
fn by_repository(chats: &[Chat]) -> Vec<wire::RecentChats> {
    let mut counts = BTreeMap::new();
    for chat in chats {
        if let Some(folder) = chat.kept_with().to_str() {
            *counts.entry(folder.to_owned()).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .map(|(folder, chats)| wire::RecentChats { folder, chats })
        .collect()
}

/// The repositories `chats` ran in, the first met first, at most
/// [`MOST_REPOSITORIES`], leaving out those under `temporary`.
fn offered<'a>(chats: &'a [Chat], home: Option<&Path>, temporary: &[PathBuf]) -> Vec<&'a Path> {
    let home =
        home.map(|home| crate::plain_paths::canonical(home).unwrap_or_else(|_| home.to_owned()));
    let home = home.as_deref();
    let mut roots: Vec<&Path> = Vec::new();
    for root in chats.iter().filter_map(|chat| chat.repository.as_deref()) {
        if roots.len() == MOST_REPOSITORIES {
            break;
        }
        // A home that is itself a repository (its dotfiles) would claim
        // every chat outside a repository of its own. One made under a
        // temporary directory, as a sandbox's is, keeps what is under it.
        let thrown_away = temporary
            .iter()
            .filter(|dir| !home.is_some_and(|home| home.starts_with(dir)))
            .any(|dir| root.starts_with(dir));
        if Some(root) != home && !thrown_away && !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

/// The repository a directory is in, as it is now: its working tree, and
/// for a linked worktree the clone it was made from, which is the one a
/// person means.
fn repository(dir: &Path) -> Option<PathBuf> {
    let (root, main) = git_facts::working_tree(dir)?;
    Some(main.unwrap_or(root))
}

/// The directories whose contents are made to be thrown away.
fn temporary_dirs() -> Vec<PathBuf> {
    let shared: &[&str] = if cfg!(unix) {
        &["/tmp", "/var/tmp", "/var/folders"]
    } else {
        &[]
    };
    let mut dirs = vec![std::env::temp_dir()];
    dirs.extend(shared.iter().map(PathBuf::from));
    let canonical: Vec<PathBuf> = dirs
        .iter()
        .filter_map(|dir| crate::plain_paths::canonical(dir).ok())
        .collect();
    dirs.extend(canonical);
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(path: &Path) -> PathBuf {
        std::fs::create_dir_all(path.join(".git")).unwrap();
        crate::plain_paths::canonical(path).unwrap()
    }

    fn ran_in(folder: &Path, last_used_at_ms: i64) -> wire::OutsideChat {
        wire::OutsideChat {
            folder: folder.to_str().unwrap().to_owned(),
            last_used_at_ms,
            ..Default::default()
        }
    }

    #[test]
    fn the_repositories_offered_are_those_chats_ran_in_the_last_used_first() {
        let dir = tempfile::tempdir().unwrap();
        let home = repo(&dir.path().join("home"));
        let scratch = repo(&dir.path().join("scratch/run"));
        let (app, lib) = (repo(&home.join("app")), repo(&home.join("lib")));
        let worktree = home.join("app-feature");
        std::fs::create_dir_all(app.join(".git/worktrees/feature")).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", app.join(".git/worktrees/feature").display()),
        )
        .unwrap();
        let nested = lib.join("src/deep");
        std::fs::create_dir_all(&nested).unwrap();
        let chats = in_repositories(vec![
            (
                "claude".into(),
                vec![ran_in(&scratch, 9), ran_in(&home, 8), ran_in(&lib, 2)],
            ),
            (
                "antigravity".into(),
                vec![ran_in(&worktree, 3), ran_in(&nested, 5)],
            ),
        ]);
        let temporary = [crate::plain_paths::canonical(&dir.path().join("scratch")).unwrap()];
        assert_eq!(
            offered(&chats, Some(&home), &temporary),
            [&*lib, &*app],
            "a folder inside one counts for it, and a worktree for its clone"
        );
        let counts: HashMap<_, _> = by_repository(&chats)
            .into_iter()
            .map(|recent| (PathBuf::from(recent.folder), recent.chats))
            .collect();
        assert_eq!((counts[&lib], counts[&app]), (2, 1));
    }

    #[test]
    fn no_more_than_the_most_are_offered() {
        let chats: Vec<Chat> = (0..MOST_REPOSITORIES + 3)
            .map(|n| Chat {
                provider: "codex".into(),
                said: Default::default(),
                repository: Some(PathBuf::from(format!("/code/{n}"))),
            })
            .collect();
        assert_eq!(offered(&chats, None, &[]).len(), MOST_REPOSITORIES);
    }
}
