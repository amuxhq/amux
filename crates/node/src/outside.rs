//! Chats a person had outside amux: in Claude Code or Codex, in a terminal
//! or an app, read from the session files each provider keeps under the
//! person's home. "Continue a chat…" lists them, `amux new --continue` takes
//! the newest in a folder, and setup brings in the most recent once.
//!
//! Only the providers' own session files are read, and never written or
//! watched. Left out: chats amux itself has (matched by the provider's
//! session id), subagent logs, and one-prompt runs a program made through
//! Claude's SDK or `codex exec`. A chat continued from here is a copy, so
//! the files read here are never changed by amux.

use std::path::PathBuf;
use std::time::Duration;

/// One chat a person drove outside amux.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutsideChat {
    /// `claude` or `codex`, as `wire::agents` names the provider.
    pub provider: String,
    /// The provider's own session id: what `--resume` takes.
    pub session: String,
    pub folder: String,
    /// The provider's title, else the first line of the first prompt.
    pub title: String,
    pub last_active_ms: u64,
    /// Prompts the person wrote.
    pub prompts: u32,
}

impl From<OutsideChat> for wire::OutsideChat {
    fn from(chat: OutsideChat) -> Self {
        Self {
            provider: chat.provider,
            session: chat.session,
            folder: chat.folder,
            title: chat.title,
            last_active_ms: chat.last_active_ms,
            prompts: chat.prompts,
        }
    }
}

/// What to look for.
#[derive(Clone, Copy, Debug, Default)]
pub struct Query<'a> {
    /// Chats in these folders or under them; empty is every folder.
    pub folders: &'a [PathBuf],
    /// Only one of these providers; empty is every provider.
    pub providers: &'a [&'a str],
    /// Only chats active at or after this time.
    pub since_ms: Option<u64>,
    pub limit: usize,
}

/// Setup brings in this many of the most recent chats…
pub const IMPORT_LIMIT: usize = 10;
/// …none older than this.
pub const IMPORT_WITHIN: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// The most chats "Continue a chat…" lists.
pub const LIST_LIMIT: usize = 50;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use read::outside_chats;

/// A phone hosts no agents, and so has no chats from outside amux to offer.
#[cfg(any(target_os = "ios", target_os = "android"))]
pub fn outside_chats(
    _home: &std::path::Path,
    _owned: &std::collections::HashSet<String>,
    _query: Query<'_>,
) -> Vec<OutsideChat> {
    Vec::new()
}

/// Reading the providers' session files, which only a desktop has.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
mod read {
    use std::collections::{HashMap, HashSet};
    use std::fs::File;
    use std::io::{BufRead, BufReader};
    use std::path::{Path, PathBuf};
    use std::time::UNIX_EPOCH;

    use codex_protocol::rollout::Driver;

    use super::{OutsideChat, Query};

