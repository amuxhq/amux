//! The tunnels experiment's calls: TCP connections to a port on a device's
//! own loopback, at that device, as `amux.experimental.Tunnels1` carries
//! them, and the listeners every front end is made of.
//!
//! One module, four front ends: `amux tunnel` joins stdin and stdout to
//! one [`Connection`]; `amux forward` accepts on a local port and
//! [`forward`]s each connection to one port on the device; `amux forward
//! --socks` and an app's preview accept SOCKS5 and [`socks`] each
//! connection to whatever it names. None of them checks a name: the device
//! decides what means itself, and its refusal is passed on.
//!
//! A device that does not run the experiment answers every call with an
//! [`RpcError`] whose code is `Unimplemented`.

use std::sync::Arc;

use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use wire::ErrorCode;
use wire::experimental::tunnel_connect_request::Of as Asked;
use wire::experimental::tunnel_connect_response::Of as Answered;
use wire::experimental::tunnels1_client::Tunnels1Client;
use wire::experimental::{TunnelConnectRequest, TunnelConnectResponse, TunnelOpen};

use crate::{Conn, RpcError, stub};

/// The most bytes one message carries, either way.
const PIECE: usize = 64 * 1024;

/// The most a tunnel's request encodes to: a piece and its framing.
const ENCODING_LIMIT: usize = PIECE + 1024;

/// The size of the message that resets a connection dropped before it
/// finished: past [`ENCODING_LIMIT`], so it never leaves.
const RESET: usize = ENCODING_LIMIT + 1;

/// Tunnels to one device.
#[derive(Clone)]
pub struct Tunnels {
    conn: Conn,
}

impl Tunnels {
    pub(crate) fn new(conn: Conn) -> Self {
        Self { conn }
    }

    /// A connection to `port` on the device, at `host` as the device reads
    /// it (`localhost`, a name under `.localhost`, a loopback address),
    /// once the device has made it.
    pub async fn connect(&self, host: &str, port: u16) -> Result<Connection, RpcError> {
        let origin = self.conn.origin();
        let mut stub = stub!(Tunnels1Client<Conn>, (self.conn.clone(), origin))
            .max_encoding_message_size(ENCODING_LIMIT);
        let (sending, outgoing) = mpsc::channel::<TunnelConnectRequest>(4);
        sending
            .send(TunnelConnectRequest {
                of: Some(Asked::Open(TunnelOpen {
                    host: host.to_owned(),
                    port: u32::from(port),
                })),
            })
            .await
            .map_err(|_| RpcError::Transport("the tunnel closed before it opened".into()))?;
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ended = finished.clone();
        // The request stream ends, the opener's FIN, only when the pump
        // says this side finished. A connection dropped any other way must
        // reach the device as a reset, never as a FIN it would pass on as an
        // orderly end; a request stream cannot fail, so it sends one message
        // past the stub's encoding limit, whose encoding fails, and a
        // request body that fails resets its HTTP/2 stream.
        let outgoing = futures_util::stream::unfold(outgoing, move |mut outgoing| {
            let ended = ended.clone();
            async move {
                match outgoing.recv().await {
                    Some(asked) => Some((asked, outgoing)),
                    None if ended.load(std::sync::atomic::Ordering::SeqCst) => None,
                    None => Some((
                        TunnelConnectRequest {
                            of: Some(Asked::Data(vec![0; RESET])),
                        },
                        outgoing,
                    )),
                }
            }
        });
        let mut answers = stub.connect(outgoing).await?.into_inner();
        match answers.message().await? {
            Some(TunnelConnectResponse {
                of: Some(Answered::Connected(_)),
            }) => Ok(Connection {
                sending,
                answers,
                finished,
            }),
            _ => Err(RpcError::Transport(
                "the device answered a tunnel without opening it".into(),
            )),
        }
    }
}

/// One TCP connection on a device, made.
pub struct Connection {
    sending: mpsc::Sender<TunnelConnectRequest>,
    answers: tonic::Streaming<TunnelConnectResponse>,
    /// Set as this side finishes in order, so the request stream ends.
    finished: Arc<std::sync::atomic::AtomicBool>,
}

/// How a pumped connection ended, when not in order.
#[derive(Debug, thiserror::Error)]
pub enum PumpError {
    /// The device's side reset, or the call failed under it.
    #[error("{0}")]
    Device(RpcError),
    /// This side's connection failed.
    #[error("{0}")]
    Local(std::io::Error),
}

