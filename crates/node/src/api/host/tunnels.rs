//! The tunnels experiment's service, Tunnels1: a person's TCP connection
//! to a port on this device's own loopback, through the link.
//!
//! Mounted only while this device runs the experiment and runs agents (a
//! phone serves no pages), so any other answers "unimplemented", which a
//! client reads as tunnels being off there. Never mounted on an agent's
//! tools socket, and an agent's call that arrives another way (carried
//! from a paired device) is refused: tunnels are opened by people. An
//! agent running `amux tunnel` in its own shell is a person at the profile
//! socket, as any command it runs there is.
//!
//! This is the one place that decides what "this device" means for a
//! target: `localhost` and every name under `.localhost` are loopback
//! without asking a resolver, a loopback address is itself, and any other
//! name only when every address it resolves to is loopback. Nothing
//! upstream (the preview's proxy, `amux forward`) checks names; they pass
//! this answer on.
//!
//! amux itself listens on no loopback TCP port (its own sockets are Unix
//! sockets and named pipes), so no port is refused for being amux's.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Weak;
use std::time::Duration;

use futures_util::Stream;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status, Streaming};
use wire::ErrorCode;
use wire::experimental::tunnel_connect_request::Of as Asked;
use wire::experimental::tunnel_connect_response::Of as Answered;
use wire::experimental::tunnels1_server::Tunnels1;
use wire::experimental::{
    TunnelConnectRequest, TunnelConnectResponse, TunnelConnected, TunnelFinished, TunnelOpen,
};

use crate::api::Entry;
use crate::api::caller::{Caller, for_a_caller};
use crate::grpc::{status, wire_error};
use crate::handle::Host as _;
use crate::runtime::ProfileRuntime;

/// How long a connect may take before the target counts as not there.
/// Loopback answers at once, listening or not, so a slow one is a target
/// that will not answer.
const CONNECT_PATIENCE: Duration = Duration::from_secs(5);

/// The most bytes one message carries, either way.
const PIECE: usize = 64 * 1024;

/// Mounts Tunnels1 for `entry`: a person's entries and links, while this
/// device runs the experiment and runs agents. Whether it does is fixed
/// when the daemon starts, before any entry is served.
pub(in crate::api) fn mount(
    routes: &mut RoutesBuilder,
    runtime: &Weak<ProfileRuntime>,
    entry: Entry,
) {
    match entry {
        Entry::Profile | Entry::Phone | Entry::Link => {}
        Entry::Tools(_) => return,
    }
    if runtime
        .upgrade()
        .is_some_and(|runtime| runtime.answers_tunnels())
    {
        routes.add_service(for_a_caller(wire::experimental::tunnels1_server(Tunnels)));
    }
}

impl ProfileRuntime {
    /// Whether this device answers Tunnels1, as its inventory entry says.
    pub(crate) fn answers_tunnels(&self) -> bool {
        self.runs_agents()
            && self
                .launch()
                .experiments
                .is_on(&settings::experiments::TUNNELS)
    }
}

#[derive(Clone)]
struct Tunnels;

type Answers = Pin<Box<dyn Stream<Item = Result<TunnelConnectResponse, Status>> + Send>>;

#[tonic::async_trait]
impl Tunnels1 for Tunnels {
    type ConnectStream = Answers;

    async fn connect(
        &self,
        request: Request<Streaming<TunnelConnectRequest>>,
    ) -> Result<Response<Self::ConnectStream>, Status> {
        if let Caller::Agent { .. } = Caller::of(&request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "tunnels are opened by people: an agent reaches this device's ports itself",
            )));
        }
        if let Some(lower) = request
            .extensions()
            .get::<link_layer::transport::BoxedGrpcConnectInfo>()
            .and_then(|info| info.lower.as_ref())
        {
            // A link stream that carries tunnels gives way to calls and chat.
            lower.lower();
        }
        let mut asked = request.into_inner();
        let open = match asked.message().await? {
            Some(TunnelConnectRequest {
                of: Some(Asked::Open(open)),
            }) => open,
            _ => {
                return Err(status(wire_error(
                    ErrorCode::InvalidArgument,
                    "a tunnel's first message says what it opens",
                )));
            }
        };
        let stream = open_target(&open).await.map_err(status)?;
        let (answers, answered) = mpsc::channel(4);
        tokio::spawn(pump(stream, asked, answers));
        Ok(Response::new(answering(answered)))
    }
}

