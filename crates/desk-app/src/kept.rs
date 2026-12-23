//! What the core keeps between runs, a file for each name, and the threads
//! that write files.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};

type Job = Box<dyn FnOnce() + Send>;

/// Where the app's files are written: what it keeps apart from the copies it
/// makes, which a slow drive may hold up.
pub struct Files {
    pub kept: InOrder,
    pub copies: InOrder,
}

impl Files {
    pub fn new() -> Self {
        Self {
            kept: InOrder::new("amux-kept"),
            copies: InOrder::new("amux-copies"),
        }
    }

    /// Waits until all that was asked is done.
    pub fn finish(&self) {
        self.kept.finish();
        self.copies.finish();
    }
}

/// Does its jobs one after another, in the order asked, on a thread of its
/// own.
#[derive(Clone)]
pub struct InOrder(Sender<Job>);

impl InOrder {
    fn new(name: &str) -> Self {
        let (ask, asked) = channel::<Job>();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || asked.iter().for_each(|job| job()))
            .expect("a thread can be started");
        Self(ask)
    }

    pub fn then(&self, job: impl FnOnce() + Send + 'static) {
        // Its thread ends only once this is gone.
        let _ = self.0.send(Box::new(job));
    }

    fn finish(&self) {
        let (done, waits) = channel::<()>();
        self.then(move || drop(done));
        let _ = waits.recv();
    }
}

/// A name is the core's own, such as `desk/resume`.
pub fn file(folder: &Path, name: &str) -> PathBuf {
    folder.join(name.split('/').collect::<PathBuf>())
}

/// Replaces the whole file, so a reader finds the old bytes or the new.
pub fn keep(file: &Path, bytes: Option<&[u8]>) -> std::io::Result<()> {
    match bytes {
        Some(bytes) => {
            std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
            os::fs::replace_atomically(file, bytes)
        }
        None => match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
    }
}
