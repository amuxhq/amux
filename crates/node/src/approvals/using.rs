//! What this host's agents asked their person to allow, kept until it is
//! answered, done once, and told to the agent.
//!
//! `secret_core` decides what an answer covers. What waits and what is being
//! done is on the agent's row, so it outlives the daemon and reaches every
//! device; the keys are here alone, in memory.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use daemon_core::payload::ClientRequest;
use secret_core::{Asked, Calls, Key, Need, NotAllowed, RequestId};
use uuid::Uuid;
use wire::approval_request::{From as Asker, Wants};
use wire::{
    AgentApprovals, AnswerApprovalRequest, ApprovalEnd, ApprovalOutcome, ApprovalRequest,
    AskApprovalRequest, ErrorCode, FromAgent, ListedSecret, OpenWebsite, WantedSecret,
    answer_approval_request, ask_approval_request, envelope,
};

use super::push;
use crate::grpc::wire_error;
use crate::own_agents;
use crate::runtime::{AgentId, ProfileRuntime, core_agent};
use crate::shared::devices::SECRET;
use crate::shared::sandboxes::listed;

/// How long a website has to answer a request its agent waits for, whose
/// provider gives a tool about a minute.
const WHILE_IT_WAITS: Duration = Duration::from_secs(50);
/// The same for one nobody waits for.
const WITHIN: Duration = Duration::from_secs(5 * 60);

/// A key as its person gave it, and what they call it and say of it.
#[derive(Clone)]
struct Given {
    key: Key,
    name: String,
    description: String,
}

impl secret_core::Given for Given {
    fn name(&self) -> &str {
        &self.name
    }
}

type Uses = secret_core::Uses<ApprovalRequest, Given>;
type Do = secret_core::Do<ApprovalRequest, Given>;

/// What each agent may read with which keys. Held while an agent's row is
/// written, so that the row always says what was decided last, and never
/// while a website is asked.
#[derive(Default)]
pub(crate) struct Approvals(Arc<tokio::sync::Mutex<HashMap<AgentId, Uses>>>);

impl ProfileRuntime {
    /// What an agent here may know of its person's secrets, by name.
    pub(crate) fn listed_secrets(&self) -> Vec<ListedSecret> {
        let mut all: Vec<_> = match self.sandboxed() {
            Some(sandboxed) => sandboxed.listed_secrets(),
            None => self.shared().read(|list| {
                let secrets = list.under(SECRET);
                secrets.filter_map(|(.., value)| listed(value)).collect()
            }),
        };
        all.sort_by_cached_key(|one| one.name.to_lowercase());
        all
    }

    /// An agent asks. What it may do already is done, and answered with what
    /// came of it; anything else waits for its person.
    pub(crate) async fn ask_approval(
        self: &Arc<Self>,
        agent: AgentId,
        asked: AskApprovalRequest,
    ) -> Result<String, wire::Error> {
        let invalid = |why: String| wire_error(ErrorCode::InvalidArgument, why);
        let website = match asked.wants {
            Some(ask_approval_request::Wants::Website(website)) => website,
            Some(ask_approval_request::Wants::Run(_)) => {
                let words = "this host can't run a command with a key yet";
                return Err(wire_error(ErrorCode::Unimplemented, words));
            }
            None => return Err(invalid("it asks for nothing".into())),
        };
        let mut secrets = asked.secrets;
        let unknown = self.fills_in(&mut secrets);
        let website = secret_core::website(website, &secrets, &asked.why);
        let website = website.map_err(|why| invalid(why.to_string()))?;
        let id: RequestId = Uuid::new_v4().into_bytes();
        let mut request = ApprovalRequest {
            request_id: id.to_vec(),
            from: None,
            wants: Some(Wants::Website(website.clone())),
            secrets,
            why: asked.why,
            asked_at_ms: self.clock_now(),
        };
        let wanted = request.clone();
        let asked = self.change_approvals(agent, |uses| {
            // One the person gave a moment ago may not be on this host's list
            // yet.
            if unknown.is_some() && uses.covered(&request).is_none() {
                return None;
            }
            let there = uses.calls();
            let there = [&there.waiting, &there.doing, &there.refused];
            let last = there
                .into_iter()
                .flatten()
                .map(|(_, request)| number(request));
            let number = last.max().unwrap_or(0) + 1;
            request.from = Some(Asker::Agent(FromAgent { number }));
            let asked = uses.ask(id, request);
            let waits = match &asked {
                Asked::WaitsAlready(id) => uses.calls().waiting.iter().find(|(at, _)| at == id),
                _ => None,
            };
            let number = waits.map_or(number, |(_, request)| self::number(request));
            Some((asked, number))
        });
        let Some(asked) = asked.await? else {
            let name = unknown.unwrap_or_default();
            return Err(invalid(format!(
                "No secret is saved as \"{name}\". Use its exact name from list_secrets, or `new` \
                 for one that isn't there."
            )));
        };
        match asked {
            (Asked::Covered(given), _) => {
                let keys = keys(&given);
                let blobs = self.agent_dir(agent).join(agent_dir::BLOBS);
                let websites = self.launch().websites;
                Ok(websites.ask(&website, &keys, WHILE_IT_WAITS, &blobs).await)
            }
            (Asked::Waits, number) => {
                push::wanted(self, agent, &wanted).await;
                Ok(format!("Asked: this is request {number}. {ASKED}"))
            }
            (Asked::WaitsAlready(_), number) => Ok(format!(
                "You asked for exactly this already: it is request {number}. {ASKED}"
            )),
            (Asked::TooMany, _) => Err(wire_error(
                ErrorCode::ResourceExhausted,
                format!(
                    "{} requests wait for the person already. End your turn, and ask again once \
                     they have answered some.",
                    secret_core::MOST_WAITING
                ),
            )),
        }
    }

