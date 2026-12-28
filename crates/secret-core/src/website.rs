//! A web request that takes keys: whether amux makes it, what it does, and
//! the headers it is sent with.

use std::collections::BTreeMap;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use url::Url;
use wire::{RequestEffect, UseWebsite, WantedSecret};
use zeroize::Zeroizing;

use crate::{Hidden, Key, Need, graphql};

/// The longest request that is kept for a person to read, in bytes.
pub(crate) const LONGEST: usize = 32 * 1024;

const METHODS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];

/// Headers that say where the request goes or how it is sent, which is
/// amux's to say. An answer that was asked for compressed would hide a key
/// that came back in it.
const AMUX_SAYS: [&str; 9] = [
    "accept-encoding",
    "connection",
    "content-length",
    "expect",
    "host",
    "proxy-authorization",
    "te",
    "transfer-encoding",
    "upgrade",
];

/// Why a request is not made, for the agent to read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Unusable(String);

pub(crate) fn unusable<T>(why: impl Into<String>) -> Result<T, Unusable> {
    Err(Unusable(why.into()))
}

/// `asked` as a person is shown it and as it will be made, with its host and
/// what it does worked out.
pub fn website(
    asked: UseWebsite,
    secrets: &[WantedSecret],
    why: &str,
) -> Result<UseWebsite, Unusable> {
    if why.trim().is_empty() {
        return unusable("Say why, for the person who has to allow it.");
    }
    let mut asked = asked;
    asked.method = asked.method.to_ascii_uppercase();
    if !METHODS.contains(&asked.method.as_str()) {
        return unusable(format!("method has to be one of {}.", METHODS.join(", ")));
    }
    let Ok(mut url) = Url::parse(&asked.url) else {
        return unusable("url isn't a whole address, such as https://api.example.com/v1/things.");
    };
    if url.scheme() != "https" {
        return unusable("Only https.");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return unusable("url can't have a sign-in in it. Use basic.");
    }
    let Some(host) = url.host_str() else {
        return unusable("url has no host.");
    };
    asked.host = host.to_owned();
    // Never sent, so it would only be something else to read.
    url.set_fragment(None);
    asked.url = url.to_string();

    placeholders(&asked, secrets)?;
    for header in &asked.headers {
        let name = header.name.to_ascii_lowercase();
        let token = |c: u8| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c);
        if name.is_empty() || !name.bytes().all(token) {
            return unusable(format!("{:?} isn't a header's name.", header.name));
        }
        if AMUX_SAYS.contains(&name.as_str()) {
            return unusable(format!("Leave {} out: amux sets it.", header.name));
        }
        if !sendable(&header.value) {
            return unusable(format!("The value of {} can't be sent.", header.name));
        }
        if name == "authorization" && asked.basic.is_some() {
            return unusable("Use basic or an Authorization header, not both.");
        }
    }
    let texts = [asked.url.len(), asked.body.len(), why.len()];
    let secrets = secrets.iter().map(length);
    let headers = asked
        .headers
        .iter()
        .map(|one| one.name.len() + one.value.len());
    if texts
        .into_iter()
        .chain(headers)
        .chain(secrets)
        .sum::<usize>()
        > LONGEST
    {
        return unusable("That's too long to ask a person about: the most is 32 KB.");
    }
    asked.effect = effect(&need(&asked)).into();
    Ok(asked)
}

/// How much there is to read of a secret that is asked for, in bytes.
pub(crate) fn length(one: &WantedSecret) -> usize {
    let new = one.new.as_ref();
    let new = new.map_or(0, |new| new.get_it_at.len() + new.advice.len());
    one.placeholder.len() + one.name.len() + one.description.len() + new
}

/// Every key is used, and only where amux puts one.
fn placeholders(asked: &UseWebsite, secrets: &[WantedSecret]) -> Result<(), Unusable> {
    if secrets.is_empty() {
        return unusable("Name at least one secret.");
    }
    let mut used: BTreeMap<&str, bool> = BTreeMap::new();
    for secret in secrets {
        let name = secret.placeholder.as_str();
        let letter = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
        if name.is_empty() || !name.bytes().all(letter) {
            return unusable(format!(
                "{name:?} can't stand for a key: use letters, digits, - and _."
            ));
        }
        if secret.name.trim().is_empty() {
            return unusable(format!("Say what the key {name} is, such as \"Hetzner\"."));
        }
        if used.insert(name, false).is_some() {
            return unusable(format!("{name} stands for two keys."));
        }
        let written = format!("{{{{{name}}}}}");
        // An address has its braces escaped by now.
        let escaped = format!("%7B%7B{name}%7D%7D");
        if [&written, &escaped]
            .iter()
            .any(|it| asked.url.contains(*it))
            || asked.body.contains(&written)
        {
            return unusable(
                "A secret can go in a header or in `basic`, not in the address or the body.",
            );
        }
    }
    let mut values: Vec<&str> = asked.headers.iter().map(|one| one.value.as_str()).collect();
    if let Some(basic) = &asked.basic {
        values.extend([basic.username.as_str(), basic.password.as_str()]);
        if basic.username.contains(':') {
            return unusable("The username of basic can't have a colon in it.");
        }
    }
    for value in values {
        for part in parts(value)? {
            let Part::Key(name) = part else { continue };
            match used.get_mut(name) {
                Some(used) => *used = true,
                None => return unusable(format!("{{{{{name}}}}} isn't one of secrets.")),
            }
        }
    }
    used.retain(|_, used| !*used);
    if used.is_empty() {
        return Ok(());
    }
    let unplaced: Vec<_> = used.into_keys().collect();
    unusable(format!(
        "Say where each secret goes: write {{{{name}}}} in a header or in `basic`. Not placed: {}",
        unplaced.join(", ")
    ))
}

