//! The profile's core, as its links and channels reach it.

use async_trait::async_trait;
use daemon_core::{ChannelId, Input, payload};

use crate::HostId;
use crate::routing::LinkId;

/// What a link or channel tells its profile's core, and asks it. The daemon
/// implements it holding the profile weakly: a link outliving its profile
/// reports to nobody, and is told nothing is pinned.
#[async_trait]
pub trait ProfileCore: Send + Sync + 'static {
    /// Reports what a link or channel did, without waiting.
    fn report(&self, input: Input);

    /// Tells the core a link resuming with a ticket came up, and waits for
    /// whether it takes the identity the ticket names.
    async fn resumed(&self, up: Input) -> bool;

    /// Whether `peer` is paired, as the core last published its trust for
    /// the handshakes to read.
    fn trusts(&self, peer: HostId) -> bool;

    /// Whether the core pins `key` for `peer`.
    async fn pins(&self, peer: HostId, key: Vec<u8>) -> bool;

    /// Asks the core for a channel to `peer` over `link`: the id to open
    /// it under, or why it is not opened.
    async fn want_channel(
        &self,
        link: LinkId,
        peer: HostId,
    ) -> Result<ChannelId, payload::ChannelError>;

    /// A link to the paired `peer` came up: the profile's sign-in offers
    /// learn where frames to it go and whether it says it is signed in.
    fn sign_in_link_up(
        &self,
        peer: HostId,
        signed_in: bool,
        out: tokio::sync::mpsc::Sender<wire::LinkMessage>,
    );

    /// A sign-in frame the paired `peer` sent.
    fn sign_in_frame(&self, peer: HostId, body: wire::link_message::Body);

    /// The channel closed, or never opened.
    fn closed(&self, channel: ChannelId) {
        self.report(Input::ChannelClosed { channel });
    }
}