    /// Puts what is said of each saved secret beside its name, for a person who
    /// answers once it is deleted. Answers the first that isn't saved.
    fn fills_in(&self, wanted: &mut [WantedSecret]) -> Option<String> {
        let listed = self.listed_secrets();
        let mut unknown = None;
        for one in wanted.iter_mut().filter(|one| one.new.is_none()) {
            match listed.iter().find(|listed| listed.name == one.name) {
                Some(listed) => one.description.clone_from(&listed.description),
                None => {
                    one.description.clear();
                    unknown.get_or_insert_with(|| one.name.clone());
                }
            }
        }
        unknown
    }

    /// A person's answer. What it allows is under way once this returns.
    pub(crate) async fn answer_approval(
        self: &Arc<Self>,
        answer: AnswerApprovalRequest,
    ) -> Result<(), wire::Error> {
        let id = RequestId::try_from(answer.request_id).map_err(|_| nothing_waits())?;
        let agent = self.asked_by(id).await?;
        match answer.answer {
            Some(answer_approval_request::Answer::Allowed(allowed)) => {
                let mut given = BTreeMap::new();
                for one in allowed.given {
                    let bytes = zeroize::Zeroizing::new(one.key);
                    let key = Key::new(&bytes).ok_or_else(|| {
                        let words = format!("the key for {} is empty, or no text", one.placeholder);
                        wire_error(ErrorCode::InvalidArgument, words)
                    })?;
                    let (name, description) = (one.name, one.description);
                    given.insert(
                        one.placeholder,
                        Given {
                            key,
                            name,
                            description,
                        },
                    );
                }
                let allowed = self.change_approvals(agent, |uses| uses.allow(id, given));
                // The first is what they answered, and the rest it covers.
                let mut opens = true;
                for one in allowed.await?.map_err(not_allowed)? {
                    self.do_it(agent, one, std::mem::take(&mut opens));
                }
            }
            Some(answer_approval_request::Answer::Refused(_)) => {
                let refused = self.change_approvals(agent, |uses| uses.refuse(id));
                let request = refused.await?.map_err(not_allowed)?;
                let text = said_no(&request);
                let me = self.clone();
                tokio::spawn(async move {
                    me.tell_what_came(agent, request, End::Refused, text).await;
                });
            }
            None => {
                let words = "it neither allows nor refuses";
                return Err(wire_error(ErrorCode::InvalidArgument, words));
            }
        }
        Ok(())
    }

