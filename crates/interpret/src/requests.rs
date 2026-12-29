//! What an agent asked its person to allow, for every kind alike.
//!
//! A request is the agent's from the moment it is made to the moment the
//! model has read what came of it, as a question is. It is in the agent's
//! state, so it outlives the agent's process, and on its snapshot, which is
//! where a person's devices read it. The keys are not: the state says which
//! answer brought each ([`KeyRef`]), and the agent's process holds that, in
//! memory, for as long as [`Shared::keys_in_use`] names it.

use std::collections::BTreeMap;

use secret_core::{Asked, Call, Do, Need, RequestId, Uses, Which};
use serde::{Deserialize, Serialize};
use wire::approval_request::{From as Asker, Wants};
use wire::{
    AgentApprovals, AnswerApprovalRequest, ApprovalEnd, ApprovalOutcome, ApprovalRequest, Envelope,
    ExitCause, FromAgent, OpenWebsite, Refusal, RequestDone, RequestMade, answer_approval_request,
    envelope, request_news, sender,
};

use crate::shared::{OpenAsk, Shared, agent_message_body};
use crate::{Effect, Emit, serde_pb};

/// What the agent's process does with the person's keys. It alone has them.
#[derive(Clone, Debug, PartialEq)]
pub enum KeyUse {
    /// Make the request or run the command, once. What comes of it is the
    /// answer to the tool that waits for it, where one does, and otherwise a
    /// [`RequestDone`].
    Do {
        request: Box<ApprovalRequest>,
        /// The key for each of its placeholders.
        keys: BTreeMap<String, KeyRef>,
        tool_waits: bool,
    },
    /// Answers the tool that asked for this: words for the model, or why not.
    Tell {
        request_id: Vec<u8>,
        said: Result<String, String>,
    },
    /// Ends the command of this request, whose end is still to be told.
    End { request_id: Vec<u8>, why: EndWhy },
    /// Ends every request a tool waits for.
    EndForTools,
}

/// Why a command is ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndWhy {
    /// Its person stops it.
    Person,
    /// The machine is to sleep, whose memory has the keys.
    Sleep,
}

/// A key by where it came from: what an answer gave for one of its request's
/// placeholders.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRef {
    pub answer: RequestId,
    pub placeholder: String,
}

/// How many of an agent's requests are not over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenRequests {
    /// They wait for its person.
    pub waiting: usize,
    /// They were allowed, and are being carried out.
    pub doing: usize,
}

/// The same with what its person calls the secret and says of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Given {
    key: KeyRef,
    name: String,
    description: String,
    unsaved: bool,
}

