//! Claude Code's own session log, read for two things only: which chats a
//! person had outside amux, and the prompts and replies of one of them.
//!
//! Claude Code writes `~/.claude/projects/<folder>/<session>.jsonl`, one JSON
//! object a line. The format is undocumented and grows new row kinds often,
//! so this reader is deliberately small and tolerant: it knows the person's
//! prompts and the text of Claude's replies, and skips every other row and
//! every line it cannot read. Tool calls, thinking, tool results, sidechain
//! rows and compaction summaries are dropped; a continued chat shows its
//! earlier turns as prompt and answer with nothing to expand.

use std::io::BufRead;

use serde::Deserialize;

/// One past turn: what the person wrote, and the text Claude answered last
/// in that turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedTurn {
    pub prompt: String,
    pub reply: String,
    /// When the person sent the prompt; 0 when the row carried no time.
    pub at_ms: u64,
}

/// What a scan needs from a log without keeping its turns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogFacts {
    /// The session's id as its rows name it.
    pub session: String,
    /// The directory the session ran in.
    pub folder: String,
    /// The newest row's time; 0 when no row carried one.
    pub last_active_ms: u64,
    /// Prompts the person wrote.
    pub prompts: u32,
    /// Whether the log is a subagent's.
    pub sidechain: bool,
    /// Whether a person drove the session from an app or the terminal, as
    /// opposed to a program through the SDK. The SDK's own entry point is
    /// `sdk-…`; amux's agents use it too, and are told apart by session id.
    pub interactive: bool,
    /// Claude's own title for the chat, else the first prompt's first line.
    pub title: String,
}

/// The longest title kept, in characters.
const TITLE_CHARS: usize = 80;

/// Prompts and reply text, in order. A line that is not JSON, or a row this
/// reader does not know, is skipped.
pub fn turns(log: impl BufRead) -> Vec<LoggedTurn> {
    let mut turns: Vec<LoggedTurn> = Vec::new();
    // The reply so far: the newest assistant message's text, by its id.
    let mut reply_id: Option<String> = None;
    for row in rows(log) {
        if row.sidechain == Some(true) {
            continue;
        }
        match row.kind.as_deref() {
            Some("user") => {
                if let Some(prompt) = row.prompt() {
                    turns.push(LoggedTurn {
                        prompt,
                        reply: String::new(),
                        at_ms: row.timestamp.as_deref().and_then(parse_ms).unwrap_or(0),
                    });
                    reply_id = None;
                }
            }
            Some("assistant") => {
                let Some(turn) = turns.last_mut() else {
                    continue;
                };
                let Some(message) = &row.message else {
                    continue;
                };
                let text = message.content.text();
                if text.is_empty() {
                    continue;
                }
                // Claude writes one row per content block of a message;
                // blocks of one message join, and a newer message's text
                // replaces the narration that came before its tool calls.
                if reply_id.is_some() && reply_id == message.id {
                    turn.reply.push_str("\n\n");
                    turn.reply.push_str(&text);
                } else {
                    turn.reply = text;
                    reply_id.clone_from(&message.id);
                }
            }
            _ => {}
        }
    }
    turns
}

