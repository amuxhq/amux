//! Chats a person had outside amux: in Claude Code or Codex, in a terminal
//! or an app, read from the session files each provider keeps under the
//! person's home. Setup brings in the most recent once, and `amux new
//! --continue` takes the newest in a folder.
//!
//! The files are never written or watched, and a scan reads each only as far
//! as its first prompt, so one costs little however long the chats ran. Left
//! out: what a program drove, amux's own agents among them, and subagents'
//! logs. A chat is continued as a copy.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Setup brings in this many of the most recent chats, at most…
pub(crate) const IMPORT_LIMIT: usize = wire::RECENT_CHATS_BROUGHT_IN as usize;
/// …none older than this.
const IMPORT_WITHIN: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// One chat a person drove outside amux.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutsideChat {
    /// `claude` or `codex`, as `wire::agents` names the provider.
    pub provider: &'static str,
    /// The provider's own session id: what `--resume` takes.
    pub session: String,
    /// The folder it ran in, which is still there.
    pub folder: PathBuf,
    pub first_prompt: String,
    pub last_active: SystemTime,
    log: PathBuf,
}

impl OutsideChat {
    /// The repository a person means by the chat's folder, as setup offers
    /// it: a linked worktree's is its main clone. A folder in no repository
    /// stands for itself.
    pub(crate) fn repository(&self) -> PathBuf {
        crate::suggestions::repository(&self.folder).unwrap_or_else(|| self.folder.clone())
    }
}

/// How many of `chats` each repository has, by its path.
pub(crate) fn by_repository(chats: &[OutsideChat]) -> Vec<wire::RecentChats> {
    let mut counts = std::collections::BTreeMap::new();
    for chat in chats {
        if let Some(folder) = chat.repository().to_str() {
            *counts.entry(folder.to_owned()).or_insert(0) += 1;
        }
    }
    counts
        .into_iter()
        .map(|(folder, chats)| wire::RecentChats { folder, chats })
        .collect()
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) use read::{newest_in, recent, title};

/// A phone hosts no agents, and has no session files to read.
#[cfg(any(target_os = "ios", target_os = "android"))]
mod nothing_to_read {
    use super::*;

    pub(crate) fn recent(_home: &Path, _now: SystemTime) -> Vec<OutsideChat> {
        Vec::new()
    }

    pub(crate) fn newest_in(_home: &Path, _provider: &str, _folder: &Path) -> Option<String> {
        None
    }

    pub(crate) fn title(_home: &Path, _chat: &OutsideChat) -> String {
        String::new()
    }
}
#[cfg(any(target_os = "ios", target_os = "android"))]
pub(crate) use nothing_to_read::{newest_in, recent, title};

/// Reading the providers' session files, which only a desktop has. Each of
/// these reads the file system: call it off the async workers.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
mod read {
    use std::fs::File;
    use std::io::{BufRead, BufReader};
    use std::time::UNIX_EPOCH;

    use codex_protocol::rollout::Driver;
    use wire::agents::{CLAUDE, CODEX};

    use super::*;

    /// The chats last written to within two weeks of `now`, newest first.
    pub(crate) fn recent(home: &Path, now: SystemTime) -> Vec<OutsideChat> {
        let since = now.checked_sub(IMPORT_WITHIN).unwrap_or(UNIX_EPOCH);
        logs(home)
            .into_iter()
            .take_while(|log| log.modified >= since)
            .filter_map(Log::chat)
            .collect()
    }

    /// The session of `provider`'s newest chat in `folder` itself.
    pub(crate) fn newest_in(home: &Path, provider: &str, folder: &Path) -> Option<String> {
        logs(home)
            .into_iter()
            .filter(|log| log.provider == provider)
            .filter_map(Log::chat)
            .find(|chat| chat.folder == folder)
            .map(|chat| chat.session)
    }

    /// The provider's own title for a chat, else its first prompt's first
    /// line.
    pub(crate) fn title(home: &Path, chat: &OutsideChat) -> String {
        let titled = match chat.provider {
            CLAUDE => File::open(&chat.log)
                .ok()
                .and_then(|log| claude_protocol::session_log::title(BufReader::new(log))),
            _ => codex_title(home, &chat.session),
        };
        first_line(titled.as_deref().unwrap_or(&chat.first_prompt))
    }

