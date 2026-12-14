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
    /// When Claude wrote last in the turn; the prompt's time when it wrote
    /// nothing.
    pub ended_at_ms: u64,
}

/// What a chat's log held when it was read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Logged {
    pub turns: Vec<LoggedTurn>,
    /// The id of the newest message, a tool call's and its result's
    /// included: `--resume-session-at` copies the chat up to one.
    pub last_message: Option<String>,
}

/// What a chat's log says by its first prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    /// The directory the session ran in.
    pub folder: String,
    /// Whether a person drove the session, from the terminal or an app: a
    /// program drives one through the SDK, whose entry point is `sdk-…`, as
    /// amux's own agents are driven.
    pub interactive: bool,
    pub first_prompt: String,
}

/// Prompts and reply text, in order. A line that is not JSON, or a row this
/// reader does not know, is skipped.
pub fn turns(log: impl BufRead) -> Logged {
    let mut turns: Vec<LoggedTurn> = Vec::new();
    let mut last_message = None;
    // The reply so far: the newest assistant message's text, by its id.
    let mut reply_id: Option<String> = None;
    for row in rows(log) {
        if row.sidechain == Some(true) {
            continue;
        }
        let at_ms = row.timestamp.as_deref().and_then(parse_ms);
        if matches!(row.kind.as_deref(), Some("user" | "assistant")) && row.uuid.is_some() {
            last_message.clone_from(&row.uuid);
        }
        match row.kind.as_deref() {
            Some("user") => {
                if let Some(prompt) = row.prompt() {
                    let at_ms = at_ms.unwrap_or(0);
                    turns.push(LoggedTurn {
                        prompt,
                        reply: String::new(),
                        at_ms,
                        ended_at_ms: at_ms,
                    });
                    reply_id = None;
                }
            }
            Some("assistant") => {
                let Some(turn) = turns.last_mut() else {
                    continue;
                };
                turn.ended_at_ms = turn.ended_at_ms.max(at_ms.unwrap_or(0));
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
    Logged {
        turns,
        last_message,
    }
}

/// How a chat opened, reading no further than its first prompt; `None` for a
/// log without one, which is no chat to carry on with.
pub fn opening(log: impl BufRead) -> Option<Opening> {
    let mut folder: Option<String> = None;
    let mut entrypoint: Option<String> = None;
    for row in rows(log) {
        if row.sidechain == Some(true) {
            continue;
        }
        let prompt = match row.kind.as_deref() {
            Some("user") => row.prompt(),
            Some("assistant") => None,
            _ => continue,
        };
        folder = folder.or(row.cwd);
        entrypoint = entrypoint.or(row.entrypoint);
        if let Some(first_prompt) = prompt {
            return Some(Opening {
                folder: folder?,
                interactive: entrypoint.is_some_and(|entry| !entry.starts_with("sdk")),
                first_prompt,
            });
        }
    }
    None
}

/// Claude's own title for the chat, the last it gave in `log`, which can be
/// a log's end alone: a line cut short is skipped.
pub fn title(log: impl BufRead) -> Option<String> {
    log.split(b'\n')
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_slice::<Title>(&line).ok()?.ai_title)
        .filter(|title| !title.trim().is_empty())
        .last()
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
    uuid: Option<String>,
    cwd: Option<String>,
    entrypoint: Option<String>,
    timestamp: Option<String>,
    #[serde(rename = "isSidechain")]
    sidechain: Option<bool>,
    #[serde(rename = "isMeta")]
    meta: Option<bool>,
    #[serde(rename = "isCompactSummary")]
    compact_summary: Option<bool>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Title {
    #[serde(rename = "aiTitle")]
    ai_title: Option<String>,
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