impl Connection {
    /// Carries bytes both ways between `local` and the device's connection
    /// until both sides have finished, each side's end passed on as the
    /// other's: a local EOF ends the request stream, the device's
    /// `finished` shuts `local` down for writing. Either side failing is an
    /// error: the call is dropped, which the device reads as a reset, and a
    /// caller whose `local` can be reset resets it, so what arrived is
    /// never taken for the whole ([`Connection::pump_tcp`]).
    pub async fn pump<S>(self, local: S) -> Result<(), PumpError>
    where
        S: AsyncRead + AsyncWrite + Send,
    {
        let Connection {
            sending,
            mut answers,
            finished,
        } = self;
        let (mut reading, mut writing) = tokio::io::split(local);
        let upload = async move {
            let mut buffer = vec![0; PIECE];
            loop {
                let read = reading.read(&mut buffer).await.map_err(PumpError::Local)?;
                if read == 0 {
                    // Dropping the sender, once finished, ends the request
                    // stream: the FIN.
                    finished.store(true, std::sync::atomic::Ordering::SeqCst);
                    drop(sending);
                    return Ok(());
                }
                let data = TunnelConnectRequest {
                    of: Some(Asked::Data(buffer[..read].to_vec())),
                };
                if sending.send(data).await.is_err() {
                    // The call is over; its answers say how it ended.
                    return Ok(());
                }
            }
        };
        let download = async move {
            let mut whole = false;
            loop {
                match answers.message().await {
                    Ok(Some(TunnelConnectResponse {
                        of: Some(Answered::Data(data)),
                    })) => {
                        // A buffered writer such as stdout holds bytes until
                        // flushed, and the other side waits on them.
                        writing.write_all(&data).await.map_err(PumpError::Local)?;
                        writing.flush().await.map_err(PumpError::Local)?;
                    }
                    Ok(Some(TunnelConnectResponse {
                        of: Some(Answered::Finished(_)),
                    })) => {
                        whole = true;
                        let _ = writing.shutdown().await;
                    }
                    Ok(Some(_)) => {}
                    // The call ends once both sides have finished.
                    Ok(None) if whole => return Ok(()),
                    Ok(None) => {
                        return Err(PumpError::Device(RpcError::Transport(
                            "the tunnel closed before the device's side finished".into(),
                        )));
                    }
                    Err(status) => return Err(PumpError::Device(RpcError::from(status))),
                }
            }
        };
        let (upload, download) = (std::pin::pin!(upload), std::pin::pin!(download));
        match futures_util::future::select(upload, download).await {
            futures_util::future::Either::Left((Ok(()), download)) => download.await,
            futures_util::future::Either::Left((Err(error), _)) => Err(error),
            // The device ended the call: it had this side's FIN, or reset.
            futures_util::future::Either::Right((ended, _)) => ended,
        }
    }

    /// [`Connection::pump`] over an accepted TCP connection, until `ends`.
    /// A connection that did not end in order is reset, not closed: a
    /// browser takes a body that ends with its connection for a whole one.
    async fn pump_tcp(self, mut accepted: TcpStream, ends: &CancellationToken) {
        let in_order = tokio::select! {
            pumped = self.pump(&mut accepted) => pumped.is_ok(),
            () = ends.cancelled() => false,
        };
        if !in_order {
            let _ = accepted.set_zero_linger();
        }
    }
}

/// What one accepted connection asked for and how opening it went: what a
/// front end shows, and what a test reads as the proxy's log.
#[derive(Clone, Debug)]
pub struct Opened {
    /// The host as the connection named it.
    pub host: String,
    pub port: u16,
    /// Whether the device made the connection, or why not.
    pub outcome: Result<(), RpcError>,
}

/// Told of every connection a listener opens, as it opens.
pub type Observer = Arc<dyn Fn(Opened) + Send + Sync>;

/// What a listener tells of the connections it carries, each as it opens
/// and how many are open now, and what ends them.
#[derive(Clone)]
pub struct Watch {
    pub observe: Observer,
    /// Each counts the connections accepted and not yet ended, opening
    /// ones included: the listener's own count, and any a caller adds
    /// across listeners.
    pub live: Vec<Arc<std::sync::atomic::AtomicUsize>>,
    /// Ends every connection when cancelled. The listener stopping does
    /// not: a suspended app closes its listeners, and what is open then
    /// lasts as long as the links do.
    pub ends: CancellationToken,
}

impl Watch {
    /// A watch that only tells `observe`.
    pub fn new(observe: Observer) -> Self {
        Self {
            observe,
            live: Vec::new(),
            ends: CancellationToken::new(),
        }
    }

