//! An app's calls on their way: to the host that answers them, through what
//! answers them there, and back.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use app_core::kit::{Address, CallId, Failure, NotSent, Request, Response};
use client::RpcError;
use futures_util::Stream;
use node::reach::Unreached;

use crate::Place;
use crate::answer::answer;
use crate::here::Here;
use crate::inside::{Device, Inside};

/// One call of one app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Key {
    pub(crate) app: usize,
    pub(crate) call: CallId,
}

/// What a host is answering, message by message.
pub(crate) type Answering = Pin<Box<dyn Stream<Item = Result<Response, wire::Error>>>>;

/// What an app has said since on a call that goes both ways, as the host that
/// answers it reads it.
pub(crate) type Written = Rc<RefCell<VecDeque<Request>>>;

/// How far a call has got.
pub(crate) enum Stage {
    /// Still on the device that made it.
    Leaving(Request),
    /// Being answered where it went.
    Answering(Answering),
    /// Over: what is left of it is on its way back.
    Over,
}

/// What comes back of a call.
pub(crate) enum Came {
    Said(Response),
    Ended(Option<Failure>),
}

pub(crate) struct Call {
    /// The device its app is on.
    pub(crate) from: usize,
    /// The device that answers it.
    pub(crate) to: usize,
    address: Address,
    pub(crate) stream: bool,
    pub(crate) stage: Stage,
    /// What the app wrote on it that has not left the device.
    pub(crate) writing: VecDeque<Request>,
    written: Written,
    pub(crate) coming: VecDeque<Came>,
}

/// Why a call went no further, where no host said so.
pub(crate) enum Failed {
    /// The device's own daemon is not there to ask.
    NoDaemon,
    /// The connection to the device's own daemon broke under it.
    Broke,
    /// There is no link to the host it is for, by its name.
    Unreachable(String),
    /// The link broke under it.
    Uncertain(String),
}

impl Call {
    pub(crate) fn new(
        devices: &[Device],
        from: usize,
        address: Address,
        request: Request,
        stream: bool,
    ) -> Self {
        let own = devices[from].profile();
        let to = match &address {
            Address::Installation => from,
            Address::Profile(profile) => {
                assert_eq!(
                    *profile, own,
                    "a call names a profile its device has not got"
                );
                from
            }
            Address::Host(profile, host) => {
                assert_eq!(
                    *profile, own,
                    "a call names a profile its device has not got"
                );
                let at = devices
                    .iter()
                    .position(|device| device.id.0[..] == host[..]);
                at.expect("a call goes to a host there is")
            }
        };
        Self {
            from,
            to,
            address,
            stream,
            stage: Stage::Leaving(request),
            writing: VecDeque::new(),
            written: Written::default(),
            coming: VecDeque::new(),
        }
    }

    /// Ends the call for `why`. What its host had answered and the app not
    /// heard is lost with it. Returns what was answering it.
    pub(crate) fn fail(&mut self, why: Failed) -> Stage {
        let failure = match why {
            Failed::NoDaemon => Failure::NotSent(NotSent::Unreachable),
            Failed::Broke => Failure::Unsure("the connection to the daemon broke".to_owned()),
            Failed::Unreachable(name) => self.reads(Unreached::Unreachable.error(&name)),
            Failed::Uncertain(name) => self.reads(node::reach::uncertain(&name)),
        };
        self.coming.clear();
        self.coming.push_back(Came::Ended(Some(failure)));
        std::mem::replace(&mut self.stage, Stage::Over)
    }

    /// A host's error as the app that called reads it: through the status
    /// it travels as, and the client library's reading of that.
    fn reads(&self, error: wire::Error) -> Failure {
        let error = RpcError::from(node::status(error));
        let refused = |error| match error {
            RpcError::Refused(error) => Failure::Refused(error),
            RpcError::Transport(words) => Failure::Unsure(words),
        };
        // How a pairing ended is the answer, whatever code it shares.
        if error.pairing().is_some() {
            return refused(error);
        }
        let carried = matches!(self.address, Address::Host(..));
        match error.not_sent() {
            // Only a host a call was carried to can have stopped trusting
            // this one; the device's own daemon says the same of an account.
            Some(client::NotSent::Revoked) if carried => {
                Failure::NotSent(NotSent::Revoked(error.to_string()))
            }
            Some(client::NotSent::Lapsed) => Failure::NotSent(NotSent::Lapsed(error.to_string())),
            Some(client::NotSent::Unreachable) => Failure::NotSent(NotSent::Unreachable),
            _ if error.uncertain() => Failure::Unsure(error.to_string()),
            _ => refused(error),
        }
    }