    /// A session file, before it is opened.
    struct Log {
        provider: &'static str,
        session: String,
        modified: SystemTime,
        path: PathBuf,
    }

    /// Every session file, the last written first.
    fn logs(home: &Path) -> Vec<Log> {
        let mut logs = Vec::new();
        // `projects/<folder>/<session>.jsonl`. A subagent's log sits a level
        // deeper, under its parent session's folder, so it is not here.
        for path in files_at(home.join(".claude").join("projects"), 1) {
            let session = path.file_stem().and_then(|stem| stem.to_str());
            let session = session.map(str::to_owned);
            logs.extend(Log::at(CLAUDE, session, path));
        }
        // `sessions/<year>/<month>/<day>/rollout-<time>-<session>.jsonl`.
        const TIME: usize = "2026-12-01T10-00-00-".len();
        for path in files_at(home.join(".codex").join("sessions"), 3) {
            let session = path
                .file_stem()
                .and_then(|stem| stem.to_str()?.strip_prefix("rollout-")?.get(TIME..))
                .map(str::to_owned);
            logs.extend(Log::at(CODEX, session, path));
        }
        logs.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| a.path.cmp(&b.path))
        });
        logs
    }

    /// The `.jsonl` files `depth` folders below `root`.
    fn files_at(root: PathBuf, depth: usize) -> Vec<PathBuf> {
        let inside = |folders: Vec<PathBuf>| -> Vec<PathBuf> {
            folders
                .into_iter()
                .filter_map(|folder| std::fs::read_dir(folder).ok())
                .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
                .collect()
        };
        let mut found = inside(vec![root]);
        for _ in 0..depth {
            found = inside(found);
        }
        found.retain(|path| path.extension().is_some_and(|ext| ext == "jsonl"));
        found
    }

    impl Log {
        fn at(provider: &'static str, session: Option<String>, path: PathBuf) -> Option<Log> {
            Some(Log {
                provider,
                session: session.filter(|session| !session.is_empty())?,
                modified: path.metadata().ok()?.modified().ok()?,
                path,
            })
        }

        /// The chat a person drove, or `None` for anything else the file
        /// holds and for a folder since gone.
        fn chat(self) -> Option<OutsideChat> {
            let log = BufReader::new(File::open(&self.path).ok()?);
            let (folder, first_prompt) = match self.provider {
                CLAUDE => {
                    let opening = claude_protocol::session_log::opening(log)?;
                    opening
                        .interactive
                        .then_some((opening.folder, opening.first_prompt))?
                }
                _ => {
                    let opening = codex_protocol::rollout::opening(log)?;
                    (opening.driver == Driver::Person
                        && opening.originator.as_deref() != Some(AMUX_ORIGINATOR))
                    .then_some((opening.folder, opening.first_prompt))?
                }
            };
            Some(OutsideChat {
                provider: self.provider,
                session: self.session,
                folder: crate::plain_paths::canonical(Path::new(&folder))
                    .ok()
                    .filter(|folder| folder.is_dir())?,
                first_prompt,
                last_active: self.modified,
                log: self.path,
            })
        }
    }

    /// The name amux gives Codex for its own agents, which Codex records as
    /// the session's originator.
    const AMUX_ORIGINATOR: &str = "amux";

    /// Codex's own title for a thread, from `session_index.jsonl`, where a
    /// later line names a thread again.
    fn codex_title(home: &Path, session: &str) -> Option<String> {
        #[derive(serde::Deserialize)]
        struct Named {
            id: String,
            thread_name: Option<String>,
        }
        let index = File::open(home.join(".codex").join("session_index.jsonl")).ok()?;
        BufReader::new(index)
            .lines()
            .map_while(Result::ok)
            .filter_map(|line| serde_json::from_str::<Named>(&line).ok())
            .filter(|named| named.id == session)
            .filter_map(|named| named.thread_name.filter(|name| !name.trim().is_empty()))
            .last()
    }

    /// The longest title kept, in characters.
    const TITLE_CHARS: usize = 80;

    fn first_line(text: &str) -> String {
        let line = text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default();
        match line.char_indices().nth(TITLE_CHARS) {
            Some((cut, _)) => format!("{}…", line[..cut].trim_end()),
            None => line.to_owned(),
        }
    }
}