    /// The person stops it: the agent can read nothing with a key any more,
    /// and nothing of its waits.
    pub(crate) async fn stop_approvals(
        self: &Arc<Self>,
        agent: AgentId,
    ) -> Result<(), wire::Error> {
        // Whether or not its row can be written.
        self.approvals.0.lock().await.remove(&agent);
        let row = crate::changes::own_row(&**self, agent).await;
        // A subagent ended its turn to wait, and its parent waits for it: it
        // has to finish. Anyone else stopped is left alone.
        let told = row.map_err(|error| error.to_wire())?.parent.is_some();
        let waited = self.change_approvals(agent, |uses| {
            let waited = uses.calls().waiting.clone();
            uses.stop(told);
            waited
        });
        let waited: Vec<_> = waited
            .await?
            .into_iter()
            .map(|(_, request)| request)
            .collect();
        if let (true, Some(first)) = (told, waited.first().cloned()) {
            let all: Vec<_> = waited.iter().map(in_words).collect();
            let text = format!(
                "Your person stopped what you were waiting for: request {}. Don't ask for it \
                 again. Finish with what you have.",
                all.join("; request ")
            );
            let me = self.clone();
            tokio::spawn(async move {
                me.tell_what_came(agent, first, End::Stopped, text).await;
            });
        }
        Ok(())
    }

    /// Makes a request that was just allowed, tells the agent what came of
    /// it, and only then forgets that it was under way. `opens` where it is
    /// the one its person answered.
    fn do_it(&self, agent: AgentId, one: Do, opens: bool) {
        // Not held while a website takes its time: a profile that stops
        // meanwhile is gone, and the next run says that this was cut off.
        let me = self.me();
        let blobs = self.agent_dir(agent).join(agent_dir::BLOBS);
        let websites = self.launch().websites;
        // A sandbox stays up until its agent has the answer.
        let awake = self.sandboxed().map(|sandboxed| sandboxed.enter());
        tokio::spawn(async move {
            let _awake = awake;
            let Some(Wants::Website(website)) = &one.call.wants else {
                return;
            };
            let given = keys(&one.keys);
            let answer = websites.ask(website, &given, WITHIN, &blobs);
            let text = format!(
                "Your person allowed request {}, with {}. amux made it once:\n\n{}",
                in_words(&one.call),
                named(&one.keys),
                answer.await
            );
            let end = End::Allowed(opens.then_some(&one.keys));
            if let Some(me) = me.upgrade() {
                me.tell_what_came(agent, one.call, end, text).await;
            }
        });
    }

    /// Tells the agent what came of `request`, and only then forgets that it
    /// was under way.
    async fn tell_what_came(
        &self,
        agent: AgentId,
        request: ApprovalRequest,
        end: End<'_>,
        text: String,
    ) {
        let Some(id) = id(&request) else { return };
        // Not where its person stopped it while it was being made.
        let all = self.approvals.0.lock().await;
        let open = all.get(&agent).map(Uses::awaited).unwrap_or_default();
        drop(all);
        let opened = match (&end, &request.wants) {
            (End::Allowed(Some(given)), Some(Wants::Website(website))) if open.contains(&id) => {
                site(&secret_core::need(website)).map(|host| OpenWebsite {
                    host: host.to_owned(),
                    secrets: given.values().map(|given| given.name.clone()).collect(),
                })
            }
            _ => None,
        };
        let outcome = ApprovalOutcome {
            text,
            request: Some(request),
            end: match end {
                End::Allowed(_) => ApprovalEnd::Allowed,
                End::Refused => ApprovalEnd::Refused,
                End::Stopped => ApprovalEnd::Stopped,
                End::CutOff => ApprovalEnd::CutOff,
            } as i32,
            opened,
        };
        // Told twice, as after a restart, the agent has it once.
        let told = self.tell_agent(
            agent,
            id.to_vec(),
            envelope::Body::Outcome(Box::new(outcome)),
        );
        if let Err(error) = told.await {
            tracing::warn!(%agent, %error, "an agent wasn't told what came of its request");
        }
        let done = self.change_approvals(agent, |uses| uses.done(id)).await;
        if let Err(error) = done {
            tracing::warn!(%agent, error = %error.message, "a request that is done stays noted");
        }
    }

