//! An app that asks what a test tells it to, and shows what came back.

use app_core::kit::calls::Carried;
use app_core::kit::{
    Address, App, Broken, CallId, Failure, Handed, Input, Ms, Output, Request, Response, Seed,
};
use app_test::TestApp;
use app_world::{Machine, World};
use ui_state::AgentKey;

#[derive(Default)]
pub(crate) struct Probe {
    last: u64,
    heard: Vec<(CallId, Heard)>,
}

#[derive(Clone, Debug)]
pub(crate) enum Do {
    Ask(Address, Request),
    Follow(Address, Request),
    Write(CallId, Request),
    Stop(CallId),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Heard {
    Answer(Result<Response, Failure>),
    Event(Response),
    Ended(Option<Failure>),
}

/// What every call heard, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AllHeard(pub(crate) Vec<(CallId, Heard)>);

impl Handed for AllHeard {
    type Change = Self;
    type Copy = Self;

    fn since(&self, was: Option<&Self>) -> Vec<Self> {
        match was == Some(self) {
            true => Vec::new(),
            false => vec![self.clone()],
        }
    }

    fn apply(copy: Option<Self>, changes: Vec<Self>) -> Option<Self> {
        changes.into_iter().last().or(copy)
    }
}

impl App for Probe {
    type Config = ();
    type Intent = Do;
    type Screen = AllHeard;

    fn new(_: Seed, (): ()) -> Self {
        Self::default()
    }

    fn step(&mut self, _: Ms, input: Input<Do>, out: &mut Vec<Output>) {
        match input {
            Input::Intent(Do::Ask(to, request)) => {
                self.last += 1;
                let call = CallId(self.last);
                out.push(Output::Call { call, to, request });
            }
            Input::Intent(Do::Follow(to, request)) => {
                self.last += 1;
                let call = CallId(self.last);
                out.push(Output::Open { call, to, request });
            }
            Input::Intent(Do::Write(call, request)) => out.push(Output::Write { call, request }),
            Input::Intent(Do::Stop(call)) => out.push(Output::Cancel { call }),
            Input::Answer { call, result } => self.heard.push((call, Heard::Answer(result))),
            Input::Event { call, event } => self.heard.push((call, Heard::Event(event))),
            Input::Ended { call, why } => self.heard.push((call, Heard::Ended(why))),
            Input::Start
            | Input::Due
            | Input::Host(_)
            | Input::FileRead { .. }
            | Input::Kept { .. }
            | Input::Proxy { .. } => {}
        }
    }

    fn screen(&self) -> AllHeard {
        AllHeard(self.heard.clone())
    }

    fn check(&self) -> Result<(), Broken> {
        Ok(())
    }
}

/// How a device's own app names another device, or itself.
pub(crate) fn host(on: Machine, at: &AgentKey) -> Address {
    Address::Host(on.profile(), at.host.clone())
}

/// Asks, and lets everything that follows happen; what came back, if
/// anything has.
pub(crate) fn ask<R: Carried>(
    w: &mut World,
    app: &mut TestApp<Probe>,
    to: Address,
    request: R,
) -> Result<R::Answer, Failure> {
    let call = sends(app, to, request);
    w.settle();
    answer::<R>(app, call).expect("it was answered")
}

/// Asks, and nothing more.
pub(crate) fn sends<R: Carried>(app: &mut TestApp<Probe>, to: Address, request: R) -> CallId {
    let before = app.asked().len();
    app.press_stale(Do::Ask(to, request.request()));
    match &app.asked()[before..] {
        [Output::Call { call, .. }] => *call,
        other => panic!("one call was made: {other:?}"),
    }
}

pub(crate) fn answer<R: Carried>(
    app: &TestApp<Probe>,
    of: CallId,
) -> Option<Result<R::Answer, Failure>> {
    let AllHeard(heard) = app.screen();
    let mut answers = heard.iter().filter_map(|(call, heard)| match heard {
        Heard::Answer(result) if *call == of => Some(result.clone()),
        _ => None,
    });
    let answer = answers.next()?;
    assert!(answers.next().is_none(), "a call is answered once");
    Some(answer.map(|answer| R::answer(answer).expect("the answer is this call's")))
}

/// Opens a stream, and lets everything that follows happen.
pub(crate) fn follow<R: Carried>(
    w: &mut World,
    app: &mut TestApp<Probe>,
    to: Address,
    request: R,
) -> CallId {
    let before = app.asked().len();
    app.press_stale(Do::Follow(to, request.request()));
    let call = match &app.asked()[before..] {
        [Output::Open { call, .. }] => *call,
        other => panic!("one stream was opened: {other:?}"),
    };
    w.settle();
    call
}

/// What a stream has said so far.
pub(crate) fn events<R: Carried>(app: &TestApp<Probe>, of: CallId) -> Vec<R::Answer> {
    let AllHeard(heard) = app.screen();
    let said = heard.iter().filter_map(|(call, heard)| match heard {
        Heard::Event(event) if *call == of => Some(event.clone()),
        _ => None,
    });
    said.map(|event| R::answer(event).expect("the event is this stream's"))
        .collect()
}

/// How a stream ended, once it has.
pub(crate) fn ended(app: &TestApp<Probe>, of: CallId) -> Option<Heard> {
    let AllHeard(heard) = app.screen();
    let mut heard = heard.iter().rev();
    let last = heard.find(|(call, heard)| *call == of && matches!(heard, Heard::Ended(_)));
    last.map(|(_, heard)| heard.clone())
}

/// What a person sends an agent.
pub(crate) fn says(agent: &AgentKey, text: &str) -> wire::SendInputRequest {
    wire::SendInputRequest {
        agent_id: agent.agent.clone(),
        input: Some(models::net::prompt(text.as_bytes(), text)),
    }
}
