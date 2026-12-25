//! The TLS 1.3 tickets a client was given, kept on disk so a relaunched
//! process resumes its first link instead of starting a full handshake.
//!
//! This module is the only user of the rustls patch (docs/ARCHITECTURE.md,
//! "The rustls patch"): a ticket is saved as it is given and loaded when its
//! peer's client configuration is first built in a process. rustls hands a
//! ticket over by value, so each is held encoded and decoded for the dial
//! that presents it, which may not be the only one ([`Offers`]).

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use rustls::client::{
    ClientSessionMemoryCache, ClientSessionStore, Resumption, Tls13ClientSessionValue,
};
use rustls::pki_types::ServerName;

use super::offers::Offers;

/// The directory a profile keeps its client tickets in, one directory per
/// peer and pinned key beneath it.
pub const CLIENT_TICKETS_DIR: &str = "client-tickets";
/// What a ticket's file is named after its number, until a dial presents
/// it and after.
const TICKET: &str = "ticket";
const PRESENTED: &str = "presented";

/// One peer's tickets, kept in its own directory: every link to a peer
/// names it the same way, so the store holds tickets for one server name.
pub struct ClientTickets {
    dir: PathBuf,
    tickets: Mutex<Offers<Kept>>,
    /// The configuration this store serves, which its tickets are bound to
    /// as they are decoded; without this store in it, which would keep both
    /// alive for good.
    config: OnceLock<rustls::ClientConfig>,
    /// Key-exchange hints and TLS 1.2 sessions, which nothing persists.
    rest: ClientSessionMemoryCache,
    next: AtomicU64,
}

struct Kept {
    encoded: Vec<u8>,
    file: PathBuf,
}

impl std::fmt::Debug for ClientTickets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientTickets")
            .field("dir", &self.dir)
            .field("tickets", &lock(&self.tickets).len())
            .finish()
    }
}

impl ClientTickets {
    /// A store saving to `dir`, holding at most `bound` tickets not yet
    /// presented.
    pub fn new(dir: PathBuf, bound: usize) -> Self {
        Self {
            dir,
            tickets: Mutex::new(Offers::new(bound)),
            config: OnceLock::new(),
            rest: ClientSessionMemoryCache::new(bound),
            next: AtomicU64::new(0),
        }
    }

    /// Serves `config`, with the tickets saved in this store's directory. A
    /// ticket that does not decode is deleted.
    pub(crate) fn serve(&self, config: &rustls::ClientConfig) {
        let config = self.config.get_or_init(|| {
            let mut config = config.clone();
            config.resumption = Resumption::disabled();
            config
        });
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        // Those presented before any that were not, so they go last.
        let mut saved: Vec<(bool, u64, PathBuf)> = entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let order = path.file_stem()?.to_str()?.parse().ok()?;
                let fresh = match path.extension()?.to_str()? {
                    TICKET => true,
                    PRESENTED => false,
                    _ => return None,
                };
                Some((fresh, order, path))
            })
            .collect();
        saved.sort();
        let mut tickets = lock(&self.tickets);
        for (_, order, file) in saved {
            self.next.fetch_max(order + 1, Ordering::Relaxed);
            match fs::read(&file) {
                Ok(encoded) if Tls13ClientSessionValue::from_slice(&encoded, config).is_ok() => {
                    for gone in tickets.given(Kept { encoded, file }) {
                        forget(&gone.file);
                    }
                }
                _ => forget(&file),
            }
        }
    }

    fn save(&self, encoded: &[u8]) -> PathBuf {
        let path = self.dir.join(format!(
            "{}.{TICKET}",
            self.next.fetch_add(1, Ordering::Relaxed)
        ));
        let written = fs::create_dir_all(&self.dir)
            .and_then(|()| private_file(&path))
            .and_then(|mut file| file.write_all(encoded));
        if let Err(error) = written {
            // The ticket still serves this process.
            tracing::debug!(%error, "a client ticket could not be saved");
            forget(&path);
        }
        path
    }
}

impl ClientSessionStore for ClientTickets {
    fn set_kx_hint(&self, server: ServerName<'static>, group: rustls::NamedGroup) {
        self.rest.set_kx_hint(server, group);
    }

    fn kx_hint(&self, server: &ServerName<'_>) -> Option<rustls::NamedGroup> {
        self.rest.kx_hint(server)
    }

    fn set_tls12_session(
        &self,
        server: ServerName<'static>,
        value: rustls::client::Tls12ClientSessionValue,
    ) {
        self.rest.set_tls12_session(server, value);
    }

    fn tls12_session(
        &self,
        server: &ServerName<'_>,
    ) -> Option<rustls::client::Tls12ClientSessionValue> {
        self.rest.tls12_session(server)
    }

    fn remove_tls12_session(&self, server: &ServerName<'static>) {
        self.rest.remove_tls12_session(server);
    }

    fn insert_tls13_ticket(&self, _: ServerName<'static>, value: Tls13ClientSessionValue) {
        let encoded = value.encode();
        let file = self.save(&encoded);
        for gone in lock(&self.tickets).given(Kept { encoded, file }) {
            forget(&gone.file);
        }
    }

    fn take_tls13_ticket(&self, _: &ServerName<'static>) -> Option<Tls13ClientSessionValue> {
        let config = self.config.get()?;
        let mut tickets = lock(&self.tickets);
        let kept = tickets.present()?;
        let presented = kept.file.with_extension(PRESENTED);
        if kept.file != presented {
            let _ = fs::rename(&kept.file, &presented);
            kept.file = presented;
        }
        Tls13ClientSessionValue::from_slice(&kept.encoded, config).ok()
    }
}

/// How many tickets `dir` holds on disk, for tests.
#[cfg(test)]
pub(crate) fn saved(dir: &Path) -> usize {
    fs::read_dir(dir).map_or(0, |entries| {
        entries
            .filter_map(Result::ok).count()
    })
}

fn forget(path: &Path) {
    let _ = fs::remove_file(path);
}

/// A new file only this user reads. Not synced: a ticket a crash loses
/// costs one full handshake.
fn private_file(path: &Path) -> io::Result<fs::File> {
    os::fs::create_private(path, os::fs::Create::New)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
