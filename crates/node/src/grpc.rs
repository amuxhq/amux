//! What every gRPC server of a profile shares: errors as statuses, the
//! connections a local socket accepts, and serving an entry's services on
//! one: the profile's socket for clients, or an agent's tools socket for
//! its MCP server, where the socket is the caller's identity. What each
//! entry serves, and who it answers as, is the services' own (see
//! [`crate::api`]).
//!
//! A service holds the runtime weakly: a connection that outlives its
//! runtime (a restart in process, a deleted profile) is answered
//! unavailable, never kept alive.

use std::pin::Pin;
use std::sync::{Arc, Weak};
use std::task::{Context, Poll};

use agent_dir::local_socket::{LocalListener, LocalStream};
use futures_util::{Stream, StreamExt as _};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tonic::Status;
use wire::profile_admin_service_server::ProfileAdminServiceServer;

use crate::runtime::{AgentId, ProfileRuntime};

/// A settings change refused, as a gRPC status.
pub(crate) fn settings_status(error: crate::host_settings::SettingsError) -> Status {
    status(error.to_wire())
}

pub(crate) use link_layer::net_error::error as wire_error;
pub use link_layer::net_error::status;
pub use wire::SURFACE_HEADER;

/// The profile runtime a service answers for, while it runs.
pub(crate) fn upgrade(runtime: &Weak<ProfileRuntime>) -> Result<Arc<ProfileRuntime>, Status> {
    runtime
        .upgrade()
        .ok_or_else(|| Status::unavailable("the profile is no longer running"))
}

pub(crate) fn agent_id(bytes: &[u8]) -> Result<AgentId, Status> {
    crate::changes::named_agent(bytes).map_err(status)
}

pub(crate) type EventStream<T> = Pin<Box<dyn Stream<Item = Result<T, Status>> + Send>>;

/// `parts` as a call answers them, worked out on a task of their own up to
/// `ahead` of what the caller has read. The caller ending the call ends the
/// work.
pub(crate) fn streamed<T: Send + 'static>(
    mut parts: crate::handle::Parts<T>,
    ahead: usize,
) -> tonic::Response<EventStream<T>> {
    let (send, mut sent) = mpsc::channel(ahead);
    tokio::spawn(async move {
        loop {
            let part = tokio::select! {
                biased;
                () = send.closed() => return,
                part = parts.next() => part,
            };
            let Some(part) = part else { return };
            if send.send(part.map_err(status)).await.is_err() {
                return;
            }
        }
    });
    tonic::Response::new(Box::pin(futures_util::stream::poll_fn(move |cx| {
        sent.poll_recv(cx)
    })))
}

/// A connection accepted on a local socket, as tonic serves it.
pub(crate) struct Connection(LocalStream);

/// The process that made the connection a call came on, among the call's
/// extensions; none where the system doesn't say.
#[derive(Clone, Copy)]
pub(crate) struct CalledBy(pub Option<os::Pid>);

impl tonic::transport::server::Connected for Connection {
    type ConnectInfo = CalledBy;

    fn connect_info(&self) -> Self::ConnectInfo {
        CalledBy(self.0.process())
    }
}

impl AsyncRead for Connection {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for Connection {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

/// Every connection the listener accepts, for the listener's life: a
/// failed accept is logged and the next one tried, so one bad moment never
/// leaves the socket unserved.
pub(crate) fn incoming(
    listener: LocalListener,
) -> impl Stream<Item = std::io::Result<Connection>> + Send + 'static {
    futures_util::stream::unfold(listener, |mut listener| async move {
        loop {
            match listener.accept().await {
                Ok(stream) => return Some((Ok(Connection(stream)), listener)),
                Err(error) => {
                    tracing::warn!(socket = %listener.path().display(), %error, "accepting a connection failed");
                    tokio::time::sleep(ACCEPT_RETRY).await;
                }
            }
        }
    })
}

/// How long an accept loop waits after a failed accept before the next.
pub(crate) const ACCEPT_RETRY: std::time::Duration = std::time::Duration::from_millis(100);

/// Serves the services `entry` is served on a listener, with the profile's
/// administration on the profile's own socket, behind the entry's layer
/// (see [`crate::api::layer`]), until the task is aborted,
/// which drops the listener and removes its socket, and closes every
/// connection it accepted.
pub(crate) fn serve_client(
    listener: LocalListener,
    runtime: Weak<ProfileRuntime>,
    entry: crate::api::Entry,
    admin: Option<ProfileAdminServiceServer<crate::ProfileAdmin>>,
) -> JoinHandle<()> {
    let routes = crate::api::routes(&runtime, entry);
    tokio::spawn(async move {
        // The signal never fires; asking for graceful shutdown at all is
        // what ties each accepted connection to this future. Without it a
        // connection outlives the abort, and a client on it is answered
        // "no longer running" by a dead runtime instead of redialling the
        // socket, where a restarted runtime may already be listening.
        // A tunnel's upload nobody here reads holds back only itself, as on
        // the link (`wire::TUNNEL_CONNECTION_WINDOW`).
        let served = tonic::transport::Server::builder()
            .initial_connection_window_size(wire::TUNNEL_CONNECTION_WINDOW)
            .initial_stream_window_size(wire::TUNNEL_STREAM_WINDOW)
            .layer(crate::api::layer(&runtime, entry))
            .add_routes(routes.routes())
            .add_optional_service(admin)
            .serve_with_incoming_shutdown(incoming(listener), std::future::pending::<()>())
            .await;
        if let Err(error) = served {
            tracing::warn!(%error, "a client socket stopped serving");
        }
    })
}