    /// Takes the next of what its host answers.
    fn came(&mut self, next: Poll<Option<Result<Response, wire::Error>>>) -> After {
        let came = match next {
            Poll::Pending => return After::Waits,
            Poll::Ready(Some(Ok(said))) => Came::Said(said),
            Poll::Ready(Some(Err(error))) => Came::Ended(Some(self.reads(error))),
            Poll::Ready(None) => Came::Ended(None),
        };
        let over = matches!(came, Came::Ended(_)) || !self.stream;
        self.coming.push_back(came);
        if over { After::Over } else { After::GoesOn }
    }
}

/// How a host stands with a call it has just worked on.
enum After {
    GoesOn,
    Waits,
    Over,
}

impl Inside {
    /// Ends every call that `lost` says what carried it broke for, and that
    /// had left the device it was made on.
    pub(crate) fn lose_calls(&mut self, lost: impl Fn(&Call) -> bool) -> Vec<Stage> {
        let devices = &self.devices;
        self.calls
            .values_mut()
            .filter(|call| lost(call) && !matches!(call.stage, Stage::Leaving(_)))
            .map(|call| {
                let here = call.from == call.to;
                call.fail(match here {
                    true => Failed::Broke,
                    false => Failed::Uncertain(devices[call.to].name.clone()),
                })
            })
            .collect()
    }
}

impl Call {
    /// The next thing the app wrote reaches the host.
    pub(crate) fn write(&mut self) {
        let next = self.writing.pop_front();
        self.written.borrow_mut().extend(next);
    }
}

impl Place {
    /// The call leaves its device and is heard by the host it is for.
    pub(crate) fn arrive(self, key: Key) {
        let arriving = self.with(|inside| {
            let call = &inside.calls[&key];
            let (from, to) = (call.from, call.to);
            let refused = match () {
                () if !inside.net.is_up(from) => Some(Failed::NoDaemon),
                () if from != to && !inside.connected(from, to) => {
                    Some(Failed::Unreachable(inside.devices[to].name.clone()))
                }
                () => None,
            };
            let call = inside.calls.get_mut(&key).expect("the call is there");
            match refused {
                Some(why) => {
                    call.fail(why);
                    None
                }
                None => match std::mem::replace(&mut call.stage, Stage::Over) {
                    Stage::Leaving(request) => {
                        let roots = inside.devices[to].roots.clone();
                        Some((Here::new(self, to, roots), request, call.written.clone()))
                    }
                    _ => unreachable!("a call arrives once"),
                },
            }
        });
        if let Some((here, request, written)) = arriving {
            let answering = answer(here, request, written);
            self.with(|inside| {
                let call = inside.calls.get_mut(&key).expect("the call is there");
                call.stage = Stage::Answering(answering);
            });
        }
    }

    /// Lets the hosts go on with everything they are answering, until each
    /// call waits for something or is done.
    pub(crate) fn work(self) {
        loop {
            let (keys, before) = self.with(|inside| {
                let keys: Vec<Key> = inside
                    .calls
                    .iter()
                    .filter(|(_, call)| matches!(call.stage, Stage::Answering(_)))
                    .map(|(key, _)| *key)
                    .collect();
                (keys, inside.asked)
            });
            for key in keys {
                self.work_on(key);
            }
            // One call's work may be what another waits for.
            if self.with(|inside| inside.asked) == before {
                return;
            }
        }
    }

    fn work_on(self, key: Key) {
        // Taken out while it works, as it asks the world for things.
        let taken = self.with(|inside| {
            let stage = &mut inside.calls.get_mut(&key).expect("the call is there").stage;
            std::mem::replace(stage, Stage::Over)
        });
        let Stage::Answering(mut answering) = taken else {
            unreachable!("only a call being answered is worked on");
        };
        loop {
            let next = answering
                .as_mut()
                .poll_next(&mut Context::from_waker(Waker::noop()));
            let after = self.with(|inside| {
                inside
                    .calls
                    .get_mut(&key)
                    .expect("the call is there")
                    .came(next)
            });
            match after {
                After::GoesOn => {}
                After::Over => return,
                After::Waits => break,
            }
        }
        self.with(|inside| {
            let call = inside.calls.get_mut(&key).expect("the call is there");
            call.stage = Stage::Answering(answering);
        });
    }
}
