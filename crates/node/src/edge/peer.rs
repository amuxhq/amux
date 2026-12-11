//! The services on the link streams whose handshake presented a trusted
//! key: the host services a paired host carries its people's and agents'
//! calls to, and the peer service its daemon asks for itself, behind the
//! link's entry layer, which settles who is calling.

use std::sync::Weak;

use futures_util::stream;
use link_layer::transport::BoxedGrpcIo;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::runtime::ProfileRuntime;

/// Serves what a link serves to paired hosts on `incoming`, until
/// shutdown.
pub(super) fn serve(
    runtime: Weak<ProfileRuntime>,
    incoming: mpsc::Receiver<BoxedGrpcIo>,
    shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    let incoming = stream::unfold(incoming, |mut incoming| async move {
        incoming
            .recv()
            .await
            .map(|io| (Ok::<_, std::io::Error>(io), incoming))
    });
    let routes = crate::api::routes(&runtime, crate::api::Entry::Link);
    tokio::spawn(async move {
        // Each link stream is a connection of its own, so these windows are
        // per stream of the link: a tunnelled upload nobody on this device
        // reads holds back only itself (`ChannelClass::Tunnels`), and the
        // other classes lose nothing by the larger shared window.
        let served = tonic::transport::Server::builder()
            .initial_connection_window_size(wire::experimental::TUNNEL_CONNECTION_WINDOW)
            .initial_stream_window_size(wire::experimental::TUNNEL_STREAM_WINDOW)
            .layer(crate::api::layer(&runtime, crate::api::Entry::Link))
            .add_routes(routes.routes())
            .serve_with_incoming_shutdown(incoming, super::wait_for(shutdown))
            .await;
        if let Err(error) = served {
            tracing::warn!(%error, "the services for paired hosts stopped");
        }
    })
}
