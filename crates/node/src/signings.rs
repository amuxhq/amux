//! Sign-ins that go on without the call that began them.
//!
//! To answer, the person opens a page in their phone's browser, and the phone
//! closes its links as they leave the app. The next call for the same program
//! is told where it is.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::StreamExt as _;
use futures_util::stream::BoxStream;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use wire::SignInProgramResponse;
use wire::program_sign_in_card::State;

use crate::grpc::EventStream;
use crate::shared::sign_ins::{Answers, From, SIGN_IN_WITHIN, failed, is_last, state_of};

/// Those under way and the last there was of each, by what is signed in and
/// for whom.
#[derive(Default)]
pub(crate) struct Signings(Mutex<HashMap<(From, String), Signing>>);

struct Signing {
    /// The newest card, once there is one. Never marked as seen here, so
    /// that each call sees it.
    card: watch::Receiver<Option<SignInProgramResponse>>,
    typed: mpsc::Sender<String>,
    /// Somebody was told that it is done.
    told: Arc<AtomicBool>,
}

impl Signing {
    /// Whether whoever asks now is asking for this one. What it made is kept
    /// for whoever comes back for it, as it is nowhere else; one that made
    /// nothing is over once somebody knows.
    fn goes_on(&self) -> bool {
        let card = self.card.borrow();
        match card.as_ref().and_then(state_of) {
            Some(State::Failed(_) | State::Locked(_)) => false,
            Some(State::Done(_)) => {
                let made = card.as_ref().is_some_and(|card| card.sign_in.is_some());
                made || !self.told.load(Ordering::Relaxed)
            }
            _ => true,
        }
    }
}

impl Signings {
    /// The cards of `program`'s sign-in: the one under way, or what `begin`
    /// begins with what the person types.
    pub(crate) fn follow(
        &self,
        from: From,
        program: &str,
        mut answers: Answers,
        begin: impl FnOnce(Answers) -> BoxStream<'static, SignInProgramResponse>,
    ) -> EventStream<SignInProgramResponse> {
        let key = (from, program.to_owned());
        let mut held = self.0.lock().unwrap();
        let signing = match held.remove(&key).filter(Signing::goes_on) {
            Some(signing) => signing,
            None => begun(begin),
        };
        let (card, typed) = (signing.card.clone(), signing.typed.clone());
        let told = signing.told.clone();
        held.insert(key, signing);
        drop(held);
        // Ended with the call.
        let mut passing = JoinSet::new();
        passing.spawn(async move {
            while let Some(answer) = answers.next().await {
                if typed.send(answer).await.is_err() {
                    return;
                }
            }
        });
        let call = Some((card, passing, told));
        let cards = futures_util::stream::unfold(call, |call| async {
            let (mut card, passing, told) = call?;
            loop {
                card.changed().await.ok()?;
                let step = card.borrow_and_update().clone();
                let Some(step) = step else { continue };
                let last = is_last(&step);
                told.fetch_or(last, Ordering::Relaxed);
                let call = (!last).then_some((card, passing, told));
                return Some((Ok(step), call));
            }
        });
        cards.boxed()
    }
}

fn begun(begin: impl FnOnce(Answers) -> BoxStream<'static, SignInProgramResponse>) -> Signing {
    let (typed, mut taken) = mpsc::channel(4);
    let answers = futures_util::stream::poll_fn(move |cx| taken.poll_recv(cx));
    let (said, card) = watch::channel(None);
    let mut steps = begin(answers.boxed());
    tokio::spawn(async move {
        let saying = async {
            while let Some(step) = steps.next().await {
                said.send_replace(Some(step));
            }
        };
        if tokio::time::timeout(SIGN_IN_WITHIN, saying).await.is_err() {
            said.send_replace(Some(failed("Nobody finished signing in.")));
        }
    });
    Signing {
        card,
        typed,
        told: Arc::default(),
    }
}
