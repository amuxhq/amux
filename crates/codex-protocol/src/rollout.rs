//! Codex's own rollout file, read only for what a scan of chats needs.
//!
//! Codex writes `~/.codex/sessions/<year>/<month>/<day>/rollout-*.jsonl`,
//! one JSON object a line: the first describes the session
//! (`session_meta`), later ones its events. A continued chat's history comes
//! from Codex's own `thread/fork`, never from this file, so this reader
//! knows the session's facts and counts the person's prompts, and skips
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

/// What a scan needs from a rollout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RolloutFacts {
    /// The thread's id: what `thread/fork` takes.
    pub session: String,
    pub folder: String,
    pub driver: Driver,
    /// The program that drove Codex, by the name it gave: `codex_cli_rs`,
    /// `codex_exec`, an app's own.
    pub originator: Option<String>,
    /// Whether Codex made this thread as a fork of another.
    pub forked: bool,
    /// Prompts the person wrote.
    pub prompts: u32,
    /// The first prompt, for a title.
    pub first_prompt: Option<String>,
    /// The newest line's time; 0 when none carried one.
    pub last_active_ms: u64,
}

/// The facts of a rollout, or `None` when its first line is not a session's
/// description.
pub fn facts(log: impl BufRead) -> Option<RolloutFacts> {
    let mut lines = log.lines().map_while(Result::ok);
    let first: Line = serde_json::from_str(&lines.next()?).ok()?;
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
    let mut facts = RolloutFacts {
        session: meta.id?,
        folder: meta.cwd?,
        driver,
        originator: meta.originator,
        forked: meta.forked_from_id.is_some_and(|id| !id.is_empty()),
        prompts: 0,
        first_prompt: None,
        last_active_ms: first.timestamp.as_deref().and_then(parse_ms).unwrap_or(0),
    };
    for line in lines {
        let Ok(line) = serde_json::from_str::<Line>(&line) else {
            continue;
        };
        if let Some(at) = line.timestamp.as_deref().and_then(parse_ms) {
            facts.last_active_ms = facts.last_active_ms.max(at);
        }
        if line.kind.as_deref() != Some("event_msg") {
            continue;
        }
        let Some(event) = line
            .payload
            .and_then(|payload| serde_json::from_value::<Event>(payload).ok())
        else {
            continue;
        };
        let Some(item) = event
            .item
            .filter(|_| event.kind.as_deref() == Some("item_completed"))
        else {
            continue;
        };
        if item.kind.as_deref() != Some("UserMessage") {
            continue;
        }
        facts.prompts += 1;
        if facts.first_prompt.is_none() {
            let text: Vec<&str> = item
                .content
                .iter()
                .filter_map(|part| part.text.as_deref())
                .collect();
            let text = text.join("\n");
            if !text.trim().is_empty() {
                facts.first_prompt = Some(text.trim().to_owned());
            }
        }
    }
    Some(facts)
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
    id: Option<String>,
    cwd: Option<String>,
    originator: Option<String>,
    source: Option<serde_json::Value>,
    thread_source: Option<String>,
    forked_from_id: Option<String>,
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: Option<String>,
    item: Option<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    content: Vec<Part>,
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
