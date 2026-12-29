//! The one socket under quinn.
//!
//! A profile has one UDP socket, and every link of the profile is a QUIC
//! connection on it. quinn never sees the network: it sends to a stand-in
//! address, one per peer, and [`LinkSocket`] puts each packet on the path
//! chosen for that peer: straight to one of its addresses, through a
//! forwarding link (the relay's or a paired daemon's) behind a 17-byte
//! header, or over a byte stream. Arrivals are mapped back to the peer's
//! stand-in whichever path brought them, so a path change is invisible to
//! quinn and to every stream open on the link.
//!
//! Our own datagrams (the forwarding header, probes and their answers) are
//! told apart from QUIC by the fixed bit, which QUIC sets on every packet
//! unless the peer agreed to grease it. No endpoint of ours offers that, so
//! a clear fixed bit always means one of ours.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io::{self, IoSliceMut};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::task::{Context, Poll, Waker};

pub use path_core::{LinkId, Path, PathId};
use quinn::udp::{RecvMeta, Transmit, UdpSocketState};
use quinn::{AsyncUdpSocket, UdpPoller};
pub use socket_core::{
    Account, FORWARD_HEADER, HostKey, MAX_DATAGRAM, Malformed, PacketKind, deliver_in_place,
    encode_delivered, encode_each_forwarded, encode_each_sent, encode_forwarded, encode_probe,
    encode_probe_answer, encode_sent, parse,
};
use socket_core::{
    Again, Arrival, Header, Heard, NoPath, Peer, Peers, Transmit as Sends, Wire, WireTo,
};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::congestion::{Moves, WeakMoves};
use super::framed::FramedKind;
use super::link_log::PathKind;
use crate::HostId;

/// What the socket layer sits on: the OS socket in production, the
/// testnet's router imitation in stories. Addresses are real; a router
/// imitation rewrites them as a NAT would.
pub trait Datagrams: Send + Sync + 'static {
    /// Sends one datagram without waiting; `WouldBlock` when the substrate
    /// is full, after which [`Datagrams::poll_send_ready`] wakes the sender.
    fn send_to(&self, buf: &[u8], to: SocketAddr) -> io::Result<()>;
    fn poll_send_ready(&self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let _ = cx;
        Poll::Ready(Ok(()))
    }
    /// Sends datagrams back to back in `datagrams`, each of `segment` bytes
    /// but the last, which may be shorter: in one system call where
    /// [`Datagrams::send_segments`] says more than one may go at once.
    fn send_each(&self, datagrams: &[u8], segment: usize, to: SocketAddr) -> io::Result<()> {
        for datagram in datagrams.chunks(segment) {
            self.send_to(datagram, to)?;
        }
        Ok(())
    }
    /// Receives into as many of `bufs` as it can without waiting, saying in
    /// `meta` what each holds: datagrams back to back from one sender where
    /// [`Datagrams::receive_segments`] says one may hold several.
    fn poll_recv(
        &self,
        cx: &mut Context<'_>,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>>;
    /// How many datagrams one send may hold.
    fn send_segments(&self) -> usize {
        1
    }
    /// How many datagrams one receive buffer may be given: a substrate over
    /// another says what that one does, or quinn's buffers are too small.
    fn receive_segments(&self) -> usize {
        1
    }
    fn local_addr(&self) -> io::Result<SocketAddr>;
    /// Binds afresh where it was bound, after the network changed under
    /// it: true when it did, false when it is not the socket's to bind.
    fn rebind(&self) -> io::Result<bool> {
        Ok(false)
    }
}

/// What a receive buffer holding the one datagram `from` sent is said to
/// hold.
pub fn one_datagram(from: SocketAddr, len: usize) -> RecvMeta {
    RecvMeta {
        addr: from,
        len,
        stride: len,
        ecn: None,
        dst_ip: None,
    }
}

/// How many packets that arrived on byte-stream paths may wait for quinn,
/// across every such path of the socket; past it the oldest is dropped, as
/// a full UDP receive buffer drops, and QUIC sends it again.
const FRAMED_RECV_QUEUE: usize = 1024;

/// How many receive errors in a row one poll skips before it yields, so a
/// substrate failing every receive cannot hold the runtime's thread.
const RECV_ERRORS_PER_POLL: usize = 64;

/// What the socket dropped rather than hand quinn an error, which would
/// end a connection (a send) or the endpoint (a receive).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drops {
    /// Sends that failed on the carrying path, or had nowhere to go.
    pub sends: u64,
    /// Receive errors the substrate reported.
    pub receive_errors: u64,
    /// Byte-stream arrivals dropped from a full receive queue.
    pub framed_arrivals: u64,
}

#[derive(Default)]
struct DropCounts {
    sends: AtomicU64,
    receive_errors: AtomicU64,
    framed_arrivals: AtomicU64,
}

/// A byte-stream path's sending half. Sending queues the packet and never
/// waits; a full queue drops it, as a full UDP buffer would. The stream's
/// reader hands each arriving packet to [`LinkSocket::deliver_framed`].
pub trait FramedIo: Send + Sync + 'static {
    fn send(&self, packet: &[u8]) -> io::Result<()>;
    fn kind(&self) -> FramedKind;
}

/// Where a forwarder's socket hands the packets other hosts send it to
/// forward: datagrams back to back from the sender with this stand-in, all
/// for the host their headers name, each of `segment` bytes but the last,
/// which may be shorter. The headers are still on them, and the sink's to
/// rewrite.
pub trait ForwardSink: Send + Sync + 'static {
    fn arrived(&self, sender: SocketAddr, dst: HostId, datagrams: &mut [u8], segment: usize);
}

/// A probe's answer arrived; the nonce names the path it was sent on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProbeAnswered {
    pub from: HostId,
    pub nonce: u64,
}

/// What a path's kind says about forwarding through it: the relay's links
/// join every first flight sent through the relay.
impl socket_core::Forwarding for PathKind {
    fn relayed(&self) -> bool {
        matches!(self, PathKind::RelayUdp | PathKind::RelayTcp)
    }
}

/// What the socket saw that the path machines act on.
pub type PathEvent = socket_core::PathEvent<PathKind>;

#[derive(Default)]
struct State {
    /// Who each stand-in stands for and where each peer's packets go.
    peers: Peers<PathKind>,
    framed: HashMap<PathId, Arc<dyn FramedIo>>,
    inbound: VecDeque<(PathId, Vec<u8>)>,
    /// What arrived in one buffer beside another peer's packets, which quinn
    /// must be given on its own; it goes to quinn before anything newer.
    apart: VecDeque<Run>,
    recv_waker: Option<Waker>,
    probe_answers: Option<mpsc::UnboundedSender<ProbeAnswered>>,
    path_events: Option<mpsc::UnboundedSender<PathEvent>>,
    /// The links that are to hear when the peer at their stand-in moves.
    moves: Vec<(SocketAddr, WeakMoves)>,
    forward_sink: Option<Arc<dyn ForwardSink>>,
}

/// Packets back to back that one peer sent.
struct Run {
    stand_in: SocketAddr,
    /// The size of every packet but the last, which may be shorter.
    stride: usize,
    packets: Vec<u8>,
}

impl Run {
    /// Whether a packet of `len` bytes from `stand_in` can follow the ones
    /// here.
    fn takes(&self, stand_in: SocketAddr, len: usize) -> bool {
        self.stand_in == stand_in
            && len <= self.stride
            && self.packets.len().is_multiple_of(self.stride)
            && self.packets.len() + len <= usize::from(u16::MAX)
    }
}

impl State {
    /// `peer`'s packets go another way from now on.
    fn moved(&mut self, peer: HostId) {
        for (stand_in, moves) in &self.moves {
            if self.peers.peer_of(*stand_in) == Some(peer) {
                moves.moved();
            }
        }
    }

    fn tell(&mut self, event: PathEvent) {
        if let PathEvent::Moved { peer, .. } = event {
            self.moved(peer);
        }
        if let Some(events) = &self.path_events
            && events.send(event).is_err()
        {
            self.path_events = None;
            self.peers.report_arrivals(false);
        }
    }
}

/// A send that has nowhere to go, as quinn's socket reports it.
fn no_path(NoPath(reason): NoPath) -> io::Error {
    let kind = if reason == socket_core::NOT_A_STAND_IN {
        io::ErrorKind::AddrNotAvailable
    } else {
        io::ErrorKind::NotConnected
    };
    io::Error::new(kind, reason)
}

/// quinn's socket: one stand-in address per peer, one route per peer.
/// quinn sends to the stand-in; the layer puts the packet on the carrying
/// path, or on every candidate while the route sends on all, and maps
/// arrivals back to the stand-in whichever path brought them. Which peer
/// and which path are [`Peers`]' to say; this sends and receives.
pub struct LinkSocket {
    /// Swapped whole when the network under the profile changes.
    substrate: RwLock<Arc<dyn Datagrams>>,
    own: HostId,
    state: Mutex<State>,
    drops: DropCounts,
    /// The endpoint over it is closed: see [`LinkSocket::close`].
    closed: AtomicBool,
    /// What the peers' clock counts from.
    epoch: Instant,
    /// Every link waiting for the substrate to take a send.
    send_waiters: Arc<SendWaiters>,
}

impl fmt::Debug for LinkSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkSocket")
            .field("own", &self.own)
            .field("local_addr", &self.substrate().local_addr().ok())
            .finish_non_exhaustive()
    }
}

impl LinkSocket {
    pub fn bind(substrate: Arc<dyn Datagrams>, own: HostId) -> io::Result<Arc<Self>> {
        substrate.local_addr()?;
        Ok(Arc::new(Self {
            substrate: RwLock::new(substrate),
            own,
            state: Mutex::new(State::default()),
            drops: DropCounts::default(),
            closed: AtomicBool::new(false),
            epoch: Instant::now(),
            send_waiters: Arc::default(),
        }))
    }

    /// Binds the profile's UDP socket: `[::]` accepting IPv4 too when `bind`
    /// is unspecified, or `0.0.0.0` when the OS has no IPv6. With port 0 it
    /// tries `remembered_port` first, so peers that remember the profile's
    /// address find it again after a restart.
    pub fn bind_dual_stack(
        bind: SocketAddr,
        remembered_port: Option<u16>,
    ) -> io::Result<Arc<dyn Datagrams>> {
        Ok(Arc::new(Udp::new(bind_udp(bind, remembered_port)?, true)?))
    }

    /// The substrate over a UDP socket the caller already bound, which
    /// stays the caller's: a network change never binds it afresh.
    pub fn on_udp(socket: std::net::UdpSocket) -> io::Result<Arc<dyn Datagrams>> {
        Ok(Arc::new(Udp::new(socket, false)?))
    }

    /// A UDP socket for a relay at `bind`.
    pub fn bind_relay(bind: SocketAddr) -> io::Result<std::net::UdpSocket> {
        let socket = std::net::UdpSocket::bind(bind)?;
        widen(
            &socket2::Socket::from(socket.try_clone()?),
            RELAY_RECEIVE_BUFFER,
        );
        Ok(socket)
    }

    pub fn own(&self) -> HostId {
        self.own
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.substrate().local_addr()
    }

    /// Moves the socket onto a new substrate, for a host whose network
    /// changed under it. Stand-ins and routes stay; quinn must be told with
    /// `Endpoint::rebind_abstract` so it polls the new substrate.
    pub fn rebind(&self, substrate: Arc<dyn Datagrams>) {
        *self
            .substrate
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = substrate;
        self.rebound();
    }

    /// Binds the substrate afresh on its port, where it is the socket's own
    /// OS socket; stand-ins and routes stay.
    pub fn rebind_in_place(&self) -> io::Result<bool> {
        let rebound = self.substrate().rebind()?;
        if rebound {
            self.rebound();
        }
        Ok(rebound)
    }

    /// The network under every path changed.
    fn rebound(&self) {
        let mut state = self.lock();
        for (_, moves) in &state.moves {
            moves.moved();
        }
        if let Some(waker) = state.recv_waker.take() {
            waker.wake();
        }
    }

