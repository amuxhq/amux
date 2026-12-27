//! What a chat keeps of the web requests its agent made with its person's
//! keys: the agent's own calls, and what came of those that waited for the
//! person. Neither ever has a key in it.

use serde_json::Value;
use ui_format::text::without_direction_controls as plain;
use wire::{
    AgentMessage, ApprovalEnd, BasicAuth, HttpHeader, OpenWebsite, UseWebsite, WantedSecret,
};

use super::asked::{Site, reads, website};
use super::words;
use crate::devices::pairing::listed;
use crate::feed::rows::{CallPhase, KeyAnswered, RowKind};

/// A web request as a chat shows it.
struct Asked {
    /// What the keys are called; the site, where they have no names.
    names: Vec<String>,
    request: String,
    sent: String,
}

impl Asked {
    fn new(website: &UseWebsite, secrets: &[WantedSecret]) -> Self {
        let mut names: Vec<String> = Vec::new();
        for secret in secrets {
            let name = plain(secret.name.trim());
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        if names.is_empty() {
            names.push(Site::of(website).shown);
        }
        Self {
            names,
            request: plain(&words::request(website)),
            sent: plain(&sent(website)),
        }
    }
}

/// The whole request, with what stands for a key where one goes.
fn sent(website: &UseWebsite) -> String {
    let mut lines = vec![format!("{} {}", website.method, website.url)];
    let headers = website.headers.iter();
    lines.extend(headers.map(|header| format!("{}: {}", header.name, header.value)));
    if let Some(BasicAuth { username, password }) = &website.basic {
        lines.push(format!("Authorization: Basic {username}:{password}"));
    }
    if !website.body.is_empty() {
        lines.extend([String::new(), website.body.clone()]);
    }
    lines.join("\n")
}

/// The agent's own call, by what it handed over; none while that is not all
/// written yet, or is no request.
pub(crate) fn call(input: &str, state: CallPhase, result: String) -> Option<RowKind> {
    let input: Value = serde_json::from_str(input).ok()?;
    let text = |of: &Value| of.as_str().unwrap_or_default().to_owned();
    let url = text(&input["url"]);
    let (_, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or_default();
    let pairs = |of: &Value| of.as_object().cloned().unwrap_or_default().into_iter();
    let secrets = pairs(&input["secrets"]).map(|(placeholder, secret)| WantedSecret {
        placeholder,
        name: match &secret["saved"] {
            Value::Null => text(&secret["new"]["name"]),
            saved => text(saved),
        },
        ..WantedSecret::default()
    });
    let headers = pairs(&input["headers"]).map(|(name, value)| HttpHeader {
        name,
        value: text(&value),
    });
    let basic = input["basic"].as_object().map(|_| BasicAuth {
        username: text(&input["basic"]["username"]),
        password: text(&input["basic"]["password"]),
    });
    let website = UseWebsite {
        host: host.to_owned(),
        method: text(&input["method"]),
        headers: headers.collect(),
        basic,
        body: match &input["body"] {
            Value::Null => String::new(),
            Value::String(body) => body.clone(),
            json => json.to_string(),
        },
        url,
        ..UseWebsite::default()
    };
    let asked = Asked::new(&website, &secrets.collect::<Vec<_>>());
    Some(RowKind::Asked {
        keys: listed(&asked.names),
        request: asked.request,
        sent: asked.sent,
        state,
        result,
    })
}

/// What came of a request that waited, as the agent was told it in `text`;
/// none where that is not of a website. The agent is `reading` these now.
pub(crate) fn came(message: &AgentMessage, text: &str, reading: &[OpenWebsite]) -> Option<RowKind> {
    let outcome = message.outcome.as_ref()?;
    let request = outcome.request.as_ref()?;
    let website = website(request)?;
    let mut asked = Asked::new(website, &request.secrets);
    let answered = match (outcome.end(), &outcome.opened) {
        (ApprovalEnd::Allowed, Some(opened)) => {
            // The person's own names for the keys they gave.
            if !opened.secrets.is_empty() {
                asked.names = opened.secrets.iter().map(|name| plain(name)).collect();
            }
            match reading.iter().any(|open| open.host == opened.host) {
                true => KeyAnswered::Open,
                false => KeyAnswered::WasOpen,
            }
        }
        (ApprovalEnd::Allowed, None) => KeyAnswered::Once,
        (ApprovalEnd::Refused, _) => KeyAnswered::Refused,
        (ApprovalEnd::Stopped, _) => KeyAnswered::Stopped,
        (ApprovalEnd::CutOff, _) => KeyAnswered::CutOff,
        (ApprovalEnd::Unspecified, _) => return None,
    };
    // Reading was allowed for the site, whatever was asked for first.
    let of_the_site = matches!(answered, KeyAnswered::Open | KeyAnswered::WasOpen);
    let request = match of_the_site && reads(website) {
        true => String::new(),
        false => asked.request,
    };
    // Before the website's answer come words for the agent.
    let answer = match outcome.end() {
        ApprovalEnd::Allowed => text.split_once("\n\n").map_or(text, |(_, answer)| answer),
        _ => "",
    };
    Some(RowKind::KeyAnswer {
        answered,
        said: words::answered(answered, &asked.names),
        names: asked.names,
        request,
        sent: asked.sent,
        answer: answer.trim_end().to_owned(),
    })
}