    /// Tells the agents what an earlier daemon hadn't as it stopped: whose
    /// requests it was making, and whose were refused. Read before anything
    /// here is answered, which would look the same.
    pub(crate) fn tell_what_was_cut_off(&self) {
        let me = self.me();
        let alone = self.approvals.0.clone().try_lock_owned();
        tokio::spawn(async move {
            let Some(me) = me.upgrade() else { return };
            let own = me.host().as_bytes().to_vec();
            let rows = me.read_store(|store| store.agents()).await;
            let Ok(Ok(rows)) = rows else { return };
            let mut untold = Vec::new();
            for row in rows.into_iter().filter(|row| row.agent.host == own) {
                let (Some(said), Ok(agent)) =
                    (row.approvals, AgentId::from_slice(&row.agent.agent))
                else {
                    continue;
                };
                if !said.reading.is_empty() {
                    // The keys went with the daemon that had them.
                    let uses = kept(None, Some(&said));
                    if let Err(error) = me.write_approvals(agent, &uses).await {
                        tracing::warn!(%agent, error = %error.message, "saying what it can read");
                    }
                }
                let refused = said.refused.into_iter();
                untold.extend(refused.map(|request| (agent, request, End::Refused)));
                let cut_off = said.doing.into_iter();
                untold.extend(cut_off.map(|request| (agent, request, End::CutOff)));
            }
            drop(alone);
            for (agent, request, end) in untold {
                let text = match end {
                    End::Refused => said_no(&request),
                    _ => format!(
                        "amux restarted while it was making request {}, so what came of it isn't \
                         known. It may have gone through: look before you ask for it again.",
                        in_words(&request)
                    ),
                };
                me.tell_what_came(agent, request, end, text).await;
            }
        });
    }

    /// Closes what the agent is done with, after a turn of its ended.
    pub(crate) fn turn_ended_with_keys(&self, agent: AgentId) {
        let me = self.me();
        tokio::spawn(async move {
            let Some(me) = me.upgrade() else { return };
            let open = me.approvals.0.lock().await;
            let awaited = open.get(&agent).map(Uses::awaited).unwrap_or_default();
            drop(open);
            if awaited.is_empty() {
                return;
            }
            let over = me.taken_up_and_over(agent, awaited).await;
            let closed = me.change_approvals(agent, |uses| {
                over.into_iter().for_each(|id| uses.finished(id));
            });
            if let Err(error) = closed.await {
                tracing::warn!(%agent, error = %error.message, "closing what an agent could read");
                me.approvals.0.lock().await.remove(&agent);
            }
        });
    }

    /// Those of `told` that the agent took up in a turn that has ended.
    async fn taken_up_and_over(&self, agent: AgentId, told: BTreeSet<RequestId>) -> Vec<RequestId> {
        let key = self.key(agent);
        let all = told.iter().copied().collect();
        let over = self.read_store(move |store| {
            let newest = store.newest_turn(&key)?;
            let mut over = Vec::new();
            for id in told {
                let Some(item) = store.item_by_input(&key, &id)? else {
                    continue;
                };
                let turn = match item.turn {
                    // It came between two turns, and opened the later one.
                    0 => newest.clone().filter(|turn| turn.last_order > item.order),
                    turn => store.turn(&key, turn)?,
                };
                if turn.is_some_and(|turn| turn.ended_at_ms.is_some()) {
                    over.push(id);
                }
            }
            Ok::<_, store::StoreError>(over)
        });
        match over.await {
            Ok(Ok(over)) => over,
            // With no way to tell, nothing stays open.
            _ => all,
        }
    }

    /// The agent's process ended: it reads nothing any more.
    pub(crate) fn agent_with_keys_ended(&self, agent: AgentId) {
        // With no runtime there was nothing to ask with either.
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let me = self.me();
        handle.spawn(async move {
            let Some(me) = me.upgrade() else { return };
            if me.approvals.0.lock().await.remove(&agent).is_some() {
                // Fails where the agent was deleted, and its row with it.
                let _ = me.change_approvals(agent, |_| ()).await;
            }
        });
    }

    /// Forgets every key, before this machine sleeps and its memory is
    /// saved.
    pub(crate) async fn forget_keys(&self) {
        let open = std::mem::take(&mut *self.approvals.0.lock().await);
        for agent in open.into_keys() {
            if let Err(error) = self.change_approvals(agent, |_| ()).await {
                tracing::warn!(%agent, error = %error.message, "saying what an agent can read");
            }
        }
    }

    /// The agent of this host whose request `id` waits.
    async fn asked_by(&self, id: RequestId) -> Result<AgentId, wire::Error> {
        let own = self.host().as_bytes().to_vec();
        let rows = self.read_store(|store| store.agents()).await;
        let failed = |why: String| wire_error(ErrorCode::Internal, why);
        let rows = rows.map_err(|error| failed(error.to_string()))?;
        let rows = rows.map_err(|error| failed(error.to_string()))?;
        let mut rows = rows.into_iter().filter(|row| row.agent.host == own);
        let found = rows.find(|row| {
            let mut waiting = row.approvals.iter().flat_map(|asked| &asked.waiting);
            waiting.any(|request| request.request_id == id)
        });
        let found = found.and_then(|row| AgentId::from_slice(&row.agent.agent).ok());
        found.ok_or_else(nothing_waits)
    }

