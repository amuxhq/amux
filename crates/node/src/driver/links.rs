//! The profile's core, as its links and channels reach it.

use std::sync::Weak;

use daemon_core::{ChannelId, Input, payload};
use link_layer::routing::{LinkId, core_host};
use link_layer::{LinkEvent, ProfileCore};

use crate::HostId;
use crate::runtime::ProfileRuntime;

/// What a link or channel tells its profile's core, and asks it
/// ([`ProfileCore`]), and what the edge asks it besides. Holds the profile
/// weakly: a link outliving it reports to nobody.
#[derive(Clone)]
pub(crate) struct CoreLinks(Weak<ProfileRuntime>);

impl CoreLinks {
    pub(crate) fn new(runtime: Weak<ProfileRuntime>) -> Self {
        Self(runtime)
    }

    /// Reports a daemon-core input directly from `node`, without waiting.
    pub(crate) fn report(&self, input: Input) {
        if let Some(runtime) = self.0.upgrade() {
            runtime.driver().report(input);
        }
    }

    /// Steps `input`, waiting until the core has: a look after it sees
    /// what it decided. Nothing while the profile is gone.
    pub(crate) async fn feed(&self, input: Input) {
        if let Some(runtime) = self.0.upgrade() {
            runtime.driver().feed(input).await;
        }
    }

    /// Tells the core a call needs a link to `host` now, and answers what
    /// the core then holds for it. Nothing while the profile is gone.
    pub(crate) async fn want(&self, host: daemon_core::HostId) -> Option<Wanted> {
        let runtime = self.0.upgrade()?;
        let driver = runtime.driver();
        driver.feed(Input::Wanted { host }).await;
        driver
            .look(move |daemon| Wanted {
                attempt: daemon.reach().attempt(host),
                revoked: daemon.revoked_by(host),
                expecting: daemon.reach().expecting(host),
            })
            .await
    }

    /// Looks at what the core decided, between its steps; nothing while the
    /// profile is gone.
    pub(crate) async fn look<T: Send + 'static>(
        &self,
        look: impl FnOnce(&daemon_core::Daemon) -> T + Send + 'static,
    ) -> Option<T> {
        let runtime = self.0.upgrade()?;
        runtime.driver().look(look).await
    }
}

fn link_event_to_input(event: LinkEvent) -> Input {
    match event {
        LinkEvent::LinkUp {
            link,
            peer,
            kind,
            lan,
            resumed,
        } => Input::LinkUp {
            link,
            peer,
            kind,
            lan,
            resumed,
        },
        LinkEvent::LinkDown { link, reason } => Input::LinkDown { link, reason },
        LinkEvent::LinkCarried { link, kind, lan } => Input::LinkCarried { link, kind, lan },
        LinkEvent::LinkControl { link, frame } => Input::LinkControl { link, frame },
        LinkEvent::Credential {
            link,
            expires_at_ms,
            fetched_at_ms,
        } => Input::Credential {
            link,
            expires_at_ms,
            fetched_at_ms,
        },
        LinkEvent::PeerRevoked { host } => Input::PeerRevoked { host },
        LinkEvent::ChannelAnswered { channel } => Input::ChannelAnswered { channel },
        LinkEvent::ChannelClosed { channel } => Input::ChannelClosed { channel },
    }
}

#[async_trait::async_trait]
impl ProfileCore for CoreLinks {
    fn report(&self, event: LinkEvent) {
        CoreLinks::report(self, link_event_to_input(event));
    }

    /// A profile gone takes nothing.
    async fn resumed(&self, up: LinkEvent) -> bool {
        let Some(runtime) = self.0.upgrade() else {
            return false;
        };
        runtime.driver().resumed(link_event_to_input(up)).await
    }

    /// A profile gone, or one with no edge, says nothing against it.
    fn trusts(&self, peer: HostId) -> bool {
        self.0
            .upgrade()
            .and_then(|runtime| runtime.edge())
            .is_none_or(|edge| edge.is_trusted(peer))
    }

    /// A profile gone pins nothing.
    async fn pins(&self, peer: HostId, key: Vec<u8>) -> bool {
        self.look(move |daemon| daemon.trust().pubkey_for_host(peer) == Some(key.as_slice()))
            .await
            .unwrap_or(false)
    }

    async fn want_channel(
        &self,
        link: LinkId,
        peer: HostId,
    ) -> Result<ChannelId, payload::ChannelError> {
        let Some(runtime) = self.0.upgrade() else {
            return Err(payload::ChannelError::NoLink);
        };
        runtime
            .driver()
            .want_channel(link.core(), core_host(peer))
            .await
    }

    fn sign_in_link_up(
        &self,
        peer: HostId,
        signed_in: bool,
        out: tokio::sync::mpsc::Sender<wire::LinkMessage>,
    ) {
        if let Some(edge) = self.0.upgrade().and_then(|runtime| runtime.edge()) {
            edge.offers().link_up(peer, signed_in, out);
        }
    }

    fn sign_in_frame(&self, peer: HostId, body: wire::link_message::Body) {
        if let Some(edge) = self.0.upgrade().and_then(|runtime| runtime.edge()) {
            edge.sign_in_frame(peer, body);
        }
    }
}

/// What the core holds for a host a call wants a link to.
pub(crate) struct Wanted {
    /// The attempt out to it, if one is.
    pub(crate) attempt: Option<daemon_core::AttemptId>,
    /// It refused this host as no longer trusted.
    pub(crate) revoked: bool,
    /// Its own dial to this host is expected, as a pairing's joiner's is.
    pub(crate) expecting: bool,
}
