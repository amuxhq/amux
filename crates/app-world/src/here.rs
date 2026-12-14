//! A device as the code behind the daemon's services sees it.

use std::future::{Future, poll_fn};
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;

use daemon_core::payload::{CallError, ClientRequest, Response, Status};
use daemon_core::{AgentId, CallId, Input};
use futures_util::Stream;
use futures_util::stream::poll_fn as stream_of;
use node::create::Starts;
use node::handle::{Host, Roots};
use node::reach::Unreached;
use node::relay::Relays;
use node::{BlobError, CatalogueError, HostId, Launch, Picked, RelayError, Workspaces};
use store::{Sqlite, StoreError};
use uuid::Uuid;
use wire::{Refusal, SendInputResponse, ctl_frame};

use crate::Place;
use crate::inside::Inside;
use crate::shell::Shell;

/// How long an input waits for its agent to be connected, and then for its
/// verdict, as the node waits.
const CONNECT_PATIENCE_MS: i64 = 5_000;

#[derive(Clone)]
pub(crate) struct Here {
    pub(crate) place: Place,
    pub(crate) at: usize,
    pub(crate) shell: Rc<Shell>,
}

impl Here {
    pub(crate) fn new(place: Place, at: usize) -> Self {
        let shell = place.with(|inside| inside.devices[at].shell.clone());
        Self { place, at, shell }
    }

    /// Looks at the world, changing nothing another call waits for.
    pub(crate) fn look<R>(&self, f: impl FnOnce(&mut Inside) -> R) -> R {
        self.place.with(f)
    }

    /// Changes the world.
    pub(crate) fn act<R>(&self, f: impl FnOnce(&mut Inside) -> R) -> R {
        self.place.with(|inside| {
            let done = f(inside);
            inside.asked += 1;
            inside.heard_net();
            done
        })
    }

    /// Calls this device's core, for as long as what is returned is kept.
    fn calling(&self, request: ClientRequest) -> Calling {
        Calling {
            place: self.place,
            at: self.at,
            call: self.act(|inside| inside.net.client_call(self.at, request)),
        }
    }

    /// Everything this device's core answers `request`, as it comes.
    pub(crate) fn follow(
        &self,
        request: ClientRequest,
    ) -> impl Stream<Item = Result<Response, CallError>> + use<> {
        self.calling(request).said()
    }

    /// The device's core call `request` makes, and everything it answers.
    pub(crate) fn opens(
        &self,
        request: ClientRequest,
    ) -> (
        CallId,
        impl Stream<Item = Result<Response, CallError>> + use<>,
    ) {
        let calling = self.calling(request);
        (calling.call, calling.said())
    }

    /// Waits until `what` is there, or the clock reaches `until`.
    pub(crate) async fn waits<R>(
        &self,
        until: i64,
        what: impl Fn(&mut Inside) -> Option<R>,
    ) -> Option<R> {
        poll_fn(|_| {
            self.look(|inside| match what(inside) {
                Some(found) => Poll::Ready(Some(found)),
                None if inside.now() >= until => Poll::Ready(None),
                None => {
                    inside.sleeping.insert(until);
                    Poll::Pending
                }
            })
        })
        .await
    }

    /// What the device is made of moved, with nothing asked of its core.
    pub(crate) fn nudge(&self) {
        self.act(|_| ());
    }

    /// Changes the device's settings, and says what they are now.
    pub(crate) fn update_settings(
        &self,
        change: &wire::UpdateSettingsRequest,
    ) -> Result<wire::Settings, wire::Error> {
        let changed = self.shell.settings.update(change);
        changed.map_err(|error| error.to_wire())?;
        self.shell.changed();
        self.nudge();
        Ok(self.shell.wire_settings())
    }

    fn name(&self, host: HostId) -> String {
        self.look(|inside| {
            let device = inside
                .devices
                .iter()
                .find(|device| device.shell.id.0 == *host.as_bytes());
            device.map_or_else(
                || format!("host {host}"),
                |device| device.shell.name.clone(),
            )
        })
    }
}

/// A call of a device's core, let go when this is.
struct Calling {
    place: Place,
    at: usize,
    call: CallId,
}

impl Calling {
    /// Everything the core answers, as it comes, until it ends the call.
    fn said(self) -> impl Stream<Item = Result<Response, CallError>> + use<> {
        let mut said = std::collections::VecDeque::new();
        stream_of(move |_| {
            said.extend(self.heard());
            if let Some(response) = said.pop_front() {
                return Poll::Ready(Some(Ok(response)));
            }
            match self.ended() {
                None => Poll::Pending,
                Some(Status::Ok) => Poll::Ready(None),
                Some(Status::Failed(error)) => Poll::Ready(Some(Err(error))),
            }
        })
    }

    fn heard(&self) -> Vec<Response> {
        self.place
            .with(|inside| inside.net.hear_client(self.at, self.call))
    }

    fn ended(&self) -> Option<Status> {
        self.place.with(|inside| {
            let call = inside.net.client(self.at, self.call);
            call.expect("a call is there until it is let go")
                .ended()
                .cloned()
        })
    }
}

