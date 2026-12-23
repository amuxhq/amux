//! The work a device's daemon and agents hand to their drivers, done for
//! real in the world's folder.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::{fs, io};

use daemon_core::payload::{CallError, JobResult, Response};
use daemon_core::workspaces::WorkspaceJob;
use daemon_core::{HostId, Job, ShellWork};
use futures_util::FutureExt as _;
use models::net::Ground;
use node::create;
use prost::Message as _;
use uuid::Uuid;

use crate::gits;
use crate::shell::{Shell, Shells};

pub(crate) struct Files {
    root: PathBuf,
    shells: Shells,
}

impl Files {
    pub(crate) fn new(root: PathBuf, shells: Shells) -> Self {
        Self { root, shells }
    }

    fn shell_of(&self, host: HostId) -> Rc<Shell> {
        self.shells.borrow()[&host].clone()
    }
}

/// What `work` comes to. Nothing it waits for is anywhere but on this
/// thread, where it is done as it is asked for.
fn done_here<T>(work: impl Future<Output = T>) -> T {
    let done = work.now_or_never();
    done.expect("work on files and programs is done at once without a runtime")
}

fn done(result: io::Result<()>) -> JobResult {
    match result {
        Ok(()) => JobResult::Done,
        Err(error) => JobResult::Failed(error.to_string()),
    }
}

impl Ground for Files {
    fn job(&mut self, host: HostId, job: Job) -> JobResult {
        match job {
            Job::Fsync { path, bytes } => done(fs::write(path, bytes)),
            // The stores are in memory.
            Job::CheckpointWal => JobResult::Done,
            Job::WriteBlob { dir, hash, bytes } => node::blobs::kept(&dir, &hash, &bytes),
            Job::RemoveDir { path } => done(match fs::remove_dir_all(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                removed => removed,
            }),
            Job::NextSpec {
                agent,
                bootstrap,
                snapshot,
            } => {
                let shell = self.shell_of(host);
                let agent = Uuid::from_bytes(agent.0);
                let snapshot = snapshot.as_deref();
                create::respecify(&shell.launch(), &shell.roots, agent, bootstrap, snapshot)
            }
            Job::Workspace(job) => {
                let shell = self.shell_of(host);
                if let WorkspaceJob::Delete { workspace, .. } = &job {
                    shell.emptied.borrow_mut().push(workspace.id.clone());
                }
                let workspaces = shell.workspaces.clone();
                JobResult::Workspace(node::workspaces::run(&workspaces, job))
            }
            Job::Review(job) => JobResult::Review(done_here(node::reviews::carried_out(job))),
            job => panic!("a world does not do this job yet: {job:?}"),
        }
    }

    fn read_file(&mut self, path: &Path, range: Range<u64>) -> Result<Response, CallError> {
        node::blobs::read_file(path, range).map(Response::Bytes)
    }

    fn spawned(&mut self, dir: &Path, spec: &wire::AgentSpec) {
        fs::create_dir_all(dir).expect("a folder for the agent");
        // The node also sees it to the drive, which takes longer than the
        // rest of a test.
        fs::write(node::spec_path(dir, spec.incarnation), spec.encode_to_vec())
            .expect("the agent's spec is written");
    }

    fn write_blob(&mut self, dir: &Path, hash: &[u8], bytes: &[u8]) {
        node::blobs::write_blob(dir, hash, bytes).expect("the agent's blob is written");
    }

    fn read_git(&mut self, spec: &wire::AgentSpec) -> Option<wire::Git> {
        // Asking git costs more than the rest of a test, and most agents in
        // one work in a plain folder. Never climb out of the world into an
        // enclosing checkout when TMPDIR lives inside a build tree.
        let folder = Path::new(&spec.folder);
        let tree = git_facts::working_tree(folder)?;
        if !tree.0.starts_with(&self.root) {
            return None;
        }
        let base = spec.base_branch.as_deref();
        gits::facts(tree, base, || done_here(agent::git::read(folder, base)))
    }

    fn turn_ended(&mut self, host: HostId) {
        let shell = self.shell_of(host);
        let mut ended = shell.install.turn_ended.borrow_mut();
        ended.insert(Uuid::from_bytes(host.0));
    }

    fn shell(&mut self, host: HostId, work: ShellWork) {
        match work {
            ShellWork::RecentDirectory => self.shell_of(host).folders_moved(),
            ShellWork::FolderEmptied { folder } => {
                self.shell_of(host).emptied.borrow_mut().push(folder);
            }
            _ => {}
        }
    }
}
