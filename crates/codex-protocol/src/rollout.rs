//! Codex's own rollout file, read for two things only: which chats a person
//! had outside amux, and the prompts and replies of one of them.
//!
//! Codex writes `~/.codex/sessions/<year>/<month>/<day>/rollout-*.jsonl`,
//! one JSON object a line: the first describes the session
//! (`session_meta`), later ones its events. This reader knows the session's
//! facts, the person's prompts and the text of Codex's replies, and skips
//! everything else, including any line it cannot read.

use std::io::BufRead;

use serde::Deserialize;

/// Who drove a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    /// A person, in Codex's terminal or an app.
    Person,
    /// A program, through `codex exec`.
    Script,
    /// Codex itself, for a subagent or a review.
    Subagent,
}

/// What a rollout says by its first prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opening {
    pub folder: String,
    pub driver: Driver,
    /// The program that drove Codex, by the name it gave: `codex_cli_rs`,
    /// `codex_exec`, an app's own.
    pub originator: Option<String>,
    pub first_prompt: String,
}

/// How a chat opened, reading no further than its first prompt; `None` when
/// the first line is not a session's description, or no prompt follows.
pub fn opening(log: impl BufRead) -> Option<Opening> {
    let mut lines = log
        .lines()
        .map_while(Result::ok)
        .map(|line| serde_json::from_str::<Line>(&line).ok());
    let first = lines.next()??;
    if first.kind.as_deref() != Some("session_meta") {
        return None;
    }
    let meta: Meta = serde_json::from_value(first.payload?).ok()?;
    let driver = match (&meta.source, meta.thread_source.as_deref()) {
        (_, Some(thread)) if thread != "user" => Driver::Subagent,
        (Some(serde_json::Value::String(source)), _) if source == "exec" => Driver::Script,
        (Some(serde_json::Value::String(_)) | None, _) => Driver::Person,
        (Some(_), _) => Driver::Subagent,
    };
    let first_prompt = lines.flatten().find_map(|line| match line.said()? {
        Said::Prompt(text) => Some(text),
        _ => None,
    })?;
    Some(Opening {
        folder: meta.cwd?,
        driver,
        originator: meta.originator,
        first_prompt,
    })
}

/// One past turn: what the person wrote, and the answer that ended it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RolloutTurn {
    pub prompt: String,
    pub reply: String,
    /// When the person sent the prompt; 0 when the line carried no time.
    pub at_ms: u64,
}

/// Prompts and replies, in order: a turn's reply is its final answer, else
/// its last message. A turn the person went back on is dropped, as Codex
/// drops it.
pub fn turns(log: impl BufRead) -> Vec<RolloutTurn> {
    let mut turns: Vec<RolloutTurn> = Vec::new();
    // Whether the newest turn's reply is its final answer.
    let mut answered = false;
    let lines = log.lines().map_while(Result::ok);
    for line in lines.filter_map(|line| serde_json::from_str::<Line>(&line).ok()) {
        let at_ms = line.timestamp.as_deref().and_then(parse_ms).unwrap_or(0);
        match line.said() {
            Some(Said::Prompt(prompt)) => {
                answered = false;
                turns.push(RolloutTurn {
                    prompt,
                    reply: String::new(),
                    at_ms,
                });
            }
            Some(Said::Reply { text, commentary }) => {
                if let Some(turn) = turns.last_mut()
                    && !(commentary && answered)
                {
                    turn.reply = text;
                    answered = !commentary;
                }
            }
            Some(Said::WentBack(dropped)) => {
                turns.truncate(turns.len().saturating_sub(dropped));
            }
            None => {}
        }
    }
    turns
}

/// What one line of a rollout says of the conversation.
enum Said {
    Prompt(String),
    Reply {
        text: String,
        commentary: bool,
    },
    /// The person went back this many turns.
    WentBack(usize),
}

impl Line {
    fn said(self) -> Option<Said> {
        if self.kind.as_deref() != Some("event_msg") {
            return None;
        }
        let event: Event = serde_json::from_value(self.payload?).ok()?;
        match event.kind.as_deref()? {
            "thread_rolled_back" => Some(Said::WentBack(event.num_turns?)),
            "item_completed" => {
                let item = event.item?;
                match item.kind.as_deref()? {
                    "UserMessage" => Some(Said::Prompt(item.text())),
                    "AgentMessage" => Some(Said::Reply {
                        text: item.text(),
                        commentary: item.phase.as_deref() == Some("commentary"),
                    })
                    .filter(|said| !matches!(said, Said::Reply { text, .. } if text.is_empty())),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    payload: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Meta {
    cwd: Option<String>,
    originator: Option<String>,
    source: Option<serde_json::Value>,
    thread_source: Option<String>,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: Option<String>,
    item: Option<Item>,
    num_turns: Option<usize>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: Option<String>,
    phase: Option<String>,
    #[serde(default)]
    content: Vec<Part>,
}

impl Item {
    /// The text parts joined; an image adds nothing.
    fn text(&self) -> String {
        let text: Vec<&str> = self
            .content
            .iter()
            .filter_map(|part| part.text.as_deref())
            .collect();
        text.join("\n").trim().to_owned()
    }
}

#[derive(Deserialize)]
struct Part {
    text: Option<String>,
}

/// Milliseconds since the epoch of an RFC 3339 time in UTC
/// (`2026-12-10T12:34:56.789Z`); `None` for any other shape.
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
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_cycle - 719_468;
    let ms = (((days * 24 + hour) * 60 + minute) * 60 + second) * 1000 + millis;
    u64::try_from(ms).ok()
}
