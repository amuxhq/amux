//! What the core keeps between runs, a file for each name.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};

type Job = Box<dyn FnOnce() + Send>;

/// Does its jobs one after another, in the order asked, on a thread of its
/// own.
#[derive(Clone)]
pub struct InOrder(Sender<Job>);

impl InOrder {
    pub fn new() -> Self {
        let (ask, asked) = channel::<Job>();
        std::thread::Builder::new()
            .name("amux-files".into())
            .spawn(move || asked.iter().for_each(|job| job()))
            .expect("a thread can be started");
        Self(ask)
    }

    pub fn then(&self, job: impl FnOnce() + Send + 'static) {
        // Its thread ends only once this is gone.
        let _ = self.0.send(Box::new(job));
    }

    /// Waits until all that was asked is done.
    pub fn finish(&self) {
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
