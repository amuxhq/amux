//! `amux internal chats <provider>`: the chats a person had with a provider
//! outside amux, for the daemon to offer and continue, listed by the
//! provider itself and written to a file. Nothing is sent to any chat.
//!
//! ```text
//! amux internal chats <provider> --command <program> [--arg <arg>]... [--folder <folder> | --also <folder>...] --out <file>
//! ```
//!
//! The provider, its command and its arguments are as for `amux internal
//! catalogue` ([`crate::catalogue`]). On success `<file>` holds an encoded
//! `OutsideChats`, the last used first: those of the last [`WITHIN`], or
//! with `--folder` those in that folder, however old, as far as the newest
//! that is not amux's own. A chat whose folder is gone is left out.
//!
//! - Codex lists its threads (`thread/list`), whose default sources leave
//!   out what `codex exec` and its subagents ran. amux's own are left out by
//!   the name amux gives Codex.
//! - Claude has nothing to ask, so its transcripts are read: each as far as
//!   its first prompt, and its end for its title. What a program drove,
//!   amux's agents among them, is left out.
//! - An ACP agent is asked `session/list`, where it can also copy a chat and
//!   show it: one that cannot do all three has no chat to continue. It does
//!   not say which chats are amux's, so the daemon leaves those out. Asked
//!   for all of them, Antigravity gives all and OpenCode (1.18.33) only
//!   those of no repository, so it is asked again of each `--also`.

use std::fs::File;
use std::io::{BufReader, Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use acp_protocol::agent::ListSessionsResponse;
use acp_protocol::client::ListSessionsRequest;
use claude_protocol::session_log;
use codex_protocol::client::{ThreadListParams, ThreadSortKey};
use codex_protocol::server::ThreadListResponse;
use interpret::chat_title;
use wire::{OutsideChat, OutsideChats};

use crate::catalogue::{AcpProbe, CodexProbe, answered, now_ms};

/// How far back chats are listed.
const WITHIN: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The name amux gives Codex for its own agents, which Codex keeps as each
/// thread's originator.
const AMUX_ORIGINATOR: &str = "amux";

/// Which chats are wanted.
struct Wanted<'a> {
    folder: Option<&'a str>,
    /// Folders to name to an agent that lists only the folder it is asked
    /// of.
    also: &'a [String],
    /// Nothing last used before this, in milliseconds.
    since_ms: i64,
}

impl Wanted<'_> {
    /// Whether the chats so far, met in order, are all that is wanted.
    fn enough(&self, chats: &[OutsideChat]) -> bool {
        self.folder.is_some() && !chats.is_empty()
    }

    /// The chat, its folder resolved, if it is one of those wanted.
    fn takes(&self, chat: OutsideChat) -> Option<OutsideChat> {
        let folder = os::fs::canonical(Path::new(&chat.folder)).ok()?;
        let folder = folder.is_dir().then(|| folder.to_str())??;
        (chat.last_used_at_ms >= self.since_ms && self.folder.is_none_or(|wanted| wanted == folder))
            .then(|| OutsideChat {
                folder: folder.to_owned(),
                ..chat
            })
    }
}

/// Lists `provider`'s chats and writes them to `out`; the exit code says
/// whether it could.
pub fn main(
    provider: &str,
    command: &str,
    args: &[String],
    folder: Option<&str>,
    also: &[String],
    out: &Path,
) -> i32 {
    let family = crate::Family::contain_self();
    let program = crate::program::find(command, &Default::default());
    let wanted = Wanted {
        folder,
        also,
        since_ms: match folder {
            Some(_) => i64::MIN,
            None => now_ms() - WITHIN.as_millis() as i64,
        },
    };
    answered("chats", out, async {
        let own = wire::agents::own_provider(provider).map(|own| own.kind);
        let mut chats = match own {
            Some(wire::Kind::Claude) => claude(&wanted)?,
            Some(wire::Kind::Codex) => codex(&program, &wanted).await?,
            _ => acp(provider, &program, args, &family, &wanted).await?,
        };
        chats.sort_by_key(|chat| std::cmp::Reverse(chat.last_used_at_ms));
        Ok(OutsideChats { chats })
    })
}

async fn codex(program: &Path, wanted: &Wanted<'_>) -> Result<Vec<OutsideChat>, String> {
    let mut codex = CodexProbe::start(program)?;
    let listed = async {
        codex.initialize().await?;
        let mut chats = Vec::new();
        let mut cursor = None;
        loop {
            let page: ThreadListResponse = codex
                .ask(codex_protocol::ClientRequest::ThreadList(
                    ThreadListParams {
                        cursor: cursor.take(),
                        limit: Some(100),
                        sort_key: Some(ThreadSortKey::UpdatedAt),
                        ..Default::default()
                    },
                ))
                .await?;
            let past = page
                .data
                .last()
                .is_none_or(|thread| seconds_ms(thread.updated_at) < wanted.since_ms);
            chats.extend(
                page.data
                    .into_iter()
                    .filter(|thread| thread.originator.as_deref() != Some(AMUX_ORIGINATOR))
                    .filter_map(|thread| {
                        wanted.takes(OutsideChat {
                            title: chat_title(&[thread.name.as_deref(), thread.preview.as_deref()]),
                            last_used_at_ms: seconds_ms(thread.updated_at),
                            folder: thread.cwd?,
                            session: thread.id,
                        })
                    }),
            );
            cursor = page.next_cursor.filter(|next| !next.is_empty());
            if past || cursor.is_none() || wanted.enough(&chats) {
                return Ok(chats);
            }
        }
    }
    .await;
    codex.end().await;
    listed
}

