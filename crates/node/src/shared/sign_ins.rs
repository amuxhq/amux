//! The sign-ins sandboxes work with: getting one, keeping it for every
//! device of the person's, and renewing Codex's before it ends.
//!
//! A computer gives what its own programs are signed in with, or asks its
//! person for a new sign-in. A phone runs none of those programs, and a
//! computer may lack one, so a sandbox made for it runs them, and the person
//! answers where they are ([`ProfileRuntime::sign_in_elsewhere`]). Either way
//! the program runs in the `amux internal sign-in` helper.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::BoxStream;
use futures_util::{Stream, StreamExt as _};
use prost::Message as _;
use shared_values::List;
use sign_ins::pass::Pass;
use sign_ins::{ANTIGRAVITY, CLAUDE, CODEX, GITHUB, GROK, keys};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use wire::program_sign_in_card::State;
use wire::shared_sign_in::{SignIn, Variables};
use wire::{
    ErrorCode, KeysHere, ProgramSignInCard, ProgramSignInStatus, SharedSignIn,
    SignInProgramResponse,
};

use super::SharedError;
use crate::HostId;
use crate::grpc::{EventStream, wire_error};
use crate::offers::Running;
use crate::runtime::{Launch, ProfileRuntime};

/// Where each program's sign-in is kept, by the program's name.
pub const SIGN_IN: &str = "sign-in/";

/// How long after a renewal that did not work, the computer being offline
/// or its Codex signed out, before the next is tried.
const RENEW_AGAIN_MS: i64 = 60 * 60 * 1000;
/// How long a renewal may take.
const RENEWAL: Duration = Duration::from_secs(90);
/// How long a person has to sign in on a sandbox, which is paid for
/// meanwhile. The vendors' codes last a quarter of an hour.
pub(crate) const SIGN_IN_WITHIN: Duration = Duration::from_secs(30 * 60);

/// What the person types, as they do. Its end is their giving up.
pub(crate) type Answers = BoxStream<'static, String>;

/// Which sign-in the helper is to get (`agent::sign_in::From`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum From {
    Held,
    New,
    Either,
    Here,
}

pub(crate) fn failed(why: impl Into<String>) -> SignInProgramResponse {
    SignInProgramResponse {
        card: Some(ProgramSignInCard {
            state: Some(State::Failed(why.into())),
        }),
        sign_in: None,
    }
}

pub(crate) fn state_of(step: &SignInProgramResponse) -> Option<&State> {
    step.card.as_ref()?.state.as_ref()
}

/// Whether the sign-in ended with `step`.
pub(crate) fn is_last(step: &SignInProgramResponse) -> bool {
    matches!(
        state_of(step),
        Some(State::Done(_) | State::Failed(_) | State::Locked(_))
    )
}

fn done(sign_in: SharedSignIn) -> SignInProgramResponse {
    SignInProgramResponse {
        card: Some(ProgramSignInCard {
            state: Some(State::Done(true)),
        }),
        sign_in: Some(sign_in),
    }
}

/// The API keys in the environment `agent` is started with here, by variable.
fn keys_here(launch: &Launch, agent: &str) -> BTreeMap<String, String> {
    let program = launch.agents.iter().find(|program| program.id == agent);
    let environment = match program {
        Some(program) => program.environment(&launch.provider_env),
        None => launch.provider_env.clone(),
    };
    let own = program.map(|program| program.env.clone());
    keys::of_agent(agent, &own.unwrap_or_default(), |name| {
        let set = environment.get(name).cloned();
        set.or_else(|| std::env::var(name).ok())
    })
}

/// The sign-ins held and whether each still works, for a person to see.
pub fn sign_in_statuses(list: &List, now_ms: i64) -> Vec<ProgramSignInStatus> {
    held(list)
        .map(|(program, sign_in)| ProgramSignInStatus {
            program: program.to_owned(),
            ends_at_ms: sign_in.ends_at_ms,
            works: sign_in.ends_at_ms.is_none_or(|ends| ends > now_ms),
            renewed_by_host_id: sign_in.renewed_by_host_id,
            account: sign_in.account,
        })
        .collect()
}