    fn substrate(&self) -> Arc<dyn Datagrams> {
        self.substrate
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn now_ms(&self) -> u64 {
        Instant::now()
            .saturating_duration_since(self.epoch)
            .as_millis()
            .try_into()
            .unwrap_or(u64::MAX)
    }

    /// The address quinn dials and hears `peer` at; see
    /// [`Peers::stand_in`].
    pub fn stand_in(&self, peer: HostId) -> SocketAddr {
        let now = self.now_ms();
        self.lock().peers.stand_in(peer, now)
    }

    /// The host behind a stand-in, if it has said who it is.
    pub fn peer_of(&self, stand_in: SocketAddr) -> Option<HostId> {
        self.lock().peers.peer_of(stand_in)
    }

    /// The address quinn dials to reach whoever answers at `addr`; see
    /// [`Peers::stand_in_at`].
    pub fn stand_in_at(&self, addr: SocketAddr) -> SocketAddr {
        let now = self.now_ms();
        self.lock().peers.stand_in_at(plain(addr), now)
    }

    /// The address quinn dials to reach whoever answers on the byte-stream
    /// path `path`.
    pub fn stand_in_on(&self, path: PathId) -> SocketAddr {
        let now = self.now_ms();
        self.lock().peers.stand_in_on(path, now)
    }

    /// The network address behind a stand-in, where it is one.
    pub fn address_of(&self, stand_in: SocketAddr) -> Option<SocketAddr> {
        self.lock().peers.address_of(stand_in)
    }

    /// Gives an unnamed sender's stand-in its host once the handshake says
    /// who it is; see [`Peers::name`]. True when the stand-in is the host's.
    pub fn name(&self, stand_in: SocketAddr, host: impl Into<HostKey>) -> bool {
        let now = self.now_ms();
        self.lock().peers.name(stand_in, host, now)
    }

    /// Answers no more probes: the endpoint over the socket is closed, and
    /// keeps it only while its connections drain. An answer would have a
    /// peer move its link to the host's next run here, where none is served.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    /// Holds `stand_in` as a dialled connection's until the hold drops;
    /// see [`Peers::dial_held`].
    pub fn hold_dial(self: &Arc<Self>, stand_in: SocketAddr) -> DialHold {
        self.lock().peers.dial_held(stand_in);
        DialHold {
            socket: Arc::downgrade(self),
            stand_in,
        }
    }

    /// Holds `stand_in` as one a connection dialled to this host is
    /// shaking hands at until the hold drops; see
    /// [`Peers::handshake_held`].
    pub fn hold_handshake(self: &Arc<Self>, stand_in: SocketAddr) -> HandshakeHold {
        self.lock().peers.handshake_held(stand_in);
        HandshakeHold {
            socket: Arc::downgrade(self),
            stand_in,
        }
    }

    /// `peer`'s last link went; see [`Peers::release`].
    pub fn release(&self, peer: HostId) {
        self.lock().peers.release(peer);
    }

    /// Whether `peer`'s last link went and nothing carries it; see
    /// [`Peers::is_cut_off`].
    pub fn is_cut_off(&self, peer: HostId) -> bool {
        self.lock().peers.is_cut_off(peer)
    }

    /// `peer`'s last link to this relay went; see [`Peers::let_go`].
    pub fn let_go(&self, peer: impl Into<HostKey>) {
        self.lock().peers.let_go(peer);
    }

    /// `peer` holds a link to this relay again: it is kept until it is let
    /// go.
    pub fn keep(&self, peer: impl Into<HostKey>) {
        self.lock().peers.keep(peer);
    }

    /// `peer` has a link again: its route is trusted once more.
    pub fn reclaim(&self, peer: HostId) {
        self.lock().peers.reclaim(peer);
    }

    /// Whether `peer`'s route is one a dial should trust; see
    /// [`Peers::trusted_route`].
    pub fn trusted_route(&self, peer: HostId) -> Option<Path> {
        self.lock().peers.trusted_route(peer)
    }

    /// Carries `peer`'s packets on one path.
    pub fn set_carrying(&self, peer: HostId, path: Path) {
        let now = self.now_ms();
        let mut state = self.lock();
        let before = state.peers.carrying(peer);
        state.peers.set_carrying(peer, path, now);
        if before.is_some_and(|before| before != path) {
            state.moved(peer);
        }
    }

    /// Counts in `moves` each time the packets of the peer behind
    /// `stand_in` go another way, or the network under the socket changes.
    pub fn count_moves(&self, stand_in: SocketAddr, moves: &Moves) {
        let mut state = self.lock();
        state.moves.retain(|(_, moves)| !moves.is_gone());
        state.moves.push((stand_in, moves.downgrade()));
    }

    /// Sends none of `peer`'s packets until a path is named again; see
    /// [`Peers::stop_carrying`].
    pub fn stop_carrying(&self, peer: HostId) {
        self.lock().peers.stop_carrying(peer);
    }

    /// Sends each of `peer`'s packets on every one of `paths` until a
    /// packet from the peer arrives on one; see [`Peers::send_on_all`].
    pub fn send_on_all(&self, peer: HostId, paths: Vec<Path>, through_relay: bool) {
        let paths = paths.into_iter().map(plain_path).collect();
        let now = self.now_ms();
        self.lock()
            .peers
            .send_on_all(peer, paths, through_relay, now);
    }

    /// Dials `peer` on every one of `paths` at once, and through the relay
    /// when `through_relay`; see [`Peers::dial_on_all`]. Answers the
    /// stand-in quinn dials.
    pub fn dial_on_all(&self, peer: HostId, paths: Vec<Path>, through_relay: bool) -> SocketAddr {
        let paths = paths.into_iter().map(plain_path).collect();
        let now = self.now_ms();
        self.lock()
            .peers
            .dial_on_all(peer, paths, through_relay, now)
    }

    /// Dials `peer` through the forwarder at the far end of `through`; see
    /// [`Peers::dial_through`]. Answers the stand-in quinn dials.
    pub fn dial_through(&self, peer: HostId, through: LinkId) -> SocketAddr {
        let now = self.now_ms();
        self.lock().peers.dial_through(peer, through, now)
    }

    /// A link to `peer` came up on its connection at `stand_in`: whether
    /// that connection is what carries the peer here; see
    /// [`Peers::linked`].
    pub fn linked(&self, peer: HostId, stand_in: SocketAddr) -> bool {
        let now = self.now_ms();
        self.lock().peers.linked(peer, stand_in, now)
    }

    /// Registers a byte-stream path; its packets arrive through
    /// [`LinkSocket::deliver_framed`].
    pub fn add_framed(&self, io: Arc<dyn FramedIo>) -> PathId {
        let mut state = self.lock();
        let id = state.peers.add_framed();
        state.framed.insert(id, io);
        id
    }

    /// What a byte-stream path runs over, while it is registered.
    pub fn framed_kind(&self, path: PathId) -> Option<FramedKind> {
        Some(self.lock().framed.get(&path)?.kind())
    }

    /// Forgets a byte-stream path; see [`Peers::remove_framed`]. Whether it
    /// was all that led to whoever was on it.
    pub fn remove_framed(&self, path: PathId) -> bool {
        let mut state = self.lock();
        state.framed.remove(&path);
        let alone = state.peers.carries_alone(path);
        for event in state.peers.remove_framed(path) {
            state.tell(event);
        }
        alone
    }

    /// One packet arrived on a byte-stream path.
    pub fn deliver_framed(&self, path: PathId, packet: Vec<u8>) {
        let mut state = self.lock();
        if state.inbound.len() >= FRAMED_RECV_QUEUE {
            state.inbound.pop_front();
            self.drops.framed_arrivals.fetch_add(1, Ordering::Relaxed);
        }
        state.inbound.push_back((path, packet));
        if let Some(waker) = state.recv_waker.take() {
            waker.wake();
        }
    }

    /// Names the forwarder a forwarding link reaches by its stand-in on
    /// this socket, and sends it the first flights it joins; see
    /// [`Peers::add_forwarding`].
    pub fn add_forwarding(&self, link: LinkId, via: SocketAddr, kind: PathKind) {
        let again = {
            let mut state = self.lock();
            let added = state.peers.add_forwarding(link, via, kind);
            for event in added.events {
                state.tell(event);
            }
            added.again
        };
        for again in again {
            self.send_again(again);
        }
    }

    /// Sends a first flight again on the path that now carries it.
    fn send_again(&self, again: Again) {
        let wire = self.lock().peers.quic_wire(again.peer, again.path);
        for packet in &again.sent {
            if let Err(error) = wire
                .map_err(no_path)
                .and_then(|wire| self.put(wire, packet))
            {
                self.drops.sends.fetch_add(1, Ordering::Relaxed);
                tracing::debug!(path = ?again.path, %error, "link socket dropped a first flight sent again");
            }
        }
    }

    /// Forgets a forwarding link; see [`Peers::remove_forwarding`].
    pub fn remove_forwarding(&self, link: LinkId) {
        let mut state = self.lock();
        if let Some(event) = state.peers.remove_forwarding(link) {
            state.tell(event);
        }
    }

    /// The forwarding link whose forwarder stands behind `stand_in`.
    pub fn forwarding_link(&self, stand_in: SocketAddr) -> Option<LinkId> {
        self.lock().peers.forwarding_link(stand_in)
    }

    /// What kind of path a link carried through `link` is: through the
    /// relay or through a paired daemon.
    pub fn forwarded_kind(&self, link: LinkId) -> Option<PathKind> {
        self.lock().peers.forwarded_kind(link)
    }

    /// Makes this a relay's socket; see
    /// [`socket_core::Peers::serve_accounts`].
    pub fn serve_accounts(&self) {
        self.lock().peers.serve_accounts();
    }

    /// Makes this the socket of a forwarder: a packet sent to it to
    /// forward goes to `sink`. Without one such packets are dropped.
    pub fn forward_to(&self, sink: Arc<dyn ForwardSink>) {
        self.lock().forward_sink = Some(sink);
    }

    /// The path a stand-in's packets go out on, where there is one.
    pub fn path_of(&self, stand_in: SocketAddr) -> Option<Path> {
        self.lock().peers.path_of(stand_in)
    }

    /// Every path a stand-in's packets go out on now; see
    /// [`socket_core::Peers::paths_of`].
    pub fn paths_of(&self, stand_in: SocketAddr) -> Vec<Path> {
        self.lock().peers.paths_of(stand_in)
    }

    /// What kind of path `path` is, as the link log names it, while the
    /// socket knows it.
    pub fn kind_of(&self, path: Path) -> Option<PathKind> {
        match path {
            Path::Direct(addr) => Some(PathKind::of_addr(addr)),
            Path::Punched(_) => Some(PathKind::Punched),
            Path::Forwarded(link) => self.forwarded_kind(link),
            Path::Framed(id) => Some(super::quic::stream_path(self.framed_kind(id)?)),
        }
    }

    /// Sends a datagram as it is, not through quinn, on the path carrying
    /// the peer behind `stand_in`: how a forwarder puts a packet it
    /// forwards on the destination's link. `datagrams` holds one after
    /// another, each of `segment` bytes but the last.
    pub fn send_raw(
        &self,
        stand_in: SocketAddr,
        datagrams: &[u8],
        segment: usize,
    ) -> io::Result<()> {
        let wire = self.lock().peers.raw(stand_in).map_err(no_path)?;
        self.put_each(wire, datagrams, segment)
    }

    /// Sends a probe to `peer` on `path`; its answer comes back on
    /// [`LinkSocket::probe_answers`].
    pub fn probe(&self, peer: HostId, path: Path, nonce: u64) -> io::Result<()> {
        let wire = self
            .lock()
            .peers
            .wire(Peer::Host(peer.into()), path)
            .map_err(no_path)?;
        self.put(wire, &encode_probe(self.own, nonce))
    }

    /// The answers to this socket's probes from now on; a second call takes
    /// them from the first receiver.
    pub fn probe_answers(&self) -> mpsc::UnboundedReceiver<ProbeAnswered> {
        let (sender, receiver) = mpsc::unbounded_channel();
        self.lock().probe_answers = Some(sender);
        receiver
    }

    /// What the path machines act on from now on: forwarding links coming
    /// and going, and packets arriving. A second call takes them from the
    /// first receiver; the forwarding links up now come first.
    pub fn path_events(&self) -> mpsc::UnboundedReceiver<PathEvent> {
        let (sender, receiver) = mpsc::unbounded_channel();
        let mut state = self.lock();
        for (link, kind) in state.peers.forwarding_links() {
            let _ = sender.send(PathEvent::ForwardingUp { link, kind });
        }
        state.path_events = Some(sender);
        state.peers.report_arrivals(true);
        receiver
    }

    /// The path carrying `peer` now, when one path does.
    pub fn carrying(&self, peer: HostId) -> Option<Path> {
        self.lock().peers.carrying(peer)
    }

    /// What the socket has dropped so far instead of failing quinn.
    pub fn drops(&self) -> Drops {
        Drops {
            sends: self.drops.sends.load(Ordering::Relaxed),
            receive_errors: self.drops.receive_errors.load(Ordering::Relaxed),
            framed_arrivals: self.drops.framed_arrivals.load(Ordering::Relaxed),
        }
    }

    fn dropped_send(&self, destination: SocketAddr, error: &io::Error) {
        self.drops.sends.fetch_add(1, Ordering::Relaxed);
        tracing::debug!(%destination, %error, "link socket dropped a send");
    }

    /// What the socket holds for its peers: their states, stand-ins,
    /// addresses and forwarding links.
    #[cfg(test)]
    pub(crate) fn held(&self) -> (usize, usize, usize, usize) {
        self.lock().peers.held()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Puts one datagram on the wire where [`Peers`] said it goes, behind
    /// the forwarding header when it goes to a forwarder.
    fn put(&self, wire: Wire, packet: &[u8]) -> io::Result<()> {
        self.put_each(wire, packet, packet.len())
    }

    /// [`LinkSocket::put`] for packets back to back, each of `segment`
    /// bytes but the last, which may be shorter.
    fn put_each(&self, wire: Wire, packets: &[u8], segment: usize) -> io::Result<()> {
        let behind;
        let (datagrams, segment) = match (wire.behind, wire.signed) {
            (Some(host), _) => {
                behind = encode_each_forwarded(host, packets, segment);
                (&behind[..], segment + FORWARD_HEADER)
            }
            (None, true) => {
                behind = encode_each_sent(self.own, packets, segment);
                (&behind[..], segment + FORWARD_HEADER)
            }
            (None, false) => (packets, segment),
        };
        match wire.to {
            WireTo::Udp(addr) => self.substrate().send_each(datagrams, segment, addr),
            WireTo::Framed(id) => {
                let io = self.lock().framed.get(&id).cloned().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotConnected, "no such byte-stream path")
                })?;
                datagrams
                    .chunks(segment)
                    .try_for_each(|datagram| io.send(datagram))
            }
        }
    }

    fn reply(&self, arrival: Arrival, packet: &[u8]) {
        let _ = match arrival {
            Arrival::Udp(addr) => self.substrate().send_to(packet, addr),
            Arrival::Framed(id) => match self.lock().framed.get(&id).cloned() {
                Some(io) => io.send(packet),
                None => Ok(()),
            },
        };
    }

    fn answered(&self, answer: ProbeAnswered) {
        let mut state = self.lock();
        if let Some(sender) = &state.probe_answers
            && sender.send(answer).is_err()
        {
            state.probe_answers = None;
        }
    }

    /// What a QUIC packet's arrival changed: the path machines hear of it,
    /// and a first flight it moved goes again.
    fn heard(&self, heard: Heard<PathKind>) -> SocketAddr {
        if let Some(again) = heard.again {
            self.send_again(again);
        }
        heard.stand_in
    }

    /// Handles one arrival in place: our own datagrams are answered or
    /// reported and dropped; a QUIC packet's stand-in and where it starts
    /// in `datagram` are returned.
    fn arrive(&self, arrival: Arrival, datagram: &[u8]) -> Option<(SocketAddr, usize)> {
        match parse(datagram).ok()? {
            PacketKind::Quic(packet) => {
                let now = self.now_ms();
                let heard = {
                    let mut state = self.lock();
                    let heard = state.peers.arrived_quic(arrival, Header::of(packet), now);
                    if let Some(event) = heard.event {
                        state.tell(event);
                    }
                    heard
                };
                Some((self.heard(heard), 0))
            }
            PacketKind::Sent { host, payload } => {
                let PacketKind::Quic(packet) = parse(payload).ok()? else {
                    return None;
                };
                let now = self.now_ms();
                let heard = {
                    let mut state = self.lock();
                    let heard = match arrival {
                        Arrival::Udp(addr) => {
                            state
                                .peers
                                .arrived_sent(addr, host, Header::of(packet), now)
                        }
                        Arrival::Framed(_) => {
                            state.peers.arrived_quic(arrival, Header::of(packet), now)
                        }
                    };
                    if let Some(event) = heard.event {
                        state.tell(event);
                    }
                    heard
                };
                Some((self.heard(heard), FORWARD_HEADER))
            }
            PacketKind::Probe { from, nonce } => {
                self.lock().peers.probed_from(from, arrival);
                if !self.closed.load(Ordering::SeqCst) {
                    self.reply(arrival, &encode_probe_answer(self.own, nonce));
                }
                None
            }
            PacketKind::ProbeAnswer { from, nonce } => {
                self.lock().peers.probed_from(from, arrival);
                self.answered(ProbeAnswered { from, nonce });
                None
            }
            // Taken before this, by [`LinkSocket::take`].
            PacketKind::Forwarded { .. } => None,
            PacketKind::Delivered { host, payload } => match parse(payload).ok()? {
                PacketKind::Quic(_) => {
                    let now = self.now_ms();
                    let heard = {
                        let mut state = self.lock();
                        let heard =
                            state
                                .peers
                                .arrived_delivered(arrival, host, Header::of(payload), now);
                        if let Some(event) = heard.event {
                            state.tell(event);
                        }
                        heard
                    };
                    Some((self.heard(heard), FORWARD_HEADER))
                }
                PacketKind::Probe { nonce, .. } => {
                    if !self.closed.load(Ordering::SeqCst) {
                        let answer = encode_probe_answer(self.own, nonce);
                        self.reply(arrival, &encode_forwarded(host, &answer));
                    }
                    None
                }
                PacketKind::ProbeAnswer { from, nonce } => {
                    self.answered(ProbeAnswered { from, nonce });
                    None
                }
                PacketKind::Forwarded { .. }
                | PacketKind::Delivered { .. }
                | PacketKind::Sent { .. } => None,
            },
        }
    }
}

impl LinkSocket {
    /// Hands the datagrams at the start of `datagrams` that are for one host
    /// to the forwarder, all at once: how many bytes they are, or `None`
    /// when the first is not to be forwarded.
    fn forward(&self, arrival: Arrival, datagrams: &mut [u8], stride: usize) -> Option<usize> {
        let first = &datagrams[..stride.min(datagrams.len())];
        let Ok(PacketKind::Forwarded { host, .. }) = parse(first) else {
            return None;
        };
        let header = *first.first_chunk::<FORWARD_HEADER>()?;
        let len = datagrams
            .chunks(stride)
            .take_while(|datagram| datagram.len() > FORWARD_HEADER && datagram.starts_with(&header))
            .map(<[u8]>::len)
            .sum();
        let now = self.now_ms();
        let (sink, sender) = {
            let mut state = self.lock();
            let Some(sink) = state.forward_sink.clone() else {
                return Some(len);
            };
            (sink, state.peers.arrived_to_forward(arrival, now))
        };
        sink.arrived(sender, host, &mut datagrams[..len], stride);
        Some(len)
    }

    /// Handles the datagrams one buffer was given, back to back from one
    /// sender: what is to be forwarded is, and quinn's packets are left at
    /// the buffer's start with `meta` saying whose they are. A buffer can
    /// hold several peers' packets, which one forwarder delivers from one
    /// address; quinn takes one peer's from each, so the others' are set
    /// apart for its next look.
    fn take(&self, arrival: Arrival, buf: &mut [u8], meta: &mut RecvMeta) {
        let (len, stride) = (meta.len, meta.stride.max(1));
        let mut kept: Option<(SocketAddr, usize)> = None;
        let (mut read, mut written) = (0, 0);
        while read < len {
            if let Some(forwarded) = self.forward(arrival, &mut buf[read..len], stride) {
                read += forwarded;
                continue;
            }
            let end = (read + stride).min(len);
            let heard = self.arrive(arrival, &buf[read..end]);
            if let Some((stand_in, start)) = heard {
                let packet = read + start..end;
                RECEIVED.fetch_add(packet.len() as u64, Ordering::Relaxed);
                let follows = match kept {
                    None => true,
                    Some((of, size)) => {
                        of == stand_in && packet.len() <= size && written % size == 0
                    }
                };
                let mut state = self.lock();
                // A peer with packets set apart has its later ones after
                // them, or quinn would take the overtaken ones for lost.
                if follows && !state.apart.iter().any(|run| run.stand_in == stand_in) {
                    drop(state);
                    let size = packet.len();
                    kept.get_or_insert((stand_in, size));
                    buf.copy_within(packet, written);
                    written += size;
                } else {
                    let packet = &buf[packet];
                    let last = state.apart.iter_mut().rfind(|run| run.stand_in == stand_in);
                    match last {
                        Some(run) if run.takes(stand_in, packet.len()) => {
                            run.packets.extend_from_slice(packet);
                        }
                        _ => state.apart.push_back(Run {
                            stand_in,
                            stride: packet.len(),
                            packets: packet.to_vec(),
                        }),
                    }
                }
            }
            read = end;
        }
        let (addr, stride) = kept.unwrap_or((meta.addr, 1));
        *meta = RecvMeta {
            addr,
            len: written,
            stride,
            ecn: None,
            dst_ip: None,
        };
    }
}

/// Every datagram any link socket in this process has handed QUIC, in
/// bytes: what a client measuring what a chat costs to open reads, and
/// nothing else depends on.
static RECEIVED: AtomicU64 = AtomicU64::new(0);

/// The bytes this process's links have received so far.
pub fn received_bytes() -> u64 {
    RECEIVED.load(Ordering::Relaxed)
}