/// The facts of a log, or `None` when it holds no row this reader knows as
/// a session's, which keeps it out of every list.
pub fn facts(log: impl BufRead) -> Option<LogFacts> {
    let mut session: Option<String> = None;
    let mut folder: Option<String> = None;
    let mut last_active_ms = 0;
    let mut prompts = 0;
    let mut sidechain = false;
    let mut entrypoint: Option<String> = None;
    let mut ai_title: Option<String> = None;
    let mut first_prompt: Option<String> = None;
    for row in rows(log) {
        if let Some(at) = row.timestamp.as_deref().and_then(parse_ms) {
            last_active_ms = last_active_ms.max(at);
        }
        match row.kind.as_deref() {
            Some("ai-title") => {
                if let Some(title) = row.ai_title.filter(|title| !title.trim().is_empty()) {
                    ai_title = Some(title);
                }
            }
            Some("user" | "assistant") => {
                if session.is_none() {
                    session.clone_from(&row.session_id);
                }
                if folder.is_none() {
                    folder.clone_from(&row.cwd);
                }
                if entrypoint.is_none() {
                    entrypoint.clone_from(&row.entrypoint);
                }
                sidechain |= row.sidechain == Some(true);
                if row.kind.as_deref() == Some("user")
                    && row.sidechain != Some(true)
                    && let Some(prompt) = row.prompt()
                {
                    prompts += 1;
                    if first_prompt.is_none() {
                        first_prompt = Some(prompt);
                    }
                }
            }
            _ => {}
        }
    }
    let session = session?;
    let folder = folder?;
    let title = ai_title
        .or(first_prompt)
        .map(|title| first_line(&title))
        .unwrap_or_default();
    Some(LogFacts {
        session,
        folder,
        last_active_ms,
        prompts,
        sidechain,
        interactive: entrypoint
            .as_deref()
            .is_some_and(|entry| !entry.starts_with("sdk")),
        title,
    })
}

/// The first non-empty line of `text`, at most [`TITLE_CHARS`] characters.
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

fn rows(log: impl BufRead) -> impl Iterator<Item = Row> {
    log.lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Row>(&line).ok())
}

#[derive(Deserialize)]
struct Row {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
    cwd: Option<String>,
    entrypoint: Option<String>,
    timestamp: Option<String>,
    #[serde(rename = "isSidechain")]
    sidechain: Option<bool>,
    #[serde(rename = "isMeta")]
    meta: Option<bool>,
    #[serde(rename = "isCompactSummary")]
    compact_summary: Option<bool>,
    #[serde(rename = "aiTitle")]
    ai_title: Option<String>,
    message: Option<Message>,
}

impl Row {
    /// What the person wrote, when this row is a prompt: not a row Claude
    /// added itself, a tool's result, a compaction summary or the echo of a
    /// slash command.
    fn prompt(&self) -> Option<String> {
        if self.meta == Some(true) || self.compact_summary == Some(true) {
            return None;
        }
        let text = self.message.as_ref()?.content.text();
        let trimmed = text.trim();
        let added = ["<command-", "<local-command-", "[Request interrupted"];
        if trimmed.is_empty() || added.iter().any(|start| trimmed.starts_with(start)) {
            return None;
        }
        Some(trimmed.to_owned())
    }
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    #[serde(default)]
    content: Content,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Parts(Vec<Part>),
}

impl Default for Content {
    fn default() -> Self {
        Self::Parts(Vec::new())
    }
}

impl Content {
    /// The text parts joined; a tool result, a tool call, thinking or an
    /// image adds nothing.
    fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Parts(parts) => parts
                .iter()
                .filter(|part| part.kind.as_deref() == Some("text"))
                .filter_map(|part| part.text.as_deref())
                .filter(|text| !text.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n\n"),
        }
    }
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
}

/// Milliseconds since the epoch of an RFC 3339 time in UTC, as Claude
/// writes them (`2026-12-10T12:34:56.789Z`); `None` for any other shape.
fn parse_ms(at: &str) -> Option<u64> {
    let (date, time) = at.split_once('T')?;
    let time = time.strip_suffix('Z')?;
    let mut date = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut clock = clock.splitn(3, ':').map(str::parse::<i64>);
    let (hour, minute, second) = (
        clock.next()?.ok()?,
        clock.next()?.ok()?,
        clock.next()?.ok()?,
    );
    let millis: i64 = format!("{fraction:0<3}").get(..3)?.parse().ok()?;
    // Days from the civil date, after Howard Hinnant's algorithm.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_cycle - 719_468;
    let ms = (((days * 24 + hour) * 60 + minute) * 60 + second) * 1000 + millis;
    u64::try_from(ms).ok()
}