/// The connection `open` asks for, made, or why not.
pub(crate) async fn open_target(open: &TunnelOpen) -> Result<TcpStream, wire::Error> {
    let port = u16::try_from(open.port)
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| {
            wire_error(
                ErrorCode::InvalidArgument,
                format!("{} is not a TCP port", open.port),
            )
        })?;
    let addresses = this_device(&open.host, port).await?;
    let shown = shown(&open.host, port);
    let mut refused = None;
    for address in addresses {
        match tokio::time::timeout(CONNECT_PATIENCE, TcpStream::connect(address)).await {
            Ok(Ok(stream)) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            // Something listened and reset the connection as it opened:
            // the same as a reset once open, not an empty port.
            Ok(Err(error)) if error.kind() == std::io::ErrorKind::ConnectionReset => {
                return Err(wire_error(
                    ErrorCode::Aborted,
                    format!("{shown} reset the connection as it opened"),
                ));
            }
            Ok(Err(error)) => refused = Some(error),
            Err(_) => {
                return Err(wire_error(
                    ErrorCode::FailedPrecondition,
                    format!("{shown} did not answer within {CONNECT_PATIENCE:?}"),
                ));
            }
        }
    }
    let why = refused.map_or_else(String::new, |error| format!(" ({error})"));
    Err(wire_error(
        ErrorCode::FailedPrecondition,
        format!("nothing is listening on {shown}{why}"),
    ))
}

/// The address `host` and `port` as a developer writes them.
fn shown(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// The loopback addresses `host` means on this device, in the order they
/// are tried, or why it does not mean this device.
pub(crate) async fn this_device(host: &str, port: u16) -> Result<Vec<SocketAddr>, wire::Error> {
    let not_here = || {
        wire_error(
            ErrorCode::PermissionDenied,
            format!("{host} is not this device: a tunnel reaches only this device's own loopback"),
        )
    };
    let bare = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(address) = bare.parse::<IpAddr>() {
        return if is_loopback(address) {
            Ok(vec![SocketAddr::new(address, port)])
        } else {
            Err(not_here())
        };
    }
    let name = bare.trim_end_matches('.').to_ascii_lowercase();
    if name.is_empty() {
        return Err(not_here());
    }
    if name == "localhost" || name.ends_with(".localhost") {
        return Ok(vec![
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port),
            SocketAddr::new(Ipv6Addr::LOCALHOST.into(), port),
        ]);
    }
    let resolved: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), port))
        .await
        .map_err(|_| not_here())?
        .collect();
    if resolved.is_empty() || !resolved.iter().all(|address| is_loopback(address.ip())) {
        return Err(not_here());
    }
    Ok(resolved)
}

