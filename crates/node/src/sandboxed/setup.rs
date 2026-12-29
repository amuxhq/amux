//! A sandbox's part in how its repository is set up.
//!
//! An agent proposes what it wrote, which its person's devices hear and
//! answer. A clean machine runs what a person said yes to, and says what came
//! of it. A task's sandbox sets up again only what has changed since the copy
//! its disk comes from was made. What each has said so far is on its disk
//! ([`SetUpKept`]), so its devices hear it whenever they come.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use daemon_core::payload::{Push, Pushed};
use daemon_core::workspaces::StartFrom;
use git_facts::configured::git;
use prost::Message as _;
use sandbox_guest::scripts::{self, RESUME, Runs, SET_UP};
use sandbox_guest::secrets::{self, Secret};
use sandbox_guest::{files, personal};
use sha2::{Digest as _, Sha256};
use wire::set_up_outcome::Of as Came;
use wire::{
    ErrorCode, Said, SandboxConfig, SandboxState, SandboxStep, SetUpKept, SetUpOutcome,
    SetUpProposal, SetUpScript, SharedSetUpScript, TellSetUpRequest,
};

use super::instructions::{self, Stands};
use super::work::{self, checkout, work_folder};
use super::{Sandboxed, memory};
use crate::runtime::ProfileRuntime;
use crate::shared::files::find;
use crate::shared::sandboxes::{has_no, is_too_long, no_to_name, said_no, script};

/// The file, in the installation's root.
pub(super) const KEPT: &str = "set-up-part";
/// In the root, once the repository was set up on this disk ([`Done`]).
pub const IS_SET_UP: &str = "set-up";
/// What the scripts print, in the root.
const LOG: &str = "set-up.log";
/// The longest setting up may take.
const WITHIN: Duration = Duration::from_secs(30 * 60);

/// What the disk says of the setup it has.
struct Done {
    /// A hash of the packages that installed.
    packages: String,
    /// The default branch as it was when the copy this disk began as was made;
    /// empty for a disk that began as none.
    copied_at: String,
}

impl Done {
    fn read(root: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(root.join(IS_SET_UP)).ok()?;
        let (packages, copied_at) = text.split_once('\n')?;
        Some(Self {
            packages: packages.into(),
            copied_at: copied_at.into(),
        })
    }

    fn keep(&self, root: &Path) -> std::io::Result<()> {
        let text = format!("{}\n{}", self.packages, self.copied_at);
        os::fs::write_durably(&root.join(IS_SET_UP), text.as_bytes())
    }
}

/// What this sandbox kept of its part; nothing for one that has none.
pub(super) fn kept(root: &Path) -> std::io::Result<SetUpKept> {
    match std::fs::read(root.join(KEPT)) {
        Ok(bytes) => SetUpKept::decode(&*bytes).map_err(std::io::Error::other),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(SetUpKept::default()),
        Err(error) => Err(error),
    }
}

/// What `kept` has for the devices to hear.
pub(super) fn says(kept: &SetUpKept, state: &mut SandboxState) {
    state.proposal = kept.proposal.clone();
    state.outcome = kept.outcome.clone();
    state.copy_is_old_for = kept.copy_is_old_for.clone();
}

fn cannot(said: impl Into<String>) -> wire::Error {
    wire::Error::new(ErrorCode::FailedPrecondition, said)
}

/// Whether the file at `path` was left as the branch has it, so that nothing
/// of the person's was put there. One that was put is another matter whatever
/// Git says of it now: what sets the repository up may have added it.
fn was_left(root: &Path, folder: &Path, path: &str) -> bool {
    files::was_put(&super::places(root), path).is_ok_and(|was_put| !was_put)
        && scripts::is_the_branchs(folder, path).unwrap_or(false)
}

