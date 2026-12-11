//! The earlier turns of a chat a person had outside amux, read from the
//! provider's own session file, and `amux internal history <dir>`, which
//! writes them into the journal of an agent that waits for its first
//! message. The daemon runs it as it makes such an agent, so the chat opens
//! with its history although no provider has run for it; the daemon itself
//! neither reads providers' conversations nor knows their items.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use agent_dir::{Clock as _, SystemClock};
use wire::{AgentSpec, Kind};

use crate::{AgentError, JOURNAL, JOURNAL_SEGMENT_BYTES};

/// Writes the history of the agent in `dir` into its journal; the exit code
/// says whether it could.
pub fn main(dir: &Path) -> i32 {
    match write(dir) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("amux history: {error}");
            1
        }
    }
}

fn write(dir: &Path) -> Result<(), AgentError> {
    // A process started for the agent meanwhile writes the journal itself,
    // history included.
    let Some(_lock) = agent_dir::lock(dir).map_err(AgentError::Dir)? else {
        return Err(AgentError::Locked(dir.to_owned()));
    };
    let Some((_, spec)) = crate::dir::newest_spec(dir).map_err(AgentError::Dir)? else {
        return Err(AgentError::NoSpec(dir.to_owned()));
    };
    let turns = earlier_turns(&spec);
    if turns.is_empty() {
        return Ok(());
    }
    let step = interpret::history(spec.kind(), &turns, SystemClock.now_ms());
    let mut journal =
        journal::Writer::open(dir.join(JOURNAL), JOURNAL_SEGMENT_BYTES).map_err(AgentError::Dir)?;
    journal.append(&step).map_err(AgentError::Dir)?;
    Ok(())
}

/// The turns an agent continuing a chat from outside amux opens with; none
/// for any other agent, and for an ACP agent's, which stay inside it.
pub(crate) fn earlier_turns(spec: &AgentSpec) -> Vec<interpret::PastTurn> {
    let Some(fork) = spec.fork.as_ref().filter(|fork| fork.outside) else {
        return Vec::new();
    };
    let turns = match spec.kind() {
        Kind::Claude => claude(&fork.session, &spec.provider_env),
        Kind::Codex => codex(&fork.session, &spec.provider_env),
        _ => None,
    };
    turns.unwrap_or_default()
}

/// `projects/<folder>/<session>.jsonl` under Claude's config folder.
fn claude(session: &str, env: &BTreeMap<String, String>) -> Option<Vec<interpret::PastTurn>> {
    let projects = crate::claude::history::config_root(env)?.join("projects");
    let name = format!("{session}.jsonl");
    let log = std::fs::read_dir(projects)
        .ok()?
        .flatten()
        .map(|folder| folder.path().join(&name))
        .find(|log| log.is_file())?;
    let log = BufReader::new(File::open(log).ok()?);
    Some(
        claude_protocol::session_log::turns(log)
            .into_iter()
            .map(|turn| past_turn(turn.prompt, turn.reply, turn.at_ms))
            .collect(),
    )
}

/// `sessions/<year>/<month>/<day>/rollout-<time>-<session>.jsonl` under
/// Codex's home.
fn codex(session: &str, env: &BTreeMap<String, String>) -> Option<Vec<interpret::PastTurn>> {
    const HOME: &str = "CODEX_HOME";
    let home = env
        .get(HOME)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os(HOME).map(PathBuf::from))
        .or_else(|| os::paths::home_dir().map(|home| home.join(".codex")))?;
    let inside = |folders: Vec<PathBuf>| -> Vec<PathBuf> {
        folders
            .into_iter()
            .filter_map(|folder| std::fs::read_dir(folder).ok())
            .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
            .collect()
    };
    let suffix = format!("-{session}.jsonl");
    let days = inside(inside(inside(vec![home.join("sessions")])));
    let log = inside(days).into_iter().find(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(&suffix))
    })?;
    let log = BufReader::new(File::open(log).ok()?);
    Some(
        codex_protocol::rollout::turns(log)
            .into_iter()
            .map(|turn| past_turn(turn.prompt, turn.reply, turn.at_ms))
            .collect(),
    )
}

fn past_turn(prompt: String, reply: String, at_ms: u64) -> interpret::PastTurn {
    interpret::PastTurn {
        prompt,
        reply,
        at_ms: (at_ms > 0).then(|| i64::try_from(at_ms).unwrap_or(i64::MAX)),
    }
}