fn is_loopback(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

/// How one side of a tunnelled connection ended.
enum Side {
    /// In order: a FIN.
    Finished,
    /// The opener reset or let go of the call, or wrote what a tunnel
    /// never carries: the target's connection is reset.
    OpenerGone,
    /// The target reset the connection: the call ends with this.
    TargetReset(Status),
}

impl Side {
    fn reset(error: &std::io::Error) -> Self {
        Self::TargetReset(status(wire_error(
            ErrorCode::Aborted,
            format!("the connection was reset: {error}"),
        )))
    }
}

/// Carries bytes both ways between the call and the target until both
/// sides have finished, or either resets.
async fn pump(
    stream: TcpStream,
    mut asked: Streaming<TunnelConnectRequest>,
    answers: mpsc::Sender<Result<TunnelConnectResponse, Status>>,
) {
    let answer = |of| Ok(TunnelConnectResponse { of: Some(of) });
    if answers
        .send(answer(Answered::Connected(TunnelConnected {})))
        .await
        .is_err()
    {
        return;
    }
    let (mut from_target, mut to_target) = stream.into_split();
    let ended = {
        // The opener's side: its bytes to the target, its end as the
        // target's FIN.
        let inbound = async {
            loop {
                match asked.message().await {
                    Ok(Some(TunnelConnectRequest {
                        of: Some(Asked::Data(data)),
                    })) => {
                        match to_target.write_all(&data).await {
                            Ok(()) => {}
                            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {
                                return Side::reset(&error);
                            }
                            // The target closed and reads no more, as a
                            // server that answered early does: what it
                            // wrote before is still on its way.
                            Err(_) => return Side::Finished,
                        }
                    }
                    // A second open, or an empty message: the connection
                    // is no longer whole.
                    Ok(Some(_)) | Err(_) => return Side::OpenerGone,
                    Ok(None) => {
                        let _ = to_target.shutdown().await;
                        return Side::Finished;
                    }
                }
            }
        };
        // The target's side: its bytes to the opener, its FIN as
        // `finished`, a reset as the call ending ABORTED.
        let outbound = async {
            let mut buffer = vec![0; PIECE];
            loop {
                match from_target.read(&mut buffer).await {
                    Ok(0) => {
                        return match answers
                            .send(answer(Answered::Finished(TunnelFinished {})))
                            .await
                        {
                            Ok(()) => Side::Finished,
                            Err(_) => Side::OpenerGone,
                        };
                    }
                    Ok(read) => {
                        let data = buffer[..read].to_vec();
                        if answers.send(answer(Answered::Data(data))).await.is_err() {
                            return Side::OpenerGone;
                        }
                    }
                    Err(error) => return Side::reset(&error),
                }
            }
        };
        let (inbound, outbound) = (std::pin::pin!(inbound), std::pin::pin!(outbound));
        let both = async {
            match futures_util::future::select(inbound, outbound).await {
                // The opener finished first: the target may still send.
                futures_util::future::Either::Left((Side::Finished, outbound)) => outbound.await,
                futures_util::future::Either::Left((side, _)) => side,
                // The target finished first: the opener may still send. A
                // reset after that takes nothing from what it wrote.
                futures_util::future::Either::Right((Side::Finished, inbound)) => {
                    match inbound.await {
                        Side::TargetReset(_) => Side::Finished,
                        side => side,
                    }
                }
                futures_util::future::Either::Right((side, _)) => side,
            }
        };
        // A call let go of drops its answers, whichever side is waiting.
        tokio::select! {
            side = both => side,
            () = answers.closed() => Side::OpenerGone,
        }
    };
    match ended {
        Side::Finished => {}
        Side::TargetReset(reset) => {
            let _ = answers.send(Err(reset)).await;
        }
        Side::OpenerGone => {
            if let Ok(stream) = from_target.reunite(to_target) {
                // Reset rather than closed in order: what the opener sent
                // last may not all have arrived.
                let _ = stream.set_zero_linger();
            }
        }
    }
}

/// The answers of a call, as tonic serves them.
fn answering(answers: mpsc::Receiver<Result<TunnelConnectResponse, Status>>) -> Answers {
    Box::pin(futures_util::stream::unfold(
        answers,
        |mut answers| async move { answers.recv().await.map(|answer| (answer, answers)) },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn localhost_names_are_this_device_without_a_resolver() {
        for name in [
            "localhost",
            "LOCALHOST",
            "eager-beaver-x7q2.localhost",
            "a.b.localhost.",
        ] {
            let addresses = this_device(name, 5173).await.unwrap();
            assert_eq!(
                addresses,
                [
                    "127.0.0.1:5173".parse::<SocketAddr>().unwrap(),
                    "[::1]:5173".parse().unwrap()
                ],
                "{name}"
            );
        }
    }

    #[tokio::test]
    async fn loopback_addresses_are_themselves_and_others_are_refused() {
        assert_eq!(
            this_device("127.0.0.2", 80).await.unwrap(),
            ["127.0.0.2:80".parse::<SocketAddr>().unwrap()]
        );
        assert_eq!(
            this_device("[::1]", 80).await.unwrap(),
            ["[::1]:80".parse::<SocketAddr>().unwrap()]
        );
        for name in ["0.0.0.0", "10.0.0.1", "[::]", "192.168.1.1", "", "."] {
            let refused = this_device(name, 80).await.unwrap_err();
            assert_eq!(refused.code(), ErrorCode::PermissionDenied, "{name}");
        }
    }

    #[tokio::test]
    async fn a_name_that_resolves_beyond_loopback_is_refused() {
        // Never resolves at all under RFC 6761, so the answer is the same
        // with or without a network.
        let refused = this_device("nothing.invalid", 80).await.unwrap_err();
        assert_eq!(refused.code(), ErrorCode::PermissionDenied);
    }

    #[tokio::test]
    async fn a_port_nothing_listens_on_says_so() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let open = TunnelOpen {
            host: "127.0.0.1".into(),
            port: u32::from(port),
        };
        let refused = open_target(&open).await.unwrap_err();
        assert_eq!(refused.code(), ErrorCode::FailedPrecondition);
        assert!(
            refused.message.contains("nothing is listening"),
            "{refused:?}"
        );
        let open = TunnelOpen {
            host: "localhost".into(),
            port: 70_000,
        };
        assert_eq!(
            open_target(&open).await.unwrap_err().code(),
            ErrorCode::InvalidArgument
        );
    }
}