impl Sandboxed {
    /// What of its person's may not leave this machine: every secret it was
    /// given, but for the files that were never put here, and for what its
    /// repository has in it for anybody to read.
    fn secrets(&self, config: &SandboxConfig, folder: &Path) -> Vec<Secret> {
        let repository = config.repository.as_ref();
        let address = repository.map_or("", |repository| &repository.address);
        let was_left = |path: &str| was_left(&self.root, folder, path);
        let mut secrets = secrets::secrets(&config.values, address, was_left, |value| {
            scripts::has(folder, "HEAD", value)
        });
        if let Some(cloud) = &config.cloud {
            secrets.push(Secret {
                name: "the sandbox's own sign-in".into(),
                value: cloud.token.clone().into_bytes(),
            });
        }
        secrets
    }

    fn keep_part(&self, change: impl FnOnce(&mut SetUpKept)) -> Result<(), String> {
        let mut part = self.part.lock().unwrap();
        let mut changed = part.clone();
        change(&mut changed);
        os::fs::write_durably(&self.root.join(KEPT), &changed.encode_to_vec())
            .map_err(|error| format!("keeping how far its setup is: {error}"))?;
        *part = changed;
        self.state.send_modify(|state| says(&part, state));
        Ok(())
    }

    fn runs(&self, folder: &Path) -> Runs {
        Runs {
            folder: folder.to_owned(),
            log: self.root.join(LOG),
            until: Instant::now() + WITHIN,
        }
    }

    /// `said` as it may leave this machine.
    fn told(&self, folder: &Path, said: &str) -> String {
        let config = self.config.lock().unwrap().clone();
        let mut told = secrets::without(said, &self.secrets(&config, folder));
        if memory::ran_out() {
            told.push_str("\n\nThis machine ran out of memory, and what used most was ended.");
        }
        told
    }

    /// Sets the repository up on this clean machine and keeps what came of it,
    /// unless it did or is at it. One that never got as far as the script has
    /// nothing to say of it: its step says that it failed, and another machine
    /// tries.
    pub(super) fn makes_copy(self: &Arc<Self>, known: Option<SetUpScript>) {
        let done = self.part.lock().unwrap().outcome.is_some();
        if done || self.trying.swap(true, Ordering::Relaxed) {
            if done {
                self.at_step(SandboxStep::Ready, String::new());
            }
            return;
        }
        let Ok(held) = self.enter() else {
            self.trying.store(false, Ordering::Relaxed);
            return;
        };
        let sandboxed = self.clone();
        // A thread of its own: it may take half an hour, and the daemon does
        // not wait for it to stop.
        std::thread::spawn(move || {
            let folder = match sandboxed.has_repository() {
                Ok(folder) => folder,
                Err(why) => {
                    tracing::warn!(why, "the clean machine has no repository");
                    sandboxed.at_step(SandboxStep::Failed, why);
                    return;
                }
            };
            let ran = sandboxed.runs_once(&folder, known);
            let outcome = SetUpOutcome {
                of: Some(ran.map_or_else(Came::Failed, Came::Ran)),
            };
            if let Err(why) = sandboxed.keep_part(|part| part.outcome = Some(outcome.clone())) {
                tracing::error!(why, "what came of the script would not be kept");
                sandboxed
                    .state
                    .send_modify(|state| state.outcome = Some(outcome));
            }
            sandboxed.at_step(SandboxStep::Ready, String::new());
            drop(held);
        });
    }

    /// The default branch, checked out with the files shared for it.
    fn has_repository(&self) -> Result<PathBuf, String> {
        self.at_step(SandboxStep::Cloning, String::new());
        let config = self.config.lock().unwrap().clone();
        let repository = config.repository.as_ref().ok_or("it has no repository")?;
        self.prepare(repository)?;
        let folder = work::check_out_alone(&work_folder(), repository, &*self.clock)
            .map_err(|said| secrets::without(&said, &self.secrets(&config, &self.root)))?;
        self.put_files(&config)?;
        Ok(folder)
    }