impl secret_core::Given for Given {
    fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Request(#[serde(with = "serde_pb::msg")] ApprovalRequest);

impl Call for Request {
    fn need(&self) -> Need {
        self.0.need()
    }

    fn same(&self, other: &Self) -> bool {
        self.0.same(&other.0)
    }

    fn secrets(&self) -> impl Iterator<Item = (&str, Which)> {
        self.0.secrets()
    }
}

/// One that is being carried out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Doing {
    id: RequestId,
    began_ms: i64,
    /// The keys it has, as their person knows them.
    with: String,
    /// What it is told of those that aren't saved.
    unsaved: String,
    /// Its person stops it, and it has yet to end.
    stopping: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Requests {
    uses: Uses<Request, Given>,
    doing: Vec<Doing>,
    /// What the end of the agent's process cut off, which the next one tells
    /// the model first.
    cut_off: Vec<Request>,
    /// What came of requests, for the message each is told in until its row is
    /// drawn. The message's id is the request's.
    #[serde(default, with = "serde_pb::msgs")]
    over: Vec<ApprovalOutcome>,
    /// What the test kind says in place of all this.
    #[cfg(any(test, feature = "testkind"))]
    #[serde(with = "serde_pb::msg")]
    shown: AgentApprovals,
}

impl Requests {
    pub(crate) fn open(&self) -> OpenRequests {
        let calls = self.uses.calls();
        OpenRequests {
            waiting: calls.waiting.len(),
            doing: calls.doing.len(),
        }
    }

    /// The answers whose keys may still be used.
    fn keys_in_use(&self) -> Vec<RequestId> {
        self.uses.awaited().into_iter().collect()
    }

    pub(crate) fn is_doing(&self, id: &[u8]) -> bool {
        self.doing.iter().any(|doing| doing.id == id)
    }

    /// A turn is over, and with it what each request opened, but for one that
    /// isn't done, or whose outcome the model has yet to read.
    pub(crate) fn turn_ended(&mut self, unread: impl Fn(&[u8]) -> bool) {
        for id in self.uses.awaited() {
            if !self.is_doing(&id) && !unread(&id) {
                self.uses.finished(id);
            }
        }
    }

    /// The agent's process ends for `cause`, and the keys with it. What waits
    /// outlasts that unless somebody stopped the agent; what else took it back
    /// by the time a new process starts, that one is told.
    pub(crate) fn process_ends(&mut self, cause: i32) {
        self.cut_off_all();
        if cause == ExitCause::Stopped as i32 {
            self.uses.take_back();
        }
    }

    /// A new process starts, with only the `open` still waiting.
    pub(crate) fn process_starts(&mut self, open: &[Vec<u8>]) -> Vec<Envelope> {
        self.cut_off_all();
        self.uses
            .keep_waiting(|id| open.iter().any(|open| open == id));
        let cut_off = std::mem::take(&mut self.cut_off);
        let mut told = Vec::new();
        for Request(it) in cut_off {
            let verb = match it.wants {
                Some(Wants::Run(_)) => "running",
                _ => "making",
            };
            let text = format!(
                "The process of this agent ended while amux was {verb} request {}, so what came \
                 of it isn't known. It may have gone through, or in part: look before you ask for \
                 it again.",
                in_words(&it)
            );
            told.push(self.over(it, ApprovalEnd::CutOff, text, None));
        }
        told
    }

    fn cut_off_all(&mut self) {
        self.doing.clear();
        let cut_off = self.uses.lose_keys().into_iter();
        self.cut_off.extend(cut_off.map(|(_, request)| request));
    }

    /// The commands that run, as the background jobs they are.
    pub(crate) fn jobs(&self) -> impl Iterator<Item = wire::BackgroundJob> {
        self.doing.iter().filter_map(|doing| {
            let mut calls = self.uses.calls().doing.iter();
            let (_, Request(request)) = calls.find(|(id, _)| *id == doing.id)?;
            let Some(Wants::Run(run)) = &request.wants else {
                return None;
            };
            Some(wire::BackgroundJob {
                command: wire::command_line(&run.command),
                started_at_ms: doing.began_ms,
                kind: wire::BackgroundKind::Shell.into(),
                key: job_key(&doing.id),
                stopping: doing.stopping,
                ..Default::default()
            })
        })
    }

    /// What the agent's row says of all this; None where there is nothing.
    pub(crate) fn said(&self) -> Option<AgentApprovals> {
        let of = |all: &[(RequestId, Request)]| {
            let all = all.iter();
            all.map(|(_, Request(request))| request.clone()).collect()
        };
        let mut reading: BTreeMap<&str, std::collections::BTreeSet<&str>> = BTreeMap::new();
        for (site, given) in self.uses.reading() {
            let names = given.map(|given| given.name.as_str());
            reading.entry(site).or_default().extend(names);
        }
        let reading = reading.into_iter().map(|(site, names)| OpenWebsite {
            host: site.to_owned(),
            secrets: names.into_iter().map(str::to_owned).collect(),
        });
        let said = AgentApprovals {
            waiting: of(&self.uses.calls().waiting),
            doing: of(&self.uses.calls().doing),
            reading: reading.collect(),
        };
        #[cfg(any(test, feature = "testkind"))]
        let said = match self.shown == AgentApprovals::default() {
            true => said,
            false => self.shown.clone(),
        };
        (said != AgentApprovals::default()).then_some(said)
    }

    fn made(&mut self, made: RequestMade) -> Option<KeyUse> {
        let mut request = made.request?;
        let id = RequestId::try_from(request.request_id.as_slice()).ok()?;
        let tell = |said| KeyUse::Tell {
            request_id: id.to_vec(),
            said,
        };
        let all = self.uses.calls();
        let last = all.waiting.iter().chain(&all.doing);
        let last = last.map(|(_, Request(request))| number(request)).max();
        let mine = last.unwrap_or(0) + 1;
        request.from = Some(Asker::Agent(FromAgent { number: mine }));
        let request = Request(request);
        // One its person gave a moment ago may not be on the list yet.
        if !made.unknown.is_empty()
            && self.uses.covered(&request).is_none()
            && !self.uses.knows(&made.unknown)
        {
            return Some(tell(Err(format!(
                "No secret is saved as \"{}\". Use its exact name from list_secrets, or `new` for \
                 one that isn't there.",
                made.unknown
            ))));
        }
        Some(match self.uses.ask(id, request.clone()) {
            Asked::Covered(given) => KeyUse::Do {
                request: Box::new(request.0),
                keys: refs(&given),
                tool_waits: true,
            },
            Asked::Waits => tell(Ok(format!("Asked: this is request {mine}. {ASKED}"))),
            Asked::WaitsAlready(waits) => {
                let mut waiting = self.uses.calls().waiting.iter();
                let there = waiting.find(|(id, _)| *id == waits);
                let there = there.map_or(0, |(_, Request(request))| number(request));
                tell(Ok(format!(
                    "You asked for exactly this already: it is request {there}. {ASKED}"
                )))
            }
            Asked::TooMany => tell(Err(format!(
                "{} requests wait for the person already. End your turn, and ask again once they \
                 have answered some.",
                secret_core::MOST_WAITING
            ))),
        })
    }

    fn allowed(
        &mut self,
        id: RequestId,
        allowed: wire::Allowed,
        now_ms: i64,
    ) -> Result<Vec<KeyUse>, secret_core::NotAllowed> {
        let given = allowed.given.into_iter().map(|one| {
            let given = Given {
                key: KeyRef {
                    answer: id,
                    placeholder: one.placeholder.clone(),
                },
                name: one.name,
                description: one.description,
                unsaved: one.unsaved,
            };
            (one.placeholder, given)
        });
        let all = self.uses.allow(id, given.collect())?;
        let each = all.into_iter().map(|Do { id, call, keys }| {
            self.doing.push(Doing {
                id,
                began_ms: now_ms,
                with: named(&keys),
                unsaved: unsaved(&keys),
                stopping: false,
            });
            KeyUse::Do {
                request: Box::new(call.0),
                keys: refs(&keys),
                tool_waits: false,
            }
        });
        Ok(each.collect())
    }

    fn done(&mut self, done: RequestDone) -> Option<Envelope> {
        let at = self
            .doing
            .iter()
            .position(|one| one.id[..] == done.request_id);
        let doing = self.doing.remove(at?);
        let Request(request) = self.uses.done(doing.id)?;
        let end = done.end();
        let did = match request.wants {
            Some(Wants::Run(_)) => "ran it once",
            _ => "made it once",
        };
        let text = format!(
            "Your person allowed request {}, with {}.{} amux {did}:\n\n{}",
            in_words(&request),
            doing.with,
            doing.unsaved,
            done.text
        );
        let opened = self.uses.opened_by(doing.id);
        let opened = opened.map(|(site, given)| OpenWebsite {
            host: site.to_owned(),
            secrets: given.map(|given| given.name.clone()).collect(),
        });
        Some(self.over(request, end, text, opened))
    }

    /// The one thing a stopped agent is told, for all that `waited`.
    fn told_of_stop(&mut self, waited: Vec<(RequestId, Request)>) -> Option<Envelope> {
        let all: Vec<_> = waited.iter().map(|(_, Request(it))| in_words(it)).collect();
        let (_, Request(first)) = waited.into_iter().next()?;
        let text = format!(
            "Your person stopped what you were waiting for: request {}. Don't ask for it again. \
             Finish with what you have.",
            all.join("; request ")
        );
        Some(self.over(first, ApprovalEnd::Stopped, text, None))
    }

    /// `request` is over: what amux tells the model of it.
    fn over(
        &mut self,
        request: ApprovalRequest,
        end: ApprovalEnd,
        text: String,
        opened: Option<OpenWebsite>,
    ) -> Envelope {
        let id = request.request_id.clone();
        self.over.push(ApprovalOutcome {
            request: Some(request),
            end: end.into(),
            opened,
        });
        Envelope {
            id,
            from: Some(wire::Sender {
                value: Some(sender::Value::Agent(wire::AgentSender {
                    agent: None,
                    name: "amux".into(),
                })),
            }),
            to: None,
            body: Some(envelope::Body::Message(wire::MessageBody {
                text,
                ..Default::default()
            })),
            cannot_answer: false,
        }
    }

    /// The requests whose commands run, which are stopping from now on.
    fn commands(&mut self) -> Vec<Vec<u8>> {
        let calls = &self.uses.calls().doing;
        let runs = |id: &RequestId| {
            let mut calls = calls.iter();
            let call = calls.find(|(doing, _)| doing == id);
            call.is_some_and(|(_, Request(it))| matches!(it.wants, Some(Wants::Run(_))))
        };
        let running = self.doing.iter_mut().filter(|doing| runs(&doing.id));
        let stops = running.map(|doing| {
            doing.stopping = true;
            doing.id.to_vec()
        });
        stops.collect()
    }

    /// Whether `key` is that of a command that runs, which is stopped now.
    fn stops(&mut self, key: &str) -> Option<RequestId> {
        let mut running = self.doing.iter_mut();
        let running = running.find(|doing| job_key(&doing.id) == key)?;
        running.stopping = true;
        Some(running.id)
    }
}

impl<A: OpenAsk> Shared<A> {
    /// Takes in news of the agent's requests. The kind gives the model each of
    /// the messages that are answered.
    pub(crate) fn request_news(
        &mut self,
        emit: &mut Emit,
        news: request_news::Of,
    ) -> Vec<Envelope> {
        match news {
            request_news::Of::Made(made) => {
                if let Some(does) = self.requests.made(made) {
                    emit.effect(Effect::Key(does));
                }
                Vec::new()
            }
            request_news::Of::Answered(answered) => self.request_answered(emit, answered),
            request_news::Of::Stopped(stopped) => self.stop_asking(emit, &stopped.id),
            request_news::Of::Done(done) => self.requests.done(done).into_iter().collect(),
            request_news::Of::Dropped(dropped) => {
                self.requests.uses.close();
                for request_id in self.requests.commands() {
                    emit.effect(Effect::Key(KeyUse::End {
                        request_id,
                        why: EndWhy::Sleep,
                    }));
                }
                self.accept(emit, &dropped.id, false);
                Vec::new()
            }
        }
    }

    /// The person stops the agent in its chat, or what it asked for alone, by
    /// the input or news `id`. What waits for them is taken back, and what a
    /// tool waits for ends. A command that runs has a stop of its own. The
    /// kind gives the model each of the messages that are answered.
    pub(crate) fn stop_asking(&mut self, emit: &mut Emit, id: &[u8]) -> Vec<Envelope> {
        // A tool waits only for what is open, which spares the stop of an
        // agent that uses no keys.
        let reads = !self.requests.keys_in_use().is_empty();
        let waited = self.requests.uses.take_back();
        if reads {
            emit.effect(Effect::Key(KeyUse::EndForTools));
        }
        self.accept(emit, id, false);
        // A subagent ended its turn to wait, and its parent waits for it: it
        // has to finish. Anyone else stopped is left alone.
        let told = self.has_parent.then(|| self.requests.told_of_stop(waited));
        told.flatten().into_iter().collect()
    }

    fn request_answered(
        &mut self,
        emit: &mut Emit,
        answered: AnswerApprovalRequest,
    ) -> Vec<Envelope> {
        let reply = answered.request_id;
        let nothing_waits = secret_core::NotAllowed::NotWaiting;
        let id = RequestId::try_from(reply.as_slice()).map_err(|_| nothing_waits);
        let mut told = Vec::new();
        let taken = id.and_then(|id| match answered.answer {
            Some(answer_approval_request::Answer::Allowed(allowed)) => {
                self.requests.allowed(id, allowed, self.now_ms())
            }
            // Read as a no, as anything that isn't a yes is.
            Some(answer_approval_request::Answer::Refused(_)) | None => {
                let Request(request) = self.requests.uses.refuse(id)?;
                let text = format!(
                    "Your person said no to request {}. Don't ask for it again unless they say so.",
                    in_words(&request)
                );
                told.push(
                    self.requests
                        .over(request, ApprovalEnd::Refused, text, None),
                );
                Ok(Vec::new())
            }
        });
        match taken {
            Ok(all) => {
                all.into_iter()
                    .for_each(|does| emit.effect(Effect::Key(does)));
                self.accept(emit, &reply, false);
            }
            Err(why) => {
                let refusal = match why {
                    secret_core::NotAllowed::NotWaiting => Refusal::ClosedAsk,
                    secret_core::NotAllowed::NoKey(_) => Refusal::Unsupported,
                };
                self.reject(emit, &reply, refusal);
            }
        }
        told
    }

    /// Stops the command amux runs for the agent as the job `key`, and answers
    /// `input_id` so. False for a job of the provider's.
    pub(crate) fn stop_command(&mut self, emit: &mut Emit, input_id: &[u8], key: &str) -> bool {
        let Some(id) = self.requests.stops(key) else {
            return false;
        };
        emit.effect(Effect::Key(KeyUse::End {
            request_id: id.to_vec(),
            why: EndWhy::Person,
        }));
        self.accept(emit, input_id, false);
        true
    }

    #[cfg(any(test, feature = "testkind"))]
    pub(crate) fn shows_approvals(&mut self, said: AgentApprovals) {
        self.requests.shown = said;
    }

    #[cfg(any(test, feature = "testkind"))]
    pub(crate) fn tells_outcome(&mut self, outcome: ApprovalOutcome, text: String) -> Envelope {
        let end = outcome.end();
        let request = outcome.request.unwrap_or_default();
        self.requests.over(request, end, text, outcome.opened)
    }

    /// The body of the item `envelope` becomes, which is drawn now.
    pub(crate) fn message_body(&mut self, envelope: &Envelope) -> wire::AgentMessage {
        let mut body = agent_message_body(envelope);
        let mut over = self.requests.over.iter();
        let at = over.position(|it| {
            let request = it.request.as_ref();
            request.is_some_and(|request| request.request_id == envelope.id)
        });
        if let Some(at) = at {
            body.kind = wire::EnvelopeKind::Outcome.into();
            body.outcome = Some(Box::new(self.requests.over.remove(at)));
        }
        body
    }

    /// The answers whose keys the agent may still use. The agent's process
    /// keeps no other.
    pub fn keys_in_use(&self) -> Vec<RequestId> {
        self.requests.keys_in_use()
    }

    /// The agent's requests that are not over.
    pub fn open_requests(&self) -> OpenRequests {
        self.requests.open()
    }
}

/// What an agent does after asking. Told only that a message would come, one
/// slept through its turn waiting for it, which would keep a sandbox awake.
const ASKED: &str = "A person has to allow it, which may take hours. Then amux does it itself and \
starts you again with the result. So don't wait, sleep or check for it, and don't send it again: \
do whatever doesn't need it, then end your turn.";

fn job_key(id: &RequestId) -> String {
    format!("amux-{}", serde_pb::to_hex(id))
}

fn number(request: &ApprovalRequest) -> u32 {
    match &request.from {
        Some(Asker::Agent(from)) => from.number,
        _ => 0,
    }
}

/// "3, GET https://api.example.com/v1/things".
fn in_words(request: &ApprovalRequest) -> String {
    let number = number(request);
    match &request.wants {
        Some(Wants::Website(asked)) => format!("{number}, {} {}", asked.method, asked.url),
        Some(Wants::Run(run)) => format!("{number}, {}", wire::command_line(&run.command)),
        None => number.to_string(),
    }
}

/// The keys as their person knows them: "Hetzner (Read-only)".
fn named(given: &BTreeMap<String, Given>) -> String {
    let each = given.values().map(|given| match given.description.trim() {
        "" => given.name.clone(),
        said => format!("{} ({said})", given.name),
    });
    each.collect::<Vec<_>>().join(" and ")
}

/// That some of the keys are gone after this, in a sentence with the space
/// before it. Its person would take it for lost, told that it isn't there "any
/// more".
fn unsaved(given: &BTreeMap<String, Given>) -> String {
    let unsaved = given.values().filter(|given| given.unsaved);
    let names: Vec<_> = unsaved.map(|given| &*given.name).collect();
    let (keys, are, them) = match names[..] {
        [] => return String::new(),
        [_] => ("key", "isn't", "It was given for this alone: ask for it"),
        _ => (
            "keys",
            "aren't",
            "They were given for this alone: ask for them",
        ),
    };
    let names = names.join(" and ");
    format!(" The {names} {keys} {are} saved. {them} with `new` when you need it another time.")
}

fn refs(given: &BTreeMap<String, Given>) -> BTreeMap<String, KeyRef> {
    let given = given.iter();
    given
        .map(|(placeholder, given)| (placeholder.clone(), given.key.clone()))
        .collect()
}