impl AsyncUdpSocket for LinkSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(Writable(self))
    }

    /// Only `WouldBlock` reaches quinn: it ends a connection on any other
    /// send error, and a link must outlive the path under it failing (a
    /// network going away, a forwarder gone). Any other failure is a lost
    /// packet, which QUIC recovers from or, if the path never comes back,
    /// the link's idle timeout ends.
    fn try_send(&self, transmit: &Transmit) -> io::Result<()> {
        // ECN marks are not carried by every path, so none are set.
        let segment = transmit.segment_size.unwrap_or(transmit.contents.len());
        let now = self.now_ms();
        if segment >= transmit.contents.len() {
            let sends = {
                let mut state = self.lock();
                if let Some(event) = state.peers.sent(transmit.destination, now) {
                    state.tell(event);
                }
                state
                    .peers
                    .transmit(transmit.destination, transmit.contents)
            };
            return self.send(transmit.destination, transmit.contents, segment, sends);
        }
        let sends: Vec<Sends> = {
            let mut state = self.lock();
            if let Some(event) = state.peers.sent(transmit.destination, now) {
                state.tell(event);
            }
            transmit
                .contents
                .chunks(segment)
                .map(|packet| state.peers.transmit(transmit.destination, packet))
                .collect()
        };
        // Nearly always they all go one way, and so go at once.
        if let Some(first @ Sends::One(_)) = sends.first()
            && sends.iter().all(|sends| sends == first)
        {
            let first = first.clone();
            return self.send(transmit.destination, transmit.contents, segment, first);
        }
        for (at, (packet, sends)) in transmit.contents.chunks(segment).zip(sends).enumerate() {
            match self.send(transmit.destination, packet, segment, sends) {
                // quinn sends the whole transmit again; past the first
                // packet that would send some twice, so the rest are lost.
                Err(error) if at == 0 => return Err(error),
                Err(error) => self.dropped_send(transmit.destination, &error),
                Ok(()) => {}
            }
        }
        Ok(())
    }

    fn poll_recv(
        &self,
        cx: &mut Context,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let mut errors = 0;
        loop {
            let waiting = self.waiting(cx, bufs, meta);
            if waiting > 0 {
                return Poll::Ready(Ok(waiting));
            }
            let framed = self.framed_arrivals(bufs, meta);
            if framed > 0 {
                return Poll::Ready(Ok(framed));
            }
            let received = match self.substrate().poll_recv(cx, bufs, meta) {
                Poll::Ready(Ok(received)) => received,
                // A substrate that cannot register a wakeup: try again
                // on the runtime's next turn.
                Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::WouldBlock => {
                    cx.waker().wake_by_ref();
                    return Poll::Pending;
                }
                // quinn ends the endpoint, and every link on it, on a
                // receive error; a network change says nothing about
                // the next datagram.
                Poll::Ready(Err(error)) => {
                    self.drops.receive_errors.fetch_add(1, Ordering::Relaxed);
                    tracing::debug!(%error, "link socket skipped a receive error");
                    errors += 1;
                    if errors >= RECV_ERRORS_PER_POLL {
                        cx.waker().wake_by_ref();
                        return Poll::Pending;
                    }
                    continue;
                }
                Poll::Pending => return Poll::Pending,
            };
            for (buf, meta) in bufs.iter_mut().zip(meta.iter_mut()).take(received) {
                self.take(Arrival::Udp(meta.addr), buf, meta);
            }
            if meta[..received].iter().any(|meta| meta.len > 0) {
                return Poll::Ready(Ok(received));
            }
        }
    }

    /// As many as the path under it takes at once: see
    /// [`Datagrams::send_segments`].
    fn max_transmit_segments(&self) -> usize {
        self.substrate().send_segments()
    }

    fn max_receive_segments(&self) -> usize {
        self.substrate().receive_segments()
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        // quinn refuses IPv6 destinations from an IPv4 socket, and every
        // stand-in is IPv6.
        let addr = self.substrate().local_addr()?;
        Ok(match addr.ip() {
            IpAddr::V4(ip) => SocketAddr::new(IpAddr::V6(ip.to_ipv6_mapped()), addr.port()),
            IpAddr::V6(_) => addr,
        })
    }
}

impl LinkSocket {
    /// Fills `bufs` with what was set apart by an earlier receive, and
    /// registers quinn to be woken for what byte streams bring.
    fn waiting(&self, cx: &Context, bufs: &mut [IoSliceMut<'_>], meta: &mut [RecvMeta]) -> usize {
        let mut state = self.lock();
        if !state
            .recv_waker
            .as_ref()
            .is_some_and(|waker| waker.will_wake(cx.waker()))
        {
            state.recv_waker = Some(cx.waker().clone());
        }
        let mut filled = 0;
        while filled < bufs.len().min(meta.len()) {
            let Some(run) = state.apart.front_mut() else {
                break;
            };
            // A buffer sized for one packet takes one.
            let most = (bufs[filled].len() / run.stride) * run.stride;
            let len = run.packets.len().min(most);
            if len == 0 {
                state.apart.pop_front();
                continue;
            }
            bufs[filled][..len].copy_from_slice(&run.packets[..len]);
            meta[filled] = RecvMeta {
                addr: run.stand_in,
                len,
                stride: run.stride,
                ecn: None,
                dst_ip: None,
            };
            if len == run.packets.len() {
                state.apart.pop_front();
            } else {
                run.packets.drain(..len);
            }
            filled += 1;
        }
        filled
    }

    /// Fills `bufs` with the packets byte streams brought for quinn, one to
    /// a buffer.
    fn framed_arrivals(&self, bufs: &mut [IoSliceMut<'_>], meta: &mut [RecvMeta]) -> usize {
        let mut filled = 0;
        while filled < bufs.len().min(meta.len()) {
            let Some((path, packet)) = self.lock().inbound.pop_front() else {
                break;
            };
            let buf = &mut bufs[filled];
            if packet.len() > buf.len() {
                continue;
            }
            buf[..packet.len()].copy_from_slice(&packet);
            meta[filled].len = packet.len();
            meta[filled].stride = packet.len();
            self.take(Arrival::Framed(path), buf, &mut meta[filled]);
            if meta[filled].len > 0 {
                filled += 1;
            }
        }
        filled
    }

    /// Sends packets back to back, each of `segment` bytes but the last,
    /// where [`Peers`] said they go.
    fn send(
        &self,
        destination: SocketAddr,
        packets: &[u8],
        segment: usize,
        sends: Sends,
    ) -> io::Result<()> {
        let put = |wire: Result<Wire, NoPath>| {
            wire.map_err(no_path)
                .and_then(|wire| self.put_each(wire, packets, segment))
        };
        match sends {
            Sends::NotStandIn => {
                self.dropped_send(destination, &no_path(NoPath(socket_core::NOT_A_STAND_IN)));
                Ok(())
            }
            Sends::Nowhere => Ok(()),
            Sends::One(wire) => match put(wire) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => Err(error),
                Err(error) => {
                    self.dropped_send(destination, &error);
                    Ok(())
                }
                Ok(()) => Ok(()),
            },
            Sends::All(wires) => {
                // One path refusing is a lost copy; only every path being
                // full holds quinn back.
                let mut blocked = !wires.is_empty();
                for wire in wires {
                    match put(wire) {
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                        Err(error) => {
                            self.dropped_send(destination, &error);
                            blocked = false;
                        }
                        Ok(()) => blocked = false,
                    }
                }
                if blocked {
                    Err(io::ErrorKind::WouldBlock.into())
                } else {
                    Ok(())
                }
            }
        }
    }
}

struct Writable(Arc<LinkSocket>);

impl fmt::Debug for Writable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Writable").finish()
    }
}

impl UdpPoller for Writable {
    /// Each link has a poller of its own, but a substrate's readiness, a
    /// tokio socket's among them, wakes only the waker of its last poll.
    /// The substrate is polled with one waker that wakes every link
    /// waiting, so no link's packets wait on a wakeup another link took.
    fn poll_writable(self: Pin<&mut Self>, cx: &mut Context) -> Poll<io::Result<()>> {
        let waiters = &self.0.send_waiters;
        // Registered before the poll, so readiness that comes in between
        // still wakes this link.
        waiters.wait(cx.waker());
        let shared = Waker::from(waiters.clone());
        let ready = self
            .0
            .substrate()
            .poll_send_ready(&mut Context::from_waker(&shared));
        if ready.is_ready() {
            waiters.forget(cx.waker());
        }
        ready
    }
}

/// The links waiting for the substrate to take a send: one wake of the
/// substrate's wakes them all.
#[derive(Default)]
struct SendWaiters(Mutex<Vec<Waker>>);

impl SendWaiters {
    fn waiting(&self) -> std::sync::MutexGuard<'_, Vec<Waker>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn wait(&self, waker: &Waker) {
        let mut waiting = self.waiting();
        if !waiting.iter().any(|held| held.will_wake(waker)) {
            waiting.push(waker.clone());
        }
    }

    fn forget(&self, waker: &Waker) {
        self.waiting().retain(|held| !held.will_wake(waker));
    }
}

impl std::task::Wake for SendWaiters {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let waiting = std::mem::take(&mut *self.waiting());
        for waker in waiting {
            waker.wake();
        }
    }
}

/// An address in its plain family: an IPv4-mapped IPv6 address as IPv4,
/// the form the OS socket reports arrivals in.
pub(crate) fn plain(addr: SocketAddr) -> SocketAddr {
    match addr {
        SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
            Some(ip) => SocketAddr::new(ip.into(), v6.port()),
            None => addr,
        },
        SocketAddr::V4(_) => addr,
    }
}

/// A path in the address family the OS socket reports arrivals in.
fn plain_path(path: Path) -> Path {
    match path {
        Path::Direct(addr) => Path::Direct(plain(addr)),
        Path::Punched(addr) => Path::Punched(plain(addr)),
        path => path,
    }
}

fn bind_udp(bind: SocketAddr, remembered_port: Option<u16>) -> io::Result<std::net::UdpSocket> {
    if bind.port() == 0
        && let Some(port) = remembered_port.filter(|port| *port != 0)
        && let Ok(socket) = bind_again(bind.ip(), port)
    {
        return Ok(socket);
    }
    bind_one(bind.ip(), bind.port())
}

/// Binds a port the profile had before, which peers may know, where that
/// brings them here ([`crate::platform::firewall::may_listen`]).
fn bind_again(ip: IpAddr, port: u16) -> io::Result<std::net::UdpSocket> {
    if ip.is_unspecified() && !crate::platform::firewall::may_listen() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    bind_one(ip, port)
}

/// Binds the profile's socket at `ip` and `port`, the port its own alone
/// ([`crate::platform::claim_port`]).
fn bind_one(ip: IpAddr, port: u16) -> io::Result<std::net::UdpSocket> {
    let at = SocketAddr::new(ip, port);
    if !ip.is_unspecified() {
        return bind_claimed(udp_socket(socket2::Domain::for_address(at))?, at);
    }
    match dual_stack_socket() {
        Ok(_) if port == 0 => bind_any_dual_stack(),
        Ok(socket) => bind_claimed(socket, SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), port)),
        // No IPv6 on this host: IPv4 alone.
        Err(_) => bind_claimed(
            udp_socket(socket2::Domain::IPV4)?,
            SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), port),
        ),
    }
}

/// Binds a dual-stack socket on a port free in both families.
///
/// macOS picks the port for an IPv6 socket without looking at the IPv4 ones,
/// so it can pick a port another program holds there, and that program then
/// gets the datagrams IPv4 peers send here. Asked for a port by number, it
/// looks at both and refuses: so the port it picked is asked for again.
fn bind_any_dual_stack() -> io::Result<std::net::UdpSocket> {
    /// Each try fails only as often as a port is held on IPv4, so running
    /// out of them means hardly a port is free.
    const TRIES: usize = 100;
    let bind = |port| {
        bind_claimed(
            dual_stack_socket()?,
            SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), port),
        )
    };
    let mut refused = io::ErrorKind::AddrInUse.into();
    for _ in 0..TRIES {
        let port = bind(0)?.local_addr()?.port();
        match bind(port) {
            Ok(socket) => return Ok(socket),
            Err(error) => refused = error,
        }
    }
    Err(refused)
}

fn bind_claimed(socket: socket2::Socket, at: SocketAddr) -> io::Result<std::net::UdpSocket> {
    crate::platform::claim_port(&socket)?;
    socket.bind(&at.into())?;
    Ok(socket.into())
}

/// How much may wait in the system for this process to read it. One socket
/// carries every link, and what arrives past this is dropped: on a busy
/// machine it may be a tenth of a second before the process runs again,
/// which at 100 Mbit/s is over a megabyte.
const RECEIVE_BUFFER: usize = 2 * 1024 * 1024;

/// The same for a relay, whose one socket carries every account's links. A
/// thousand hosts sending 100 KB a second each overran a buffer of 2 MiB
/// now and then, and the 208 KiB Debian gives unasked all the time.
const RELAY_RECEIVE_BUFFER: usize = 8 * 1024 * 1024;

/// Asks for `size` bytes of receive buffer, unless it has more. The system
/// caps it (Linux's `net.core.rmem_max`) or refuses; what it gives serves.
fn widen(socket: &socket2::Socket, size: usize) {
    if socket.recv_buffer_size().is_ok_and(|now| now < size) {
        let _ = socket.set_recv_buffer_size(size);
    }
}