    /// Changes what an agent asked for and may do, or nothing where that
    /// can't be written down.
    async fn change_approvals<T>(
        &self,
        agent: AgentId,
        change: impl FnOnce(&mut Uses) -> T,
    ) -> Result<T, wire::Error> {
        let mut open = self.approvals.0.lock().await;
        let row = crate::changes::own_row(self, agent).await;
        let row = row.map_err(|error| error.to_wire())?;
        let mut uses = kept(open.get(&agent), row.approvals.as_ref());
        let changed = change(&mut uses);
        self.write_approvals(agent, &uses).await?;
        let reads = uses.reading().next().is_some();
        match reads {
            true => open.insert(agent, uses),
            false => open.remove(&agent),
        };
        Ok(changed)
    }

    /// Says on the agent's row what it asked for and may do.
    async fn write_approvals(&self, agent: AgentId, uses: &Uses) -> Result<(), wire::Error> {
        let mut reading: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (site, given) in uses.reading() {
            let names = given.map(|given| given.name.as_str());
            reading.entry(site).or_default().extend(names);
        }
        let reading = reading.into_iter().map(|(site, names)| OpenWebsite {
            host: site.to_owned(),
            secrets: names.into_iter().map(str::to_owned).collect(),
        });
        let approvals = AgentApprovals {
            waiting: written(&uses.calls().waiting),
            doing: written(&uses.calls().doing),
            refused: written(&uses.calls().refused),
            reading: reading.collect(),
        };
        let request = ClientRequest::SetApprovals {
            agent: core_agent(agent),
            approvals,
        };
        let written = own_agents::ask(self, agent, request).await;
        written.map(drop).map_err(|error| error.to_wire())
    }
}

/// How a request ended.
enum End<'a> {
    /// With these, where that opened a website for reading.
    Allowed(Option<&'a BTreeMap<String, Given>>),
    Refused,
    Stopped,
    CutOff,
}

/// What an agent asked for as its row has it, with what is `open` to it.
fn kept(open: Option<&Uses>, said: Option<&AgentApprovals>) -> Uses {
    let by_id = |all: &[ApprovalRequest]| {
        let all = all.iter();
        all.filter_map(|one| Some((id(one)?, one.clone())))
            .collect()
    };
    let mut uses = open.cloned().unwrap_or_default();
    let calls = said.map(|said| Calls {
        waiting: by_id(&said.waiting),
        doing: by_id(&said.doing),
        refused: by_id(&said.refused),
    });
    uses.restore(calls.unwrap_or_default());
    uses
}

fn written(calls: &[(RequestId, ApprovalRequest)]) -> Vec<ApprovalRequest> {
    calls.iter().map(|(_, request)| request.clone()).collect()
}

fn id(request: &ApprovalRequest) -> Option<RequestId> {
    request.request_id.clone().try_into().ok()
}

fn said_no(request: &ApprovalRequest) -> String {
    format!(
        "Your person said no to request {}. Don't ask for it again unless they say so.",
        in_words(request)
    )
}

fn site(need: &Need) -> Option<&str> {
    match need {
        Need::Reads { site } | Need::Queries { site, .. } | Need::Changes { site, .. } => {
            Some(site)
        }
        Need::Runs => None,
    }
}

/// What an agent does after asking. Told only that a message would come, one
/// slept through its turn waiting for it, which would keep a sandbox awake.
const ASKED: &str = "A person has to allow it, which may take hours. Then amux does it itself and \
starts you again with the result. So don't wait, sleep or check for it, and don't send it again: \
do whatever doesn't need it, then end your turn.";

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
        Some(Wants::Run(run)) => format!("{number}, {}", run.command.join(" ")),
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

fn keys(given: &BTreeMap<String, Given>) -> BTreeMap<String, Key> {
    let keys = given.iter();
    keys.map(|(placeholder, given)| (placeholder.clone(), given.key.clone()))
        .collect()
}

fn nothing_waits() -> wire::Error {
    not_allowed(NotAllowed::NotWaiting)
}

fn not_allowed(why: NotAllowed) -> wire::Error {
    let code = match why {
        NotAllowed::NotWaiting => ErrorCode::NotFound,
        NotAllowed::NoKey(_) => ErrorCode::InvalidArgument,
    };
    wire_error(code, why.to_string())
}
