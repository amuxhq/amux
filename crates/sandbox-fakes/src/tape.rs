//! What a real provider answered to each call the checks made, kept so that
//! its adapter is held to it on every change: [`Recorder`] stands between
//! the two and writes it down, and [`misunderstood`] answers it again.
//!
//! Nothing of whose account it was is kept. Every value but those named in
//! [`KEPT`] is replaced, the same one by the same words throughout, and no
//! request is written down but for its path.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef,
    ProviderError, RunOutput, SavedCopy, Since, Size, Usage,
};
use sandbox_providers::SandboxProvider;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::serve::{Answered, Asked, serve};

/// What the values of these say is about the machine, not about whose it is.
/// So is when anything was, `…At` or `…_at`.
const KEPT: [&str; 28] = [
    "status",
    "state",
    "type",
    "code",
    "error_code",
    "message",
    "error",
    "accepted",
    "mode",
    "reason",
    "labels",
    "init",
    "timestamp",
    "periodEnd",
    "subscriptionCurrentPeriodEnd",
    "start",
    "end",
    "stdout",
    "stderr",
    "encoding",
    "exitCode",
    "buildStatus",
    "envdVersion",
    "amux",
    "path",
    "data",
    "onTimeout",
    "amux-repository",
];
/// More than the checks ask for: a loop is not written down.
const MOST: usize = 1_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tape(Vec<Exchange>);

impl Tape {
    /// As it is kept in a file: JSON with one call on each line.
    pub fn text(&self) -> String {
        let line = |exchange| serde_json::to_string(exchange).expect("JSON");
        let lines: Vec<String> = self.0.iter().map(line).collect();
        format!("[\n{}\n]\n", lines.join(",\n"))
    }
}

/// One call of an adapter, what its provider answered to that, and what the
/// adapter made of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Exchange {
    call: Call,
    answers: Vec<Taped>,
    gave: Value,
}

/// What a script had for its input is not kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Call {
    Check,
    Sizes,
    Usage(Since),
    List,
    Create(MachineName, From, Size, String),
    Start(MachineRef, Size),
    Stop(MachineRef),
    Delete(MachineRef),
    SetDeadline(MachineRef, Duration),
    Run(MachineRef, String),
    SaveCopy(MachineRef, CopyName),
    DeleteCopy(CopyRef),
}

impl Call {
    async fn ask(&self, provider: &dyn SandboxProvider) -> Value {
        match self {
            Call::Check => told(&provider.check().await),
            Call::Sizes => told(&provider.sizes().await),
            Call::Usage(since) => told(&provider.usage(*since).await),
            Call::List => told(&provider.list().await),
            Call::Create(name, from, size, repository) => {
                told(&provider.create(name, from, *size, repository).await)
            }
            Call::Start(id, size) => told(&provider.start(id, *size).await),
            Call::Stop(id) => told(&provider.stop(id).await),
            Call::Delete(id) => told(&provider.delete(id).await),
            Call::SetDeadline(id, ahead) => told(&provider.set_deadline(id, *ahead).await),
            Call::Run(id, script) => told(&provider.run(id, script, b"").await),
            Call::SaveCopy(id, name) => told(&provider.save_copy(id, name).await),
            Call::DeleteCopy(copy) => told(&provider.delete_copy(copy).await),
        }
    }
}