fn held(list: &List) -> impl Iterator<Item = (&str, SharedSignIn)> {
    list.under(SIGN_IN)
        .filter_map(|(program, _, value)| Some((program, SharedSignIn::decode(value).ok()?)))
}

/// Which sign-in `program` is to get on a computer that has it. This
/// computer's own token for GitHub may be the very one that is shared, so
/// whoever signs in again is after another. Codex's is the only one that can
/// be renewed.
fn from(list: &List, program: &str) -> From {
    match program == GITHUB && held(list).any(|(held, _)| held == GITHUB) {
        true => From::New,
        false => From::Either,
    }
}

/// Codex's pass, where `sign_in` is one.
fn pass_of(sign_in: &SharedSignIn) -> Option<Pass> {
    match sign_in.sign_in.as_ref()? {
        SignIn::Pass(file) => Pass::read(file),
        _ => None,
    }
}

/// When `own` is next to renew Codex's pass; never when another computer
/// does, or none can.
fn renew_at_ms(list: &List, own: HostId) -> Option<i64> {
    let (_, sign_in) = held(list).find(|(program, _)| *program == CODEX)?;
    let ours = sign_in.renewed_by_host_id == own.as_bytes();
    let pass = pass_of(&sign_in).filter(|_| ours)?;
    Some(pass.renew_at_ms())
}

