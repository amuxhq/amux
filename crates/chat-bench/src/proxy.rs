//! A socket in front of a profile's, counting the bytes that cross it each
//! way: what a client really receives from its daemon, whatever calls it
//! makes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use agent_dir::local_socket::{LocalListener, connect};
use anyhow::Result;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

pub struct Counted {
    pub path: PathBuf,
    /// Bytes from the daemon to its clients.
    received: Arc<AtomicU64>,
    /// Bytes from the clients to the daemon.
    sent: Arc<AtomicU64>,
    accept: tokio::task::JoinHandle<()>,
}

impl Counted {
    /// Listens at a fresh path and carries every connection to `target`.
    pub fn start(target: &Path) -> Result<Counted> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "chat-bench-{}-{}.sock",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut listener = LocalListener::bind(&path)?;
        let path = listener.path().to_owned();
        let received = Arc::new(AtomicU64::new(0));
        let sent = Arc::new(AtomicU64::new(0));
        let target = target.to_owned();
        let accept = tokio::spawn({
            let (received, sent) = (received.clone(), sent.clone());
            async move {
                while let Ok(client) = listener.accept().await {
                    let Ok(daemon) = connect(&target).await else {
                        continue;
                    };
                    let (client_read, client_write) = tokio::io::split(client);
                    let (daemon_read, daemon_write) = tokio::io::split(daemon);
                    tokio::spawn(carry(daemon_read, client_write, received.clone()));
                    tokio::spawn(carry(client_read, daemon_write, sent.clone()));
                }
            }
        });
        Ok(Counted {
            path,
            received,
            sent,
            accept,
        })
    }

    pub fn received(&self) -> u64 {
        self.received.load(Ordering::Relaxed)
    }

    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        // The listener goes with the task, and takes its socket with it.
        self.accept.abort();
    }
}

async fn carry(
    mut from: impl tokio::io::AsyncRead + Unpin,
    mut to: impl tokio::io::AsyncWrite + Unpin,
    count: Arc<AtomicU64>,
) {
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match from.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                count.fetch_add(read as u64, Ordering::Relaxed);
                if to.write_all(&buffer[..read]).await.is_err() {
                    break;
                }
            }
        }
    }
    let _ = to.shutdown().await;
}
