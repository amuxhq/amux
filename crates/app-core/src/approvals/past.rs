//! What a chat keeps of what its agent asked to do with its person's keys: the
//! agent's own calls, and what came of those that waited for the person.
//! Neither ever has a key in it.

use serde_json::Value;
use ui_format::text::without_direction_controls as plain;
use wire::approval_request::Wants;
use wire::{
    AgentMessage, ApprovalEnd, BasicAuth, GiveSecret, HttpHeader, OpenWebsite, RunCommand,
    UseWebsite, WantedSecret,
};

use super::asked::{Site, reads};
use super::words;
use crate::devices::pairing::listed;
use crate::feed::rows::{CallPhase, KeyAnswered, RowKind};

/// A web request or a command as a chat shows it.
struct Asked {
    /// What the keys are called; the site, where they have no names.
    names: Vec<String>,
    request: String,
    sent: String,
}

impl Asked {
    fn new(wants: &Wants, secrets: &[WantedSecret]) -> Self {
        let mut names = called(secrets.iter().map(|secret| &*secret.name));
        if names.is_empty() {
            names.push(match wants {
                Wants::Website(website) => Site::of(website).shown,
                Wants::Run(run) => words::program(run),
            });
        }
        let (request, sent) = match wants {
            Wants::Website(website) => (words::request(website), sent(website)),
            Wants::Run(run) => (words::command(run), words::whole_command(run, secrets)),
        };
        Self {
            names,
            request: plain(&request),
            sent: plain(&sent),
        }
    }
}

/// What the keys of these `names` are called, each name once: several may be for
/// one site and called by it.
fn called<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut called: Vec<String> = Vec::new();
    for name in names {
        let name = plain(name.trim());
        if !name.is_empty() && !called.contains(&name) {
            called.push(name);
        }
    }
    called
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

/// The agent's own call, which `runs` a command or makes a web request, by
/// what it handed over; none while that is not all written yet, or is no
/// request.
pub(crate) fn call(runs: bool, input: &str, state: CallPhase, result: String) -> Option<RowKind> {
    let input: Value = serde_json::from_str(input).ok()?;
    let (wants, secrets) = match runs {
        true => command(&input)?,
        false => request(&input)?,
    };
    let asked = Asked::new(&wants, &secrets);
    Some(RowKind::Asked {
        runs,
        keys: listed(&asked.names),
        request: asked.request,
        sent: asked.sent,
        state,
        result,
    })
}

fn text(of: &Value) -> String {
    of.as_str().unwrap_or_default().to_owned()
}

fn pairs(of: &Value) -> impl Iterator<Item = (String, Value)> {
    of.as_object().cloned().unwrap_or_default().into_iter()
}

fn secret(placeholder: String, secret: &Value) -> WantedSecret {
    WantedSecret {
        placeholder,
        name: match &secret["saved"] {
            Value::Null => text(&secret["new"]["name"]),
            saved => text(saved),
        },
        ..WantedSecret::default()
    }
}

fn command(input: &Value) -> Option<(Wants, Vec<WantedSecret>)> {
    let words = input["command"].as_array().filter(|it| !it.is_empty())?;
    let run = RunCommand {
        command: words.iter().map(text).collect(),
        folder: text(&input["folder"]),
        env: pairs(&input["env"])
            .map(|(name, value)| (name, text(&value)))
            .collect(),
        ..RunCommand::default()
    };
    let secrets = pairs(&input["secrets"]).map(|(_, one)| WantedSecret {
        give: match one["give"].as_str() {
            Some("file") => GiveSecret::File,
            Some("input") => GiveSecret::Input,
            _ => GiveSecret::Variable,
        }
        .into(),
        ..secret(text(&one["env"]), &one)
    });
    Some((Wants::Run(run), secrets.collect()))
}

fn request(input: &Value) -> Option<(Wants, Vec<WantedSecret>)> {
    let url = text(&input["url"]);
    let (_, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or_default();
    let secrets = pairs(&input["secrets"]).map(|(placeholder, one)| secret(placeholder, &one));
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
    Some((Wants::Website(website), secrets.collect()))
}

/// What came of a request that waited, as the agent was told it in `text`;
/// none where this version doesn't know what it was. The agent is `reading`
/// these now.
pub(crate) fn came(message: &AgentMessage, text: &str, reading: &[OpenWebsite]) -> Option<RowKind> {
    let outcome = message.outcome.as_ref()?;
    let request = outcome.request.as_ref()?;
    let wants = request.wants.as_ref()?;
    let mut asked = Asked::new(wants, &request.secrets);
    let answered = match (outcome.end(), &outcome.opened) {
        (ApprovalEnd::Allowed, Some(opened)) => {
            // The person's own names for the keys they gave.
            if !opened.secrets.is_empty() {
                asked.names = called(opened.secrets.iter().map(String::as_str));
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
    let request = match of_the_site && matches!(wants, Wants::Website(it) if reads(it)) {
        true => String::new(),
        false => asked.request,
    };
    // Before the website's answer, or how the command ended, come words for
    // the agent.
    let answer = match outcome.end() {
        ApprovalEnd::Allowed => text.split_once("\n\n").map_or(text, |(_, answer)| answer),
        _ => "",
    };
    Some(RowKind::KeyAnswer {
        answered,
        said: words::answered(answered, &asked.names, matches!(wants, Wants::Run(_))),
        names: asked.names,
        request,
        sent: asked.sent,
        answer: answer.trim_end().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_keys_of_one_name_are_said_once() {
        let website = UseWebsite {
            host: "httpbin.org".to_owned(),
            ..UseWebsite::default()
        };
        let message = AgentMessage {
            outcome: Some(Box::new(wire::ApprovalOutcome {
                request: Some(wire::ApprovalRequest {
                    wants: Some(Wants::Website(website)),
                    ..Default::default()
                }),
                end: ApprovalEnd::Allowed as i32,
                opened: Some(OpenWebsite {
                    host: "httpbin.org".to_owned(),
                    secrets: vec!["httpbin.org".to_owned(); 2],
                }),
            })),
            ..AgentMessage::default()
        };
        let Some(RowKind::KeyAnswer { said, names, .. }) = came(&message, "", &[]) else {
            panic!("it says what came of it");
        };
        assert_eq!(said, "You allowed httpbin.org");
        assert_eq!(words::locked_again(&names), "httpbin.org is locked again");
    }
}
