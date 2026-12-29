//! Signing a program in on a sandbox made for nothing else, for a person
//! whose device doesn't have it.
//!
//! The person leaves the app to answer, and a phone closes its links as they
//! do. The sandbox carries on by itself, so this device asks it again until
//! it has the last card. The sandbox is deleted then, or when the person
//! gives up.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{Stream, StreamExt as _};
use link_layer::net_error::from_status;
use tokio::sync::mpsc;
use tonic::Status;
use wire::sign_in_program_request::{Begin, Step};
use wire::{
    ErrorCode, SandboxConfig, SandboxProviderStatus, SandboxPurpose, SandboxTrouble, SharedSandbox,
    SignInFor, SignInProgramRequest, SignInProgramResponse, SubscribeSandboxesResponse,
};

use super::family::by_its_person;
use super::{Runtime, Unit, awake};
use crate::HostId;
use crate::grpc::{EventStream, wire_error};
use crate::runtime::ProfileRuntime;
use crate::shared::sign_ins::{Answers, SIGN_IN_WITHIN, failed, is_last};

/// How long the sandbox has to start before the person is told why it has
/// not.
const UP_WITHIN: Duration = Duration::from_secs(5 * 60);
/// How long before a sandbox that could not be asked is asked again.
const AGAIN: Duration = Duration::from_secs(1);

impl ProfileRuntime {
    /// Signs `program` in on a sandbox of its own.
    pub(crate) fn sign_in_elsewhere(
        &self,
        program: String,
        answers: Answers,
    ) -> impl Stream<Item = SignInProgramResponse> + Send + use<> {
        let (cards, mut taken) = mpsc::channel(4);
        let (runtime, said) = (self.me(), self.follow_sandboxes());
        tokio::spawn(async move {
            let place = tokio::select! {
                place = place(said) => place,
                () = cards.closed() => return,
            };
            // Begun, it is seen through: one half made would be left behind.
            let made = match place {
                Ok(place) => makes(&runtime, place).await,
                Err(error) => Err(error),
            };
            let why = match made {
                Ok(id) => {
                    let signing = signs_in(&runtime, id, &program, answers, &cards);
                    let why = tokio::select! {
                        ended = tokio::time::timeout(SIGN_IN_WITHIN, signing) => match ended {
                            Ok(ended) => ended.err().map(|error| error.message),
                            Err(_) => Some("Nobody finished signing in.".to_owned()),
                        },
                        () = cards.closed() => None,
                    };
                    if let Some(me) = runtime.upgrade()
                        && let Err(error) = me.mark_deleted(id)
                    {
                        tracing::warn!(error = %error.message, sandbox = %id, "a sign-in's sandbox stays");
                    }
                    why
                }
                Err(error) => Some(error.message),
            };
            if let Some(why) = why {
                let _ = cards.send(failed(why)).await;
            }
        });
        futures_util::stream::poll_fn(move |cx| taken.poll_recv(cx))
    }
}

fn stopping() -> wire::Error {
    wire_error(ErrorCode::Unavailable, "amux is stopping")
}

/// How far an account is from starting a sandbox now; none where nothing
/// is to be asked of it. One in trouble that only its person can end is
/// tried all the same where there is no other: it says what the trouble is.
fn far(account: &SandboxProviderStatus) -> Option<u8> {
    use SandboxTrouble::*;
    match account.trouble() {
        Unspecified => Some(0),
        DeviceOffline => None,
        DeviceGettingReady => Some(2),
        SignIn | Plan | NeedsPro | Refused | NeverAnswered => Some(3),
        _ => Some(1),
    }
}

/// The account to make the sandbox on. Nothing is made while the only one
/// there could be is getting ready, which takes as long as a download, so
/// the time a sandbox has to start is all its own.
async fn place(mut said: EventStream<SubscribeSandboxesResponse>) -> Result<Vec<u8>, wire::Error> {
    while let Some(Ok(now)) = said.next().await {
        let places = now.providers.into_iter();
        let places = places.filter_map(|at| Some((far(&at)?, at)));
        let (_, nearest) = places.min_by_key(|(far, _)| *far).ok_or_else(|| {
            wire_error(
                ErrorCode::FailedPrecondition,
                "Connect a sandbox provider first: this device signs in on one of its machines.",
            )
        })?;
        if nearest.trouble() != SandboxTrouble::DeviceGettingReady {
            return Ok(nearest.sandbox_provider_id);
        }
    }
    Err(stopping())
}

/// A sandbox with no work and no chat, on the account `place`.
async fn makes(runtime: &Runtime, place: Vec<u8>) -> Result<HostId, wire::Error> {
    let me = runtime.upgrade().ok_or_else(stopping)?;
    let id = HostId::new_v4();
    let sandbox = SharedSandbox {
        sandbox_provider_id: place,
        purpose: SandboxPurpose::SignIn as i32,
        ..SharedSandbox::default()
    };
    me.make_sandbox(id, sandbox, None, SandboxConfig::default(), None)
        .await?;
    Ok(id)
}