impl ProfileRuntime {
    /// Signs `program` in for every sandbox of the person's, on this device
    /// or a sandbox, and keeps what comes of it for all their devices.
    /// `with_key`: by the API key this device has for it.
    pub(crate) fn sign_in_for_sandboxes(
        self: &Arc<Self>,
        program: String,
        with_key: bool,
        answers: Answers,
    ) -> Result<EventStream<SignInProgramResponse>, wire::Error> {
        let launch = self.launch();
        let runs_it = launch.runs_programs && crate::programs::is_installed(&launch, &program);
        let steps: BoxStream<'static, _> = match program.as_str() {
            CLAUDE | CODEX | GITHUB | ANTIGRAVITY | GROK if !with_key => match runs_it {
                true => {
                    let from = self.shared().read(|list| from(list, &program));
                    self.run_sign_in(&program, from, true, answers).boxed()
                }
                false => {
                    let steps = self.sign_in_elsewhere(program.clone(), answers);
                    // Nobody renews what a sandbox signed in: it is gone.
                    return Ok(self.keeping(program, Vec::new(), steps.boxed()));
                }
            },
            agent => {
                let step = self.keys_of(agent)?;
                futures_util::stream::once(async { step }).boxed()
            }
        };
        Ok(self.keeping(program, self.host().as_bytes().to_vec(), steps))
    }

    /// Passes on each card of `steps`, keeping the sign-in that comes with
    /// the last before the person is told it is done.
    fn keeping(
        self: &Arc<Self>,
        program: String,
        renewed_by_host_id: Vec<u8>,
        steps: BoxStream<'static, SignInProgramResponse>,
    ) -> EventStream<SignInProgramResponse> {
        let shared = self.shared().clone();
        steps
            .map(move |mut step| {
                if let Some(mut sign_in) = step.sign_in.take() {
                    if program == CODEX && pass_of(&sign_in).is_some() {
                        sign_in.renewed_by_host_id.clone_from(&renewed_by_host_id);
                    }
                    if let Err(error) = keep(&shared, &program, &sign_in) {
                        step = failed(error.to_string());
                    }
                }
                Ok(step)
            })
            .boxed()
    }

    /// The API keys `agent` is started with here, kept as what it reads them
    /// from: Claude's and Codex's as their sign-in, any other's as the
    /// variables they are in.
    fn keys_of(&self, agent: &str) -> Result<SignInProgramResponse, wire::Error> {
        let launch = self.launch();
        let known = wire::agents::provider(agent).map(|known| known.name.to_owned());
        let added = launch.agents.iter().find(|program| program.id == agent);
        let name = known.or_else(|| added.map(|program| program.name.clone()));
        let name = name.ok_or_else(|| {
            wire_error(
                ErrorCode::NotFound,
                format!("this computer knows no agent called {agent}"),
            )
        })?;
        let mut keys = keys_here(&launch, agent);
        let sign_in = match agent {
            CLAUDE | CODEX => keys.pop_first().map(|(_, key)| SignIn::ApiKey(key)),
            _ => (!keys.is_empty()).then_some(SignIn::Variables(Variables { values: keys })),
        };
        Ok(match sign_in {
            Some(sign_in) => done(SharedSignIn {
                sign_in: Some(sign_in),
                ..Default::default()
            }),
            None => failed(format!("{name} has no API key here.")),
        })
    }

    /// The agents whose API keys were found here, and the variables they are
    /// in, for a person to say yes to.
    pub(crate) fn keys_found(&self) -> Vec<KeysHere> {
        let launch = self.launch();
        if !launch.runs_programs {
            return Vec::new();
        }
        let known = wire::agents::PROVIDERS.iter().map(|known| known.id);
        let added = launch.agents.iter().filter(|agent| !agent.built_in);
        let all = known.chain(added.map(|agent| agent.id.as_str()));
        let found = all.map(|agent| KeysHere {
            program: agent.to_owned(),
            variables: keys_here(&launch, agent).into_keys().collect(),
        });
        found.filter(|keys| !keys.variables.is_empty()).collect()
    }

    /// Runs the helper, passing it the person's answers. Its last step is
    /// done or failed. Dropping the stream ends it and what it started.
    /// `in_front`: the person is at this computer.
    pub(crate) fn run_sign_in(
        &self,
        program: &str,
        from: From,
        in_front: bool,
        answers: Answers,
    ) -> impl Stream<Item = SignInProgramResponse> + Send + use<> {
        let (steps, mut taken) = mpsc::channel(4);
        let helper = helper(&self.launch(), program, from, in_front);
        tokio::spawn(async move {
            tokio::select! {
                () = run_helper(helper, answers, &steps) => {}
                () = steps.closed() => {}
            }
        });
        futures_util::stream::poll_fn(move |cx| taken.poll_recv(cx))
    }

    /// Renews Codex's pass whenever it is due and this computer owns the
    /// sign-in, for as long as the profile runs.
    pub(crate) fn start_renewing(&self) -> JoinHandle<()> {
        let (runtime, shared) = (self.me(), self.shared().clone());
        let (own, clock) = (self.host(), self.clock().clone());
        tokio::spawn(async move {
            let mut changes = shared.changes();
            let mut not_before = i64::MIN;
            loop {
                changes.borrow_and_update();
                let due = shared.read(|list| renew_at_ms(list, own));
                let wake = async {
                    match due {
                        Some(due) => clock.sleep_until(due.max(not_before)).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    () = wake => {}
                    more = changes.changed() => match more {
                        Ok(()) => continue,
                        Err(_) => return,
                    }
                }
                let Some(me) = runtime.upgrade() else { return };
                not_before = clock.now_ms() + RENEW_AGAIN_MS;
                if let Err(why) = me.renew().await {
                    tracing::warn!(why, "Codex's pass for sandboxes was not renewed");
                }
            }
        })
    }

    /// Gets the shared pass's successor from this computer's Codex. Codex
    /// here may be signed in to something else by now, which its person never
    /// shared, so only the same account's pass takes the place of the old,
    /// and only while that is still the one shared.
    async fn renew(&self) -> Result<(), String> {
        let name = format!("{SIGN_IN}{CODEX}");
        let before = self
            .shared()
            .read(|list| list.get(&name).map(<[u8]>::to_vec))
            .ok_or("it is no longer shared")?;
        let old = SharedSignIn::decode(&*before)
            .ok()
            .and_then(|held| pass_of(&held));
        let old = old.ok_or("what is shared is no pass")?;
        let nothing = futures_util::stream::pending().boxed();
        let steps = self.run_sign_in(CODEX, From::Held, false, nothing);
        let last = tokio::time::timeout(RENEWAL, std::pin::pin!(steps).next())
            .await
            .map_err(|_| "Codex took too long".to_owned())?;
        let last = last.unwrap_or_else(|| failed("it said nothing"));
        match (last.sign_in, last.card.and_then(|card| card.state)) {
            (Some(mut sign_in), _) => {
                if pass_of(&sign_in).is_none_or(|new| new.account != old.account) {
                    return Err("Codex here is signed in to another account".to_owned());
                }
                sign_in.renewed_by_host_id = self.host().as_bytes().to_vec();
                let new = Some(sign_in.encode_to_vec());
                let renewed = self
                    .shared()
                    .set_when(&name, new, |list| list.get(&name) == Some(&before[..]));
                renewed.map(drop).map_err(|error| error.to_string())
            }
            (None, Some(State::Failed(why))) => Err(why),
            (None, _) => Err("it gave nothing".to_owned()),
        }
    }
}

