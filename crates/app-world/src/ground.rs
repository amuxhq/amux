//! The work a device's daemon and agents hand to their drivers, done for
//! real in the world's folder.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::{fs, io};

use daemon_core::payload::{CallError, JobResult, Response};
use daemon_core::{HostId, Job};
use models::net::Ground;

pub(crate) struct Files {
    /// Everything on every device is under here.
    root: PathBuf,
}

impl Files {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

fn done(result: io::Result<()>) -> JobResult {
    match result {
        Ok(()) => JobResult::Done,
        Err(error) => JobResult::Failed(error.to_string()),
    }
}

impl Ground for Files {
    fn job(&mut self, _: HostId, job: Job) -> JobResult {
        match job {
            Job::Fsync { path, bytes } => done(fs::write(path, bytes)),
            // The stores are in memory.
            Job::CheckpointWal => JobResult::Done,
            Job::WriteBlob { dir, hash, bytes } => {
                done(node::blobs::write_blob(&dir, &hash, &bytes))
            }
            Job::RemoveDir { path } => done(match fs::remove_dir_all(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                removed => removed,
            }),
            job => panic!("a world does not do this job yet: {job:?}"),
        }
    }

    fn read_file(&mut self, path: &Path, range: Range<u64>) -> Result<Response, CallError> {
        node::blobs::read_file(path, range).map(Response::Bytes)
    }

    fn spawned(&mut self, dir: &Path, _: &wire::AgentSpec) {
        fs::create_dir_all(dir).expect("a folder for the agent");
    }

    fn write_blob(&mut self, dir: &Path, hash: &[u8], bytes: &[u8]) {
        node::blobs::write_blob(dir, hash, bytes).expect("the agent's blob is written");
    }

    fn read_git(&mut self, spec: &wire::AgentSpec) -> Option<wire::Git> {
        // Asking git costs more than the rest of a test, and most agents in
        // one work in a plain folder.
        let folder = Path::new(&spec.folder);
        let within = folder
            .ancestors()
            .take_while(|up| up.starts_with(&self.root));
        let repository = within.into_iter().any(|up| up.join(".git").exists());
        assert!(!repository, "a world does not read git yet");
        None
    }
}