    /// Runs what sets the project up: its own script, else `known`. Answers
    /// that script's hash.
    fn runs_once(&self, folder: &Path, known: Option<SetUpScript>) -> Result<String, String> {
        self.at_step(SandboxStep::SettingUp, String::new());
        let io = |error: std::io::Error| format!("setting it up: {error}");
        let ran = || {
            let own = scripts::own(folder, "HEAD").map_err(io)?;
            let script = own.or(known).ok_or("nothing says how it is set up")?;
            let changed = scripts::put(folder, &script).map_err(io)?;
            self.runs_script(&self.runs(folder), SET_UP)?;
            scripts::put_back(folder, &changed).map_err(io)?;
            let done = Done {
                packages: scripts::packages(folder, &script).map_err(io)?,
                copied_at: default_commit(folder)?,
            };
            done.keep(&self.root).map_err(io)?;
            Ok(scripts::hash(&script))
        };
        ran().map_err(|said: String| self.told(folder, &said))
    }

    /// The script a person said yes to for the repository, as this sandbox
    /// was last told.
    fn saved(&self) -> Option<SharedSetUpScript> {
        let config = self.config.lock().unwrap();
        script(&super::list(&config), &config.repository.as_ref()?.address)
    }

    /// Sets up what has changed in a task's checkout since the copy its disk
    /// comes from was made, and starts what the project needs running.
    pub(super) fn brings_up_to_date(&self, folder: &Path, from: &StartFrom) -> Result<(), String> {
        let Some(script) = self.script_in(folder)? else {
            return Ok(());
        };
        let updated = self.updates(folder, &script);
        if *from == StartFrom::DefaultBranch {
            self.finds_copy_old(folder)?;
        }
        updated.map_err(|said| self.told(folder, &said))
    }

    /// What sets up the checkout in `folder`: its own script, else the saved
    /// one.
    fn script_in(&self, folder: &Path) -> Result<Option<SetUpScript>, String> {
        let own = scripts::own(folder, "HEAD")
            .map_err(|error| format!("reading how it is set up: {error}"))?;
        Ok(own.or_else(|| self.saved()?.script))
    }

    /// Says so where the default branch has moved on since the copy this disk
    /// began as was made, or it began as none.
    fn finds_copy_old(&self, folder: &Path) -> Result<(), String> {
        let Some(done) = Done::read(&self.root) else {
            return Ok(());
        };
        let said = self.part.lock().unwrap().copy_is_old_for.is_some();
        if said || default_commit(folder)? == done.copied_at {
            return Ok(());
        }
        let script = self.script_in(folder)?;
        self.keep_part(|part| part.copy_is_old_for = script.as_ref().map(scripts::hash))
    }

    /// The same once more as it is about to rest: what its start fetched may
    /// have come after its agent began.
    pub(super) fn looks_at_its_copy(&self) {
        let config = self.config.lock().unwrap().clone();
        let Some(repository) = &config.repository else {
            return;
        };
        let begins_at = repository
            .start_from
            .as_ref()
            .and_then(|from| from.at.as_ref());
        if !matches!(
            begins_at,
            None | Some(wire::start_from::At::DefaultBranch(_))
        ) {
            return;
        }
        let looked =
            checkout(&work_folder(), repository).and_then(|folder| self.finds_copy_old(&folder));
        if let Err(why) = looked {
            tracing::warn!(why, "whether its copy is old is not known");
        }
    }

    fn updates(&self, folder: &Path, script: &SetUpScript) -> Result<(), String> {
        let io = |error: std::io::Error| format!("setting it up: {error}");
        let packages = scripts::packages(folder, script).map_err(io)?;
        let had = Done::read(&self.root);
        let runs = self.runs(folder);
        let changed = scripts::put(folder, script).map_err(io)?;
        if had.as_ref().is_none_or(|had| had.packages != packages) {
            self.at_step(
                match had {
                    Some(_) => SandboxStep::Updating,
                    None => SandboxStep::SettingUp,
                },
                String::new(),
            );
            self.runs_script(&runs, SET_UP)?;
            let copied_at = had.map(|had| had.copied_at).unwrap_or_default();
            let done = Done {
                packages,
                copied_at,
            };
            done.keep(&self.root).map_err(io)?;
        }
        if folder.join(RESUME).is_file() {
            self.runs_script(&runs, RESUME)?;
            self.has_resumed()?;
        }
        scripts::put_back(folder, &changed).map_err(io)
    }