    /// Chats newest first, at most `query.limit`. `owned` holds the session ids
    /// of amux's own agents. Reads the file system: call it off the async
    /// workers.
    pub fn outside_chats(
        home: &Path,
        owned: &HashSet<String>,
        query: Query<'_>,
    ) -> Vec<OutsideChat> {
        let wants =
            |provider: &str| query.providers.is_empty() || query.providers.contains(&provider);
        let mut files: Vec<(u64, PathBuf, &'static str)> = Vec::new();
        if wants(wire::agents::CLAUDE) {
            claude_logs(&home.join(".claude").join("projects"), &mut files);
        }
        if wants(wire::agents::CODEX) {
            codex_rollouts(&home.join(".codex").join("sessions"), &mut files);
        }
        let since = query.since_ms.unwrap_or(0);
        files.retain(|(modified, _, _)| *modified >= since);
        files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        let titles = codex_titles(home);
        let mut chats: Vec<OutsideChat> = Vec::new();
        for (modified, path, provider) in files {
            if chats.len() >= query.limit {
                break;
            }
            let Ok(file) = File::open(&path) else {
                continue;
            };
            let read = BufReader::new(file);
            let chat = match provider {
                wire::agents::CLAUDE => claude_chat(read),
                _ => codex_chat(read, &titles),
            };
            let Some(mut chat) = chat else {
                continue;
            };
            if owned.contains(&chat.session) || !in_folders(&chat.folder, query.folders) {
                continue;
            }
            if chat.last_active_ms == 0 {
                chat.last_active_ms = modified;
            }
            if chat.last_active_ms < since {
                continue;
            }
            chats.push(chat);
        }
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.last_active_ms));
        chats
    }

    /// Whether `folder` is one of `folders` or under one; any when none are
    /// named.
    /// The roots arrive canonical, so the chat's folder is compared as its
    /// canonical path too (on macOS `/tmp` is `/private/tmp`).
    fn in_folders(folder: &str, folders: &[PathBuf]) -> bool {
        if folders.is_empty() {
            return true;
        }
        let folder = crate::plain_paths::canonical(Path::new(folder))
            .unwrap_or_else(|_| PathBuf::from(folder));
        folders.iter().any(|root| folder.starts_with(root))
    }

    fn modified_ms(path: &Path) -> Option<u64> {
        let modified = path.metadata().ok()?.modified().ok()?;
        let since = modified.duration_since(UNIX_EPOCH).ok()?;
        u64::try_from(since.as_millis()).ok()
    }

    /// `projects/<folder>/<session>.jsonl`: a subagent's log sits a level
    /// deeper, under its parent session's folder, so it is never collected.
    fn claude_logs(projects: &Path, files: &mut Vec<(u64, PathBuf, &'static str)>) {
        let Ok(folders) = std::fs::read_dir(projects) else {
            return;
        };
        for folder in folders.flatten() {
            let Ok(logs) = std::fs::read_dir(folder.path()) else {
                continue;
            };
            for log in logs.flatten() {
                let path = log.path();
                if path.extension().is_some_and(|ext| ext == "jsonl")
                    && let Some(modified) = modified_ms(&path)
                {
                    files.push((modified, path, wire::agents::CLAUDE));
                }
            }
        }
    }

    /// `sessions/<year>/<month>/<day>/rollout-*.jsonl`.
    fn codex_rollouts(sessions: &Path, files: &mut Vec<(u64, PathBuf, &'static str)>) {
        let mut dirs = vec![(sessions.to_owned(), 0)];
        while let Some((dir, depth)) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if depth < 3 && path.is_dir() {
                    dirs.push((path, depth + 1));
                } else if depth == 3
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| {
                            name.starts_with("rollout-") && name.ends_with(".jsonl")
                        })
                    && let Some(modified) = modified_ms(&path)
                {
                    files.push((modified, path, wire::agents::CODEX));
                }
            }
        }
    }

    fn claude_chat(log: impl BufRead) -> Option<OutsideChat> {
        let facts = claude_protocol::session_log::facts(log)?;
        // A subagent's log has only sidechain rows, so no prompts; a program's
        // one-prompt run through the SDK is no chat to continue.
        if facts.prompts == 0 || !facts.interactive && facts.prompts < 2 {
            return None;
        }
        Some(OutsideChat {
            provider: wire::agents::CLAUDE.to_owned(),
            session: facts.session,
            folder: facts.folder,
            title: facts.title,
            last_active_ms: facts.last_active_ms,
            prompts: facts.prompts,
        })
    }

    /// The name amux gives Codex for its own agents, which Codex records as the
    /// session's originator.
    const AMUX_ORIGINATOR: &str = "amux";

    fn codex_chat(log: impl BufRead, titles: &HashMap<String, String>) -> Option<OutsideChat> {
        let facts = codex_protocol::rollout::facts(log)?;
        if facts.originator.as_deref() == Some(AMUX_ORIGINATOR) || facts.prompts == 0 {
            return None;
        }
        match facts.driver {
            Driver::Person => {}
            Driver::Script if facts.prompts >= 2 => {}
            Driver::Script | Driver::Subagent => return None,
        }
        let title = titles
            .get(&facts.session)
            .cloned()
            .or(facts.first_prompt)
            .map(|title| first_line(&title))
            .unwrap_or_default();
        Some(OutsideChat {
            provider: wire::agents::CODEX.to_owned(),
            session: facts.session,
            folder: facts.folder,
            title,
            last_active_ms: facts.last_active_ms,
            prompts: facts.prompts,
        })
    }

    /// Codex's own titles for its threads, from `session_index.jsonl`, by
    /// thread id; a later line names a thread again.
    fn codex_titles(home: &Path) -> HashMap<String, String> {
        #[derive(serde::Deserialize)]
        struct Named {
            id: String,
            thread_name: Option<String>,
        }
        let Ok(file) = File::open(home.join(".codex").join("session_index.jsonl")) else {
            return HashMap::new();
        };
        BufReader::new(file)
            .lines()
            .map_while(Result::ok)
            .filter_map(|line| serde_json::from_str::<Named>(&line).ok())
            .filter_map(|named| {
                Some((
                    named.id,
                    named.thread_name.filter(|name| !name.trim().is_empty())?,
                ))
            })
            .collect()
    }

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