fn keep(shared: &super::Shared, program: &str, sign_in: &SharedSignIn) -> Result<(), SharedError> {
    shared.set(&format!("{SIGN_IN}{program}"), sign_in.encode_to_vec())?;
    Ok(())
}

fn helper(launch: &Launch, program: &str, from: From, in_front: bool) -> tokio::process::Command {
    let (command, environment) = crate::programs::started_as(launch, program);
    let mut helper = tokio::process::Command::new(&launch.install_path);
    helper
        .args(["internal", "sign-in", program])
        .arg(format!("--command={command}"))
        .args(match from {
            From::Held => Some("--only-held"),
            From::New => Some("--only-new"),
            From::Here => Some("--here"),
            From::Either => None,
        })
        .args(in_front.then_some("--in-front"))
        .envs(&environment)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(false);
    if let Some(path) = os::paths::Lookup::new(&environment).refreshed_path() {
        helper.env("PATH", path);
    }
    os::process::own_group(&mut helper);
    helper
}

async fn run_helper(
    mut helper: tokio::process::Command,
    mut answers: Answers,
    steps: &mpsc::Sender<SignInProgramResponse>,
) {
    let mut child = match helper.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = steps.send(failed(format!("amux: {error}"))).await;
            return;
        }
    };
    let _running = Running(os::process::ProcessRef::of_child(&child).ok());
    let mut input = child.stdin.take().expect("stdin is piped");
    let mut output = child.stdout.take().expect("stdout is piped");
    let typed = async move {
        while let Some(answer) = answers.next().await {
            let line = format!("{}\n", answer.replace(['\r', '\n'], ""));
            if input.write_all(line.as_bytes()).await.is_err() || input.flush().await.is_err() {
                break;
            }
        }
        drop(input);
        std::future::pending::<()>().await
    };
    let said = async {
        while let Ok(Some(step)) = agent_dir::read_message(&mut output).await {
            let step: SignInProgramResponse = step;
            let last = is_last(&step);
            if steps.send(step).await.is_err() || last {
                return;
            }
        }
        let _ = steps.send(failed("The sign-in ended early.")).await;
    };
    tokio::select! {
        () = typed => {}
        () = said => {}
    }
}

#[cfg(test)]
mod tests {
    use sign_ins::pass;

    use super::*;

    const MAC: HostId = HostId::from_u128(1);
    const LAPTOP: HostId = HostId::from_u128(2);

    /// Only the computer whose Codex it is renews a pass, at its half.
    #[test]
    fn the_owning_computer_renews_a_pass_at_its_half() {
        let mut list = List::default();
        assert_eq!(renew_at_ms(&list, MAC), None);
        let pass = pass::file(&provider_fakes::sign_in::codex_pass(100, 300)).unwrap();
        for (sign_in, expected) in [
            (SignIn::Pass(pass), Some(200_000)),
            (SignIn::ApiKey("sk-proj-key".to_owned()), None),
        ] {
            let sign_in = SharedSignIn {
                sign_in: Some(sign_in),
                ends_at_ms: Some(300_000),
                renewed_by_host_id: MAC.as_bytes().to_vec(),
                account: Some("ada@example.com".to_owned()),
            };
            let value = Some(sign_in.encode_to_vec());
            let entry = list.change("sign-in/codex", value, 1, [1; 16]).unwrap();
            list.take("sign-in/codex".to_owned(), entry.unwrap());
            assert_eq!(renew_at_ms(&list, MAC), expected);
            assert_eq!(renew_at_ms(&list, LAPTOP), None);
        }
        let said = &sign_in_statuses(&list, 299_999)[0];
        assert!(said.works);
        assert_eq!(said.account.as_deref(), Some("ada@example.com"));
        assert!(!sign_in_statuses(&list, 300_000)[0].works);
    }
}