    /// Runs one of the repository's own scripts. What it does to a file of its
    /// person's is no agent's change to it.
    fn runs_script(&self, runs: &Runs, script: &str) -> Result<(), String> {
        let places = super::places(&self.root);
        files::around_a_script(&places, &runs.folder, || runs.script(script))
            .map_err(|error| format!("looking at the files it was given: {error}"))?
    }

    fn has_resumed(&self) -> Result<(), String> {
        let boot = crate::generation::boot_id().unwrap_or_default();
        self.keep_part(|part| part.resumed_on = boot)
    }

    /// Has what the project needs running started once more, the next time it is
    /// looked at.
    pub(super) fn resumes_again(&self) -> Result<(), String> {
        self.keep_part(|part| part.resumed_on.clear())
    }

    /// Starts what the project needs running again, on a machine that has
    /// started afresh since it did.
    pub(super) fn resumes(self: &Arc<Self>) {
        let config = self.config.lock().unwrap().clone();
        // Until its work has begun, checking the repository out does this.
        let (Some(repository), None) = (&config.repository, &config.work) else {
            return;
        };
        let boot = crate::generation::boot_id().unwrap_or_default();
        let (has_run, proposed) = {
            let part = self.part.lock().unwrap();
            let proposed = part.proposal.as_ref();
            let proposed = proposed.is_some_and(files::is_of_a_setup);
            (part.resumed_on == boot, proposed)
        };
        let is_set_up = self.root.join(IS_SET_UP).exists() || proposed;
        let folder = checkout(&work_folder(), repository).ok();
        let folder = folder.filter(|folder| folder.join(RESUME).is_file());
        let (Some(folder), true, false) = (folder, is_set_up, has_run) else {
            return;
        };
        let Ok(held) = self.enter() else { return };
        let sandboxed = self.clone();
        std::thread::spawn(move || {
            let ran = sandboxed.runs_script(&sandboxed.runs(&folder), RESUME);
            if let Err(said) = ran.and_then(|()| sandboxed.has_resumed()) {
                let said = sandboxed.told(&folder, &said);
                tracing::warn!(said, "what the project needs running did not start");
                sandboxed.at_step(SandboxStep::Failed, said);
            }
            drop(held);
        });
    }

    /// Has the agents that start here from now on read how the repository
    /// stands, once it is checked out, after what their person tells every
    /// agent.
    pub(super) fn instructs(&self) -> Result<(), String> {
        let config = self.config.lock().unwrap().clone();
        let stands = config.repository.as_ref().map(|repository| {
            let list = super::list(&config);
            let part = self.part.lock().unwrap();
            let proposed = part.proposal.as_ref().is_some_and(files::is_of_a_setup);
            drop(part);
            let folder = checkout(&work_folder(), repository).unwrap_or_default();
            match () {
                () if own_in_git(&folder) => Stands::SaysItself,
                () if script(&list, &repository.address).is_some() => Stands::Saved,
                () if config.sets_up_first && !proposed && !has_no(&list, &repository.address) => {
                    Stands::First
                }
                () => Stands::NotSetUp,
            }
        });
        let machine = (instructions::HEADING, &*instructions::text(stands));
        let begun = config.work.is_none();
        personal::apply(&super::places(&self.root), &config.values, machine, begun)
            .map_err(|error| format!("putting what its agents are told in place: {error}"))
    }