/// What a call gave, with what a script printed as text.
fn told<T: Serialize>(gave: &Result<T, ProviderError>) -> Value {
    let mut told = serde_json::to_value(gave).expect("JSON");
    for name in ["stdout", "stderr"] {
        let printed = told.get_mut("Ok").and_then(|ran| ran.get_mut(name));
        if let Some(printed) = printed {
            let bytes: Vec<u8> = serde_json::from_value(printed.take()).expect("bytes");
            *printed = String::from_utf8_lossy(&bytes).into();
        }
    }
    told
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Taped {
    /// The method and the path, without what was asked for with it.
    pub asked: String,
    pub status: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<String>,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Body {
    Json(Value),
    /// One on each line.
    Lines(Vec<Value>),
    /// Each behind a byte of flags and its length in four.
    Messages(Vec<(u8, Value)>),
    Text(String),
}

impl Body {
    fn read(bytes: &[u8]) -> Body {
        if let Ok(value) = serde_json::from_slice(bytes) {
            return Body::Json(value);
        }
        let lines = bytes
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty());
        if let Ok(lines) = lines.map(serde_json::from_slice).collect() {
            return match bytes.is_empty() {
                true => Body::Json(Value::Null),
                false => Body::Lines(lines),
            };
        }
        let mut rest = bytes;
        let mut messages = Vec::new();
        while let Some((head, after)) = rest.split_first_chunk::<5>() {
            let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
            let message = after.split_at_checked(length);
            let message = message
                .and_then(|(message, after)| Some((serde_json::from_slice(message).ok()?, after)));
            let Some((message, after)) = message else {
                return Body::Text(String::from_utf8_lossy(bytes).into_owned());
            };
            messages.push((head[0], message));
            rest = after;
        }
        Body::Messages(messages)
    }

    fn write(&self) -> Vec<u8> {
        match self {
            Body::Json(Value::Null) => Vec::new(),
            Body::Json(value) => value.to_string().into_bytes(),
            Body::Text(text) => text.clone().into_bytes(),
            Body::Lines(lines) => lines
                .iter()
                .flat_map(|line| format!("{line}\n").into_bytes())
                .collect(),
            Body::Messages(messages) => {
                let mut bytes = Vec::new();
                for (flags, message) in messages {
                    let message = message.to_string();
                    bytes.push(*flags);
                    bytes.extend((message.len() as u32).to_be_bytes());
                    bytes.extend(message.bytes());
                }
                bytes
            }
        }
    }

    fn values(&mut self) -> Vec<&mut Value> {
        match self {
            Body::Json(value) => vec![value],
            Body::Text(_) => Vec::new(),
            Body::Lines(lines) => lines.iter_mut().collect(),
            Body::Messages(messages) => messages.iter_mut().map(|(_, message)| message).collect(),
        }
    }
}

type Answers = Arc<Mutex<Vec<Taped>>>;

/// Passes what it is asked on to the real API, and writes down the answers.
#[derive(Default)]
pub struct Recorder {
    /// Where an adapter is pointed at.
    pub at: String,
    answers: Answers,
    tape: Mutex<Vec<Exchange>>,
    /// How many calls were begun, and how many of them are under way.
    calls: Mutex<(usize, usize)>,
}

impl Recorder {
    /// `to` says where a path is answered.
    pub async fn start(to: impl Fn(&str) -> &'static str + Send + Sync + 'static) -> Self {
        let answers = Answers::default();
        let http = tls::https().build().expect("an HTTPS client");
        let taped = answers.clone();
        let at = serve(move |asked: Asked| {
            let (taped, http) = (taped.clone(), http.clone());
            let url = format!("{}{}", to(&asked.target), asked.target);
            async move {
                let mut headers = asked.headers;
                headers.remove("host");
                let method = asked.method.parse().expect("a method");
                let sent = http.request(method, url).headers(headers).body(asked.body);
                let answer = sent.send().await.expect("the provider answers");
                let status = answer.status().as_u16();
                let header = |name: &str| {
                    let value = answer.headers().get(name)?;
                    Some(value.to_str().ok()?.to_owned())
                };
                let (next, retry_after) = (header("x-next-token"), header("retry-after"));
                let bytes = answer.bytes().await.expect("the provider's whole answer");
                let path = asked.target.split('?').next().unwrap_or_default();
                let mut taped = taped.lock().unwrap();
                assert!(taped.len() < MOST, "this goes on for ever");
                taped.push(Taped {
                    asked: format!("{} {path}", asked.method),
                    status,
                    next: next.clone(),
                    retry_after: retry_after.clone(),
                    body: Body::read(&bytes),
                });
                let headers = [("x-next-token", next), ("retry-after", retry_after)];
                Answered {
                    status,
                    headers: headers
                        .into_iter()
                        .filter_map(|(name, value)| Some((name, value?)))
                        .collect(),
                    body: bytes.to_vec(),
                }
            }
        })
        .await;
        Recorder {
            at,
            answers,
            ..Recorder::default()
        }
    }

    /// `adapter`, which asks this recorder, with its calls written down.
    pub fn around(self: &Arc<Self>, adapter: Arc<dyn SandboxProvider>) -> Arc<dyn SandboxProvider> {
        Arc::new(Recorded {
            adapter,
            by: self.clone(),
        })
    }

    /// Does `asked`, and writes it down as `call`. Of calls made at the same
    /// time nobody can tell whose an answer was: those are left out.
    async fn during<T: Serialize>(
        &self,
        call: Call,
        asked: impl Future<Output = Result<T, ProviderError>>,
    ) -> Result<T, ProviderError> {
        let (begun, others) = {
            let mut calls = self.calls.lock().unwrap();
            calls.0 += 1;
            calls.1 += 1;
            (calls.0, calls.1 - 1)
        };
        if others == 0 {
            self.answers.lock().unwrap().clear();
        }
        let gave = asked.await;
        let alone = {
            let mut calls = self.calls.lock().unwrap();
            calls.1 -= 1;
            others == 0 && calls.0 == begun
        };
        if alone {
            let exchange = Exchange {
                call,
                answers: std::mem::take(&mut *self.answers.lock().unwrap()),
                gave: told(&gave),
            };
            let mut tape = self.tape.lock().unwrap();
            if !tape.contains(&exchange) {
                tape.push(exchange);
            }
        }
        gave
    }

    /// What was answered, with nothing in it of whose account it was.
    pub fn tape(&self) -> Tape {
        let mut tape = self.tape.lock().unwrap().clone();
        let mut private = BTreeSet::new();
        let answers = tape.iter_mut().flat_map(|exchange| &mut exchange.answers);
        for value in answers.flat_map(|taped| taped.body.values()) {
            find(None, value, &mut private);
        }
        // The longest first, or part of one is replaced before the whole.
        // Ours are kept, but for the address one is at.
        let mut private: Vec<String> = private
            .into_iter()
            .filter(|value| value.len() > 3)
            .filter(|value| !value.starts_with("amux-") || value.contains('.'))
            .collect();
        private.sort_by_key(|value| std::cmp::Reverse(value.len()));
        let hide = |text: &mut String| {
            for (at, value) in private.iter().enumerate() {
                *text = text.replace(value, &format!("private-{at}"));
            }
        };
        let mut tape = serde_json::to_value(tape).expect("JSON");
        each_text(&mut tape, &hide);
        serde_json::from_value(tape).expect("it is a tape still")
    }
}

struct Recorded {
    adapter: Arc<dyn SandboxProvider>,
    by: Arc<Recorder>,
}

#[async_trait]
impl SandboxProvider for Recorded {
    fn facts(&self) -> Facts {
        self.adapter.facts()
    }

    async fn check(&self) -> Result<Account, ProviderError> {
        self.by.during(Call::Check, self.adapter.check()).await
    }

    async fn sizes(&self) -> Result<Vec<Size>, ProviderError> {
        self.by.during(Call::Sizes, self.adapter.sizes()).await
    }

    async fn usage(&self, since: Since) -> Result<Usage, ProviderError> {
        let call = Call::Usage(since);
        self.by.during(call, self.adapter.usage(since)).await
    }

    async fn list(&self) -> Result<Listing, ProviderError> {
        self.by.during(Call::List, self.adapter.list()).await
    }

    async fn create(
        &self,
        name: &MachineName,
        from: &From,
        size: Size,
        repository: &str,
    ) -> Result<Machine, ProviderError> {
        let call = Call::Create(name.clone(), from.clone(), size, repository.to_owned());
        self.by
            .during(call, self.adapter.create(name, from, size, repository))
            .await
    }

    async fn start(&self, id: &MachineRef, size: Size) -> Result<(), ProviderError> {
        let call = Call::Start(id.clone(), size);
        self.by.during(call, self.adapter.start(id, size)).await
    }

    async fn stop(&self, id: &MachineRef) -> Result<(), ProviderError> {
        let call = Call::Stop(id.clone());
        self.by.during(call, self.adapter.stop(id)).await
    }

    async fn delete(&self, id: &MachineRef) -> Result<(), ProviderError> {
        let call = Call::Delete(id.clone());
        self.by.during(call, self.adapter.delete(id)).await
    }

    async fn set_deadline(&self, id: &MachineRef, from_now: Duration) -> Result<(), ProviderError> {
        let call = Call::SetDeadline(id.clone(), from_now);
        self.by
            .during(call, self.adapter.set_deadline(id, from_now))
            .await
    }

    async fn run(
        &self,
        id: &MachineRef,
        script: &str,
        input: &[u8],
    ) -> Result<RunOutput, ProviderError> {
        let call = Call::Run(id.clone(), script.to_owned());
        self.by
            .during(call, self.adapter.run(id, script, input))
            .await
    }

    async fn save_copy(
        &self,
        id: &MachineRef,
        name: &CopyName,
    ) -> Result<SavedCopy, ProviderError> {
        let call = Call::SaveCopy(id.clone(), name.clone());
        self.by.during(call, self.adapter.save_copy(id, name)).await
    }

    async fn delete_copy(&self, copy: &CopyRef) -> Result<(), ProviderError> {
        let call = Call::DeleteCopy(copy.clone());
        self.by.during(call, self.adapter.delete_copy(copy)).await
    }
}

fn each_text(value: &mut Value, hide: &impl Fn(&mut String)) {
    match value {
        Value::String(text) => hide(text),
        Value::Array(all) => all.iter_mut().for_each(|value| each_text(value, hide)),
        Value::Object(all) => all.values_mut().for_each(|value| each_text(value, hide)),
        _ => {}
    }
}

/// What was asked for, whatever is in the template it names: that ends in a
/// hash of what is in it, which changes when the image does.
fn whatever_is_in_it(asked: &str) -> &str {
    match asked.split_once("/amux-base-") {
        Some(_) => asked.rsplit_once('-').map_or(asked, |(named, _)| named),
        None => asked,
    }
}

fn is_kept(name: &str) -> bool {
    KEPT.contains(&name) || name.ends_with("At") || name.ends_with("_at")
}

/// Every value in `value` that is not known to be about the machine.
fn find(name: Option<&str>, value: &Value, private: &mut BTreeSet<String>) {
    match value {
        Value::String(text) if !name.is_some_and(is_kept) => {
            // `<team>/<ours>:<tag>`: the team alone.
            if let Some((whose, _)) = text.split_once("/amux-")
                && !text.contains("://")
            {
                private.insert(whose.to_owned());
                return;
            }
            // A plain word is the provider's own, like `running`, unless it
            // is somebody's name.
            let is_word = text.bytes().all(|c| c.is_ascii_lowercase() || c == b'_');
            if !is_word || name.is_some_and(|name| name.starts_with("org")) {
                private.insert(text.clone());
            }
        }
        Value::Array(all) => all.iter().for_each(|value| find(name, value, private)),
        Value::Object(all) => all
            .iter()
            .for_each(|(name, value)| find(Some(name), value, private)),
        _ => {}
    }
}

/// Makes every call on the tape of the adapter `open` has ask the address it
/// is given, answers as the real one did, and says where the adapter asked
/// for something else or made something else of it.
pub async fn misunderstood(
    tape: &Tape,
    open: impl Fn(&str) -> Box<dyn SandboxProvider>,
) -> Vec<String> {
    let left = Answers::default();
    let answers = left.clone();
    let at = serve(move |asked: Asked| {
        let path = asked.target.split('?').next().unwrap_or_default();
        let asked = format!("{} {path}", asked.method);
        let mut left = answers.lock().unwrap();
        let next = left
            .iter()
            .position(|taped| whatever_is_in_it(&taped.asked) == whatever_is_in_it(&asked));
        let taped = next.map(|next| left.remove(next));
        async move {
            let Some(taped) = taped else {
                let body = format!("the real one was not asked for {asked}");
                return Answered::json(500, &serde_json::json!({ "message": body }));
            };
            let headers = [
                ("x-next-token", taped.next),
                ("retry-after", taped.retry_after),
            ];
            Answered {
                status: taped.status,
                headers: headers
                    .into_iter()
                    .filter_map(|(name, value)| Some((name, value?)))
                    .collect(),
                body: taped.body.write(),
            }
        }
    })
    .await;
    let provider = open(&at);
    let mut wrong = Vec::new();
    for Exchange {
        call,
        answers,
        gave,
    } in &tape.0
    {
        left.lock().unwrap().clone_from(answers);
        let gives = call.ask(provider.as_ref()).await;
        if gives != *gave {
            wrong.push(format!("{call:?} gave {gave}, and now {gives}"));
        }
        for taped in left.lock().unwrap().iter() {
            wrong.push(format!("{call:?} no longer asks for {}", taped.asked));
        }
    }
    wrong
}

#[cfg(test)]
mod tests {
    use sandbox_providers::{Boat, E2b, Sprites};

    use super::*;

    async fn understands(tape: &str, open: impl Fn(&str) -> Box<dyn SandboxProvider>) {
        let tape: Tape = serde_json::from_str(tape).unwrap();
        assert!(!tape.0.is_empty());
        let wrong = misunderstood(&tape, open).await;
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Each said what it charged for a day of tests.
    #[tokio::test]
    async fn what_each_charged_is_understood() {
        let boat = include_str!("../tapes/boat-usage.json");
        understands(boat, |at| {
            Box::new(Boat::at(&format!("{at}/api/v1"), "key"))
        })
        .await;
        let sprites = include_str!("../tapes/sprites-usage.json");
        understands(sprites, |at| {
            Box::new(Sprites::at(&format!("{at}/v1"), "key"))
        })
        .await;
        let e2b = include_str!("../tapes/e2b-usage.json");
        understands(e2b, |at| Box::new(E2b::at(at, at, "key"))).await;
    }

    #[tokio::test]
    async fn what_boat_answered_is_understood() {
        let tape = include_str!("../tapes/boat.json");
        understands(tape, |at| {
            Box::new(Boat::at(&format!("{at}/api/v1"), "key"))
        })
        .await;
    }

    #[tokio::test]
    async fn what_sprites_answered_is_understood() {
        let tape = include_str!("../tapes/sprites.json");
        understands(tape, |at| Box::new(Sprites::at(&format!("{at}/v1"), "key"))).await;
    }

    #[tokio::test]
    async fn what_e2b_answered_is_understood() {
        let tape = include_str!("../tapes/e2b.json");
        understands(tape, |at| Box::new(E2b::at(at, at, "key"))).await;
    }
}