    /// Counts one connection live until the returned guard drops.
    fn carrying(&self) -> Live {
        for live in &self.live {
            live.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        Live(self.live.clone())
    }
}

/// One connection counted live while it is held.
struct Live(Vec<Arc<std::sync::atomic::AtomicUsize>>);

impl Drop for Live {
    fn drop(&mut self) {
        for live in &self.0 {
            live.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// Whether an accept failed for the connection alone, so the listener
/// carries on: anything else means the listening socket itself failed.
fn passing(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::WouldBlock
    )
}

/// Carries every connection `listener` accepts with `carry`, until the
/// listening socket fails, which it answers.
async fn accepting<C, F>(listener: TcpListener, watch: Watch, carry: C) -> std::io::Error
where
    C: Fn(TcpStream, Watch) -> F,
    F: Future<Output = ()> + Send + 'static,
{
    loop {
        let accepted = match listener.accept().await {
            Ok((accepted, _)) => accepted,
            Err(error) if passing(&error) => continue,
            Err(error) => return error,
        };
        let _ = accepted.set_nodelay(true);
        let live = watch.carrying();
        let carried = carry(accepted, watch.clone());
        tokio::spawn(async move {
            let _live = live;
            carried.await;
        });
    }
}

/// Forwards every connection `listener` accepts to `port` at `host` on
/// the device, until the listening socket fails, which it answers.
pub async fn forward(
    listener: TcpListener,
    tunnels: Tunnels,
    host: String,
    port: u16,
    watch: Watch,
) -> std::io::Error {
    accepting(listener, watch, |accepted, watch| {
        let (tunnels, host) = (tunnels.clone(), host.clone());
        async move {
            let (outcome, connection) = match tunnels.connect(&host, port).await {
                Ok(connection) => (Ok(()), Some(connection)),
                Err(error) => (Err(error), None),
            };
            (watch.observe)(Opened {
                host,
                port,
                outcome,
            });
            match connection {
                Some(connection) => connection.pump_tcp(accepted, &watch.ends).await,
                None => {
                    let _ = accepted.set_zero_linger();
                }
            }
        }
    })
    .await
}

/// Answers SOCKS5 on every connection `listener` accepts, opening each on
/// the device at the host and port it names, unchanged, until the
/// listening socket fails, which it answers.
pub async fn socks(listener: TcpListener, tunnels: Tunnels, watch: Watch) -> std::io::Error {
    accepting(listener, watch, |accepted, watch| {
        let tunnels = tunnels.clone();
        async move {
            let _ = socks_one(accepted, &tunnels, &watch).await;
        }
    })
    .await
}

/// SOCKS5's replies, by what the device said (RFC 1928, section 6).
mod reply {
    pub const SUCCEEDED: u8 = 0;
    pub const NOT_ALLOWED: u8 = 2;
    pub const HOST_UNREACHABLE: u8 = 4;
    pub const REFUSED: u8 = 5;
    pub const COMMAND_NOT_SUPPORTED: u8 = 7;
    pub const ADDRESS_NOT_SUPPORTED: u8 = 8;
}

/// The SOCKS5 reply for a connect the device refused.
fn reply_for(error: &RpcError) -> u8 {
    match error.code() {
        Some(ErrorCode::PermissionDenied) if error.reason().is_none() => reply::NOT_ALLOWED,
        Some(ErrorCode::FailedPrecondition) if error.reason().is_none() => reply::REFUSED,
        Some(ErrorCode::InvalidArgument) => reply::ADDRESS_NOT_SUPPORTED,
        _ => reply::HOST_UNREACHABLE,
    }
}

async fn socks_one(
    mut accepted: TcpStream,
    tunnels: &Tunnels,
    watch: &Watch,
) -> std::io::Result<()> {
    // The greeting: version 5 and the methods offered. Only "no
    // authentication" is answered; the listener is on loopback.
    let mut head = [0u8; 2];
    accepted.read_exact(&mut head).await?;
    if head[0] != 5 {
        return Ok(());
    }
    let mut methods = vec![0u8; usize::from(head[1])];
    accepted.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        accepted.write_all(&[5, 0xff]).await?;
        return Ok(());
    }
    accepted.write_all(&[5, 0]).await?;
    // The request: version, command, reserved, then the address.
    let mut request = [0u8; 4];
    accepted.read_exact(&mut request).await?;
    let host = match request[3] {
        1 => {
            let mut octets = [0u8; 4];
            accepted.read_exact(&mut octets).await?;
            std::net::Ipv4Addr::from(octets).to_string()
        }
        3 => {
            let mut length = [0u8; 1];
            accepted.read_exact(&mut length).await?;
            let mut name = vec![0u8; usize::from(length[0])];
            accepted.read_exact(&mut name).await?;
            String::from_utf8_lossy(&name).into_owned()
        }
        4 => {
            let mut octets = [0u8; 16];
            accepted.read_exact(&mut octets).await?;
            std::net::Ipv6Addr::from(octets).to_string()
        }
        _ => {
            return answer(&mut accepted, reply::ADDRESS_NOT_SUPPORTED).await;
        }
    };
    let mut port = [0u8; 2];
    accepted.read_exact(&mut port).await?;
    let port = u16::from_be_bytes(port);
    if request[1] != 1 {
        return answer(&mut accepted, reply::COMMAND_NOT_SUPPORTED).await;
    }
    match tunnels.connect(&host, port).await {
        Ok(connection) => {
            (watch.observe)(Opened {
                host,
                port,
                outcome: Ok(()),
            });
            answer(&mut accepted, reply::SUCCEEDED).await?;
            connection.pump_tcp(accepted, &watch.ends).await;
            Ok(())
        }
        Err(error) => {
            let code = reply_for(&error);
            (watch.observe)(Opened {
                host,
                port,
                outcome: Err(error),
            });
            answer(&mut accepted, code).await
        }
    }
}

/// Writes a SOCKS5 reply with an empty bound address.
async fn answer(accepted: &mut TcpStream, code: u8) -> std::io::Result<()> {
    accepted
        .write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0])
        .await?;
    if code != reply::SUCCEEDED {
        let _ = accepted.shutdown().await;
    }
    Ok(())
}