impl Drop for Calling {
    fn drop(&mut self) {
        // A world that is gone holds no call.
        self.place
            .if_there(|inside| inside.net.cancel_client(self.at, self.call));
    }
}

impl Host for Here {
    fn id(&self) -> HostId {
        Uuid::from_bytes(self.shell.id.0)
    }

    fn name_of(&self, host: HostId) -> String {
        self.name(host)
    }

    fn runs_agents(&self) -> bool {
        true
    }

    fn roots(&self) -> &Roots {
        &self.shell.roots
    }

    fn now_ms(&self) -> i64 {
        self.look(|inside| inside.now())
    }

    fn new_id(&self) -> Uuid {
        Uuid::from_bytes(self.look(|inside| inside.rng.bytes()))
    }

    async fn ask(&self, request: ClientRequest) -> Result<Option<Response>, CallError> {
        let calling = self.calling(request);
        let ended = poll_fn(|_| calling.ended().map_or(Poll::Pending, Poll::Ready)).await;
        match ended {
            Status::Ok => Ok(calling.heard().pop()),
            Status::Failed(error) => Err(error),
        }
    }

    async fn read<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Sqlite) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        self.look(|inside| inside.net.read_held(self.at, read))
    }
}

impl Relays for Here {
    async fn relay(
        &self,
        id: node::AgentId,
        input_id: Vec<u8>,
        of: ctl_frame::Of,
    ) -> Result<SendInputResponse, RelayError> {
        let agent = AgentId(id.into_bytes());
        let exited = || Ok(interpret::reply::rejected(Refusal::Exited));
        // None once the agent has no process.
        let connected = |inside: &mut Inside| match inside.net.process_of(agent) {
            None => Some(None),
            Some(p) => inside.net.processes()[p].conn.is_some().then_some(Some(p)),
        };
        let connect_by = self.now_ms() + CONNECT_PATIENCE_MS;
        let p = match self.waits(connect_by, connected).await {
            None => return Err(RelayError::Unavailable),
            Some(None) => return exited(),
            Some(Some(p)) => p,
        };
        let connection = self.look(|inside| inside.net.processes()[p].conn);
        self.act(|inside| inside.net.relay_frame(p, input_id.clone(), of))
            .expect("the process is connected");
        let patience = daemon_core::Settings::default().reply_patience_ms;
        let answer_by = self.now_ms() + patience as i64;
        let verdict = self.waits(answer_by, |inside| {
            if let Some(verdict) = inside.net.verdict(p, &input_id) {
                return Some(Some(verdict.clone()));
            }
            let process = &inside.net.processes()[p];
            let there = process.running && process.conn == connection;
            (!there).then_some(None)
        });
        let verdict = verdict.await.flatten();
        self.look(|inside| inside.net.forget_relayed(p, &input_id));
        verdict.ok_or(RelayError::Lost)
    }

    fn mark_exiting(&self, id: node::AgentId) {
        let agent = AgentId(id.into_bytes());
        self.act(|inside| inside.net.feed(self.at, Input::Exiting { agent }));
    }
}

impl node::blobs::Fetches for Here {
    fn fetch_blob(
        &self,
        owner: HostId,
        agent_id: &[u8],
        hash: &[u8],
    ) -> impl Future<Output = Result<Vec<u8>, BlobError>> {
        let request = ClientRequest::GetBlob(wire::GetBlobRequest {
            agent_id: agent_id.to_vec(),
            hash: hash.to_vec(),
        });
        async move {
            let there = self.look(|inside| {
                let devices = &inside.devices;
                let to = devices
                    .iter()
                    .position(|device| device.shell.id.0 == *owner.as_bytes());
                to.filter(|to| inside.connected(self.at, *to))
            });
            let Some(there) = there.map(|to| Here::new(self.place, to)) else {
                let error = Unreached::Unreachable.error(&self.name(owner));
                return Err(BlobError::Unreached(error));
            };
            let owners = |error: BlobError| BlobError::Owner(error.to_wire());
            match there
                .ask(request)
                .await
                .map_err(|error| owners(error.into()))?
            {
                Some(Response::Bytes(bytes)) => Ok(bytes),
                other => unreachable!("a blob read was answered with {other:?}"),
            }
        }
    }
}

impl Starts for Here {
    fn launch(&self) -> Launch {
        self.shell.launch()
    }

    fn offered(&self, provider: &str) -> Option<wire::Catalogue> {
        self.shell.offers.offered(provider)
    }

    async fn ask_offered(&self, provider: &str) -> Option<wire::Catalogue> {
        self.offered(provider)
    }

    fn may_continue(&self, provider: &str) -> bool {
        self.shell.offers.may_continue(provider)
    }

    async fn newest_outside_chat(
        &self,
        _provider: &str,
        _folder: &str,
    ) -> Result<Option<wire::OutsideChat>, CatalogueError> {
        // Nobody here has used a provider outside amux.
        Ok(None)
    }

    fn workspaces(&self) -> &Arc<Workspaces> {
        &self.shell.workspaces
    }

    async fn remember(&self, picked: Picked) {
        let kept = self.shell.settings.remember(&picked);
        if kept.expect("the settings are in memory").is_some() {
            self.shell.changed();
        }
    }
}
