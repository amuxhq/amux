//! Calls in flight, and the handles that hold them.
//!
//! A call lives as long as its handle. Dropping the handle of a read or a
//! stream cancels it. A change has no such way out: the host may have made
//! it, so its handle is held until it lands or is handed over, and a change
//! nobody holds is reported.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Weak};

use super::app::Output;
use super::calls::{Carried, Kind, Request, Response};
use super::cx::Cx;
use super::failure::Failure;
use super::{ChatId, ProfileId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CallId(pub u64);

/// Where a call goes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Address {
    Installation,
    Profile(ProfileId),
    /// A host, by its id, as this profile reaches it.
    Host(ProfileId, Vec<u8>),
}

/// Runs when a change nobody is waiting for any more lands.
type Then = Box<dyn FnOnce(Result<Response, Failure>, &mut Cx<'_>) + Send>;

/// Whose a call is: what its answer can move. A chat is settled again
/// when one of its own calls hears something, and every chat when a call
/// of anybody else's does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Owner {
    #[default]
    Anybody,
    Chat(ChatId),
    /// What [`super::told::Told`] hears on it, it says itself what moved.
    Told,
}

struct Open {
    kind: Kind,
    owner: Owner,
    /// Gone once the last handle is.
    held: Weak<CallId>,
    what: What,
}

enum What {
    Ask(Option<Result<Response, Failure>>),
    Change {
        landed: Option<Result<Response, Failure>>,
        then: Option<Then>,
    },
    Stream {
        said: VecDeque<Response>,
        ended: Option<Option<Failure>>,
    },
}

/// Every call that has not been taken or let go.
#[derive(Default)]
pub struct Flight {
    last: u64,
    open: BTreeMap<CallId, Open>,
    out: Vec<Output>,
    unheld: Option<Kind>,
    /// Whose the calls made now are.
    owner: Owner,
}

impl Flight {
    pub(super) fn drain(&mut self) -> impl Iterator<Item = Output> + '_ {
        self.out.drain(..)
    }

    pub(super) fn push(&mut self, output: Output) {
        self.out.push(output);
    }

    fn start(&mut self, to: Address, request: Request, what: What) -> Arc<CallId> {
        self.last += 1;
        let call = CallId(self.last);
        let held = Arc::new(call);
        let kind = request.kind();
        self.out.push(match what {
            What::Stream { .. } => Output::Open { call, to, request },
            _ => Output::Call { call, to, request },
        });
        let open = Open {
            kind,
            owner: self.owner.clone(),
            held: Arc::downgrade(&held),
            what,
        };
        self.open.insert(call, open);
        held
    }

    /// The calls made until this is called again are `owner`'s. Returns
    /// whose they were.
    pub(super) fn owned_by(&mut self, owner: Owner) -> Owner {
        std::mem::replace(&mut self.owner, owner)
    }

    /// Whose the call is, while it is open.
    pub(super) fn owner_of(&self, call: CallId) -> Option<&Owner> {
        self.open.get(&call).map(|open| &open.owner)
    }

    pub(super) fn ask<R: Carried>(&mut self, to: Address, request: R) -> Asked<R::Answer> {
        Asked {
            id: self.start(to, request.request(), What::Ask(None)),
            read: R::answer,
        }
    }

    pub(super) fn change<R: Carried>(&mut self, to: Address, request: R) -> Outcome<R::Answer> {
        let what = What::Change {
            landed: None,
            then: None,
        };
        Outcome {
            id: self.start(to, request.request(), what),
            read: R::answer,
        }
    }

    pub(super) fn listen<R: Carried>(&mut self, to: Address, request: R) -> Listening<R::Answer> {
        let what = What::Stream {
            said: VecDeque::new(),
            ended: None,
        };
        Listening {
            id: self.start(to, request.request(), what),
            read: R::answer,
        }
    }

    /// A stream whose messages are told apart by whoever hears them.
    pub(super) fn listen_to_any(&mut self, to: Address, request: Request) -> Listening<Response> {
        let what = What::Stream {
            said: VecDeque::new(),
            ended: None,
        };
        Listening {
            id: self.start(to, request, what),
            read: Some,
        }
    }

    pub(super) fn converse<R: Carried>(&mut self, to: Address, first: R) -> Talking<R> {
        Talking {
            from: self.listen(to, first),
            to: std::marker::PhantomData,
        }
    }

    /// Files what came back. A call nobody has any more hears nothing.
    pub(super) fn answered(&mut self, call: CallId, result: Result<Response, Failure>) {
        match self.open.get_mut(&call).map(|open| &mut open.what) {
            Some(What::Ask(landed) | What::Change { landed, .. }) => *landed = Some(result),
            Some(What::Stream { ended, .. }) => *ended = Some(result.err()),
            None => {}
        }
    }

    pub(super) fn said(&mut self, call: CallId, event: Response) {
        if let Some(What::Stream { said, .. }) = self.open.get_mut(&call).map(|o| &mut o.what) {
            said.push_back(event);
        }
    }

    pub(super) fn ended(&mut self, call: CallId, why: Option<Failure>) {
        if let Some(What::Stream { ended, .. }) = self.open.get_mut(&call).map(|o| &mut o.what) {
            *ended = Some(why);
        }
    }

    fn landed(&mut self, call: CallId) -> Option<Result<Response, Failure>> {
        let landed = match &mut self.open.get_mut(&call)?.what {
            What::Ask(landed) | What::Change { landed, .. } => landed.take()?,
            What::Stream { .. } => return None,
        };
        self.open.remove(&call);
        Some(landed)
    }

    /// The handed-over changes that have landed, for the kit to run.
    pub(super) fn take_handed_over(&mut self) -> Vec<(Then, Result<Response, Failure>)> {
        let landed: Vec<CallId> = self
            .open
            .iter()
            .filter(|(_, open)| {
                matches!(
                    &open.what,
                    What::Change {
                        landed: Some(_),
                        then: Some(_)
                    }
                )
            })
            .map(|(call, _)| *call)
            .collect();
        landed
            .into_iter()
            .filter_map(|call| match self.open.remove(&call)?.what {
                What::Change {
                    landed: Some(result),
                    then: Some(then),
                } => Some((then, result)),
                _ => None,
            })
            .collect()
    }

    /// Lets go of every call whose handle is gone, cancelling the reads and
    /// streams among them.
    pub(super) fn sweep(&mut self) {
        let Flight {
            open, out, unheld, ..
        } = self;
        open.retain(|call, open| {
            if open.held.strong_count() > 0 {
                return true;
            }
            match &open.what {
                What::Change { then: Some(_), .. } => true,
                What::Change { .. } => {
                    unheld.get_or_insert(open.kind);
                    false
                }
                What::Ask(Some(_)) | What::Stream { ended: Some(_), .. } => false,
                What::Ask(None) | What::Stream { ended: None, .. } => {
                    out.push(Output::Cancel { call: *call });
                    false
                }
            }
        });
    }

    /// A change that was dropped with nobody to hear of it.
    pub(super) fn unheld(&self) -> Option<Kind> {
        self.unheld
    }

    /// Whether any change is still on its way.
    pub(super) fn changing(&self) -> bool {
        self.open
            .values()
            .any(|open| matches!(open.what, What::Change { landed: None, .. }))
    }
}

