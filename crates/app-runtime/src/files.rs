//! A look through a device's files, as an app holds it: the shared
//! runtime's [`Files`], with a wake whenever it moved.

use std::sync::Arc;

use tokio::task::JoinHandle;
use ui_runtime::files::Files;

/// Files open in an app.
pub struct FilesSession {
    id: u64,
    files: Arc<Files>,
    watcher: JoinHandle<()>,
}

impl FilesSession {
    pub(crate) fn start(
        id: u64,
        files: Arc<Files>,
        wake: impl Fn() + Send + 'static,
    ) -> Arc<FilesSession> {
        let mut moved = files.changed();
        let watcher = tokio::spawn(async move {
            while moved.changed().await.is_ok() {
                wake();
            }
        });
        Arc::new(FilesSession { id, files, watcher })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn files(&self) -> &Arc<Files> {
        &self.files
    }
}

impl Drop for FilesSession {
    fn drop(&mut self) {
        self.watcher.abort();
    }
}
