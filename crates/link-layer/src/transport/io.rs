//! Common tonic IO wrapper for transports that do not need connect metadata.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tonic::transport::server::Connected;

use crate::HostId;

pub trait BoxedGrpcInner: AsyncRead + AsyncWrite + Send + Unpin + 'static {}

impl<T> BoxedGrpcInner for T where T: AsyncRead + AsyncWrite + Send + Unpin + 'static {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BoxedGrpcAuth {
    /// A paired host, authenticated by the TLS handshake inside the stream
    /// or by the direct link that carries it.
    Trusted { peer: HostId },
    PreTrustPairing {
        reachability: PreTrustPairingReachability,
        /// Whether asks are taken from where it comes from. One from
        /// anywhere else is let in only while a code is on show, and is
        /// answered only if it proves it holds the code.
        admitted: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreTrustPairingReachability {
    Cloud,
    /// Through a paired host forwarding for both.
    Forwarded,
    /// Dialled directly from this address. A host dials from the same QUIC
    /// endpoint it listens on, so the address it was seen at is where it
    /// can be dialled back.
    Direct(std::net::SocketAddr),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoxedGrpcConnectInfo {
    pub auth: BoxedGrpcAuth,
    /// Lowers the send priority of the link stream the connection rides,
    /// when it rides one: a service whose calls must give way to the
    /// others on the link (tunnels) says so as it answers.
    pub lower: Option<LowerPriority>,
}

/// The send priority a link stream that carries tunnels takes, below the
/// default (0) every other stream keeps: its bytes give way to calls and
/// chat when the link is busy.
pub const TUNNEL_PRIORITY: i32 = -1;

/// A handle that lowers a link stream's send priority to
/// [`TUNNEL_PRIORITY`], from its next write on.
#[derive(Clone, Debug)]
pub struct LowerPriority(pub(crate) std::sync::Arc<std::sync::atomic::AtomicI32>);

impl LowerPriority {
    /// From the stream's next write on, its bytes give way to other
    /// streams'.
    pub fn lower(&self) {
        self.0
            .store(TUNNEL_PRIORITY, std::sync::atomic::Ordering::Relaxed);
    }
}

// Two handles are equal when they lower the same stream.
impl PartialEq for LowerPriority {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LowerPriority {}

pub struct BoxedGrpcIo {
    inner: Box<dyn BoxedGrpcInner>,
    connect_info: BoxedGrpcConnectInfo,
}

impl BoxedGrpcIo {
    pub fn trusted<T>(inner: T, peer: HostId) -> Self
    where
        T: BoxedGrpcInner,
    {
        Self::new(inner, BoxedGrpcAuth::Trusted { peer })
    }

    /// A trusted connection on a link stream `lower` can give way.
    pub fn trusted_on_link<T>(inner: T, peer: HostId, lower: LowerPriority) -> Self
    where
        T: BoxedGrpcInner,
    {
        let mut io = Self::new(inner, BoxedGrpcAuth::Trusted { peer });
        io.connect_info.lower = Some(lower);
        io
    }

    pub fn pre_trust_pairing<T>(
        inner: T,
        reachability: PreTrustPairingReachability,
        admitted: bool,
    ) -> Self
    where
        T: BoxedGrpcInner,
    {
        Self::new(
            inner,
            BoxedGrpcAuth::PreTrustPairing {
                reachability,
                admitted,
            },
        )
    }

    fn new<T>(inner: T, auth: BoxedGrpcAuth) -> Self
    where
        T: BoxedGrpcInner,
    {
        Self {
            inner: Box::new(inner),
            connect_info: BoxedGrpcConnectInfo { auth, lower: None },
        }
    }
}

impl AsyncRead for BoxedGrpcIo {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for BoxedGrpcIo {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut *self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.inner).poll_shutdown(cx)
    }
}

impl Connected for BoxedGrpcIo {
    type ConnectInfo = BoxedGrpcConnectInfo;

    fn connect_info(&self) -> Self::ConnectInfo {
        self.connect_info.clone()
    }
}