type Read<T> = fn(Response) -> Option<T>;

fn read<T>(read: Read<T>, landed: Result<Response, Failure>) -> Result<T, Failure> {
    read(landed?).ok_or_else(|| Failure::Unsure("another call's answer".to_owned()))
}

/// A change on its way. Hold it until it lands: whether the host made the
/// change is something somebody must hear.
#[must_use = "hold it until it lands, or hand it over"]
pub struct Outcome<T> {
    id: Arc<CallId>,
    read: Read<T>,
}

/// A read on its way. Dropping it cancels it.
#[must_use = "dropping it cancels the read"]
pub struct Asked<T> {
    id: Arc<CallId>,
    read: Read<T>,
}

/// A stream being heard. Dropping it ends it.
#[must_use = "dropping it ends the stream"]
pub struct Listening<T> {
    id: Arc<CallId>,
    read: Read<T>,
}

/// A stream each way. Dropping it ends it.
#[must_use = "dropping it ends the stream"]
pub struct Talking<R: Carried> {
    from: Listening<R::Answer>,
    to: std::marker::PhantomData<fn(R)>,
}

/// What lands once: an [`Outcome`] or an [`Asked`].
pub trait Landing<T> {
    /// What became of it, once it has.
    fn take(&mut self, flight: &mut Flight) -> Option<Result<T, Failure>>;
}

impl<T> Landing<T> for Outcome<T> {
    fn take(&mut self, flight: &mut Flight) -> Option<Result<T, Failure>> {
        flight
            .landed(*self.id)
            .map(|landed| read(self.read, landed))
    }
}

impl<T> Landing<T> for Asked<T> {
    fn take(&mut self, flight: &mut Flight) -> Option<Result<T, Failure>> {
        flight
            .landed(*self.id)
            .map(|landed| read(self.read, landed))
    }
}

impl<T: 'static> Outcome<T> {
    /// The holder is going away: `then` hears what became of it.
    pub(super) fn hand_over(
        self,
        flight: &mut Flight,
        then: impl FnOnce(Result<T, Failure>, &mut Cx<'_>) + Send + 'static,
    ) {
        let of = self.read;
        if let Some(Open {
            what: What::Change { then: slot, .. },
            ..
        }) = flight.open.get_mut(&*self.id)
        {
            *slot = Some(Box::new(move |landed, cx| then(read(of, landed), cx)));
        }
    }
}

impl<T> Listening<T> {
    /// The next message, in order.
    pub(super) fn next(&mut self, flight: &mut Flight) -> Option<T> {
        let open = flight.open.get_mut(&*self.id)?;
        let What::Stream { said, .. } = &mut open.what else {
            return None;
        };
        while let Some(event) = said.pop_front() {
            if let Some(event) = (self.read)(event) {
                return Some(event);
            }
        }
        None
    }

    /// How it ended, once every message before that was taken.
    pub(super) fn ended(&self, flight: &Flight) -> Option<Option<Failure>> {
        match &flight.open.get(&*self.id)?.what {
            What::Stream { said, ended } if said.is_empty() => ended.clone(),
            _ => None,
        }
    }
}

impl<R: Carried> Talking<R> {
    pub(super) fn say(&mut self, flight: &mut Flight, message: R) {
        let ended = match flight.open.get(&*self.from.id).map(|open| &open.what) {
            Some(What::Stream { ended, .. }) => ended.is_some(),
            _ => true,
        };
        if !ended {
            flight.push(Output::Write {
                call: *self.from.id,
                request: message.request(),
            });
        }
    }

    pub(super) fn from(&mut self) -> &mut Listening<R::Answer> {
        &mut self.from
    }
}

macro_rules! debug {
    ($($name:ident),*) => { $(
        impl<T> std::fmt::Debug for $name<T> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}({})", stringify!($name), self.id.0)
            }
        }
    )* };
}
debug!(Outcome, Asked, Listening);

impl<R: Carried> std::fmt::Debug for Talking<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Talking({})", self.from.id.0)
    }
}
