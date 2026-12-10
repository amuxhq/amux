//! What goldens print for the values every kind of agent has, one line
//! each: an exit's cause, a decision's grant, a tool's class, a task list,
//! the offered models and commands, a compaction, and the small text
//! helpers those lines share.
//!
//! They belong to no provider, so they live here rather than with one
//! provider's interpreter: Codex's and ACP's goldens print the same lines
//! as Claude's without reaching into Claude's module.

use serde_json::Value;
#[cfg(any(test, feature = "golden"))]
use wire::{OfferedCommand, OfferedModel};
use wire::{TaskList, TaskListStatus, ToolClass, codex_grant, tool_decision};

pub(crate) fn compact_json(value: &Value) -> String {
    if value.is_null() {
        String::new()
    } else {
        value.to_string()
    }
}

/// A golden's words for an exit boundary's cause: its value's name and its
/// own words, or nothing for a boundary that is not an exit.
pub(crate) fn describe_cause(boundary: &wire::Boundary) -> String {
    let Some(exit) = &boundary.exit else {
        return String::new();
    };
    let name = wire::ExitCause::try_from(exit.cause).map_or_else(
        |_| exit.cause.to_string(),
        |cause| {
            cause
                .as_str_name()
                .trim_start_matches("EXIT_CAUSE_")
                .to_owned()
        },
    );
    let mut text = format!(" cause={name}");
    if let Some(detail) = &exit.detail {
        text += &format!(" detail={}", serde_json::Value::String(detail.clone()));
    }
    text + &describe_status(exit)
}

/// A provider's exit status as the goldens print it: its code, its signal.
pub(crate) fn describe_status(end: &wire::IncarnationEnd) -> String {
    let mut text = String::new();
    if let Some(code) = end.exit_code {
        text += &format!(" exit_code={code}");
    }
    if let Some(signal) = end.signal {
        text += &format!(" signal={signal}");
    }
    text
}

pub(crate) fn or_dash(text: &str) -> &str {
    if text.is_empty() { "-" } else { text }
}

pub(crate) fn clip(text: &str, chars: usize) -> String {
    let clipped = match text.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    };
    Value::String(clipped).to_string()
}

/// What a decision granted, as goldens print it.
pub(crate) fn describe_grant(granted: Option<&tool_decision::Granted>) -> String {
    let words = |words: &[String]| format!("{words:?}");
    match granted {
        None => String::new(),
        Some(tool_decision::Granted::Claude(grant)) => {
            let mut text = format!(
                " grant=claude(destination={}",
                or_dash(&grant.destination_word)
            );
            if !grant.rules.is_empty() {
                text.push_str(&format!(" rules={}", words(&grant.rules)));
            }
            if !grant.directories.is_empty() {
                text.push_str(&format!(" directories={}", words(&grant.directories)));
            }
            if let Some(mode) = &grant.mode {
                text.push_str(&format!(" mode={mode}"));
            }
            text.push(')');
            text
        }
        Some(tool_decision::Granted::Codex(grant)) => match &grant.of {
            Some(codex_grant::Of::Session(_)) => " grant=session".into(),
            Some(codex_grant::Of::Always(_)) => " grant=always".into(),
            Some(codex_grant::Of::CommandPrefix(prefix)) => {
                format!(" grant=prefix{}", words(&prefix.words))
            }
            Some(codex_grant::Of::NetworkHosts(hosts)) => {
                format!(" grant=hosts{}", words(&hosts.hosts))
            }
            None => " grant=?".into(),
        },
    }
}

/// A class as goldens show it: nothing for a consequential call, the verb
/// for one that only looks.
pub(crate) fn describe_class(class: i32) -> &'static str {
    match ToolClass::try_from(class) {
        Ok(ToolClass::Read) => " read",
        Ok(ToolClass::Search) => " search",
        Ok(ToolClass::List) => " list",
        Ok(ToolClass::Fetch) => " fetch",
        Ok(ToolClass::WebSearch) => " web-search",
        Ok(ToolClass::Look) => " look",
        Ok(ToolClass::Unspecified | ToolClass::Consequential) | Err(_) => "",
    }
}

/// A task list as goldens show it.
pub(crate) fn describe_tasks(tasks: &TaskList) -> String {
    if !tasks.known {
        return "?".into();
    }
    format!(
        "[{}]",
        tasks
            .entries
            .iter()
            .map(|entry| format!(
                "{}:{}:{}",
                entry.id,
                TaskListStatus::try_from(entry.status).map_or("?", |status| status.as_str_name()),
                Value::String(entry.subject.clone())
            ))
            .collect::<Vec<_>>()
            .join(",")
    )
}

/// Offered models as `value{effort/effort*}`, the default effort starred,
/// and the provider's default model starred before its value.
#[cfg(any(test, feature = "golden"))]
pub(crate) fn describe_models(models: &[OfferedModel]) -> String {
    models
        .iter()
        .map(|model| {
            let efforts = model
                .efforts
                .iter()
                .map(|effort| {
                    if model.default_effort.as_ref() == Some(effort) {
                        format!("{effort}*")
                    } else {
                        effort.clone()
                    }
                })
                .collect::<Vec<_>>();
            let star = if model.default { "*" } else { "" };
            if efforts.is_empty() {
                format!("{star}{}", model.value)
            } else {
                format!("{star}{}{{{}}}", model.value, efforts.join("/"))
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Offered commands by count: the lists are long, and the clients' goldens
/// show them in full.
#[cfg(any(test, feature = "golden"))]
pub(crate) fn describe_commands(commands: &[OfferedCommand]) -> String {
    commands.len().to_string()
}

/// A model's display name in a golden: quoted, or `?` while unknown.
#[cfg(any(test, feature = "golden"))]
pub(crate) fn describe_model_name(name: Option<&str>) -> String {
    name.map_or("?".to_owned(), |name| {
        serde_json::Value::String(name.to_owned()).to_string()
    })
}

/// A compaction as the emission goldens print it: the tokens either side,
/// and who started it.
pub(crate) fn describe_compaction(compaction: &wire::Compaction) -> String {
    format!(
        "{}→{}{}{}",
        compaction
            .tokens_before
            .map_or("?".to_owned(), |tokens| tokens.to_string()),
        compaction
            .tokens_after
            .map_or("?".to_owned(), |tokens| tokens.to_string()),
        if compaction.automatic { " auto" } else { "" },
        if compaction.idle { " idle" } else { "" },
    )
}