    /// Proposes what the agent `agent` wrote to its person, and answers what
    /// it is told of that.
    pub(crate) async fn propose_set_up(
        self: &Arc<Self>,
        runtime: &ProfileRuntime,
        agent: Vec<u8>,
        summary: String,
    ) -> Result<String, wire::Error> {
        if summary.trim().is_empty() {
            let said = "say in the summary what the setup does and what will not work";
            return Err(wire::Error::new(ErrorCode::InvalidArgument, said));
        }
        let config = self.config.lock().unwrap().clone();
        let repository = config.repository.clone();
        let repository = repository.ok_or_else(|| cannot("it has no repository"))?;
        let address = repository.address.clone();
        let address_of = address.clone();
        let id = agent.clone();
        let row = runtime.read_store(move |store| store.agent_by_id(&id));
        let row = row.await.map_err(super::failed("reading the agent"))?;
        let row = row.map_err(super::failed("reading the agent"))?;
        let row = row.ok_or_else(|| cannot("there is no such agent here"))?;
        let started_in = PathBuf::from(row.folder);
        let sandboxed = self.clone();
        let wrote = super::blocking(move || {
            let folder = git_facts::configured::toplevel(&started_in).unwrap_or(started_in);
            // Git leaves both files out, so a worktree has none unless its agent
            // wrote them there.
            let main = checkout(&work_folder(), &repository).map_err(std::io::Error::other)?;
            let scripts_at = match folder.join(SET_UP).is_file() {
                true => &folder,
                false => &main,
            };
            let read = |path: &str| match std::fs::read_to_string(scripts_at.join(path)) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
                read => read,
            };
            let script = SetUpScript {
                setup: read(SET_UP)?,
                resume: read(RESUME)?,
            };
            let scripts = [&*script.setup, &*script.resume];
            let is_public = |value: &str| scripts::has(&folder, "HEAD", value);
            let others: Vec<String> = find(&folder).into_iter().map(|it| it.path).collect();
            let values = &config.values;
            let adds = files::added(values, &address_of, &folder, &others, &scripts, is_public)?;
            let mut secrets = sandboxed.secrets(&config, &folder);
            for file in &adds {
                secrets.extend(secrets::in_file(&file.path, &file.lines, is_public));
            }
            Ok((own_in_git(&folder), secrets, script, adds))
        });
        let (has_own, secrets, wrote, adds) = wrote
            .await
            .map_err(|error| cannot(format!("reading {SET_UP}: {error}")))?;
        if has_own && adds.is_empty() {
            return Err(cannot(format!(
                "this repository has its own `{SET_UP}` in Git: change it there, with your work"
            )));
        }
        let texts = [&wrote.setup, &wrote.resume, &summary];
        let holds = |secret: &&Secret| {
            let value = String::from_utf8_lossy(&secret.value);
            texts.iter().any(|text| text.contains(&*value))
        };
        if let Some(secret) = secrets.iter().find(holds) {
            return Err(cannot(format!(
                "{} is written in it. Read it where it is needed, each time, and propose again",
                secret.name
            )));
        }
        let saved = self.saved();
        let list = super::list(&self.config.lock().unwrap());
        let has_new = !adds.is_empty();
        let adds = files::not_refused(adds, |path, name| {
            list.get(&no_to_name(&address, path, name)).is_some()
        });
        let mut script = (!has_own && !wrote.setup.trim().is_empty()).then_some(wrote);
        const REFUSED: &str = "Your person already said no to exactly this. Carry on without it.";
        let known = match &script {
            None => (has_new && adds.is_empty()).then_some(REFUSED),
            Some(script) if saved.as_ref().and_then(|it| it.script.as_ref()) == Some(script) => {
                Some("Nothing changed: new sandboxes already start from exactly this.")
            }
            Some(script) => said_no(&list, &address, script).then_some(REFUSED),
        };
        if let Some(known) = known {
            if adds.is_empty() {
                return Ok(known.into());
            }
            script = None;
        }
        if script.is_none() && !adds.is_empty() {
            let part = self.part.lock().unwrap();
            let last = part.proposal.as_ref();
            if last.is_some_and(|last| last.script.is_none() && last.adds == adds) {
                return Ok("Your person was asked about exactly this already. Carry on.".into());
            }
        }
        let is_script = script.is_some();
        let is_file = !adds.is_empty();
        let proposal = SetUpProposal {
            agent_id: agent.clone(),
            script,
            summary,
            adds,
            ..SetUpProposal::default()
        };
        if is_too_long(&proposal) {
            return Err(cannot(format!(
                "the summary, `{SET_UP}`, `{RESUME}` and what you added to `.env` files are more \
                 than 16 KB together. Have the script run files that are in the repository, and \
                 propose again"
            )));
        }
        self.keep_part(|part| {
            let number = part.proposal.as_ref().map_or(0, |last| last.number) + 1;
            part.proposal = Some(SetUpProposal { number, ..proposal });
        })
        .map_err(cannot)?;
        if let Err(why) = self.instructs() {
            tracing::warn!(why, "later agents here are told what no longer holds");
        }
        if !is_script && !is_file {
            return Ok(format!(
                "There is no `{SET_UP}`, so your person sees that the repository could not be set \
                 up, and why. Carry on with the task."
            ));
        }
        let name = address.rsplit('/').next().unwrap_or(&address).to_owned();
        let push = Push {
            host_id: runtime.host().as_bytes().to_vec(),
            agent_id: agent,
            revision: self.now_ms(),
            name: row.name,
            what: Pushed::Said(Said::SetUpProposed {
                repository: name,
                changes: saved.is_some() || !is_script,
            }),
            recipients: crate::terminals::phones(runtime).await,
        };
        crate::terminals::send_push(runtime, push);
        Ok("Your person has it and answers when they like. Carry on without waiting.".into())
    }

    /// Tells the agent that proposed a setup that it did not work. The sandbox
    /// is held up meanwhile, or it could go to sleep on the turn this begins.
    pub(crate) async fn tell_set_up(
        self: &Arc<Self>,
        runtime: &ProfileRuntime,
        told: TellSetUpRequest,
    ) -> Result<(), wire::Error> {
        let _awake = self.enter()?;
        let mut id = Sha256::new();
        id.update(told.began_at_ms.to_be_bytes());
        id.update(&told.failed);
        let agent = crate::changes::named_agent(&told.agent_id)?;
        let machine = instructions::processor();
        let failed = &told.failed;
        let text = match told.is_in_use {
            false => format!(
                "Your person said yes to the setup you proposed, but it did not work on a clean \
                 {machine} machine, with nothing on it but a clone of the default \
                 branch:\n\n{failed}\n\nNew sandboxes don't use it. Find out why, change \
                 `{SET_UP}` or `{RESUME}`, and call propose_setup again."
            ),
            true => format!(
                "This repository's setup did not work on a clean {machine} machine, with nothing \
                 on it but a clone of the default branch:\n\n{failed}\n\nIt may have been \
                 written on another kind of machine. Find out why and change `{SET_UP}` or \
                 `{RESUME}`, so that it works on ARM and on x86. Then call propose_setup, or, if \
                 the repository has them in Git, change them there with your work."
            ),
        };
        // Told twice, the agent has it once.
        let id = id.finalize()[..16].to_vec();
        let body = wire::envelope::Body::Message(wire::MessageBody {
            text,
            attachments: Vec::new(),
        });
        let sent = runtime.tell_agent(agent, id, body).await;
        sent.map_err(|error| error.to_wire())
    }
}

/// The repository's default branch as it was fetched.
const DEFAULT_BRANCH: &str = "refs/remotes/origin/HEAD";

/// The commit that is at.
fn default_commit(folder: &Path) -> Result<String, String> {
    git(folder, &["rev-parse", DEFAULT_BRANCH])
}

/// Whether the repository in `folder` has a script on its default branch, and
/// so changes it through Git. Not what is checked out: an agent whose person
/// asked for a pull request has its own there.
fn own_in_git(folder: &Path) -> bool {
    scripts::own(folder, DEFAULT_BRANCH).is_ok_and(|own| own.is_some())
}