fn udp_socket(domain: socket2::Domain) -> io::Result<socket2::Socket> {
    let socket = socket2::Socket::new(domain, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
    widen(&socket, RECEIVE_BUFFER);
    Ok(socket)
}

fn dual_stack_socket() -> io::Result<socket2::Socket> {
    let socket = udp_socket(socket2::Domain::IPV6)?;
    socket.set_only_v6(false)?;
    Ok(socket)
}

/// The most bytes one send may hold, however many datagrams they are: what
/// one UDP datagram may carry over IPv4.
const MAX_SEND_BYTES: usize = 65_507;

/// The OS socket. Addresses cross it in their plain family: an IPv4 peer
/// on the dual-stack socket reads as IPv4, not as an IPv4-mapped IPv6
/// address, so a path learned in one form matches arrivals in the other.
struct Udp {
    /// None only while it is bound afresh.
    socket: RwLock<Option<Bound>>,
    v6: bool,
    /// Whether the socket is this layer's to bind afresh, rather than one
    /// a caller bound and holds.
    rebindable: bool,
}

/// A bound socket, and what the system was found to do with it: how many
/// datagrams it takes in one send and hands over in one receive.
struct Bound {
    socket: tokio::net::UdpSocket,
    able: UdpSocketState,
}

impl Udp {
    fn new(socket: std::net::UdpSocket, rebindable: bool) -> io::Result<Self> {
        let v6 = socket.local_addr()?.is_ipv6();
        Ok(Self {
            socket: RwLock::new(Some(Self::receiving(socket)?)),
            v6,
            rebindable,
        })
    }

    /// `socket` made ready for the runtime, its receives deaf to ICMP
    /// unreachables ([`crate::platform::ignore_unreachable`]), a caller's
    /// socket too.
    fn receiving(socket: std::net::UdpSocket) -> io::Result<Bound> {
        crate::platform::ignore_unreachable(&socket)?;
        let able = UdpSocketState::new((&socket).into())?;
        socket.set_nonblocking(true)?;
        Ok(Bound {
            able,
            socket: tokio::net::UdpSocket::from_std(socket)?,
        })
    }

    fn with<T>(&self, use_socket: impl FnOnce(&Bound) -> io::Result<T>) -> io::Result<T> {
        match &*self
            .socket
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
        {
            Some(socket) => use_socket(socket),
            None => Err(io::ErrorKind::WouldBlock.into()),
        }
    }
}

impl Datagrams for Udp {
    fn send_to(&self, buf: &[u8], to: SocketAddr) -> io::Result<()> {
        self.send_each(buf, buf.len(), to)
    }

    fn send_each(&self, datagrams: &[u8], segment: usize, to: SocketAddr) -> io::Result<()> {
        let to = match (self.v6, to.ip()) {
            (true, IpAddr::V4(ip)) => SocketAddr::new(ip.to_ipv6_mapped().into(), to.port()),
            (false, IpAddr::V6(ip)) => match ip.to_ipv4_mapped() {
                Some(ip) => SocketAddr::new(ip.into(), to.port()),
                None => to,
            },
            _ => to,
        };
        self.with(|Bound { socket, able }| {
            // As many at once as the system takes, and never past the most
            // bytes one datagram may hold, which bounds them all together.
            let most = able
                .max_gso_segments()
                .min(MAX_SEND_BYTES / segment.max(1))
                .max(1);
            for contents in datagrams.chunks(segment.max(1) * most) {
                let transmit = Transmit {
                    destination: to,
                    ecn: None,
                    contents,
                    segment_size: (contents.len() > segment).then_some(segment),
                    src_ip: None,
                };
                socket.try_io(tokio::io::Interest::WRITABLE, || {
                    able.try_send(socket.into(), &transmit)
                })?;
            }
            Ok(())
        })
    }

    fn send_segments(&self) -> usize {
        self.with(|bound| Ok(bound.able.max_gso_segments()))
            .unwrap_or(1)
    }

    fn receive_segments(&self) -> usize {
        self.with(|bound| Ok(bound.able.gro_segments()))
            .unwrap_or(1)
    }

    fn poll_send_ready(&self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &*self
            .socket
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
        {
            Some(bound) => bound.socket.poll_send_ready(cx),
            None => Poll::Ready(Ok(())),
        }
    }

    fn poll_recv(
        &self,
        cx: &mut Context<'_>,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let guard = self
            .socket
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(Bound { socket, able }) = &*guard else {
            return Poll::Ready(Err(io::ErrorKind::WouldBlock.into()));
        };
        loop {
            std::task::ready!(socket.poll_recv_ready(cx))?;
            let received = socket.try_io(tokio::io::Interest::READABLE, || {
                able.recv(socket.into(), bufs, meta)
            });
            match received {
                Ok(received) => {
                    // plain keeps a link-local sender's scope, which the
                    // answer needs to find its interface.
                    for meta in &mut meta[..received] {
                        meta.addr = plain(meta.addr);
                    }
                    return Poll::Ready(Ok(received));
                }
                // Nothing to read after all; wait again.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                // An earlier send's ICMP unreachable says nothing about this
                // receive. Our sockets don't report one (`receiving`); this
                // is for an OS that does all the same.
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused
                    ) => {}
                Err(error) => return Poll::Ready(Err(error)),
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.with(|bound| bound.socket.local_addr())
    }

    /// Closes the socket and binds its address again: the port peers know
    /// stays, or any port when another took it in between.
    fn rebind(&self) -> io::Result<bool> {
        if !self.rebindable {
            return Ok(false);
        }
        let mut held = self
            .socket
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(old) = held.take() else {
            return Ok(false);
        };
        let at = match old.socket.local_addr() {
            Ok(at) => at,
            Err(error) => {
                *held = Some(old);
                return Err(error);
            }
        };
        drop(old);
        let fresh = bind_again(at.ip(), at.port()).or_else(|_| bind_one(at.ip(), 0))?;
        *held = Some(Self::receiving(fresh)?);
        Ok(true)
    }
}

/// A dialled connection's claim on its stand-in, for as long as the
/// connection is held.
pub struct DialHold {
    socket: std::sync::Weak<LinkSocket>,
    stand_in: SocketAddr,
}

impl Drop for DialHold {
    fn drop(&mut self) {
        if let Some(socket) = self.socket.upgrade() {
            socket.lock().peers.dial_ended(self.stand_in);
        }
    }
}

/// A stand-in a connection dialled to this host is shaking hands at.
#[derive(Debug)]
pub struct HandshakeHold {
    socket: std::sync::Weak<LinkSocket>,
    stand_in: SocketAddr,
}

impl Drop for HandshakeHold {
    fn drop(&mut self) {
        if let Some(socket) = self.socket.upgrade() {
            socket.lock().peers.handshake_ended(self.stand_in);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use core_ring::trust::PairingUpdate;

    use super::*;
    use crate::identity::DeviceIdentity;
    use crate::trust::{SharedTrustStore, TrustStore};

    /// An in-memory substrate: what was sent, and what to receive next.
    #[derive(Default)]
    struct Fake {
        sent: Mutex<Vec<(SocketAddr, Vec<u8>)>>,
        /// What arrives, and the size of each datagram in it where one
        /// receive gathers several.
        incoming: Mutex<VecDeque<(SocketAddr, Vec<u8>, usize)>>,
        blocked: Mutex<Vec<SocketAddr>>,
        /// Addresses every send to fails, as on a network that went away.
        unreachable: Mutex<Vec<SocketAddr>>,
        /// Receive errors to report before the next datagram.
        recv_errors: Mutex<usize>,
    }

    impl Fake {
        fn push(&self, from: SocketAddr, datagram: &[u8]) {
            self.incoming
                .lock()
                .unwrap()
                .push_back((from, datagram.to_vec(), datagram.len()));
        }

        /// Has one receive gather `datagrams`, as the system does those of
        /// one size from one sender; only the last may be shorter.
        fn gather(&self, from: SocketAddr, datagrams: &[Vec<u8>]) {
            let gathered = (from, datagrams.concat(), datagrams[0].len());
            self.incoming.lock().unwrap().push_back(gathered);
        }

        fn take_sent(&self) -> Vec<(SocketAddr, Vec<u8>)> {
            std::mem::take(&mut self.sent.lock().unwrap())
        }
    }

    impl Datagrams for Fake {
        fn send_to(&self, buf: &[u8], to: SocketAddr) -> io::Result<()> {
            if self.blocked.lock().unwrap().contains(&to) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            if self.unreachable.lock().unwrap().contains(&to) {
                return Err(io::ErrorKind::NetworkUnreachable.into());
            }
            self.sent.lock().unwrap().push((to, buf.to_vec()));
            Ok(())
        }

        fn poll_recv(
            &self,
            _cx: &mut Context<'_>,
            bufs: &mut [IoSliceMut<'_>],
            meta: &mut [RecvMeta],
        ) -> Poll<io::Result<usize>> {
            let mut errors = self.recv_errors.lock().unwrap();
            if *errors > 0 {
                *errors -= 1;
                return Poll::Ready(Err(io::ErrorKind::NetworkDown.into()));
            }
            drop(errors);
            match self.incoming.lock().unwrap().pop_front() {
                Some((addr, datagrams, stride)) => {
                    bufs[0][..datagrams.len()].copy_from_slice(&datagrams);
                    meta[0] = RecvMeta {
                        addr,
                        len: datagrams.len(),
                        stride,
                        ecn: None,
                        dst_ip: None,
                    };
                    Poll::Ready(Ok(1))
                }
                None => Poll::Pending,
            }
        }

        fn local_addr(&self) -> io::Result<SocketAddr> {
            Ok("192.0.2.1:4000".parse().unwrap())
        }
    }

    fn fake_socket() -> (Arc<Fake>, Arc<LinkSocket>, HostId) {
        let fake = Arc::new(Fake::default());
        let own = HostId::new_v4();
        let socket = LinkSocket::bind(fake.clone(), own).unwrap();
        (fake, socket, own)
    }

    fn transmit(destination: SocketAddr, contents: &[u8]) -> Transmit<'_> {
        Transmit {
            destination,
            ecn: None,
            contents,
            segment_size: None,
            src_ip: None,
        }
    }

    /// A substrate not yet writable that, as tokio's `poll_send_ready`
    /// does, keeps only the waker of the last poll.
    #[derive(Default)]
    struct NotYetWritable {
        writable: std::sync::atomic::AtomicBool,
        waker: Mutex<Option<Waker>>,
    }

    impl NotYetWritable {
        fn becomes_writable(&self) {
            self.writable.store(true, Ordering::SeqCst);
            if let Some(waker) = self.waker.lock().unwrap().take() {
                waker.wake();
            }
        }
    }

    impl Datagrams for NotYetWritable {
        fn send_to(&self, _buf: &[u8], _to: SocketAddr) -> io::Result<()> {
            Ok(())
        }

        fn poll_send_ready(&self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            if self.writable.load(Ordering::SeqCst) {
                return Poll::Ready(Ok(()));
            }
            *self.waker.lock().unwrap() = Some(cx.waker().clone());
            Poll::Pending
        }

        fn poll_recv(
            &self,
            _cx: &mut Context<'_>,
            _bufs: &mut [IoSliceMut<'_>],
            _meta: &mut [RecvMeta],
        ) -> Poll<io::Result<usize>> {
            Poll::Pending
        }

        fn local_addr(&self) -> io::Result<SocketAddr> {
            Ok("192.0.2.1:4000".parse().unwrap())
        }
    }

    /// A waker that counts its wakes.
    #[derive(Default)]
    struct Wakes(AtomicU64);

    impl std::task::Wake for Wakes {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Every link on the socket has its own poller, and a freshly bound
    /// socket is not writable until the OS says so. A launch dials its
    /// hosts within a millisecond of each other, so each link's first
    /// packets wait on that at once: each must be woken when it comes, or a
    /// link's first flight waits for its retransmit timer, a second at the
    /// start of a handshake.
    #[test]
    fn every_link_waiting_to_send_is_woken_when_the_socket_is_writable() {
        let substrate = Arc::new(NotYetWritable::default());
        let socket = LinkSocket::bind(substrate.clone(), HostId::new_v4()).unwrap();
        let mut first = socket.clone().create_io_poller();
        let mut second = socket.clone().create_io_poller();
        let first_wakes = Arc::new(Wakes::default());
        let second_wakes = Arc::new(Wakes::default());
        let first_waker = Waker::from(first_wakes.clone());
        let second_waker = Waker::from(second_wakes.clone());
        assert!(
            first
                .as_mut()
                .poll_writable(&mut Context::from_waker(&first_waker))
                .is_pending()
        );
        assert!(
            second
                .as_mut()
                .poll_writable(&mut Context::from_waker(&second_waker))
                .is_pending()
        );

        substrate.becomes_writable();

        assert_eq!(first_wakes.0.load(Ordering::SeqCst), 1, "the first link");
        assert_eq!(second_wakes.0.load(Ordering::SeqCst), 1, "the second link");
        assert!(
            first
                .as_mut()
                .poll_writable(&mut Context::from_waker(&first_waker))
                .is_ready()
        );
    }

    /// One poll of quinn's receive side: the stand-in and the packet, or
    /// nothing if the socket kept everything to itself.
    fn receive(socket: &LinkSocket) -> Option<(SocketAddr, Vec<u8>)> {
        let mut storage = [0u8; 2048];
        let mut bufs = [IoSliceMut::new(&mut storage)];
        let mut meta = [RecvMeta::default()];
        let waker = futures_util::task::noop_waker();
        let mut cx = Context::from_waker(&waker);
        match socket.poll_recv(&mut cx, &mut bufs, &mut meta) {
            Poll::Ready(Ok(1)) => Some((meta[0].addr, bufs[0][..meta[0].len].to_vec())),
            Poll::Pending => None,
            other => panic!("unexpected receive: {other:?}"),
        }
    }

    /// A short-header QUIC packet: the fixed bit set.
    const QUIC: &[u8] = &[0x40, 1, 2, 3, 4];

    #[test]
    fn socket_parses_each_kind_by_the_fixed_bit() {
        let host = HostId::new_v4();
        assert_eq!(parse(QUIC), Ok(PacketKind::Quic(QUIC)));
        // A long header has the fixed bit too.
        let long = [0xc0, 0, 0, 0, 1];
        assert_eq!(parse(&long), Ok(PacketKind::Quic(&long)));

        let forwarded = encode_forwarded(host, QUIC);
        assert_eq!(forwarded.len(), FORWARD_HEADER + QUIC.len());
        assert_eq!(
            parse(&forwarded),
            Ok(PacketKind::Forwarded {
                host,
                payload: QUIC
            })
        );
        let delivered = encode_delivered(host, QUIC);
        assert_eq!(delivered.len(), FORWARD_HEADER + QUIC.len());
        assert_eq!(
            parse(&delivered),
            Ok(PacketKind::Delivered {
                host,
                payload: QUIC
            })
        );
        assert_eq!(
            parse(&encode_probe(host, 7)),
            Ok(PacketKind::Probe {
                from: host,
                nonce: 7
            })
        );
        assert_eq!(
            parse(&encode_probe_answer(host, u64::MAX)),
            Ok(PacketKind::ProbeAnswer {
                from: host,
                nonce: u64::MAX
            })
        );

        let sent = encode_sent(host, QUIC);
        assert_eq!(
            parse(&sent),
            Ok(PacketKind::Sent {
                host,
                payload: QUIC
            })
        );

        assert_eq!(parse(&[]), Err(Malformed::Empty));
        assert_eq!(parse(&[0x05, 0]), Err(Malformed::UnknownKind(0x05)));
        // A header with nothing behind it, and probes of the wrong length.
        assert_eq!(parse(&forwarded[..FORWARD_HEADER]), Err(Malformed::Length));
        assert_eq!(
            parse(&encode_probe(host, 7)[..socket_core::PROBE_LEN - 1]),
            Err(Malformed::Length)
        );
        let mut long_probe = encode_probe(host, 7).to_vec();
        long_probe.push(0);
        assert_eq!(parse(&long_probe), Err(Malformed::Length));
    }

    #[test]
    fn socket_endpoints_never_offer_to_grease_the_fixed_bit() {
        let config = format!("{:?}", crate::identity::quic_endpoint_config());
        assert!(config.contains("grease_quic_bit: false"), "{config}");
    }

    /// A known host probing from another of its addresses is known there
    /// from then on: its link's packets from that address reach the same
    /// stand-in, so its path machine can move the link there.
    #[test]
    fn socket_tells_a_link_when_its_packets_go_another_way() {
        let (_fake, socket, _own) = fake_socket();
        let (peer, other) = (HostId::new_v4(), HostId::new_v4());
        let direct = Path::Direct("192.168.1.9:7000".parse().unwrap());
        socket.set_carrying(peer, direct);
        socket.set_carrying(other, direct);
        let (moves, others) = (Moves::default(), Moves::default());
        socket.count_moves(socket.stand_in(peer), &moves);
        socket.count_moves(socket.stand_in(other), &others);

        socket.set_carrying(peer, direct);
        assert_eq!(moves.count(), 0, "it stayed where it was");
        socket.set_carrying(peer, Path::Forwarded(LinkId(3)));
        assert_eq!((moves.count(), others.count()), (1, 0));
        socket.rebind(Arc::new(Fake::default()));
        assert_eq!((moves.count(), others.count()), (2, 1), "a new network");
    }

    /// Packets that go unanswered on the path carrying a host report it
    /// silent, over and over; one arriving there starts afresh. A packet
    /// sent long after an exchange's last, which nobody answers, does not.
    #[test]
    fn socket_reports_a_path_silent_while_nothing_answers_on_it() {
        let mut peers = Peers::<PathKind>::default();
        peers.report_arrivals(true);
        let (host, addr) = (HostId::new_v4(), "192.168.1.9:7000".parse().unwrap());
        let stand_in = peers.stand_in(host, 0);
        peers.set_carrying(host, Path::Direct(addr), 0);
        let mut reports = |at: &[u64]| -> Vec<u64> {
            let silent = |now: &u64| peers.sent(stand_in, *now).is_some();
            let told = at.iter().copied().filter(silent).collect();
            peers.arrived_sent(addr, host, Header::of(&[0x40]), *at.last().unwrap());
            told
        };
        assert_eq!(reports(&[0, 100, 300, 700, 900, 1_500]), vec![700, 1_500]);
        assert_eq!(reports(&[1_600, 1_900]), Vec::<u64>::new());
        assert_eq!(reports(&[2_000, 12_000, 12_100]), Vec::<u64>::new());
    }

    #[test]
    fn socket_knows_a_host_at_the_address_it_probes_from() {
        let (fake, socket, _own) = fake_socket();
        let peer = HostId::new_v4();
        let (first, second): (SocketAddr, SocketAddr) = (
            "127.0.0.1:7000".parse().unwrap(),
            "192.168.1.9:7000".parse().unwrap(),
        );
        socket.set_carrying(peer, Path::Direct(first));
        let stand_in = socket.stand_in(peer);

        fake.push(second, &encode_probe(peer, 7));
        assert_eq!(
            receive(&socket),
            None,
            "a probe is answered, not handed to quinn"
        );
        fake.push(second, QUIC);
        assert_eq!(receive(&socket).map(|(at, _)| at), Some(stand_in));

        // A host this socket never heard of teaches it nothing.
        let stranger = HostId::new_v4();
        let third: SocketAddr = "192.168.1.10:7000".parse().unwrap();
        fake.push(third, &encode_probe(stranger, 8));
        assert_eq!(receive(&socket), None);
        fake.push(third, QUIC);
        assert_ne!(receive(&socket).map(|(at, _)| at), Some(stand_in));
        assert_eq!(socket.peer_of(socket.stand_in_at(third)), None);
    }

    /// A known host probing from an address that so far only sent this
    /// host packets it could not name, as a peer's dead connection to this
    /// host's last run does, is known there from then on.
    #[test]
    fn socket_knows_a_host_probing_from_where_strays_came_from() {
        let (fake, socket, _own) = fake_socket();
        let peer = HostId::new_v4();
        let punched: SocketAddr = "192.168.1.9:7000".parse().unwrap();
        socket.set_carrying(peer, Path::Forwarded(LinkId(3)));
        let stand_in = socket.stand_in(peer);
        fake.push(punched, QUIC);
        let (stray, _) = receive(&socket).unwrap();
        assert_ne!(stray, stand_in);

        fake.push(punched, &encode_probe(peer, 7));
        assert_eq!(receive(&socket), None);
        fake.push(punched, QUIC);
        assert_eq!(receive(&socket).map(|(at, _)| at), Some(stand_in));
    }

    /// A known host probing from an address this host is still dialling
    /// unnamed leaves that address to the dial: quinn's client would drop
    /// the handshake's answers arriving at the host's stand-in instead.
    #[test]
    fn socket_leaves_an_address_a_dial_is_unnamed_at_to_the_dial() {
        let (fake, socket, _own) = fake_socket();
        let peer = HostId::new_v4();
        let (known, dialled): (SocketAddr, SocketAddr) = (
            "127.0.0.1:7000".parse().unwrap(),
            "192.168.1.9:7000".parse().unwrap(),
        );
        socket.set_carrying(peer, Path::Direct(known));
        let dial = socket.stand_in_at(dialled);

        fake.push(dialled, &encode_probe(peer, 7));
        assert_eq!(receive(&socket), None);
        fake.push(dialled, QUIC);
        assert_eq!(
            receive(&socket).map(|(at, _)| at),
            Some(dial),
            "the answer reaches the dial"
        );
        assert!(socket.name(dial, peer), "and its handshake names it");
    }

    /// A host's packets name it, so they reach its stand-in from any of
    /// its addresses, however it was last heard: its path machine can move
    /// the link to a new one, and a connection it begins from somewhere new
    /// is heard where quinn knows it. A packet naming no one from the same
    /// address is a stranger's.
    #[test]
    fn socket_hears_a_host_naming_itself_from_any_address() {
        let (fake, socket, _own) = fake_socket();
        let peer = HostId::new_v4();
        let (first, second): (SocketAddr, SocketAddr) = (
            "127.0.0.1:7000".parse().unwrap(),
            "192.168.1.9:7000".parse().unwrap(),
        );
        socket.set_carrying(peer, Path::Direct(first));
        let stand_in = socket.stand_in(peer);

        fake.push(second, &encode_sent(peer, QUIC));
        assert_eq!(receive(&socket), Some((stand_in, QUIC.to_vec())));
        // What it sends from there naming no one, as a packet for this
        // host to forward does, is its too.
        fake.push(second, QUIC);
        assert_eq!(receive(&socket).map(|(at, _)| at), Some(stand_in));

        // Never heard of before, a host is known from its first packet.
        let stranger = HostId::new_v4();
        let third: SocketAddr = "192.168.1.10:7000".parse().unwrap();
        fake.push(third, &encode_sent(stranger, QUIC));
        assert_eq!(
            receive(&socket).map(|(at, _)| at),
            Some(socket.stand_in(stranger))
        );
    }

    /// The relay reads only raw QUIC from a host: what goes to it goes raw
    /// even once its stand-in is named for its host.
    #[test]
    fn socket_sends_the_relay_raw_quic() {
        let (fake, socket, _own) = fake_socket();
        let relay_addr: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay_addr);
        socket.add_forwarding(LinkId(5), via, PathKind::RelayUdp);
        let relay = HostId::new_v4();
        assert!(socket.name(via, relay));
        socket.try_send(&transmit(via, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(relay_addr, QUIC.to_vec())]);

        // A redial once its link went finds the relay named at its address.
        socket.remove_forwarding(LinkId(5));
        let again = socket.stand_in_at(relay_addr);
        assert_eq!(socket.peer_of(again), Some(relay));
        socket.try_send(&transmit(again, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(relay_addr, QUIC.to_vec())]);
    }

    /// A relay names its peers by account as well, so a packet naming its
    /// sender is heard there as any packet from its address.
    #[test]
    fn socket_of_a_relay_hears_a_named_packet_by_its_address() {
        let (fake, socket, _own) = fake_socket();
        socket.serve_accounts();
        let peer = HostId::new_v4();
        let from: SocketAddr = "192.168.1.9:7000".parse().unwrap();
        socket.set_carrying(peer, Path::Direct(from));
        fake.push(from, &encode_sent(HostId::new_v4(), QUIC));
        assert_eq!(
            receive(&socket).map(|(at, _)| at),
            Some(socket.stand_in(peer)),
            "the address names the sender"
        );
        socket
            .try_send(&transmit(socket.stand_in(peer), QUIC))
            .unwrap();
        assert_eq!(fake.take_sent(), vec![(from, QUIC.to_vec())], "sent raw");
    }

    /// A first flight's route collapses to the path the peer answers on,
    /// even one the flight did not name: a host known at another address,
    /// or a flight that found no candidate at all.
    #[test]
    fn socket_carries_a_first_flight_where_the_peer_answers() {
        let (fake, socket, own) = fake_socket();
        let peer = HostId::new_v4();
        let (named, elsewhere): (SocketAddr, SocketAddr) = (
            "192.168.1.9:7000".parse().unwrap(),
            "192.168.1.10:7000".parse().unwrap(),
        );
        socket.set_carrying(peer, Path::Direct(elsewhere));
        socket.send_on_all(peer, vec![Path::Direct(named)], false);
        fake.push(elsewhere, QUIC);
        assert_eq!(
            receive(&socket).map(|(at, _)| at),
            Some(socket.stand_in(peer))
        );
        assert_eq!(socket.carrying(peer), Some(Path::Direct(elsewhere)));

        socket.send_on_all(peer, Vec::new(), false);
        fake.push(elsewhere, QUIC);
        receive(&socket);
        assert_eq!(socket.carrying(peer), Some(Path::Direct(elsewhere)));
        socket
            .try_send(&transmit(socket.stand_in(peer), QUIC))
            .unwrap();
        assert_eq!(fake.take_sent(), vec![(elsewhere, encode_sent(own, QUIC))]);
    }

    /// The path a first flight settles on is only the first to answer:
    /// until a link comes up on it no dial trusts it, so the next goes out
    /// on every candidate again rather than only where it was turned away.
    #[test]
    fn socket_trusts_a_first_flights_path_only_once_a_link_comes_up_on_it() {
        let (fake, socket, own) = fake_socket();
        let peer = HostId::new_v4();
        let (refusing, real): (SocketAddr, SocketAddr) = (
            "192.168.1.9:7000".parse().unwrap(),
            "192.168.1.10:7000".parse().unwrap(),
        );
        let stand_in = socket.dial_on_all(
            peer,
            vec![Path::Direct(refusing), Path::Direct(real)],
            false,
        );
        fake.push(refusing, QUIC);
        receive(&socket);
        assert_eq!(socket.carrying(peer), Some(Path::Direct(refusing)));
        assert_eq!(socket.trusted_route(peer), None, "nothing linked on it");

        fake.take_sent();
        socket.dial_on_all(peer, vec![Path::Direct(real)], false);
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(real, encode_sent(own, QUIC))]);

        fake.push(real, QUIC);
        receive(&socket);
        socket.reclaim(peer);
        assert_eq!(socket.trusted_route(peer), Some(Path::Direct(real)));
    }

    #[test]
    fn socket_largest_datagram_fits_ipv6_behind_the_header() {
        let (_fake, socket, _own) = fake_socket();
        // IPv6's minimum MTU less its own and UDP's headers.
        const { assert!(MAX_DATAGRAM + FORWARD_HEADER <= 1280 - 40 - 8) };
        // The fake reports a v4 address; quinn still sees an IPv6 socket.
        assert!(AsyncUdpSocket::local_addr(&*socket).unwrap().is_ipv6());
    }

    /// A forwarding link that goes takes the paths through it: the peer it
    /// carried has none until a link through the forwarder's next one sets
    /// it, so a dial then is not sent into the old one.
    #[test]
    fn removing_a_forwarding_link_unsets_the_paths_through_it() {
        let (fake, socket, _own) = fake_socket();
        let (a, b) = (HostId::new_v4(), HostId::new_v4());
        let lan: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(9), via, PathKind::RelayUdp);
        socket.set_carrying(a, Path::Forwarded(LinkId(9)));
        socket.set_carrying(b, Path::Direct(lan));
        let (stand_in_a, stand_in_b) = (socket.stand_in(a), socket.stand_in(b));

        socket.remove_forwarding(LinkId(9));
        assert_eq!(socket.path_of(stand_in_a), None);
        assert_eq!(socket.path_of(stand_in_b), Some(Path::Direct(lan)));

        socket.add_forwarding(LinkId(10), via, PathKind::RelayUdp);
        socket.set_carrying(a, Path::Forwarded(LinkId(10)));
        socket.try_send(&transmit(stand_in_a, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(relay, encode_forwarded(a, QUIC))]);
    }

    #[test]
    fn socket_stand_ins_map_both_ways() {
        let (fake, socket, own) = fake_socket();
        let (a, b) = (HostId::new_v4(), HostId::new_v4());
        let stand_in_a = socket.stand_in(a);
        assert_eq!(socket.stand_in(a), stand_in_a, "a stand-in is stable");
        assert_ne!(socket.stand_in(b), stand_in_a);
        assert_eq!(socket.peer_of(stand_in_a), Some(a));

        // Outward: quinn's packet to a's stand-in goes to a's path.
        let lan: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        socket.set_carrying(a, Path::Direct(lan));
        socket.try_send(&transmit(stand_in_a, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(lan, encode_sent(own, QUIC))]);

        // Inward: a's packet from that path comes back from the stand-in.
        fake.push(lan, QUIC);
        assert_eq!(receive(&socket), Some((stand_in_a, QUIC.to_vec())));

        // Through a forwarder: the header names the destination going out
        // and the sender coming in, and quinn sees neither.
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(9), via, PathKind::RelayUdp);
        socket.set_carrying(a, Path::Forwarded(LinkId(9)));
        socket.try_send(&transmit(stand_in_a, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(relay, encode_forwarded(a, QUIC))]);
        fake.push(relay, &encode_delivered(a, QUIC));
        assert_eq!(receive(&socket), Some((stand_in_a, QUIC.to_vec())));
        // Still the same stand-in on the old path: the switch is invisible.
        fake.push(lan, QUIC);
        assert_eq!(receive(&socket), Some((stand_in_a, QUIC.to_vec())));

        // A byte-stream path maps the same way.
        let framed = Arc::new(Recorded::default());
        let path = socket.add_framed(framed.clone());
        socket.set_carrying(b, Path::Framed(path));
        socket
            .try_send(&transmit(socket.stand_in(b), QUIC))
            .unwrap();
        assert_eq!(framed.sent.lock().unwrap().as_slice(), [QUIC.to_vec()]);
        socket.deliver_framed(path, QUIC.to_vec());
        assert_eq!(receive(&socket), Some((socket.stand_in(b), QUIC.to_vec())));

        // An address that is not a stand-in goes nowhere, as a lost packet.
        socket.try_send(&transmit(lan, QUIC)).unwrap();
        assert!(fake.take_sent().is_empty());
        assert_eq!(socket.drops().sends, 1);
    }

    /// quinn ends a connection on any send error but `WouldBlock`, so a
    /// failing path loses the packet instead and the link lives on.
    #[test]
    fn socket_failed_sends_are_lost_packets() {
        let (fake, socket, _own) = fake_socket();
        let peer = HostId::new_v4();
        let lan: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let stand_in = socket.stand_in(peer);
        socket.set_carrying(peer, Path::Direct(lan));

        fake.unreachable.lock().unwrap().push(lan);
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(socket.drops().sends, 1);
        // Through a forwarding link that is gone.
        socket.set_carrying(peer, Path::Forwarded(LinkId(5)));
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(socket.drops().sends, 2);
        // On a byte stream that has ended.
        let path = socket.add_framed(Arc::new(Recorded::default()));
        socket.remove_framed(path);
        socket.set_carrying(peer, Path::Framed(path));
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(socket.drops().sends, 3);
        assert!(fake.take_sent().is_empty());

        // A full substrate still holds quinn back.
        socket.set_carrying(peer, Path::Direct(lan));
        fake.unreachable.lock().unwrap().clear();
        fake.blocked.lock().unwrap().push(lan);
        let error = socket.try_send(&transmit(stand_in, QUIC)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(socket.drops().sends, 3);
    }

    #[test]
    fn socket_skips_receive_errors() {
        let (fake, socket, _own) = fake_socket();
        let lan: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        // More errors than one poll skips: that poll yields, the next goes on.
        *fake.recv_errors.lock().unwrap() = RECV_ERRORS_PER_POLL + 2;
        fake.push(lan, QUIC);
        assert_eq!(receive(&socket), None);
        let (_, packet) = receive(&socket).expect("the datagram behind the errors");
        assert_eq!(packet, QUIC);
        assert_eq!(
            socket.drops().receive_errors,
            RECV_ERRORS_PER_POLL as u64 + 2
        );
    }

    #[test]
    fn socket_framed_receive_queue_drops_the_oldest() {
        let (_fake, socket, _own) = fake_socket();
        let path = socket.add_framed(Arc::new(Recorded::default()));
        let packet = |i: usize| [0x40, (i >> 8) as u8, i as u8].to_vec();
        for i in 0..FRAMED_RECV_QUEUE + 3 {
            socket.deliver_framed(path, packet(i));
        }
        assert_eq!(socket.drops().framed_arrivals, 3);
        let mut received = Vec::new();
        while let Some((_, got)) = receive(&socket) {
            received.push(got);
        }
        assert_eq!(received.len(), FRAMED_RECV_QUEUE);
        assert_eq!(received[0], packet(3));
        assert_eq!(received.last(), Some(&packet(FRAMED_RECV_QUEUE + 2)));
    }

    #[test]
    fn socket_transport_keeps_every_datagram_at_the_one_size() {
        let config = format!(
            "{:?}",
            crate::identity::quic_transport_config(Default::default())
        );
        for field in [
            "initial_mtu: 1200",
            "min_mtu: 1200",
            "mtu_discovery_config: None",
        ] {
            assert!(config.contains(field), "{field} in {config}");
        }
    }

    #[test]
    fn socket_unnamed_sender_keeps_its_stand_in_once_named() {
        let (fake, socket, _own) = fake_socket();
        let dialler: SocketAddr = "192.0.2.20:6000".parse().unwrap();
        fake.push(dialler, QUIC);
        let (stand_in, _) = receive(&socket).unwrap();
        assert_eq!(socket.peer_of(stand_in), None);
        // The reply goes back the way it came.
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(dialler, QUIC.to_vec())]);

        let host = HostId::new_v4();
        assert!(socket.name(stand_in, host));
        assert_eq!(socket.stand_in(host), stand_in);
        assert_eq!(socket.peer_of(stand_in), Some(host));
        fake.push(dialler, QUIC);
        assert_eq!(receive(&socket).unwrap().0, stand_in);
        assert!(
            socket.name(stand_in, host),
            "naming it again changes nothing"
        );
        assert_eq!(socket.peer_of(stand_in), Some(host));
    }

    /// A host whose own dial crossed this host's: its connection, heard
    /// before this host dialled it, is at a stand-in of its own, and naming
    /// it there leaves the host at the stand-in this host's dial is at, so
    /// the dial still hears its answers; once that dial is gone, the host is
    /// named afresh where it is heard, as before.
    #[test]
    fn socket_keeps_a_dialled_hosts_stand_in_when_its_crossing_link_is_named() {
        let (fake, socket, own) = fake_socket();
        let desk = HostId::new_v4();
        let at: SocketAddr = "192.168.1.9:7000".parse().unwrap();
        fake.push(at, QUIC);
        let (crossing, _) = receive(&socket).unwrap();
        let dialled = socket.dial_on_all(desk, vec![Path::Direct(at)], false);
        assert_ne!(crossing, dialled);
        let hold = socket.hold_dial(dialled);

        assert!(socket.name(crossing, desk));
        assert_eq!(socket.stand_in(desk), dialled, "the dial's stand-in stays");
        fake.push(at, QUIC);
        assert_eq!(receive(&socket).unwrap().0, dialled, "the dial hears it");
        socket.try_send(&transmit(crossing, QUIC)).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![(at, encode_sent(own, QUIC))],
            "the crossing link still reaches it"
        );

        drop(hold);
        let elsewhere: SocketAddr = "192.168.1.10:7000".parse().unwrap();
        fake.push(elsewhere, QUIC);
        let (moved, _) = receive(&socket).unwrap();
        assert!(socket.name(moved, desk));
        assert_eq!(socket.stand_in(desk), moved, "no dial holds it now");
    }

    /// A host resuming its link while this host dials it: the link is named
    /// before its handshake ends, and until it does quinn takes its packets
    /// only from the address the first came from, so they are heard there
    /// rather than at the dial's.
    #[test]
    fn socket_hears_a_crossing_link_where_it_came_from_until_its_handshake_ends() {
        let (fake, socket, _own) = fake_socket();
        let laptop = HostId::new_v4();
        let remembered: SocketAddr = "192.168.1.9:7000".parse().unwrap();
        let at: SocketAddr = "192.168.1.9:7001".parse().unwrap();
        let dialled = socket.dial_on_all(laptop, vec![Path::Direct(remembered)], false);
        let _dial = socket.hold_dial(dialled);

        fake.push(at, QUIC);
        let (resuming, _) = receive(&socket).unwrap();
        let handshake = socket.hold_handshake(resuming);
        assert!(socket.name(resuming, laptop));
        fake.push(at, QUIC);
        assert_eq!(
            receive(&socket).unwrap().0,
            resuming,
            "the end of its handshake reaches it"
        );

        drop(handshake);
        fake.push(at, QUIC);
        assert_eq!(
            receive(&socket).unwrap().0,
            dialled,
            "and then the dial hears the laptop too"
        );
    }

    /// An address is one host's at a time. A host proving itself at the
    /// stand-in another was last heard at (a reused LAN address) takes it
    /// and the host that left is forgotten; a host given an address
    /// another was carried on takes it from that host's route.
    #[test]
    fn socket_reused_address_never_maps_to_the_host_that_left_it() {
        let (fake, socket, _own) = fake_socket();
        let lan: SocketAddr = "192.0.2.40:5000".parse().unwrap();
        let (laptop, desk) = (HostId::new_v4(), HostId::new_v4());
        fake.push(lan, QUIC);
        let (at_lan, _) = receive(&socket).unwrap();
        assert!(socket.name(at_lan, laptop));

        // The laptop left; the desk is given its address and connects
        // from it. Its packets come in at the laptop's stand-in until its
        // handshake names it there.
        fake.push(lan, QUIC);
        assert_eq!(receive(&socket).unwrap().0, at_lan);
        assert!(socket.name(at_lan, desk));
        assert_eq!(socket.peer_of(at_lan), Some(desk));
        assert_ne!(socket.stand_in(laptop), at_lan, "the laptop is forgotten");
        assert_eq!(socket.path_of(socket.stand_in(laptop)), None);
        fake.push(lan, QUIC);
        assert_eq!(receive(&socket).unwrap().0, at_lan);

        // The laptop is carried at the address: the desk loses it.
        socket.set_carrying(laptop, Path::Direct(lan));
        assert_eq!(socket.path_of(at_lan), None);
        fake.push(lan, QUIC);
        assert_eq!(receive(&socket).unwrap().0, socket.stand_in(laptop));

        // A path the laptop switches from still leads to it, for the
        // packets still in flight there.
        let elsewhere: SocketAddr = "192.0.2.41:5000".parse().unwrap();
        socket.set_carrying(laptop, Path::Direct(elsewhere));
        fake.push(lan, QUIC);
        assert_eq!(receive(&socket).unwrap().0, socket.stand_in(laptop));
    }

    /// A host heard again at a new address (its connection moved there,
    /// or it connected again from there) is named afresh: its packets map
    /// to the new stand-in, its earlier stand-in reaches it at the new
    /// address, and the old address is let go. A host carried through a
    /// forwarder keeps that route.
    /// A burst of senders that never finish a handshake, and a forwarder
    /// delivering in the names of hosts no link follows, leave nothing
    /// behind once a minute passes without them: the socket holds what it
    /// held before. A sender that goes on sending without its handshake
    /// naming it is let go too, while a named host and a dialled forwarder
    /// still heard from stay.
    #[tokio::test(start_paused = true)]
    async fn socket_peer_count_returns_to_its_baseline_after_a_burst_of_idle_senders() {
        let (fake, socket, _own) = fake_socket();
        let lan: SocketAddr = "192.0.2.40:5000".parse().unwrap();
        let laptop = HostId::new_v4();
        fake.push(lan, QUIC);
        let (laptop_at, _) = receive(&socket).unwrap();
        assert!(socket.name(laptop_at, laptop));
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(1), via, PathKind::RelayUdp);
        let baseline = socket.held();

        let flood: IpAddr = "203.0.113.9".parse().unwrap();
        for port in 0..100 {
            fake.push(SocketAddr::new(flood, 1000 + port), QUIC);
            receive(&socket).unwrap();
        }
        for _ in 0..20 {
            fake.push(relay, &encode_delivered(HostId::new_v4(), QUIC));
            receive(&socket).unwrap();
        }
        let chatty: SocketAddr = "203.0.113.10:4000".parse().unwrap();
        fake.push(chatty, QUIC);
        let (chatty_at, _) = receive(&socket).unwrap();
        assert_eq!(socket.held().0, baseline.0 + 121);

        // The relay's link and the unnamed sender go on sending.
        for _ in 0..6 {
            tokio::time::advance(Duration::from_secs(10)).await;
            fake.push(relay, QUIC);
            assert_eq!(receive(&socket).unwrap().0, via);
            fake.push(chatty, QUIC);
            receive(&socket).unwrap();
        }
        assert_ne!(
            socket.stand_in_at(chatty),
            chatty_at,
            "a sender never named is let go, and minted afresh"
        );
        assert_eq!(socket.path_of(chatty_at), None);
        let (peers, stand_ins, addresses, forwarding) = socket.held();
        assert_eq!(
            (peers - 1, stand_ins - 1, addresses, forwarding),
            baseline,
            "only the chatty sender's fresh stand-in is new"
        );
        assert_eq!(socket.peer_of(laptop_at), Some(laptop));
        assert_eq!(socket.address_of(laptop_at), Some(lan));
        assert_eq!(socket.forwarding_link(via), Some(LinkId(1)));
    }

    /// Removing a byte-stream path forgets the sender on it that was never
    /// named, and removing a forwarding link forgets the hosts known only
    /// from its deliveries; a host this host dialled through it stays.
    #[test]
    fn socket_removing_a_path_forgets_the_senders_known_only_on_it() {
        let (fake, socket, _own) = fake_socket();
        let baseline = socket.held();
        let path = socket.add_framed(Arc::new(Recorded::default()));
        socket.deliver_framed(path, QUIC.to_vec());
        let (on_stream, _) = receive(&socket).unwrap();
        socket.remove_framed(path);
        assert_eq!(socket.path_of(on_stream), None);
        assert_eq!(socket.held(), baseline);

        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(1), via, PathKind::RelayUdp);
        let with_relay = socket.held();
        let dialled = HostId::new_v4();
        socket.set_carrying(dialled, Path::Forwarded(LinkId(1)));
        let dialled_at = socket.stand_in(dialled);
        let stranger = HostId::new_v4();
        fake.push(relay, &encode_delivered(stranger, QUIC));
        let (stranger_at, _) = receive(&socket).unwrap();
        assert_eq!(socket.peer_of(stranger_at), Some(stranger));
        socket.remove_forwarding(LinkId(1));
        assert_eq!(socket.peer_of(stranger_at), None);
        assert_eq!(socket.peer_of(dialled_at), Some(dialled));
        let (peers, stand_ins, addresses, _) = socket.held();
        assert_eq!(
            (peers, stand_ins, addresses),
            (with_relay.0 + 1, with_relay.1 + 1, with_relay.2)
        );
    }

    #[test]
    fn socket_names_a_host_afresh_at_a_new_address() {
        let (fake, socket, own) = fake_socket();
        let (old, new): (SocketAddr, SocketAddr) = (
            "192.0.2.50:5000".parse().unwrap(),
            "203.0.113.7:6100".parse().unwrap(),
        );
        let phone = HostId::new_v4();
        fake.push(old, QUIC);
        let (first, _) = receive(&socket).unwrap();
        assert!(socket.name(first, phone));
        fake.push(new, QUIC);
        let (moved, _) = receive(&socket).unwrap();
        assert_ne!(moved, first);
        assert!(socket.name(moved, phone));
        assert_eq!(socket.stand_in(phone), moved);
        assert_eq!(socket.peer_of(first), Some(phone));
        for stand_in in [first, moved] {
            assert_eq!(socket.address_of(stand_in), Some(new));
            socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        }
        assert_eq!(
            fake.take_sent(),
            vec![(new, encode_sent(own, QUIC)), (new, encode_sent(own, QUIC))]
        );
        fake.push(new, QUIC);
        assert_eq!(receive(&socket).unwrap().0, moved);
        fake.push(old, QUIC);
        assert_eq!(socket.peer_of(receive(&socket).unwrap().0), None);

        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(5), via, PathKind::RelayUdp);
        let desk = HostId::new_v4();
        socket.set_carrying(desk, Path::Forwarded(LinkId(5)));
        fake.push("192.0.2.60:5000".parse().unwrap(), QUIC);
        let (direct, _) = receive(&socket).unwrap();
        assert!(!socket.name(direct, desk));
        assert_eq!(
            socket.path_of(socket.stand_in(desk)),
            Some(Path::Forwarded(LinkId(5)))
        );
    }

    /// A host whose last link went keeps its route for what its closing
    /// connection still sends, but no dial trusts it, and a connection
    /// from it elsewhere names it there; its next link takes that back.
    #[test]
    fn socket_releases_a_host_whose_last_link_went() {
        let (fake, socket, own) = fake_socket();
        let (old, new): (SocketAddr, SocketAddr) = (
            "192.0.2.50:5000".parse().unwrap(),
            "192.0.2.51:5000".parse().unwrap(),
        );
        let desk = HostId::new_v4();
        let dialled = socket.stand_in_at(old);
        assert!(socket.name(dialled, desk));
        assert_eq!(socket.trusted_route(desk), Some(Path::Direct(old)));
        socket.release(desk);
        assert_eq!(socket.trusted_route(desk), None, "no dial trusts it");
        socket.try_send(&transmit(dialled, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(old, encode_sent(own, QUIC))]);
        socket.reclaim(desk);
        assert_eq!(socket.trusted_route(desk), Some(Path::Direct(old)));

        socket.release(desk);
        socket.set_carrying(desk, Path::Forwarded(LinkId(5)));
        socket.release(desk);
        fake.push(new, QUIC);
        let (moved, _) = receive(&socket).unwrap();
        assert!(socket.name(moved, desk), "named afresh where it came from");
        assert_eq!(socket.trusted_route(desk), Some(Path::Direct(new)));
    }

    /// A host that dialled through a daemon is linked: with the daemon gone,
    /// what the closing connection still says goes out on the paths left.
    #[test]
    fn socket_keeps_a_linked_host_that_dialled_through_a_forwarder_now_gone() {
        let (fake, socket, own) = fake_socket();
        let phone = HostId::new_v4();
        let daemon: SocketAddr = "192.0.2.60:5000".parse().unwrap();
        let at: SocketAddr = "192.0.2.50:5000".parse().unwrap();
        let via = socket.stand_in_at(daemon);
        socket.add_forwarding(LinkId(5), via, PathKind::ViaDaemon);
        fake.push(daemon, &encode_delivered(phone, &initial(1)));
        let (stand_in, _) = receive(&socket).unwrap();
        assert!(socket.linked(phone, stand_in));

        socket.remove_forwarding(LinkId(5));
        assert!(!socket.is_cut_off(phone));
        socket.release(phone);
        assert!(socket.is_cut_off(phone));
        socket.send_on_all(phone, vec![Path::Direct(at)], false);
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(at, encode_sent(own, QUIC))]);
    }

    /// A QUIC v1 Initial from the side whose connection id is `scid`.
    fn initial(scid: u8) -> Vec<u8> {
        initial_to(0xaa, scid)
    }

    /// The same, addressed to the side whose connection id is `dcid`.
    fn initial_to(dcid: u8, scid: u8) -> Vec<u8> {
        vec![0xc3, 0, 0, 0, 1, 1, dcid, 1, scid, 0]
    }

    /// A laptop started again on another port dials in while this host is
    /// still dialling it where its last run was. That run, on its way out,
    /// refuses the dial from there, which moves nothing: the laptop's
    /// packets keep going where it dialled in from.
    #[test]
    fn socket_stays_with_a_host_dialling_in_when_its_last_run_refuses_a_dial() {
        let (fake, socket, own) = fake_socket();
        let laptop = HostId::new_v4();
        let left: SocketAddr = "192.168.1.9:7000".parse().unwrap();
        let now: SocketAddr = "192.168.1.9:7001".parse().unwrap();
        let stand_in = socket.dial_on_all(laptop, vec![Path::Direct(left)], false);
        let _dial = socket.hold_dial(stand_in);
        socket.try_send(&transmit(stand_in, &initial(1))).unwrap();

        fake.push(now, &encode_sent(laptop, &initial(2)));
        receive(&socket);
        assert_eq!(socket.carrying(laptop), Some(Path::Direct(now)));

        fake.push(left, &encode_sent(laptop, &initial_to(1, 3)));
        assert_eq!(
            receive(&socket).map(|(at, _)| at),
            Some(stand_in),
            "the dial hears it was refused"
        );
        assert_eq!(socket.carrying(laptop), Some(Path::Direct(now)));
        fake.take_sent();
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(now, encode_sent(own, QUIC))]);
    }

    /// A phone opened again sends its first flight on the LAN and through
    /// the relay at once, while this host still carries it through the
    /// relay for its last link. The LAN copy, first to arrive, is answered
    /// on the LAN; the relay copy behind it moves nothing, and the
    /// handshake is answered on both paths its copies came on, the
    /// connection's own packets on the LAN alone. The next connection it
    /// begins is a connection beginning again.
    #[test]
    fn socket_answers_a_connection_where_it_began_and_its_late_copies_move_nothing() {
        let (fake, socket, own) = fake_socket();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        socket.add_forwarding(LinkId(5), socket.stand_in_at(relay), PathKind::RelayUdp);
        let phone = HostId::new_v4();
        let lan: SocketAddr = "192.168.1.9:7000".parse().unwrap();
        socket.set_carrying(phone, Path::Forwarded(LinkId(5)));
        let stand_in = socket.stand_in(phone);
        let mut events = socket.path_events();
        while events.try_recv().is_ok() {}

        fake.push(lan, &encode_sent(phone, &initial(1)));
        assert_eq!(receive(&socket).map(|(at, _)| at), Some(stand_in));
        assert_eq!(socket.carrying(phone), Some(Path::Direct(lan)));
        assert!(matches!(
            events.try_recv(),
            Ok(PathEvent::Moved { path: Path::Direct(at), .. }) if at == lan
        ));

        fake.push(relay, &encode_delivered(phone, &initial(1)));
        assert_eq!(receive(&socket).map(|(at, _)| at), Some(stand_in));
        assert_eq!(
            socket.carrying(phone),
            Some(Path::Direct(lan)),
            "a late copy"
        );
        assert!(
            !std::iter::from_fn(|| events.try_recv().ok())
                .any(|event| matches!(event, PathEvent::Moved { .. })),
            "nothing told of a move"
        );

        let handshake = [0xe0, 0, 0, 0, 1];
        socket.try_send(&transmit(stand_in, &handshake)).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![
                (lan, encode_sent(own, &handshake)),
                (relay, encode_forwarded(phone, &handshake)),
            ]
        );
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(lan, encode_sent(own, QUIC))]);

        socket.set_carrying(phone, Path::Forwarded(LinkId(5)));
        fake.push(lan, &encode_sent(phone, &initial(2)));
        receive(&socket);
        assert_eq!(socket.carrying(phone), Some(Path::Direct(lan)), "a new one");
    }

    /// A host heard at an address it never had has moved there: its packets
    /// follow, and the path machine hears of it. One heard at another of
    /// the addresses it is known by has only chosen a path of its own.
    #[test]
    fn socket_follows_a_host_to_a_new_address_and_not_between_its_known_ones() {
        let (fake, socket, _) = fake_socket();
        let phone = HostId::new_v4();
        let [first, second]: [SocketAddr; 2] =
            ["203.0.113.9:7000", "203.0.113.9:7001"].map(|addr| addr.parse().unwrap());
        socket.set_carrying(phone, Path::Direct(first));
        let mut events = socket.path_events();
        let mut moved = || {
            std::iter::from_fn(|| events.try_recv().ok())
                .any(|event| matches!(event, PathEvent::Moved { .. }))
        };

        fake.push(second, &encode_sent(phone, QUIC));
        receive(&socket);
        assert_eq!(socket.carrying(phone), Some(Path::Direct(second)));
        assert!(moved(), "the path machine hears where the host went");

        fake.push(first, &encode_sent(phone, QUIC));
        receive(&socket);
        assert_eq!(socket.carrying(phone), Some(Path::Direct(second)));
        assert!(!moved());
    }

    /// A link to the relay over TCP whose stream ends before QUIC closes
    /// the link is reported gone once, as the stream goes, so the path
    /// machines stop holding a relay path that can never answer.
    #[test]
    fn a_relay_link_over_a_stream_that_ends_is_reported_gone_once() {
        let (_fake, socket, _own) = fake_socket();
        let stream = Arc::new(Recorded::default());
        let path = socket.add_framed(stream);
        let via = socket.stand_in_on(path);
        socket.add_forwarding(LinkId(7), via, PathKind::RelayTcp);
        let mut events = socket.path_events();
        assert!(matches!(
            events.try_recv(),
            Ok(PathEvent::ForwardingUp {
                link: LinkId(7),
                ..
            })
        ));

        socket.remove_framed(path);
        assert!(matches!(
            events.try_recv(),
            Ok(PathEvent::ForwardingDown { link: LinkId(7) })
        ));

        socket.remove_forwarding(LinkId(7));
        assert!(events.try_recv().is_err());
    }

    /// A forwarder silent past the time unnamed senders are kept is kept
    /// while its link is up, and so are the routes through it: a phone
    /// suspended for minutes hears again before QUIC closes the link.
    #[tokio::test(start_paused = true)]
    async fn socket_keeps_a_silent_forwarder_while_its_link_is_up() {
        let (fake, socket, _own) = fake_socket();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(5), via, PathKind::RelayUdp);
        let desk = HostId::new_v4();
        socket.set_carrying(desk, Path::Forwarded(LinkId(5)));
        let stand_in = socket.stand_in(desk);

        tokio::time::advance(std::time::Duration::from_millis(
            socket_core::UNCLAIMED_PEER_TIMEOUT_MS * 2,
        ))
        .await;
        fake.push("192.0.2.61:5000".parse().unwrap(), QUIC);
        receive(&socket).unwrap();

        assert_eq!(socket.forwarding_link(via), Some(LinkId(5)));
        assert_eq!(socket.path_of(stand_in), Some(Path::Forwarded(LinkId(5))));
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![(relay, encode_forwarded(desk, QUIC))]
        );
    }

    /// Anyone can make the socket mint a stand-in by sending from a new
    /// address, faster than a minute's silence lets one go: past a bound,
    /// the longest unheard are crowded out, and a host this one routes and
    /// the forwarder it sends through stay.
    #[tokio::test(start_paused = true)]
    async fn socket_crowds_out_a_flood_of_unnamed_senders() {
        let (fake, socket, _own) = fake_socket();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(5), via, PathKind::RelayUdp);
        let desk = HostId::new_v4();
        let desk_lan: SocketAddr = "192.0.2.60:5000".parse().unwrap();
        socket.set_carrying(desk, Path::Direct(desk_lan));
        let desk_at = socket.stand_in(desk);

        let flood = socket_core::CROWDED_PEERS + socket_core::CROWDED_PEERS / 2;
        for n in 0..flood as u32 {
            fake.push(
                SocketAddr::from((Ipv4Addr::from(0x0a00_0000 + n), 5000)),
                QUIC,
            );
            receive(&socket).unwrap();
        }

        let (peers, stand_ins, _, _) = socket.held();
        assert!(peers <= socket_core::CROWDED_PEERS, "{peers} peers");
        assert_eq!(stand_ins, peers, "each let go with its stand-in");
        assert_eq!(socket.path_of(desk_at), Some(Path::Direct(desk_lan)));
        assert_eq!(socket.forwarding_link(via), Some(LinkId(5)));
    }

    /// A sender whose handshake is done but that the socket cannot name,
    /// because its host is carried another way, is kept while it sends:
    /// a crossed direct link next to a relayed one stays where it is.
    #[tokio::test(start_paused = true)]
    async fn socket_keeps_a_sender_it_cannot_name_while_it_sends() {
        let (fake, socket, _own) = fake_socket();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(5), via, PathKind::RelayUdp);
        let desk = HostId::new_v4();
        socket.set_carrying(desk, Path::Forwarded(LinkId(5)));
        let lan: SocketAddr = "192.0.2.60:5000".parse().unwrap();
        fake.push(lan, QUIC);
        let (direct, _) = receive(&socket).unwrap();
        assert!(!socket.name(direct, desk));

        for _ in 0..12 {
            tokio::time::advance(Duration::from_secs(10)).await;
            fake.push(lan, QUIC);
            assert_eq!(receive(&socket).unwrap().0, direct);
        }
        assert_eq!(socket.stand_in_at(lan), direct);
        assert_eq!(socket.address_of(direct), Some(lan));
        socket.try_send(&transmit(direct, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(lan, QUIC.to_vec())]);

        // Once it stops, it is let go like any silent sender.
        tokio::time::advance(std::time::Duration::from_millis(
            socket_core::UNCLAIMED_PEER_TIMEOUT_MS,
        ))
        .await;
        fake.push("192.0.2.61:5000".parse().unwrap(), QUIC);
        receive(&socket).unwrap();
        assert_eq!(socket.path_of(direct), None);
    }

    /// A host this host is dialling is not named at a byte stream's stand-in
    /// too: the dial's connection and the stream's each hear only what
    /// arrives at their own. Once the dial is over, it is.
    #[test]
    fn socket_leaves_a_byte_stream_unnamed_beside_a_dial_to_its_host() {
        let (_fake, socket, own) = fake_socket();
        let desk = HostId::new_v4();
        let dialled = socket.dial_on_all(desk, Vec::new(), false);
        let dial = socket.hold_dial(dialled);
        socket.set_carrying(desk, Path::Forwarded(LinkId(7)));
        socket.release(desk);
        let path = socket.add_framed(Arc::new(Recorded::default()));
        socket.deliver_framed(path, encode_sent(own, QUIC));
        let (on_stream, _) = receive(&socket).unwrap();
        assert!(!socket.linked(desk, on_stream));
        assert_eq!(socket.path_of(on_stream), Some(Path::Framed(path)));
        assert_eq!(socket.carrying(desk), Some(Path::Forwarded(LinkId(7))));

        drop(dial);
        assert!(socket.linked(desk, on_stream));
        assert_eq!(socket.carrying(desk), Some(Path::Framed(path)));
    }

    /// A host whose byte-stream link ended is named where it comes back
    /// over UDP.
    #[test]
    fn socket_names_a_host_back_over_udp_once_its_byte_stream_goes() {
        let (fake, socket, own) = fake_socket();
        let stream = Arc::new(Recorded::default());
        let path = socket.add_framed(stream.clone());
        socket.deliver_framed(path, encode_sent(own, QUIC));
        let (on_stream, _) = receive(&socket).unwrap();
        let host = HostId::new_v4();
        assert!(socket.name(on_stream, host));
        assert_eq!(socket.path_of(on_stream), Some(Path::Framed(path)));

        socket.remove_framed(path);
        assert_eq!(socket.path_of(on_stream), None);
        let back: SocketAddr = "203.0.113.7:6100".parse().unwrap();
        fake.push(back, QUIC);
        let (over_udp, _) = receive(&socket).unwrap();
        assert!(socket.name(over_udp, host));
        assert_eq!(socket.stand_in(host), over_udp);
        assert_eq!(socket.address_of(over_udp), Some(back));
        socket.try_send(&transmit(on_stream, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(back, encode_sent(own, QUIC))]);
        fake.push(back, QUIC);
        assert_eq!(receive(&socket).unwrap().0, over_udp);
    }

    /// Senders from one IP stand in at one IP, each on a port of its own,
    /// so quinn's address validation, which names only the IP, carries
    /// over to a sender's new port; senders from other IPs, hosts and byte
    /// streams stand in elsewhere.
    #[test]
    fn socket_senders_from_one_ip_share_a_stand_in_ip() {
        let (fake, socket, _own) = fake_socket();
        let mut heard = Vec::new();
        for from in [
            "192.0.2.70:5000",
            "192.0.2.70:5001",
            "[::ffff:192.0.2.70]:5002",
            "192.0.2.71:5000",
            "[2001:db8::7]:5000",
            "[2001:db8::7]:5001",
        ] {
            fake.push(from.parse().unwrap(), QUIC);
            heard.push(receive(&socket).unwrap().0);
        }
        let host = socket.stand_in(HostId::new_v4());
        let path = socket.add_framed(Arc::new(Recorded::default()));
        let on_stream = socket.stand_in_on(path);
        let ip = |at: SocketAddr| at.ip();
        assert_eq!(ip(heard[0]), ip(heard[1]));
        assert_eq!(ip(heard[0]), ip(heard[2]));
        assert_ne!(ip(heard[0]), ip(heard[3]));
        assert_eq!(ip(heard[4]), ip(heard[5]));
        assert_ne!(ip(heard[0]), ip(heard[4]));
        let mut all = heard.clone();
        all.extend([host, on_stream]);
        let unique: std::collections::HashSet<_> = all.iter().collect();
        assert_eq!(unique.len(), all.len(), "every stand-in is its own");
        for stand_in in all {
            let IpAddr::V6(v6) = stand_in.ip() else {
                panic!("{stand_in} is not in the stand-in prefix");
            };
            assert_eq!(v6.segments()[..3], socket_core::STAND_IN_PREFIX);
        }
    }

    #[test]
    fn socket_forwarded_dial_is_answered_through_its_forwarder() {
        let (fake, socket, _own) = fake_socket();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(3), via, PathKind::RelayUdp);
        let peer = HostId::new_v4();
        fake.push(relay, &encode_delivered(peer, QUIC));
        let (stand_in, packet) = receive(&socket).unwrap();
        assert_eq!(
            (socket.peer_of(stand_in), packet),
            (Some(peer), QUIC.to_vec())
        );
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![(relay, encode_forwarded(peer, QUIC))]
        );
    }

    /// A forwarder's sink that keeps what it is handed.
    #[derive(Default)]
    struct Kept(Mutex<Vec<(SocketAddr, HostId, Vec<u8>)>>);

    impl ForwardSink for Kept {
        fn arrived(&self, sender: SocketAddr, dst: HostId, datagrams: &mut [u8], segment: usize) {
            let mut kept = self.0.lock().unwrap();
            for datagram in datagrams.chunks(segment) {
                kept.push((sender, dst, datagram[FORWARD_HEADER..].to_vec()));
            }
        }
    }

    /// Hands the socket `datagrams` as one receive does that the system
    /// gathered several into, and returns what quinn is given, buffer by
    /// buffer: whose, and its packets.
    fn receive_gathered(
        socket: &LinkSocket,
        fake: &Fake,
        from: SocketAddr,
        datagrams: &[Vec<u8>],
    ) -> Vec<(SocketAddr, Vec<Vec<u8>>)> {
        fake.gather(from, datagrams);
        let mut cx = Context::from_waker(Waker::noop());
        let mut heard = Vec::new();
        loop {
            let (mut one, mut two) = (vec![0; 4096], vec![0; 4096]);
            let mut bufs = [IoSliceMut::new(&mut one), IoSliceMut::new(&mut two)];
            let mut meta = [RecvMeta::default(); 2];
            let Poll::Ready(received) = socket.poll_recv(&mut cx, &mut bufs, &mut meta) else {
                return heard;
            };
            for (buf, meta) in bufs.iter().zip(meta).take(received.unwrap()) {
                if meta.len > 0 {
                    let packets = buf[..meta.len].chunks(meta.stride);
                    heard.push((meta.addr, packets.map(<[u8]>::to_vec).collect()));
                }
            }
        }
    }

    fn packet(id: u8, len: usize) -> Vec<u8> {
        let mut packet = vec![id; len];
        packet[0] = 0x40;
        packet
    }

    #[test]
    fn socket_keeps_a_gathered_receive_whole_without_its_headers() {
        let (fake, socket, _own) = fake_socket();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let desk = HostId::new_v4();
        let packets = [packet(1, 60), packet(2, 60), packet(3, 20)];
        let arriving: Vec<_> = packets.iter().map(|p| encode_delivered(desk, p)).collect();

        let heard = receive_gathered(&socket, &fake, relay, &arriving);

        assert_eq!(heard, [(socket.stand_in(desk), packets.to_vec())]);
    }

    /// One relay delivers every peer's packets from one address, so one
    /// receive can hold several peers'. quinn takes one's from a buffer.
    #[test]
    fn socket_parts_the_peers_a_gathered_receive_mixes_and_keeps_each_in_order() {
        let (fake, socket, _own) = fake_socket();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let (desk, phone) = (HostId::new_v4(), HostId::new_v4());
        let arriving = [
            encode_delivered(desk, &packet(1, 60)),
            encode_delivered(phone, &packet(2, 60)),
            encode_delivered(desk, &packet(3, 60)),
            encode_delivered(phone, &packet(4, 60)),
            encode_delivered(desk, &packet(5, 60)),
        ];

        let heard = receive_gathered(&socket, &fake, relay, &arriving);

        let of = |host| -> Vec<Vec<u8>> {
            let at = socket.stand_in(host);
            let runs = heard.iter().filter(|(from, _)| *from == at);
            runs.flat_map(|(_, packets)| packets.clone()).collect()
        };
        assert_eq!(of(desk), [packet(1, 60), packet(3, 60), packet(5, 60)]);
        assert_eq!(of(phone), [packet(2, 60), packet(4, 60)]);
    }

    #[test]
    fn socket_forwards_what_a_gathered_receive_holds_for_each_host() {
        let (fake, socket, _own) = fake_socket();
        let kept = Arc::new(Kept::default());
        socket.forward_to(kept.clone());
        let laptop: SocketAddr = "192.0.2.30:7000".parse().unwrap();
        let via = socket.stand_in_at(laptop);
        let (desk, phone) = (HostId::new_v4(), HostId::new_v4());
        let arriving = [
            encode_forwarded(desk, &packet(1, 60)),
            encode_forwarded(desk, &packet(2, 60)),
            encode_forwarded(phone, &packet(3, 60)),
            // The laptop's own link, on the same address.
            packet(4, 60 + FORWARD_HEADER),
            encode_forwarded(desk, &packet(5, 30)),
        ];

        let heard = receive_gathered(&socket, &fake, laptop, &arriving);

        assert_eq!(heard, [(via, vec![packet(4, 60 + FORWARD_HEADER)])]);
        assert_eq!(
            kept.0.lock().unwrap().as_slice(),
            [
                (via, desk, packet(1, 60)),
                (via, desk, packet(2, 60)),
                (via, phone, packet(3, 60)),
                (via, desk, packet(5, 30)),
            ]
        );
    }

    #[test]
    fn socket_sends_several_packets_at_once_each_behind_its_header() {
        let (fake, socket, own) = fake_socket();
        let peer = HostId::new_v4();
        let lan: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        socket.set_carrying(peer, Path::Direct(lan));
        let packets = [packet(1, 60), packet(2, 60), packet(3, 20)];

        let contents = packets.concat();
        let several = Transmit {
            segment_size: Some(60),
            ..transmit(socket.stand_in(peer), &contents)
        };
        socket.try_send(&several).unwrap();

        let sent: Vec<_> = packets.iter().map(|p| (lan, encode_sent(own, p))).collect();
        assert_eq!(fake.take_sent(), sent);
    }

    #[test]
    fn socket_of_a_daemon_forwards_for_a_host_it_also_sends_through() {
        let (fake, socket, _own) = fake_socket();
        let kept = Arc::new(Kept::default());
        socket.forward_to(kept.clone());
        let laptop: SocketAddr = "192.0.2.30:7000".parse().unwrap();
        let via = socket.stand_in_at(laptop);
        socket.add_forwarding(LinkId(4), via, PathKind::ViaDaemon);
        let (desk, phone) = (HostId::new_v4(), HostId::new_v4());

        // Sent to forward: to the sink, though the link is one this socket
        // sends through.
        fake.push(laptop, &encode_forwarded(desk, QUIC));
        assert_eq!(receive(&socket), None);
        assert_eq!(
            kept.0.lock().unwrap().as_slice(),
            [(via, desk, QUIC.to_vec())]
        );

        // Delivered: this socket's own, from the host it names.
        fake.push(laptop, &encode_delivered(phone, QUIC));
        let (stand_in, packet) = receive(&socket).unwrap();
        assert_eq!(
            (socket.peer_of(stand_in), packet),
            (Some(phone), QUIC.to_vec())
        );
        assert_eq!(kept.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn socket_sends_on_all_until_one_carries() {
        let (fake, socket, own) = fake_socket();
        let peer = HostId::new_v4();
        let lan: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let public: SocketAddr = "203.0.113.5:5000".parse().unwrap();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(1), via, PathKind::RelayUdp);
        let stand_in = socket.stand_in(peer);

        // No route yet: dropped as a lost packet would be.
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert!(fake.take_sent().is_empty());

        socket.send_on_all(
            peer,
            vec![
                Path::Direct(lan),
                Path::Punched(public),
                Path::Forwarded(LinkId(1)),
            ],
            false,
        );
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![
                (lan, encode_sent(own, QUIC)),
                (public, encode_sent(own, QUIC)),
                (relay, encode_forwarded(peer, QUIC)),
            ]
        );

        // One full path is a lost copy; every path full holds quinn back.
        fake.blocked.lock().unwrap().push(lan);
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent().len(), 2);
        fake.blocked.lock().unwrap().extend([public, relay]);
        let error = socket.try_send(&transmit(stand_in, QUIC)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        fake.blocked.lock().unwrap().clear();

        // The first answer reaches the one stand-in, and the path it came
        // on carries the link from then on; answers on the others still
        // reach the stand-in.
        fake.push(public, QUIC);
        assert_eq!(receive(&socket).unwrap().0, stand_in);
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(public, encode_sent(own, QUIC))]);
        fake.push(lan, QUIC);
        assert_eq!(receive(&socket).unwrap().0, stand_in);
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(public, encode_sent(own, QUIC))]);

        // A path chosen by hand carries it the same way.
        socket.set_carrying(peer, Path::Direct(lan));
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(lan, encode_sent(own, QUIC))]);
    }

    /// A relay dial moves the forwarding link from the attempt that said
    /// its Hello first to the one it keeps: the first flight goes again
    /// to the new address, since what went to the old may have gone
    /// nowhere. The same address again sends nothing twice.
    #[test]
    fn socket_sends_a_first_flight_again_where_its_forwarding_moves() {
        let (fake, socket, _own) = fake_socket();
        let peer = HostId::new_v4();
        let (first, kept): (SocketAddr, SocketAddr) = (
            "[2001:db8::1]:9001".parse().unwrap(),
            "198.51.100.1:9001".parse().unwrap(),
        );
        let stand_in = socket.stand_in(peer);
        socket.send_on_all(peer, Vec::new(), true);
        socket.add_forwarding(LinkId(7), socket.stand_in_at(first), PathKind::RelayUdp);
        socket.try_send(&transmit(stand_in, b"\x40first")).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![(first, encode_forwarded(peer, b"\x40first"))]
        );

        socket.add_forwarding(LinkId(7), socket.stand_in_at(kept), PathKind::RelayUdp);
        assert_eq!(
            fake.take_sent(),
            vec![(kept, encode_forwarded(peer, b"\x40first"))]
        );
        socket.add_forwarding(LinkId(7), socket.stand_in_at(kept), PathKind::RelayUdp);
        assert_eq!(fake.take_sent(), Vec::new());
    }

    /// A host started again dials its peer only through the relay, at an
    /// address nothing answers at, while the peer's link from the last run
    /// still probes the address this run took over. Once that link's
    /// packets carry the dial, the flight goes again where they came from,
    /// and only there: what went out so far would otherwise wait out a
    /// retransmit.
    #[test]
    fn socket_sends_a_first_flight_again_where_an_arrival_moves_it() {
        let (fake, socket, own) = fake_socket();
        let peer = HostId::new_v4();
        let (relay, punched): (SocketAddr, SocketAddr) = (
            "[2001:db8::1]:9001".parse().unwrap(),
            "192.168.1.9:7000".parse().unwrap(),
        );
        let stand_in = socket.stand_in(peer);
        socket.send_on_all(peer, Vec::new(), true);
        socket.add_forwarding(LinkId(7), socket.stand_in_at(relay), PathKind::RelayUdp);
        socket.try_send(&transmit(stand_in, b"\x40first")).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![(relay, encode_forwarded(peer, b"\x40first"))]
        );

        fake.push(punched, &encode_probe(peer, 1));
        assert!(receive(&socket).is_none());
        assert_eq!(
            fake.take_sent(),
            vec![(punched, encode_probe_answer(socket.own, 1).to_vec())]
        );
        fake.push(punched, &encode_sent(peer, QUIC));
        assert_eq!(receive(&socket).unwrap().0, stand_in);
        assert_eq!(
            fake.take_sent(),
            vec![(punched, encode_sent(own, b"\x40first"))]
        );
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(fake.take_sent(), vec![(punched, encode_sent(own, QUIC))]);
    }

    /// An arrival on a path the flight already took sends nothing twice.
    #[test]
    fn socket_sends_no_first_flight_again_where_it_already_went() {
        let (fake, socket, own) = fake_socket();
        let peer = HostId::new_v4();
        let lan: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let stand_in = socket.stand_in(peer);
        socket.send_on_all(peer, vec![Path::Direct(lan)], true);
        socket.try_send(&transmit(stand_in, b"\x40first")).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![(lan, encode_sent(own, b"\x40first"))]
        );
        fake.push(lan, QUIC);
        assert_eq!(receive(&socket).unwrap().0, stand_in);
        assert_eq!(fake.take_sent(), Vec::new());
    }

    #[test]
    fn socket_sends_a_first_flight_through_a_relay_that_joins_late() {
        let (fake, socket, own) = fake_socket();
        let peer = HostId::new_v4();
        let lan: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let stand_in = socket.stand_in(peer);
        socket.send_on_all(peer, vec![Path::Direct(lan)], true);
        socket.try_send(&transmit(stand_in, b"\x40first")).unwrap();
        socket.try_send(&transmit(stand_in, b"\x40second")).unwrap();
        assert_eq!(fake.take_sent().len(), 2);

        // The relay's connection carries data before the relay admits it:
        // the first flight goes through it at once, what went out before
        // first.
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(7), via, PathKind::RelayUdp);
        assert_eq!(
            fake.take_sent(),
            vec![
                (relay, encode_forwarded(peer, b"\x40first")),
                (relay, encode_forwarded(peer, b"\x40second")),
            ]
        );
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![
                (lan, encode_sent(own, QUIC)),
                (relay, encode_forwarded(peer, QUIC))
            ]
        );

        // Admitted, the relay's link is named afresh; the route follows.
        socket.add_forwarding(LinkId(8), via, PathKind::RelayUdp);
        assert_eq!(socket.forwarded_kind(LinkId(7)), None);
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![
                (lan, encode_sent(own, QUIC)),
                (relay, encode_forwarded(peer, QUIC))
            ]
        );

        // The host answers through the relay first: the relay carries it.
        fake.push(relay, &encode_delivered(peer, QUIC));
        assert_eq!(receive(&socket).unwrap().0, stand_in);
        assert_eq!(socket.path_of(stand_in), Some(Path::Forwarded(LinkId(8))));
        socket.try_send(&transmit(stand_in, QUIC)).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![(relay, encode_forwarded(peer, QUIC))]
        );

        // A flight that does not go through the relay is not joined.
        let other = HostId::new_v4();
        socket.send_on_all(other, vec![Path::Direct(lan)], false);
        socket.add_forwarding(
            LinkId(9),
            socket.stand_in_at("198.51.100.2:443".parse().unwrap()),
            PathKind::RelayUdp,
        );
        assert!(fake.take_sent().is_empty());
    }

    #[test]
    fn socket_answers_no_probe_once_closed() {
        let (fake, socket, _own) = fake_socket();
        let at: SocketAddr = "192.168.1.9:7000".parse().unwrap();
        socket.close();
        fake.push(at, &encode_probe(HostId::new_v4(), 1));
        assert!(receive(&socket).is_none());
        assert_eq!(fake.take_sent(), vec![]);
    }

    #[test]
    fn socket_answers_probes_and_reports_answers() {
        let (fake, socket, own) = fake_socket();
        let mut answers = socket.probe_answers();
        let peer = HostId::new_v4();
        let lan: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let relay: SocketAddr = "198.51.100.1:443".parse().unwrap();
        let via = socket.stand_in_at(relay);
        socket.add_forwarding(LinkId(1), via, PathKind::RelayUdp);

        socket.probe(peer, Path::Direct(lan), 11).unwrap();
        socket.probe(peer, Path::Forwarded(LinkId(1)), 12).unwrap();
        assert_eq!(
            fake.take_sent(),
            vec![
                (lan, encode_probe(own, 11).to_vec()),
                (relay, encode_forwarded(peer, &encode_probe(own, 12))),
            ]
        );

        // A probe is answered on the path it came by and never reaches quinn.
        fake.push(lan, &encode_probe(peer, 21));
        fake.push(relay, &encode_delivered(peer, &encode_probe(peer, 22)));
        assert_eq!(receive(&socket), None);
        assert_eq!(
            fake.take_sent(),
            vec![
                (lan, encode_probe_answer(own, 21).to_vec()),
                (relay, encode_forwarded(peer, &encode_probe_answer(own, 22))),
            ]
        );

        // Answers are reported, directly or through the forwarder.
        fake.push(lan, &encode_probe_answer(peer, 11));
        fake.push(
            relay,
            &encode_delivered(peer, &encode_probe_answer(peer, 12)),
        );
        // Malformed datagrams are dropped on the way.
        fake.push(lan, &[0x07]);
        assert_eq!(receive(&socket), None);
        assert_eq!(
            answers.try_recv().unwrap(),
            ProbeAnswered {
                from: peer,
                nonce: 11
            }
        );
        assert_eq!(
            answers.try_recv().unwrap(),
            ProbeAnswered {
                from: peer,
                nonce: 12
            }
        );
    }

    #[derive(Default)]
    struct Recorded {
        sent: Mutex<Vec<Vec<u8>>>,
    }

    impl FramedIo for Recorded {
        fn send(&self, packet: &[u8]) -> io::Result<()> {
            self.sent.lock().unwrap().push(packet.to_vec());
            Ok(())
        }

        fn kind(&self) -> FramedKind {
            FramedKind::Loopback
        }
    }

    #[tokio::test]
    async fn socket_dual_stack_bind_hears_both_families() {
        let substrate = LinkSocket::bind_dual_stack("0.0.0.0:0".parse().unwrap(), None).unwrap();
        let local = substrate.local_addr().unwrap();
        let port = local.port();
        let v4 = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        // A host without IPv6 binds the IPv4 fallback.
        let v6 = tokio::net::UdpSocket::bind("[::1]:0").await.ok();
        if v6.is_some() {
            assert_eq!(local.ip(), IpAddr::V6(Ipv6Addr::UNSPECIFIED));
        }

        v4.send_to(b"\x40v4", ("127.0.0.1", port)).await.unwrap();
        let (len, from) = recv(&*substrate).await;
        // An IPv4 sender reads as IPv4, not as an IPv4-mapped address.
        assert_eq!((len, from), (3, v4.local_addr().unwrap()));
        substrate.send_to(b"back", from).unwrap();
        let mut buf = [0; 16];
        let (len, _) = v4.recv_from(&mut buf).await.unwrap();
        assert_eq!(&buf[..len], b"back");

        if let Some(v6) = v6 {
            v6.send_to(b"\x40v6", ("::1", port)).await.unwrap();
            let (_, from) = recv(&*substrate).await;
            assert_eq!(from, v6.local_addr().unwrap());
        }
    }

    /// A port another program holds on IPv4 is never the one a listener
    /// asking for any port gets: what IPv4 peers send there would go to the
    /// other program.
    #[test]
    fn socket_any_port_is_never_one_held_on_ipv4() {
        let held: Vec<_> = (0..64)
            .map(|_| std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap())
            .collect();
        let ports: Vec<u16> = held
            .iter()
            .map(|socket| socket.local_addr().unwrap().port())
            .collect();
        // Enough that macOS, choosing blindly among its 16384 ports, lands
        // on a held one a dozen times.
        for _ in 0..3000 {
            let socket = bind_one(Ipv6Addr::UNSPECIFIED.into(), 0).unwrap();
            let port = socket.local_addr().unwrap().port();
            assert!(!ports.contains(&port), "bound {port}, held on IPv4");
        }
    }

    /// Taking the remembered port again is best effort: anything on the
    /// machine may have it by now. Only the fallback is certain here, the
    /// port held by this test's own socket.
    #[tokio::test]
    async fn socket_bind_takes_another_port_when_the_remembered_one_is_held() {
        let holder = LinkSocket::bind_dual_stack("0.0.0.0:0".parse().unwrap(), None).unwrap();
        let port = holder.local_addr().unwrap().port();
        // Taken: any port rather than none.
        let other = LinkSocket::bind_dual_stack("0.0.0.0:0".parse().unwrap(), Some(port)).unwrap();
        assert_ne!(other.local_addr().unwrap().port(), port);
        // An explicit address is bound as given.
        let loopback =
            LinkSocket::bind_dual_stack("127.0.0.1:0".parse().unwrap(), Some(port)).unwrap();
        assert_eq!(loopback.local_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
        drop(holder);
    }

    async fn recv(substrate: &dyn Datagrams) -> (usize, SocketAddr) {
        let mut buf = [0; 64];
        let mut meta = [RecvMeta::default()];
        tokio::time::timeout(
            Duration::from_secs(5),
            std::future::poll_fn(|cx| {
                substrate.poll_recv(cx, &mut [IoSliceMut::new(&mut buf)], &mut meta)
            }),
        )
        .await
        .expect("datagram arrives")
        .unwrap();
        (meta[0].len, meta[0].addr)
    }

    fn trust_for(peer: &DeviceIdentity) -> SharedTrustStore {
        let mut trust = TrustStore::default();
        assert_eq!(
            trust
                .upsert_paired_peer(
                    peer.host_id,
                    peer.public_key().to_vec(),
                    "peer".to_string(),
                    None
                )
                .unwrap(),
            PairingUpdate::Inserted
        );
        Arc::new(std::sync::RwLock::new(trust))
    }

    fn endpoint(socket: Arc<LinkSocket>, server: Option<quinn::ServerConfig>) -> quinn::Endpoint {
        quinn::Endpoint::new_with_abstract_socket(
            crate::identity::quic_endpoint_config(),
            server,
            socket,
            quinn::default_runtime().unwrap(),
        )
        .unwrap()
    }

    /// Two hosts' link sockets over loopback: a QUIC connection between
    /// stand-ins, its first flight sent on a dead address and the live one
    /// at once, then carried on the live one alone.
    #[tokio::test]
    async fn socket_carries_a_quic_connection_sent_on_all() {
        let server_identity = DeviceIdentity::for_test(HostId::new_v4());
        let client_identity = DeviceIdentity::for_test(HostId::new_v4());
        let server_socket = LinkSocket::bind(
            LinkSocket::bind_dual_stack("127.0.0.1:0".parse().unwrap(), None).unwrap(),
            server_identity.host_id,
        )
        .unwrap();
        let client_socket = LinkSocket::bind(
            LinkSocket::bind_dual_stack("127.0.0.1:0".parse().unwrap(), None).unwrap(),
            client_identity.host_id,
        )
        .unwrap();
        let server_addr = server_socket.local_addr().unwrap();
        let server_endpoint = endpoint(
            server_socket.clone(),
            Some(
                server_identity
                    .quic_server_config(
                        trust_for(&client_identity),
                        &crate::link::resumption::SessionTickets::in_memory(16),
                    )
                    .unwrap(),
            ),
        );
        let client_endpoint = endpoint(client_socket.clone(), None);

        let dead = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let dead_addr = dead.local_addr().unwrap();
        client_socket.send_on_all(
            server_identity.host_id,
            vec![Path::Direct(dead_addr), Path::Direct(server_addr)],
            false,
        );
        let config = client_identity
            .quic_client_config_for_peer(trust_for(&server_identity), server_identity.host_id)
            .unwrap();
        let stand_in = client_socket.stand_in(server_identity.host_id);
        let connect = async {
            client_endpoint
                .connect_with(config, stand_in, crate::link::quic::DEVICE_SERVER_NAME)
                .unwrap()
                .await
                .unwrap()
        };
        let accept = async { server_endpoint.accept().await.unwrap().await.unwrap() };
        let (client, server) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(connect, accept)
        })
        .await
        .expect("handshake completes");
        // The dead address got the same first flight.
        let mut buf = [0; 2048];
        let (len, _) = dead.recv_from(&mut buf).await.unwrap();
        assert!(matches!(
            parse(&buf[..len]),
            Ok(PacketKind::Sent { host, .. }) if host == client_identity.host_id
        ));

        // The dialler's packets named it: the server heard it at its
        // stand-in from the first.
        let dialler = server.remote_address();
        assert_eq!(
            server_socket.peer_of(dialler),
            Some(client_identity.host_id)
        );
        assert!(server_socket.name(dialler, client_identity.host_id));
        assert_eq!(server_socket.stand_in(client_identity.host_id), dialler);
        assert_eq!(client.remote_address(), stand_in);

        client_socket.set_carrying(server_identity.host_id, Path::Direct(server_addr));
        let echo = async {
            let (mut send, mut recv) = server.accept_bi().await.unwrap();
            let got = recv.read_to_end(64).await.unwrap();
            send.write_all(&got).await.unwrap();
            send.finish().unwrap();
            let _ = send.stopped().await;
        };
        let ask = async {
            let (mut send, mut recv) = client.open_bi().await.unwrap();
            send.write_all(b"over the stand-in").await.unwrap();
            send.finish().unwrap();
            recv.read_to_end(64).await.unwrap()
        };
        let ((), reply) =
            tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(echo, ask) })
                .await
                .expect("stream round trip");
        assert_eq!(reply, b"over the stand-in");
        assert_eq!(server.remote_address(), dialler);
    }

    /// A real UDP substrate that can be made to fail, as a network change
    /// fails it.
    struct Flaky {
        inner: Arc<dyn Datagrams>,
        refuse_sends: std::sync::atomic::AtomicBool,
        recv_errors: std::sync::atomic::AtomicUsize,
    }

    impl Flaky {
        fn loopback() -> Arc<Self> {
            Arc::new(Self {
                inner: LinkSocket::bind_dual_stack("127.0.0.1:0".parse().unwrap(), None).unwrap(),
                refuse_sends: Default::default(),
                recv_errors: Default::default(),
            })
        }
    }

    impl Datagrams for Flaky {
        fn send_to(&self, buf: &[u8], to: SocketAddr) -> io::Result<()> {
            if self.refuse_sends.load(Ordering::SeqCst) {
                return Err(io::ErrorKind::NetworkUnreachable.into());
            }
            self.inner.send_to(buf, to)
        }

        fn poll_send_ready(&self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            self.inner.poll_send_ready(cx)
        }

        fn poll_recv(
            &self,
            cx: &mut Context<'_>,
            bufs: &mut [IoSliceMut<'_>],
            meta: &mut [RecvMeta],
        ) -> Poll<io::Result<usize>> {
            let take = |left: usize| left.checked_sub(1);
            if self
                .recv_errors
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, take)
                .is_ok()
            {
                return Poll::Ready(Err(io::ErrorKind::NetworkDown.into()));
            }
            self.inner.poll_recv(cx, bufs, meta)
        }

        fn receive_segments(&self) -> usize {
            self.inner.receive_segments()
        }

        fn local_addr(&self) -> io::Result<SocketAddr> {
            self.inner.local_addr()
        }
    }

    /// A link between two hosts' sockets over loopback on flaky
    /// substrates, carried on the server's address.
    struct Loopback {
        client_net: Arc<Flaky>,
        server_net: Arc<Flaky>,
        client_socket: Arc<LinkSocket>,
        server_socket: Arc<LinkSocket>,
        client: quinn::Connection,
        server: quinn::Connection,
        client_endpoint: quinn::Endpoint,
        _server_endpoint: quinn::Endpoint,
    }

    async fn loopback(transport: Arc<quinn::TransportConfig>) -> Loopback {
        let server_identity = DeviceIdentity::for_test(HostId::new_v4());
        let client_identity = DeviceIdentity::for_test(HostId::new_v4());
        let (client_net, server_net) = (Flaky::loopback(), Flaky::loopback());
        let server_socket = LinkSocket::bind(server_net.clone(), server_identity.host_id).unwrap();
        let client_socket = LinkSocket::bind(client_net.clone(), client_identity.host_id).unwrap();
        let mut server_config = server_identity
            .quic_server_config(
                trust_for(&client_identity),
                &crate::link::resumption::SessionTickets::in_memory(16),
            )
            .unwrap();
        server_config.transport_config(transport.clone());
        let server_endpoint = endpoint(server_socket.clone(), Some(server_config));
        let client_endpoint = endpoint(client_socket.clone(), None);
        let server_addr = server_socket.local_addr().unwrap();
        client_socket.set_carrying(server_identity.host_id, Path::Direct(server_addr));
        let mut config = client_identity
            .quic_client_config_for_peer(trust_for(&server_identity), server_identity.host_id)
            .unwrap();
        config.transport_config(transport);
        let stand_in = client_socket.stand_in(server_identity.host_id);
        let connect = async {
            client_endpoint
                .connect_with(config, stand_in, crate::link::quic::DEVICE_SERVER_NAME)
                .unwrap()
                .await
                .unwrap()
        };
        let accept = async { server_endpoint.accept().await.unwrap().await.unwrap() };
        let (client, server) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(connect, accept)
        })
        .await
        .expect("handshake completes");
        Loopback {
            client_net,
            server_net,
            client_socket,
            server_socket,
            client,
            server,
            client_endpoint,
            _server_endpoint: server_endpoint,
        }
    }

    async fn round_trip(link: &Loopback, message: &[u8]) -> Vec<u8> {
        let echo = async {
            let (mut send, mut recv) = link.server.accept_bi().await.unwrap();
            let got = recv.read_to_end(64).await.unwrap();
            send.write_all(&got).await.unwrap();
            send.finish().unwrap();
            let _ = send.stopped().await;
        };
        let ask = async {
            let (mut send, mut recv) = link.client.open_bi().await.unwrap();
            send.write_all(message).await.unwrap();
            send.finish().unwrap();
            recv.read_to_end(64).await.unwrap()
        };
        let ((), reply) =
            tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(echo, ask) })
                .await
                .expect("stream round trip");
        reply
    }

    /// A link whose carrying path refuses every send stays up, and ends
    /// only by its idle timeout, not by quinn giving up on the error.
    #[tokio::test]
    async fn socket_link_outlives_a_path_refusing_every_send() {
        const IDLE: Duration = Duration::from_secs(2);
        let mut transport = crate::identity::quic_transport_base();
        transport
            .keep_alive_interval(Some(Duration::from_millis(300)))
            .max_idle_timeout(Some(IDLE.try_into().unwrap()));
        let link = loopback(Arc::new(transport)).await;
        assert_eq!(round_trip(&link, b"before").await, b"before");

        link.client_net.refuse_sends.store(true, Ordering::SeqCst);
        let refused = tokio::time::Instant::now();
        tokio::time::sleep(IDLE / 2).await;
        assert!(link.client_socket.drops().sends > 0, "keepalives were sent");
        assert_eq!(link.client.close_reason(), None, "a refused send is a loss");

        let reason = tokio::time::timeout(Duration::from_secs(15), link.client.closed())
            .await
            .expect("the idle timeout ends the link");
        assert_eq!(reason, quinn::ConnectionError::TimedOut);
        assert!(refused.elapsed() >= IDLE);
    }

    /// The dialler's network changes under a link it holds: its packets
    /// from the new address still name it, so the accepting side's socket
    /// carries it there, and quinn sees nothing change.
    #[tokio::test]
    async fn socket_accepting_side_keeps_a_peer_that_rebinds() {
        let link = loopback(crate::identity::quic_transport_config(Default::default())).await;
        let dialler = link.client_socket.own();
        let first = link.server.remote_address();
        assert!(link.server_socket.name(first, dialler));
        assert_eq!(round_trip(&link, b"before").await, b"before");

        let elsewhere = Flaky::loopback();
        let new_addr = elsewhere.local_addr().unwrap();
        link.client_socket.rebind(elsewhere);
        link.client_endpoint
            .rebind_abstract(link.client_socket.clone())
            .unwrap();
        assert_eq!(round_trip(&link, b"after").await, b"after");
        assert_eq!(
            link.server.remote_address(),
            first,
            "the dialler's packets name it: quinn hears it where it did"
        );
        assert_eq!(link.server_socket.address_of(first), Some(new_addr));
        assert_eq!(link.server.close_reason(), None);
    }

    /// A receive error is skipped: the endpoint goes on driving its links.
    #[tokio::test]
    async fn socket_receive_error_leaves_the_endpoint_running() {
        let link = loopback(crate::identity::quic_transport_config(Default::default())).await;
        link.server_net.recv_errors.store(5, Ordering::SeqCst);
        assert_eq!(round_trip(&link, b"after errors").await, b"after errors");
        assert_eq!(link.server_socket.drops().receive_errors, 5);
        assert_eq!(link.server.close_reason(), None);
    }

    /// The port a profile's socket is bound on is its own: no other socket
    /// binds it, not even one that asks to share it (Windows lets a socket
    /// with SO_REUSEADDR take a port another holds, and its datagrams with
    /// it, unless the holder bound it exclusively).
    #[test]
    fn socket_port_is_its_own_against_a_socket_asking_to_share_it() {
        let held = bind_one(Ipv4Addr::LOCALHOST.into(), 0).unwrap();
        let at = held.local_addr().unwrap();
        let other = socket2::Socket::new(
            socket2::Domain::IPV4,
            socket2::Type::DGRAM,
            Some(socket2::Protocol::UDP),
        )
        .unwrap();
        other.set_reuse_address(true).unwrap();
        other
            .bind(&at.into())
            .expect_err("another socket binds the profile's port");
    }

    /// A datagram sent to a port nobody listens on leaves the socket's next
    /// receive waiting for the next datagram: Windows would otherwise
    /// report the ICMP unreachable that comes back as an error on it.
    #[tokio::test]
    async fn socket_send_to_a_closed_port_leaves_the_next_receive_waiting() {
        let closed = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap();
        let udp = Udp::new(bind_one(Ipv4Addr::LOCALHOST.into(), 0).unwrap(), true).unwrap();
        for _ in 0..3 {
            std::future::poll_fn(|cx| udp.poll_send_ready(cx))
                .await
                .unwrap();
            udp.send_to(b"anyone there?", closed).unwrap();
        }
        let socket = udp.socket.write().unwrap().take().unwrap().socket;
        let mut buf = [0u8; 64];
        let received =
            tokio::time::timeout(Duration::from_millis(500), socket.recv_from(&mut buf)).await;
        assert!(received.is_err(), "the receive ended: {received:?}");
    }
}
