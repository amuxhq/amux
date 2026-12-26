//! The sign-ins sandboxes work with: getting one, keeping it for every
//! device of the person's, and renewing Codex's before it ends.
//!
//! A computer gives what its own programs are signed in with, or asks its
//! person for a new sign-in. A phone runs none of those programs, so a
//! sandbox runs them for it, and the person answers on the phone
//! ([`ProfileRuntime::sign_in_on`]). Either way the program runs in the
//! `amux internal sign-in` helper.

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::BoxStream;
use futures_util::{Stream, StreamExt as _};
use prost::Message as _;
use shared_values::List;
use sign_ins::pass::Pass;
use sign_ins::{CLAUDE, CODEX, GITHUB, keys};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tonic::Status;
use wire::program_sign_in_card::State;
use wire::sign_in_program_request::Step;
use wire::{
    ErrorCode, ProgramSignInCard, ProgramSignInStatus, SharedSignIn, SignInForSandboxesResponse,
    SignInProgramRequest, SignInProgramResponse,
};

use super::SharedError;
use crate::HostId;
use crate::grpc::{EventStream, wire_error};
use crate::offers::Running;
use crate::runtime::{Launch, ProfileRuntime};
use crate::serve::ServeError;

/// Where each program's sign-in is kept, by the program's name.
pub const SIGN_IN: &str = "sign-in/";

/// How long after a renewal that did not work, the computer being offline
/// or its Codex signed out, before the next is tried.
const RENEW_AGAIN_MS: i64 = 60 * 60 * 1000;
/// How long a renewal may take.
const RENEWAL: Duration = Duration::from_secs(90);

/// What the person types, as they do. Its end is their giving up.
pub(crate) type Answers = BoxStream<'static, String>;

/// Which sign-in the helper is to get (`agent::sign_in::From`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum From {
    Held,
    New,
    Either,
}

fn failed(why: impl Into<String>) -> SignInProgramResponse {
    SignInProgramResponse {
        card: Some(ProgramSignInCard {
            state: Some(State::Failed(why.into())),
        }),
        sign_in: None,
    }
}

fn done(sign_in: SharedSignIn) -> SignInProgramResponse {
    SignInProgramResponse {
        card: Some(ProgramSignInCard {
            state: Some(State::Done(true)),
        }),
        sign_in: Some(sign_in),
    }
}

/// The sign-ins held and whether each still works, for a person to see.
pub fn sign_in_statuses(list: &List, now_ms: i64) -> Vec<ProgramSignInStatus> {
    held(list)
        .map(|(program, sign_in)| ProgramSignInStatus {
            program: program.to_owned(),
            ends_at_ms: sign_in.ends_at_ms,
            works: sign_in.ends_at_ms.is_none_or(|ends| ends > now_ms),
            renewed_by_host_id: sign_in.renewed_by_host_id,
        })
        .collect()
}

fn held(list: &List) -> impl Iterator<Item = (&str, SharedSignIn)> {
    list.under(SIGN_IN)
        .filter_map(|(program, _, value)| Some((program, SharedSignIn::decode(value).ok()?)))
}

/// When `own` is next to renew Codex's pass; never when another computer
/// does, or none can.
fn renew_at_ms(list: &List, own: HostId) -> Option<i64> {
    let (_, sign_in) = held(list).find(|(program, _)| *program == CODEX)?;
    let ours = sign_in.renewed_by_host_id == own.as_bytes();
    let pass = Pass::read(&sign_in.secret).filter(|_| ours)?;
    Some(pass.renew_at_ms())
}