fn seconds_ms(at: Option<i64>) -> i64 {
    at.unwrap_or_default().saturating_mul(1000)
}

async fn acp(
    agent: &str,
    program: &Path,
    args: &[String],
    family: &crate::Family,
    wanted: &Wanted<'_>,
) -> Result<Vec<OutsideChat>, String> {
    let mut probe = AcpProbe::start(agent, program, args).await?;
    let listed = async {
        let init = probe.initialize().await?;
        if !interpret::acp::lists_to_continue(&init) {
            return Ok(Vec::new());
        }
        let mut chats: Vec<OutsideChat> = Vec::new();
        let of = match wanted.folder {
            Some(folder) => vec![Some(folder)],
            None => std::iter::once(None)
                .chain(wanted.also.iter().map(|folder| Some(folder.as_str())))
                .collect(),
        };
        for folder in of {
            let listed = match acp_list(&mut probe, folder).await {
                Ok(listed) => listed,
                // One folder it cannot read does not cost the rest.
                Err(error) if wanted.folder.is_none() && folder.is_some() => {
                    eprintln!("amux chats: {agent} in {folder:?}: {error}");
                    continue;
                }
                Err(error) => return Err(error),
            };
            // One that answers with other folders' chats gave them all the
            // first time.
            let all = folder.is_some_and(|asked| listed.iter().any(|chat| chat.folder != asked));
            for chat in listed.into_iter().filter_map(|chat| wanted.takes(chat)) {
                if !chats.iter().any(|known| known.session == chat.session) {
                    chats.push(chat);
                }
            }
            if all {
                break;
            }
        }
        Ok(chats)
    }
    .await;
    probe.end(family).await;
    listed
}

/// Every chat an ACP agent lists, of `folder` alone when it heeds that.
async fn acp_list(
    probe: &mut AcpProbe<'_>,
    folder: Option<&str>,
) -> Result<Vec<OutsideChat>, String> {
    let mut chats = Vec::new();
    let mut cursor = None;
    // Antigravity's list is in no order, so it is read to its end.
    loop {
        let page: ListSessionsResponse = probe
            .ask(acp_protocol::ClientRequest::SessionList(
                ListSessionsRequest {
                    cwd: folder.map(|folder| Some(folder.to_owned())),
                    cursor: cursor.take().map(Some),
                    ..Default::default()
                },
            ))
            .await?;
        let more = !page.sessions.is_empty();
        chats.extend(page.sessions.into_iter().filter_map(|session| {
            let updated: jiff::Timestamp = session.updated_at.flatten()?.parse().ok()?;
            Some(OutsideChat {
                title: chat_title(&[session.title.flatten().as_deref()]),
                last_used_at_ms: updated.as_millisecond(),
                folder: session.cwd,
                session: session.session_id,
            })
        }));
        cursor = page
            .next_cursor
            .flatten()
            .filter(|next| more && !next.is_empty());
        if cursor.is_none() {
            return Ok(chats);
        }
    }
}

/// `projects/<folder>/<session>.jsonl` under Claude's config folder. A
/// subagent's transcript sits a level deeper.
fn claude(wanted: &Wanted<'_>) -> Result<Vec<OutsideChat>, String> {
    let Some(config) = crate::claude::history::config_root(&Default::default()) else {
        return Ok(Vec::new());
    };
    let projects = match std::fs::read_dir(config.join("projects")) {
        Ok(projects) => projects,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("reading Claude's chats: {error}")),
    };
    let mut logs: Vec<_> = projects
        .flatten()
        .filter_map(|project| std::fs::read_dir(project.path()).ok())
        .flat_map(|logs| logs.flatten().map(|log| log.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .filter_map(|path| {
            let modified = path.metadata().ok()?.modified().ok()?;
            Some((since_epoch_ms(modified), path))
        })
        .filter(|(modified, _)| *modified >= wanted.since_ms)
        .collect();
    logs.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    let mut chats = Vec::new();
    for (last_used_at_ms, path) in logs {
        if wanted.enough(&chats) {
            break;
        }
        chats.extend(claude_chat(&path, last_used_at_ms).and_then(|chat| wanted.takes(chat)));
    }
    Ok(chats)
}

/// How much of a transcript's end is read for its title, which Claude
/// writes again as the chat goes on.
const TITLE_WITHIN: u64 = 256 * 1024;

/// The chat a person drove, or `None` for anything else the file holds.
fn claude_chat(path: &Path, last_used_at_ms: i64) -> Option<OutsideChat> {
    let mut log = File::open(path).ok()?;
    let opening =
        session_log::opening(BufReader::new(&log)).filter(|opening| opening.interactive)?;
    let end = log.metadata().ok()?.len();
    log.seek(SeekFrom::Start(end.saturating_sub(TITLE_WITHIN)))
        .ok()?;
    let titled = session_log::title(BufReader::new(log.take(TITLE_WITHIN)));
    Some(OutsideChat {
        session: path.file_stem()?.to_str()?.to_owned(),
        folder: opening.folder,
        title: chat_title(&[titled.as_deref(), Some(&opening.first_prompt)]),
        last_used_at_ms,
    })
}

fn since_epoch_ms(at: SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or_default()
}
