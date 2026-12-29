//! Signing a program in here for the device that controls this sandbox, which
//! keeps what comes of it.
//!
//! It goes on without the call that began it: to answer, the person opens a
//! page in their phone's browser, and the phone closes its links as they
//! leave the app. The next call for the same program is told where it is.

use std::sync::Arc;

use futures_util::StreamExt as _;
use link_layer::trust::Role;
use sandbox_guest::programs;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use wire::program_sign_in_card::State;
use wire::{ErrorCode, SignInProgramResponse};

use super::Sandboxed;
use crate::HostId;
use crate::grpc::{EventStream, wire_error};
use crate::runtime::ProfileRuntime;
use crate::shared::sign_ins::{Answers, From, SIGN_IN_WITHIN, failed, is_last, state_of};

/// The sign-in under way here, or the last there was. What came of it is
/// nowhere else in the sandbox.
pub(super) struct Signing {
    program: String,
    /// The newest card, once there is one.
    card: watch::Receiver<Option<SignInProgramResponse>>,
    typed: mpsc::Sender<String>,
}

impl Signing {
    fn has_failed(&self) -> bool {
        let card = self.card.borrow();
        matches!(card.as_ref().and_then(state_of), Some(State::Failed(_)))
    }
}

impl ProfileRuntime {
    /// Signs `program` in here for every sandbox of the person's, as a sandbox
    /// is asked to by the device `from`.
    pub(crate) fn sign_in_for_controller(
        &self,
        from: HostId,
        program: &str,
        answers: Answers,
    ) -> Result<EventStream<SignInProgramResponse>, wire::Error> {
        match (self.sandboxed(), self.driver().role(from)) {
            (Some(sandboxed), Some(Role::Controller)) => sandboxed.sign_in(self, program, answers),
            _ => Err(wire_error(
                ErrorCode::PermissionDenied,
                "a program is signed in for sandboxes on the device in front of its person",
            )),
        }
    }
}

impl Sandboxed {
    /// Signs `program` in, or goes on with that where it is under way. What
    /// the sandbox has of an earlier sign-in is no part of it.
    fn sign_in(
        self: &Arc<Self>,
        runtime: &ProfileRuntime,
        program: &str,
        mut answers: Answers,
    ) -> Result<EventStream<SignInProgramResponse>, wire::Error> {
        let mut signing = self.signing.lock().unwrap();
        let goes_on = |held: &&Signing| held.program == program && !held.has_failed();
        let (card, typed) = match signing.as_ref().filter(goes_on) {
            Some(held) => (held.card.clone(), held.typed.clone()),
            None => {
                let begun = self.begin_sign_in(runtime, program)?;
                let one = (begun.card.clone(), begun.typed.clone());
                *signing = Some(begun);
                one
            }
        };
        drop(signing);
        // Ended with the call.
        let mut passing = JoinSet::new();
        passing.spawn(async move {
            while let Some(answer) = answers.next().await {
                if typed.send(answer).await.is_err() {
                    return;
                }
            }
        });
        let cards = futures_util::stream::unfold(Some((card, passing)), |call| async {
            let (mut card, passing) = call?;
            loop {
                card.changed().await.ok()?;
                let step = card.borrow_and_update().clone();
                if let Some(step) = step {
                    let call = (!is_last(&step)).then_some((card, passing));
                    return Some((Ok(step), call));
                }
            }
        });
        Ok(cards.boxed())
    }

    fn begin_sign_in(
        self: &Arc<Self>,
        runtime: &ProfileRuntime,
        program: &str,
    ) -> Result<Signing, wire::Error> {
        let awake = self.enter()?;
        let (typed, mut taken) = mpsc::channel(4);
        let answers = futures_util::stream::poll_fn(move |cx| taken.poll_recv(cx));
        let (said, card) = watch::channel(None);
        let (runtime, of) = (runtime.me(), program.to_owned());
        tokio::spawn(async move {
            let _awake = awake;
            let saying = async {
                let program = of.clone();
                let ready = os::task::aside(move || programs::ready(&program)).await;
                if let Ok(Err(why)) = ready {
                    said.send_replace(Some(failed(why)));
                    return;
                }
                let Some(runtime) = runtime.upgrade() else {
                    return;
                };
                let steps = runtime.run_sign_in(&of, From::New, answers.boxed());
                drop(runtime);
                let mut steps = std::pin::pin!(steps);
                while let Some(step) = steps.next().await {
                    said.send_replace(Some(step));
                }
            };
            if tokio::time::timeout(SIGN_IN_WITHIN, saying).await.is_err() {
                said.send_replace(Some(failed("Nobody finished signing in.")));
            }
        });
        Ok(Signing {
            program: program.to_owned(),
            card,
            typed,
        })
    }
}