/// Passes on every card of the sign-in, to the last.
async fn signs_in(
    runtime: &Runtime,
    id: HostId,
    program: &str,
    mut answers: Answers,
    cards: &mpsc::Sender<SignInProgramResponse>,
) -> Result<(), wire::Error> {
    let unit = taken_on(runtime, id).await?;
    let _wanted = unit.want();
    match tokio::time::timeout(UP_WITHIN, awake(runtime, id)).await {
        Ok(up) => drop(up?),
        Err(_) => {
            let said = unit.standing().borrow().said.clone();
            let why = match said.is_empty() {
                true => "The sandbox to sign in on did not start.".to_owned(),
                false => format!("The sandbox to sign in on did not start: {said}"),
            };
            return Err(wire_error(ErrorCode::Unavailable, why));
        }
    }
    loop {
        match follows(runtime, id, program, &mut answers, cards).await {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            // Refused in words is refused; a link that broke says none.
            Err(status) => match from_status(&status) {
                Some(error) if error.code() != ErrorCode::Unavailable => return Err(error),
                _ => tracing::debug!(%status, sandbox = %id, "a sign-in is asked for again"),
            },
        }
        tokio::time::sleep(AGAIN).await;
        drop(awake(runtime, id).await?);
    }
}

/// The sandbox `id`, once this device looks after it: a moment after it is
/// in the list.
async fn taken_on(runtime: &Runtime, id: HostId) -> Result<Arc<Unit>, wire::Error> {
    let me = runtime.upgrade().ok_or_else(stopping)?;
    let mut changes = me.sandboxes.known.subscribe();
    drop(me);
    loop {
        changes.borrow_and_update();
        let me = runtime.upgrade().ok_or_else(stopping)?;
        if let Some(unit) = me.sandboxes.get(id) {
            return Ok(unit);
        }
        drop(me);
        changes.changed().await.map_err(|_| stopping())?;
    }
}

/// Follows the sign-in from wherever it is; whether it is over.
async fn follows(
    runtime: &Runtime,
    id: HostId,
    program: &str,
    answers: &mut Answers,
    cards: &mpsc::Sender<SignInProgramResponse>,
) -> Result<bool, Status> {
    let Some(me) = runtime.upgrade() else {
        return Ok(true);
    };
    let channel = me.reach(id).await;
    let channel = channel.map_err(|_| Status::unavailable("it cannot be reached"))?;
    drop(me);
    let (says, mut said) = mpsc::channel(4);
    let asked = |step| SignInProgramRequest { step: Some(step) };
    let begin = Begin {
        program: program.to_owned(),
        what_for: SignInFor::Sandboxes as i32,
        with_key: false,
    };
    let _ = says.try_send(asked(Step::Begin(begin)));
    let said = futures_util::stream::poll_fn(move |cx| said.poll_recv(cx));
    let steps = wire::host_service_client(channel)
        .sign_in_program(by_its_person(said))
        .await?;
    let mut steps = steps.into_inner();
    loop {
        tokio::select! {
            step = steps.message() => {
                let Some(step) = step? else { return Ok(false) };
                let last = is_last(&step);
                if cards.send(step).await.is_err() || last {
                    return Ok(true);
                }
            }
            typed = answers.next() => {
                // Their end is the person giving up.
                let Some(typed) = typed else { return Ok(true) };
                // One lost with the link is asked for again by the card.
                let _ = says.send(asked(Step::Typed(typed))).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(providers: &[(u8, SandboxTrouble)]) -> SubscribeSandboxesResponse {
        let providers = providers.iter().map(|(id, trouble)| SandboxProviderStatus {
            sandbox_provider_id: vec![*id],
            trouble: *trouble as i32,
            ..SandboxProviderStatus::default()
        });
        SubscribeSandboxesResponse {
            providers: providers.collect(),
            ..SubscribeSandboxesResponse::default()
        }
    }

    /// Where a sign-in's sandbox is made, as `all` is said one after another.
    async fn chosen(all: Vec<SubscribeSandboxesResponse>) -> Result<Vec<u8>, String> {
        let said = futures_util::stream::iter(all.into_iter().map(Ok)).boxed();
        place(said).await.map_err(|error| error.message)
    }

    /// One that nothing but its person can put right is passed over, and one
    /// that is getting ready is waited for only where there is no other.
    #[tokio::test]
    async fn a_sign_in_is_made_where_a_sandbox_can_start() {
        use SandboxTrouble::*;
        let all = [
            (1, DeviceOffline),
            (2, Plan),
            (3, DeviceGettingReady),
            (4, Busy),
            (5, Unspecified),
        ];
        for (among, expected) in [(&all[..], 5), (&all[..4], 4), (&all[..2], 2)] {
            assert_eq!(chosen(vec![said(among)]).await, Ok(vec![expected]));
        }
        let ready = said(&[(2, Plan), (3, Unspecified)]);
        assert_eq!(chosen(vec![said(&all[..3]), ready]).await, Ok(vec![3]));
        let none = chosen(vec![said(&all[..1])]).await.unwrap_err();
        assert!(none.starts_with("Connect a sandbox provider"), "{none}");
    }
}