impl ProfileRuntime {
    /// Signs `program` in for every sandbox of the person's, on this
    /// computer, and keeps what comes of it for all their devices.
    pub(crate) fn sign_in_for_sandboxes(
        self: &Arc<Self>,
        program: String,
        answers: Answers,
    ) -> Result<EventStream<SignInForSandboxesResponse>, wire::Error> {
        if cfg!(any(target_os = "ios", target_os = "android")) {
            return Err(wire_error(
                ErrorCode::FailedPrecondition,
                "a phone signs programs in on a sandbox",
            ));
        }
        let steps: BoxStream<'static, _> = match program.as_str() {
            CLAUDE | CODEX | GITHUB => self.run_sign_in(&program, From::Either, answers).boxed(),
            agent => {
                let step = self.keys_of(agent)?;
                futures_util::stream::once(async { step }).boxed()
            }
        };
        Ok(self.keeping(program, self.host().as_bytes().to_vec(), steps))
    }

    /// Signs `program` in on `sandbox`, which this device controls, and keeps
    /// what comes of it for all the person's devices.
    pub async fn sign_in_on(
        self: &Arc<Self>,
        sandbox: HostId,
        program: String,
        answers: Answers,
    ) -> Result<EventStream<SignInForSandboxesResponse>, Status> {
        let stopped = || crate::grpc::status(ServeError::Stopped.to_wire());
        let edge = self.edge().ok_or_else(stopped)?;
        let channel = edge.channel(sandbox).await;
        let channel = channel.map_err(|error| Status::unavailable(error.to_string()))?;
        drop(edge);
        let begin = futures_util::stream::iter([Step::Program(program.clone())]);
        let asked = begin.chain(answers.map(Step::Typed));
        let asked = asked.map(|step| SignInProgramRequest { step: Some(step) });
        let steps = wire::sandbox_control_service_client(channel)
            .sign_in_program(asked)
            .await?
            .into_inner()
            .map(|step| step.unwrap_or_else(|status| failed(status.message())));
        // Nobody renews what a sandbox signed in: it keeps nothing of it.
        Ok(self.keeping(program, Vec::new(), steps.boxed()))
    }

    /// Signs `program` in here for the device that controls this sandbox,
    /// which keeps what comes of it. What the sandbox has of an earlier
    /// sign-in is no part of it.
    pub(crate) fn sign_in_as_sandbox(
        &self,
        program: &str,
        answers: Answers,
    ) -> EventStream<SignInProgramResponse> {
        self.run_sign_in(program, From::New, answers)
            .map(Ok)
            .boxed()
    }

    /// Passes on each card of `steps`, keeping the sign-in that comes with
    /// the last before the person is told it is done.
    fn keeping(
        self: &Arc<Self>,
        program: String,
        renewed_by_host_id: Vec<u8>,
        steps: BoxStream<'static, SignInProgramResponse>,
    ) -> EventStream<SignInForSandboxesResponse> {
        let shared = self.shared().clone();
        steps
            .map(move |mut step| {
                if let Some(mut sign_in) = step.sign_in.take() {
                    if program == CODEX && Pass::read(&sign_in.secret).is_some() {
                        sign_in.renewed_by_host_id.clone_from(&renewed_by_host_id);
                    }
                    if let Err(error) = keep(&shared, &program, &sign_in) {
                        step = failed(error.to_string());
                    }
                }
                Ok(SignInForSandboxesResponse { card: step.card })
            })
            .boxed()
    }

    /// The API keys the ACP agent `agent` is started with here.
    fn keys_of(&self, agent: &str) -> Result<SignInProgramResponse, wire::Error> {
        let launch = self.launch();
        let program = launch.agents.iter().find(|program| program.id == agent);
        let program = program.ok_or_else(|| {
            wire_error(
                ErrorCode::NotFound,
                format!("this computer knows no agent called {agent}"),
            )
        })?;
        let environment = program.environment(&launch.provider_env);
        let keys = keys::of_agent(agent, &program.env, |name| {
            let set = environment.get(name).cloned();
            set.or_else(|| std::env::var(name).ok())
        });
        Ok(match keys.is_empty() {
            true => failed(format!(
                "{} has no API key here. Sign in to it inside the sandbox.",
                program.name
            )),
            false => done(SharedSignIn {
                secret: keys::write(&keys),
                ..Default::default()
            }),
        })
    }

    /// Runs the helper, passing it the person's answers. Its last step is
    /// done or failed. Dropping the stream ends it and what it started.
    fn run_sign_in(
        &self,
        program: &str,
        from: From,
        answers: Answers,
    ) -> impl Stream<Item = SignInProgramResponse> + Send + use<> {
        let (steps, mut taken) = mpsc::channel(4);
        let helper = helper(&self.launch(), program, from);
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

    async fn renew(&self) -> Result<(), String> {
        let steps = self.run_sign_in(CODEX, From::Held, futures_util::stream::pending().boxed());
        let last = tokio::time::timeout(RENEWAL, std::pin::pin!(steps).next())
            .await
            .map_err(|_| "Codex took too long".to_owned())?;
        let last = last.unwrap_or_else(|| failed("it said nothing"));
        match (last.sign_in, last.card.and_then(|card| card.state)) {
            (Some(mut sign_in), _) => {
                sign_in.renewed_by_host_id = self.host().as_bytes().to_vec();
                keep(self.shared(), CODEX, &sign_in).map_err(|error| error.to_string())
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

fn helper(launch: &Launch, program: &str, from: From) -> tokio::process::Command {
    let command = match program {
        CLAUDE => &launch.claude_command,
        CODEX => &launch.codex_command,
        _ => "gh",
    };
    let mut helper = tokio::process::Command::new(&launch.install_path);
    helper
        .args(["internal", "sign-in", program])
        .arg(format!("--command={command}"))
        .args(match from {
            From::Held => Some("--only-held"),
            From::New => Some("--only-new"),
            From::Either => None,
        })
        .envs(&launch.provider_env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(false);
    if let Some(path) = os::paths::Lookup::new(&launch.provider_env).refreshed_path() {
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
            let state = step.card.as_ref().and_then(|card| card.state.as_ref());
            let last = matches!(state, Some(State::Done(_) | State::Failed(_)));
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
    use super::*;

    const MAC: HostId = HostId::from_u128(1);
    const LAPTOP: HostId = HostId::from_u128(2);

    /// Only the computer whose Codex it is renews a pass, at its half.
    #[test]
    fn the_owning_computer_renews_a_pass_at_its_half() {
        let mut list = List::default();
        assert_eq!(renew_at_ms(&list, MAC), None);
        for (secret, expected) in [
            (provider_fakes::sign_in::codex_pass(100, 300), Some(200_000)),
            ("sk-proj-key".to_owned(), None),
        ] {
            let sign_in = SharedSignIn {
                secret,
                ends_at_ms: Some(300_000),
                renewed_by_host_id: MAC.as_bytes().to_vec(),
            };
            let value = Some(sign_in.encode_to_vec());
            let entry = list.change("sign-in/codex", value, 1, [1; 16]).unwrap();
            list.take("sign-in/codex".to_owned(), entry.unwrap());
            assert_eq!(renew_at_ms(&list, MAC), expected);
            assert_eq!(renew_at_ms(&list, LAPTOP), None);
        }
        assert!(sign_in_statuses(&list, 299_999)[0].works);
        assert!(!sign_in_statuses(&list, 300_000)[0].works);
    }
}