enum Part<'a> {
    Text(&'a str),
    Key(&'a str),
}

fn parts(value: &str) -> Result<Vec<Part<'_>>, Unusable> {
    let mut all = Vec::new();
    let mut rest = value;
    while let Some((before, after)) = rest.split_once("{{") {
        let Some((name, after)) = after.split_once("}}") else {
            return unusable("A {{ in a header or in basic has no }}.");
        };
        all.extend([Part::Text(before), Part::Key(name.trim())]);
        rest = after;
    }
    all.push(Part::Text(rest));
    Ok(all)
}

/// Whether a header can carry it.
fn sendable(value: &str) -> bool {
    value
        .bytes()
        .all(|c| c == b'\t' || (c >= b' ' && c != 0x7f))
}

/// Which answer covers a request that [`website`] took.
pub fn need(asked: &UseWebsite) -> Need {
    // Its host, and its port where it isn't the usual one.
    let site = match Url::parse(&asked.url).ok().and_then(|url| url.port()) {
        Some(port) => format!("{}:{port}", asked.host),
        None => asked.host.clone(),
    };
    // Some servers take the method from such a header instead.
    let overrides = |name: &str| name.to_ascii_lowercase().contains("method-override");
    if asked.headers.iter().any(|one| overrides(&one.name)) {
        return Need::Changes {
            site,
            queries: None,
        };
    }
    let url = asked.url.clone();
    match asked.method.as_str() {
        "GET" | "HEAD" => Need::Reads { site },
        "POST" => match graphql::operation(&asked.body) {
            Some(graphql::Operation::Queries) => Need::Queries { site, url },
            Some(graphql::Operation::Changes) => Need::Changes {
                site,
                queries: Some(url),
            },
            None => Need::Changes {
                site,
                queries: None,
            },
        },
        _ => Need::Changes {
            site,
            queries: None,
        },
    }
}

fn effect(need: &Need) -> RequestEffect {
    match need {
        Need::Reads { .. } => RequestEffect::Reads,
        Need::Queries { .. } => RequestEffect::Queries,
        Need::Changes { .. } | Need::Runs => RequestEffect::Changes,
    }
}

/// The headers to send, with the keys in them.
pub struct Filled {
    pub headers: Vec<(String, Zeroizing<String>)>,
    /// What must not come back to the agent.
    pub hidden: Hidden,
}

/// Puts `keys`, one for each placeholder, into a request that [`website`]
/// took.
pub fn fill(asked: &UseWebsite, keys: &BTreeMap<String, Key>) -> Result<Filled, Unusable> {
    let filled = |value: &str| -> Result<Zeroizing<String>, Unusable> {
        // Made as long as it gets, as growing would leave a copy behind.
        let mut whole = Zeroizing::new(String::with_capacity(
            value.len() + keys.values().map(|key| key.text().len()).sum::<usize>() * 4,
        ));
        for part in parts(value)? {
            match part {
                Part::Text(text) => whole.push_str(text),
                Part::Key(name) => match keys.get(name) {
                    Some(key) => whole.push_str(key.text()),
                    None => return unusable(format!("No key was given for {name}.")),
                },
            }
        }
        if !sendable(&whole) {
            return unusable("The key has a line break or another character no header can carry.");
        }
        Ok(whole)
    };
    let mut headers = Vec::new();
    let mut hidden: Vec<Key> = keys.values().cloned().collect();
    for header in &asked.headers {
        headers.push((header.name.clone(), filled(&header.value)?));
    }
    if let Some(basic) = &asked.basic {
        let (username, password) = (filled(&basic.username)?, filled(&basic.password)?);
        let both = Zeroizing::new(format!("{}:{}", *username, *password));
        let encoded = Zeroizing::new(BASE64_STANDARD.encode(both.as_bytes()));
        headers.push((
            "Authorization".to_owned(),
            Zeroizing::new(format!("Basic {}", *encoded)),
        ));
        hidden.push(Key::from(encoded));
    }
    Ok(Filled {
        headers,
        hidden: Hidden::new(hidden),
    })
}

#[cfg(test)]
mod tests;
