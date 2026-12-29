//! The path machines under the link socket.
//!
//! Every peer this profile links to or remembers has a [`Paths`] machine of
//! its own, which decides which path its link's packets take: straight to
//! one of its addresses, or through a forwarding link. [`PathDriver`]
//! steps each one with what happens to it (links coming up and going,
//! addresses listed, probes answered, packets arriving, forwarding links
//! coming and going, refusals, the plan, the network changing, the clock)
//! and carries out what it asks: probes from the one socket, and the path
//! the socket puts the peer's packets on. quinn sends to the peer's
//! stand-in throughout, so a path change is invisible to the connection and
//! every stream open on it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use core_ring::{CarrierKind, PeerAddress, Source};
use path_core::{ForwardRefusal, Input, LinkId, Output, Path, Paths};
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::link_log::{EarlyData, LinkEvent, LinkTransition, PathKind};
use super::socket::{LinkSocket, PathEvent, ProbeAnswered};
use crate::{HostId, ProfileCore};

/// The path machines of one profile's socket.
pub struct PathDriver {
    socket: Arc<LinkSocket>,
    /// Where a link moving to a path of another kind is reported, so the
    /// host reads by it.
    core: Option<Arc<dyn ProfileCore>>,
    state: Mutex<State>,
    /// Woken when a machine asks for an earlier tick.
    wake: Arc<Notify>,
    epoch: Instant,
    /// The checks the machines broke, counted once per kind in each
    /// interval: a machine meets the same broken check with every event.
    dumps: Mutex<core_ring::DumpLimit>,
    analytics: analytics::Analytics,
}

struct State {
    machines: HashMap<HostId, Machine>,
    paid: bool,
    /// The forwarding links to the relay: a path to every peer.
    relays: BTreeSet<LinkId>,
}

/// One peer's machine and what the driver keeps beside it.
struct Machine {
    paths: Paths,
    /// The peer's links up on this socket.
    links: BTreeSet<LinkId>,
    /// The addresses the machine was given, and where each came from.
    candidates: BTreeMap<SocketAddr, Source>,
    /// The probe outstanding on each path: only its nonce's answer counts.
    probes: HashMap<Path, Probe>,
    /// The tick the machine last asked for.
    armed: Option<u64>,
    /// The kind of path last carrying the link, as the link log names it.
    kind: Option<PathKind>,
}

#[derive(Clone, Copy)]
struct Probe {
    nonce: u64,
    sent: Instant,
    timeout_ms: u64,
}

impl PathDriver {
    /// Drives a machine for every peer of `socket`'s profile, reporting
    /// path changes to `core`, until the returned task is aborted or the
    /// driver is dropped.
    pub fn start(
        socket: Arc<LinkSocket>,
        core: Option<Arc<dyn ProfileCore>>,
        analytics: analytics::Analytics,
    ) -> (Arc<Self>, JoinHandle<()>) {
        let events = socket.path_events();
        let answers = socket.probe_answers();
        let driver = Arc::new(Self {
            socket,
            core,
            state: Mutex::new(State {
                machines: HashMap::new(),
                paid: false,
                relays: BTreeSet::new(),
            }),
            wake: Arc::new(Notify::new()),
            epoch: Instant::now(),
            dumps: Mutex::new(core_ring::DumpLimit::default()),
            analytics,
        });
        let task = tokio::spawn(run(
            Arc::downgrade(&driver),
            driver.wake.clone(),
            events,
            answers,
        ));
        (driver, task)
    }

    /// A link to `peer` came up on `carrier`, its `Up` logged on a path of
    /// the kind `logged`.
    pub(crate) fn link_up(
        &self,
        link: LinkId,
        peer: HostId,
        carrier: &super::QuicCarrier,
        logged: PathKind,
    ) {
        self.link_up_at(link, peer, carrier.remote_address(), logged);
    }

    /// A link to `peer` came up on its connection at `stand_in`, logged on
    /// a path of the kind `logged`.
    fn link_up_at(&self, link: LinkId, peer: HostId, stand_in: SocketAddr, logged: PathKind) {
        if !self.socket.linked(peer, stand_in) {
            // Carried some other way than this connection: the peer still
            // has its machine, which a network change tells.
            let now_ms = self.now_ms();
            self.lock().machine(peer, now_ms);
            return;
        }
        // Read with the state held: another link to the peer may be moving
        // the route meanwhile.
        let mut state = self.lock();
        let path = self.socket.path_of(stand_in);
        let now_ms = self.now_ms();
        self.socket.reclaim(peer);
        let machine = state.machine(peer, now_ms);
        let first = machine.links.is_empty();
        machine.links.insert(link);
        machine.kind = Some(logged);
        // The route may have moved since the link was logged, and since the
        // core was told of it before that. Later changes are told against
        // the route as it is here, so it is told too.
        self.moved(
            peer,
            machine,
            path.and_then(|path| self.socket.kind_of(path))
                .unwrap_or(logged),
        );
        let mut inputs = Vec::new();
        if !first {
            // Another link while the peer holds one: the peer may have
            // started afresh or moved, its last link dead but yet to time
            // out here, so what answered for that one says nothing of this
            // one. Its paths are probed afresh, as when its last link goes.
            inputs.push(Input::LinkDown);
        }
        inputs.extend(up_on(path));
        self.step(&mut state, peer, inputs);
    }

    /// The link went. Its peer's machine stays, remembering its paths for
    /// the next link.
    pub(crate) fn link_down(&self, link: LinkId) {
        let mut state = self.lock();
        let Some((peer, machine)) = state
            .machines
            .iter_mut()
            .find(|(_, machine)| machine.links.contains(&link))
        else {
            return;
        };
        let peer = *peer;
        machine.links.remove(&link);
        if machine.links.is_empty() {
            machine.kind = None;
            self.socket.release(peer);
            self.step(&mut state, peer, vec![Input::LinkDown]);
        }
    }

    /// What `peer` lists for itself now, each address with where it came
    /// from. Addresses no longer listed are gone.
    pub fn addresses(&self, peer: HostId, addrs: &[PeerAddress]) {
        if peer == self.socket.own() {
            return;
        }
        let mut state = self.lock();
        let now_ms = self.now_ms();
        let machine = state.machine(peer, now_ms);
        let fresh: BTreeMap<SocketAddr, Source> =
            addrs.iter().map(|addr| (addr.addr, addr.source)).collect();
        let mut inputs: Vec<Input> = machine
            .candidates
            .keys()
            .filter(|addr| !fresh.contains_key(addr))
            .map(|addr| Input::CandidateGone { addr: *addr })
            .collect();
        inputs.extend(
            fresh
                .iter()
                .filter(|(addr, source)| machine.candidates.get(addr) != Some(source))
                .map(|(addr, source)| Input::Candidate {
                    addr: *addr,
                    source: *source,
                }),
        );
        machine.candidates = fresh;
        self.step(&mut state, peer, inputs);
    }

    /// The forwarding link `through` refused to carry packets to `peer`.
    pub(crate) fn forward_refused(&self, peer: HostId, through: LinkId, reason: ForwardRefusal) {
        let mut state = self.lock();
        if !state.machines.contains_key(&peer) {
            return;
        }
        self.step(
            &mut state,
            peer,
            vec![Input::ForwardRefused {
                link: through,
                reason,
            }],
        );
    }

    /// The account's plan, as the relay last said it. A machine ignores
    /// an address only the relay's observation gave while the plan is
    /// free, so paying again gives each machine those addresses afresh.
    pub fn plan(&self, paid: bool) {
        let mut state = self.lock();
        if state.paid == paid {
            return;
        }
        state.paid = paid;
        let peers: Vec<HostId> = state.machines.keys().copied().collect();
        for peer in peers {
            let mut inputs = vec![Input::Plan { paid }];
            if paid {
                inputs.extend(
                    state.machines[&peer]
                        .candidates
                        .iter()
                        .filter(|(_, source)| **source == Source::Observed)
                        .map(|(addr, source)| Input::Candidate {
                            addr: *addr,
                            source: *source,
                        }),
                );
            }
            self.step(&mut state, peer, inputs);
        }
    }

    /// The host's network changed: every path is suspect, and each machine
    /// probes its paths again. How many machines were told.
    pub fn network_changed(&self) -> usize {
        let mut state = self.lock();
        // An answer to a probe sent before the change says nothing of the
        // network now.
        for machine in state.machines.values_mut() {
            machine.probes.clear();
        }
        self.step_all(&mut state, || Input::NetworkChanged)
    }

    /// The path carrying the link to `peer`, as its machine chose it.
    pub fn carrying(&self, peer: HostId) -> Option<Path> {
        self.lock()
            .machines
            .get(&peer)
            .and_then(|machine| machine.paths.carrying().copied())
    }

    /// How many peers have a machine.
    pub fn machines(&self) -> usize {
        self.lock().machines.len()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn event(&self, event: PathEvent) {
        let mut state = self.lock();
        match event {
            PathEvent::ForwardingUp { link, kind } => {
                if !matches!(kind, PathKind::RelayUdp | PathKind::RelayTcp) {
                    return;
                }
                state.relays.insert(link);
                self.step_all(&mut state, || Input::ForwardingUp { link });
            }
            PathEvent::ForwardingDown { link } => {
                state.relays.remove(&link);
                self.step_all(&mut state, || Input::ForwardingDown { link });
            }
            PathEvent::StreamEnded { peer, path } => {
                if let Some(machine) = state.machines.get_mut(&peer) {
                    machine.probes.remove(&Path::Framed(path));
                    self.step(&mut state, peer, vec![Input::StreamEnded { id: path }]);
                }
            }
            PathEvent::Arrived { peer, path } => {
                let Some(machine) = state
                    .machines
                    .get(&peer)
                    .filter(|machine| !machine.links.is_empty())
                else {
                    return;
                };
                // The socket names any address a packet came from direct.
                // One only the relay's observation gave is punched: the
                // peer may still be sending there after this account
                // lapsed, and a free machine hears it only while the link
                // is still on it.
                let path = match path {
                    Path::Direct(addr)
                        if machine.candidates.iter().any(|(candidate, source)| {
                            *source == Source::Observed && same_path(Path::Direct(*candidate), path)
                        }) =>
                    {
                        Path::Punched(addr)
                    }
                    path => path,
                };
                self.step(&mut state, peer, vec![Input::PacketArrived { path }]);
            }
            PathEvent::Silent { peer, path } => {
                if state.machines.contains_key(&peer) {
                    self.step(&mut state, peer, vec![Input::Silent { path }]);
                }
            }
            PathEvent::Moved { peer, path } => {
                if state
                    .machines
                    .get(&peer)
                    .is_none_or(|machine| machine.links.is_empty())
                {
                    return;
                }
                // The machine names a path only when its choice changes, so
                // it chooses again: left on the path it had, it would go on
                // reporting that one while the link stayed on this.
                let mut inputs = vec![Input::LinkDown];
                inputs.extend(up_on(Some(path)));
                self.step(&mut state, peer, inputs);
            }
        }
    }

    /// A probe's answer. Only the answer to the probe outstanding on a path,
    /// within its timeout, says the path works: a late or repeated one
    /// matches nothing.
    fn answered(&self, answer: ProbeAnswered) {
        let mut state = self.lock();
        let Some(machine) = state.machines.get_mut(&answer.from) else {
            return;
        };
        let Some(path) = machine
            .probes
            .iter()
            .find(|(_, probe)| probe.nonce == answer.nonce)
            .map(|(path, _)| *path)
        else {
            return;
        };
        let probe = machine.probes.remove(&path).expect("just found");
        let rtt = probe.sent.elapsed();
        if rtt.as_millis() >= u128::from(probe.timeout_ms) {
            return;
        }
        let rtt_ms = u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX);
        self.step(
            &mut state,
            answer.from,
            vec![Input::ProbeAnswered { path, rtt_ms }],
        );
    }

    /// Ticks every machine whose time has come; when the next one is due.
    fn tick(&self) -> Option<Instant> {
        let mut state = self.lock();
        let now_ms = self.now_ms();
        let due: Vec<HostId> = state
            .machines
            .iter()
            .filter(|(_, machine)| machine.armed.is_some_and(|at| at <= now_ms))
            .map(|(peer, _)| *peer)
            .collect();
        for peer in due {
            if let Some(machine) = state.machines.get_mut(&peer) {
                machine.armed = None;
            }
            self.step(&mut state, peer, vec![Input::Tick { now_ms }]);
        }
        state
            .machines
            .values()
            .filter_map(|machine| machine.armed)
            .min()
            .map(|at_ms| self.epoch + std::time::Duration::from_millis(at_ms))
    }

    fn step_all(&self, state: &mut State, input: impl Fn() -> Input) -> usize {
        let peers: Vec<HostId> = state.machines.keys().copied().collect();
        for peer in &peers {
            self.step(state, *peer, vec![input()]);
        }
        peers.len()
    }

    /// Steps `peer`'s machine with each input in turn, and with whatever
    /// carrying out its outputs feeds back, until nothing is left.
    fn step(&self, state: &mut State, peer: HostId, inputs: Vec<Input>) {
        let mut queue = std::collections::VecDeque::from(inputs);
        let now_ms = self.now_ms();
        let mut out = Vec::new();
        while let Some(input) = queue.pop_front() {
            let Some(machine) = state.machines.get_mut(&peer) else {
                return;
            };
            machine.paths.step(Input::Tick { now_ms }, &mut out);
            machine.paths.step(input, &mut out);
            for output in out.drain(..) {
                match output {
                    Output::Probe { path, timeout_ms } => {
                        // Fresh and random every time: an answer is taken
                        // from any address, so only the nonce ties it to
                        // this probe, and one that counted up from the last
                        // could be guessed from it.
                        let nonce = uuid::Uuid::new_v4().as_u64_pair().0;
                        machine.probes.insert(
                            path,
                            Probe {
                                nonce,
                                sent: Instant::now(),
                                timeout_ms,
                            },
                        );
                        // A probe that cannot go is a path that did not
                        // answer.
                        if self.socket.probe(peer, path, nonce).is_err() {
                            machine.probes.remove(&path);
                            queue.push_back(Input::ProbeTimedOut { path });
                        }
                    }
                    Output::Carry { path } => self.carry(peer, machine, path),
                    Output::SendOnAll { paths } => {
                        // Until a link is up its first flight chose where
                        // its packets go, and while a path that only
                        // stopped answering still carries it the link stays
                        // there until the machine names the next. A path
                        // the machine gave up (a refused forwarding link, a
                        // dropped address) gives way to the paths it still
                        // names; with none named the route stays, so the
                        // peer coming back on it is still answered.
                        let kept = self
                            .socket
                            .carrying(peer)
                            .is_some_and(|path| paths.iter().any(|p| same_path(*p, path)));
                        // A link that ended with the forwarder carrying it
                        // has yet to say so. The peer may have just moved
                        // its end to a path of its own, and would hold the
                        // link until it timed out.
                        let has_packets = !machine.links.is_empty() || self.socket.is_cut_off(peer);
                        if has_packets && !kept && !paths.is_empty() {
                            self.socket.send_on_all(peer, paths, false);
                        }
                    }
                    Output::DropCandidate { addr } => {
                        // Only a lapse drops an address: one the relay
                        // observed, which stays among the peer's candidates
                        // so paying again punches to it. A free account may
                        // not punch, so the link leaves that address even
                        // with no other path to go to, unlike one that only
                        // stopped answering.
                        machine.probes.remove(&Path::Direct(addr));
                        machine.probes.remove(&Path::Punched(addr));
                        if self
                            .socket
                            .carrying(peer)
                            .is_some_and(|path| same_path(path, Path::Punched(addr)))
                        {
                            self.socket.stop_carrying(peer);
                        }
                    }
                    Output::Arm { at_ms } => {
                        machine.armed = Some(at_ms);
                        self.wake.notify_one();
                    }
                    Output::Dump { reason } => {
                        match reason.check() {
                            Some(_) => {
                                tracing::error!(%peer, %reason, "a path machine failed a check")
                            }
                            None => tracing::warn!(%peer, %reason, "a slow path machine step"),
                        }
                        if matches!(reason, core_ring::DumpReason::Waited(_)) {
                            continue;
                        }
                        let now_ms = self.epoch.elapsed().as_millis() as u64;
                        let check = reason.check().map_or("", |check| check.id);
                        let admitted =
                            self.dumps
                                .lock()
                                .unwrap()
                                .reason("a path machine: ", &reason, now_ms);
                        if let Some(admitted) = admitted {
                            self.analytics.check_failed(
                                analytics::CheckCore::Path,
                                check,
                                admitted.held_back,
                            );
                        }
                    }
                }
            }
        }
    }

    /// Puts `peer`'s packets on `path`. quinn keeps sending to the peer's
    /// stand-in; only the socket's route moves.
    fn carry(&self, peer: HostId, machine: &mut Machine, path: Path) {
        if machine.links.is_empty() {
            return;
        }
        if self.socket.carrying(peer) != Some(path) {
            self.socket.set_carrying(peer, path);
        }
        if let Some(kind) = self.socket.kind_of(path)
            && machine.kind != Some(kind)
        {
            self.moved(peer, machine, kind);
        }
    }

    /// `peer`'s links are carried on a path of `kind`: the link log says so
    /// if it last said another, and the core hears it of every link.
    fn moved(&self, peer: HostId, machine: &mut Machine, kind: PathKind) {
        if machine.kind.replace(kind) != Some(kind) {
            LinkEvent {
                peer,
                event: LinkTransition::PathChanged,
                path: kind,
                resumed: false,
                early_data: EarlyData::None,
                first_packet_to_catch_up_ms: None,
            }
            .write(self.socket.own());
        }
        if let Some(core) = &self.core {
            for link in &machine.links {
                core.report(crate::LinkEvent::LinkCarried {
                    link: *link,
                    kind: carrier_kind(kind),
                    lan: kind == PathKind::Lan,
                });
            }
        }
    }
}

impl State {
    /// `peer`'s machine, made on the plan and network as they are now,
    /// with every relay path, if it has none.
    fn machine(&mut self, peer: HostId, now_ms: u64) -> &mut Machine {
        let (paid, relays) = (self.paid, self.relays.clone());
        self.machines.entry(peer).or_insert_with(|| {
            let mut paths = Paths::new(now_ms, paid);
            let mut out = Vec::new();
            for link in relays {
                paths.step(Input::ForwardingUp { link }, &mut out);
            }
            // Nothing is up yet: nothing to probe, carry or send on.
            let armed = out.iter().rev().find_map(|output| match output {
                Output::Arm { at_ms } => Some(*at_ms),
                _ => None,
            });
            Machine {
                paths,
                links: BTreeSet::new(),
                candidates: BTreeMap::new(),
                probes: HashMap::new(),
                armed,
                kind: None,
            }
        })
    }
}

/// What a machine hears of a link that is up, its packets on `path`.
fn up_on(path: Option<Path>) -> impl Iterator<Item = Input> {
    // A link through a paired daemon is carried on that daemon's forwarding
    // link, a path to this peer alone.
    let through = match path {
        Some(Path::Forwarded(link)) => Some(Input::ForwardingUp { link }),
        _ => None,
    };
    through
        .into_iter()
        .chain([Input::LinkUp])
        .chain(path.map(|path| Input::PacketArrived { path }))
}

/// Whether two paths are one: the same peer address, however named and in
/// whichever family form, or the same forwarding link or byte stream.
fn same_path(a: Path, b: Path) -> bool {
    match (a, b) {
        (Path::Direct(a) | Path::Punched(a), Path::Direct(b) | Path::Punched(b)) => {
            super::socket::plain(a) == super::socket::plain(b)
        }
        (a, b) => a == b,
    }
}

/// The kind of carrier the core reads a link by, from the path carrying it.
pub(super) fn carrier_kind(kind: PathKind) -> CarrierKind {
    match kind {
        PathKind::Lan | PathKind::Direct | PathKind::Punched => CarrierKind::Direct,
        PathKind::RelayUdp | PathKind::RelayTcp | PathKind::ViaDaemon => CarrierKind::Forwarded,
        PathKind::Ssh => CarrierKind::Ssh,
    }
}

async fn run(
    driver: Weak<PathDriver>,
    wake: Arc<Notify>,
    mut events: mpsc::UnboundedReceiver<PathEvent>,
    mut answers: mpsc::UnboundedReceiver<ProbeAnswered>,
) {
    let mut next = None;
    loop {
        let woken = wake.notified();
        tokio::select! {
            event = events.recv() => {
                let (Some(event), Some(driver)) = (event, driver.upgrade()) else { return };
                driver.event(event);
            }
            answer = answers.recv() => {
                let (Some(answer), Some(driver)) = (answer, driver.upgrade()) else { return };
                driver.answered(answer);
            }
            () = sleep_until(next) => {}
            () = woken => {}
        }
        let Some(driver) = driver.upgrade() else {
            return;
        };
        next = driver.tick();
    }
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, IoSliceMut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Context, Poll};
    use std::time::Duration;

    use core_ring::trust::PairingUpdate;
    use quinn::udp::RecvMeta;

    use super::*;
    use crate::identity::DeviceIdentity;
    use crate::link::socket::{Datagrams, PacketKind, encode_delivered, encode_forwarded, parse};
    use crate::trust::{SharedTrustStore, TrustStore};

    /// The real loopback network, with the path to one address that can
    /// be cut both ways: what is sent there and what comes from there is
    /// lost, as it is when a LAN goes away.
    struct Cut {
        inner: Arc<dyn Datagrams>,
        other: Mutex<Option<SocketAddr>>,
        cut: AtomicBool,
    }

    impl Cut {
        fn loopback() -> Arc<Self> {
            Arc::new(Self {
                inner: LinkSocket::bind_dual_stack("127.0.0.1:0".parse().unwrap(), None).unwrap(),
                other: Mutex::new(None),
                cut: AtomicBool::new(false),
            })
        }

        fn cuts(&self, addr: SocketAddr) -> bool {
            self.cut.load(Ordering::SeqCst) && *self.other.lock().unwrap() == Some(addr)
        }
    }

    impl Datagrams for Cut {
        fn send_to(&self, buf: &[u8], to: SocketAddr) -> io::Result<()> {
            if self.cuts(to) {
                return Ok(());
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
            // One buffer at a time, so one from the cut path goes alone.
            loop {
                match self.inner.poll_recv(cx, &mut bufs[..1], &mut meta[..1]) {
                    Poll::Ready(Ok(1)) if self.cuts(meta[0].addr) => {}
                    other => return other,
                }
            }
        }

        fn receive_segments(&self) -> usize {
            self.inner.receive_segments()
        }

        fn local_addr(&self) -> io::Result<SocketAddr> {
            self.inner.local_addr()
        }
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

    /// A forwarder standing in for the relay: each host's packets for the
    /// other, behind the forwarding header, go to the other naming their
    /// sender.
    async fn forwarder(hosts: [(HostId, SocketAddr); 2]) -> SocketAddr {
        let socket = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = socket.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = vec![0; 2048];
            loop {
                let Ok((len, from)) = socket.recv_from(&mut buf).await else {
                    return;
                };
                let Ok(PacketKind::Forwarded { host: dst, payload }) = parse(&buf[..len]) else {
                    continue;
                };
                let sender = hosts.iter().find(|(_, at)| *at == from);
                let to = hosts.iter().find(|(id, _)| *id == dst);
                if let (Some((sender, _)), Some((_, to))) = (sender, to) {
                    let _ = socket
                        .send_to(&encode_delivered(*sender, payload), to)
                        .await;
                }
            }
        });
        addr
    }

    /// Two hosts linked over loopback with a forwarder beside them, each
    /// with its path machines.
    struct Linked {
        laptop: HostId,
        desk: HostId,
        laptop_net: Arc<Cut>,
        desk_net: Arc<Cut>,
        laptop_paths: Arc<PathDriver>,
        desk_paths: Arc<PathDriver>,
        lan: SocketAddr,
        relay: SocketAddr,
        client: quinn::Connection,
        server: quinn::Connection,
        _endpoints: (quinn::Endpoint, quinn::Endpoint),
        _tasks: (JoinHandle<()>, JoinHandle<()>),
    }

    const RELAY: LinkId = LinkId(90);
    const LINK: LinkId = LinkId(1);

    async fn linked(relayed: bool) -> Linked {
        linked_dialling(relayed, false).await
    }

    /// As [`linked`], the laptop dialling the desk's address, as a pairing
    /// does, rather than the desk itself, when `by_address`.
    async fn linked_dialling(relayed: bool, by_address: bool) -> Linked {
        let desk_identity = DeviceIdentity::for_test(HostId::new_v4());
        let laptop_identity = DeviceIdentity::for_test(HostId::new_v4());
        let (laptop, desk) = (laptop_identity.host_id, desk_identity.host_id);
        let (laptop_net, desk_net) = (Cut::loopback(), Cut::loopback());
        let lan = desk_net.local_addr().unwrap();
        let laptop_addr = laptop_net.local_addr().unwrap();
        *laptop_net.other.lock().unwrap() = Some(lan);
        *desk_net.other.lock().unwrap() = Some(laptop_addr);
        let desk_socket = LinkSocket::bind(desk_net.clone(), desk).unwrap();
        let laptop_socket = LinkSocket::bind(laptop_net.clone(), laptop).unwrap();

        let mut transport = crate::identity::quic_transport_base();
        transport
            .keep_alive_interval(Some(Duration::from_millis(500)))
            .max_idle_timeout(Some(Duration::from_secs(60).try_into().unwrap()));
        let transport = Arc::new(transport);
        let mut server_config = desk_identity
            .quic_server_config(
                trust_for(&laptop_identity),
                &crate::link::resumption::SessionTickets::in_memory(16),
            )
            .unwrap();
        server_config.transport_config(transport.clone());
        let desk_endpoint = endpoint(desk_socket.clone(), Some(server_config));
        let laptop_endpoint = endpoint(laptop_socket.clone(), None);
        let stand_in = if by_address {
            laptop_socket.stand_in_at(lan)
        } else {
            laptop_socket.set_carrying(desk, Path::Direct(lan));
            laptop_socket.stand_in(desk)
        };
        let mut config = laptop_identity
            .quic_client_config_for_peer(trust_for(&desk_identity), desk)
            .unwrap();
        config.transport_config(transport);
        let connect = async {
            laptop_endpoint
                .connect_with(config, stand_in, crate::link::quic::DEVICE_SERVER_NAME)
                .unwrap()
                .await
                .unwrap()
        };
        let accept = async { desk_endpoint.accept().await.unwrap().await.unwrap() };
        let (client, server) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(connect, accept)
        })
        .await
        .expect("handshake completes");
        // The handshake named the laptop, as a link's admission does.
        assert!(desk_socket.name(server.remote_address(), laptop));

        let relay = forwarder([(laptop, laptop_addr), (desk, lan)]).await;
        let (laptop_paths, laptop_task) =
            PathDriver::start(laptop_socket.clone(), None, analytics::Analytics::off());
        let (desk_paths, desk_task) =
            PathDriver::start(desk_socket.clone(), None, analytics::Analytics::off());
        for socket in [&laptop_socket, &desk_socket]
            .into_iter()
            .filter(|_| relayed)
        {
            socket.add_forwarding(RELAY, socket.stand_in_at(relay), PathKind::RelayUdp);
        }
        laptop_paths.link_up_at(LINK, desk, client.remote_address(), PathKind::Lan);
        desk_paths.link_up_at(LINK, laptop, server.remote_address(), PathKind::Lan);
        Linked {
            laptop,
            desk,
            laptop_net,
            desk_net,
            laptop_paths,
            desk_paths,
            lan,
            relay,
            client,
            server,
            _endpoints: (laptop_endpoint, desk_endpoint),
            _tasks: (laptop_task, desk_task),
        }
    }

    impl Linked {
        fn cut(&self, cut: bool) {
            self.laptop_net.cut.store(cut, Ordering::SeqCst);
            self.desk_net.cut.store(cut, Ordering::SeqCst);
        }

        /// Waits until each end carries the link on `path` of the laptop's
        /// and its match at the desk.
        async fn carried(&self, laptop: Path, desk: impl Fn(Path) -> bool) {
            tokio::time::timeout(Duration::from_secs(30), async {
                loop {
                    let at_laptop = self.laptop_paths.carrying(self.desk);
                    let at_desk = self.desk_paths.carrying(self.laptop);
                    if at_laptop == Some(laptop) && at_desk.is_some_and(&desk) {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "the laptop carries {:?} and the desk {:?}",
                    self.laptop_paths.carrying(self.desk),
                    self.desk_paths.carrying(self.laptop)
                )
            });
        }
    }

    /// One line said on the open stream comes back from the far end.
    async fn echoed(send: &mut quinn::SendStream, recv: &mut quinn::RecvStream, line: &[u8; 4]) {
        send.write_all(line).await.unwrap();
        let mut back = [0; 4];
        tokio::time::timeout(Duration::from_secs(10), recv.read_exact(&mut back))
            .await
            .expect("the echo comes back")
            .unwrap();
        assert_eq!(&back, line);
    }

    /// A link carried on the LAN moves to the relay when the LAN goes, and
    /// back when it returns, with one stream open throughout: quinn sends
    /// to the same stand-in all along, and the stream never notices.
    #[tokio::test(flavor = "multi_thread")]
    async fn path_moves_a_link_from_lan_to_relay_and_back_with_its_stream_open() {
        moves_from_lan_to_relay_and_back(linked(true).await).await;
    }

    /// A link the laptop dialled at the desk's address, as a pairing or a
    /// discovered host's is, is named for the desk once its handshake
    /// proves it, and moves as one the desk dialled does.
    #[tokio::test(flavor = "multi_thread")]
    async fn path_moves_a_link_dialled_by_address_as_any_other() {
        let linked = linked_dialling(true, true).await;
        assert_eq!(
            linked
                .laptop_paths
                .socket
                .peer_of(linked.client.remote_address()),
            Some(linked.desk),
            "the dial's stand-in is the desk's"
        );
        moves_from_lan_to_relay_and_back(linked).await;
    }

    async fn moves_from_lan_to_relay_and_back(linked: Linked) {
        let server = linked.server.clone();
        tokio::spawn(async move {
            let (mut send, mut recv) = server.accept_bi().await.unwrap();
            let mut line = [0; 4];
            while recv.read_exact(&mut line).await.is_ok() {
                send.write_all(&line).await.unwrap();
            }
        });
        let (mut send, mut recv) = linked.client.open_bi().await.unwrap();
        let stand_in = linked.client.remote_address();

        echoed(&mut send, &mut recv, b"lan1").await;
        linked
            .carried(Path::Direct(linked.lan), |path| {
                matches!(path, Path::Direct(_))
            })
            .await;

        linked.cut(true);
        linked
            .carried(Path::Forwarded(RELAY), |path| {
                path == Path::Forwarded(RELAY)
            })
            .await;
        echoed(&mut send, &mut recv, b"rly1").await;

        linked.cut(false);
        linked
            .carried(Path::Direct(linked.lan), |path| {
                matches!(path, Path::Direct(_))
            })
            .await;
        echoed(&mut send, &mut recv, b"lan2").await;

        assert_eq!(
            linked.client.remote_address(),
            stand_in,
            "quinn saw no move"
        );
        assert!(linked.client.close_reason().is_none(), "the link stayed up");
    }

    /// The relay refusing the link for the account's plan takes the relay
    /// path away at once: with the LAN gone nothing carries the link and
    /// no packet of it goes to the relay; when the LAN returns the link
    /// carries on there, its stream still open, and the refused relay is
    /// never probed again.
    #[tokio::test(flavor = "multi_thread")]
    async fn entitlement_a_payment_refusal_leaves_the_link_only_its_free_paths() {
        let linked = linked(true).await;
        for paths in [&linked.laptop_paths, &linked.desk_paths] {
            paths.plan(true);
        }
        let server = linked.server.clone();
        tokio::spawn(async move {
            let (mut send, mut recv) = server.accept_bi().await.unwrap();
            let mut line = [0; 4];
            while recv.read_exact(&mut line).await.is_ok() {
                send.write_all(&line).await.unwrap();
            }
        });
        let (mut send, mut recv) = linked.client.open_bi().await.unwrap();
        echoed(&mut send, &mut recv, b"lan1").await;
        // The link settles on the LAN before the LAN goes. A link that began
        // on the relay, whose first probe may be answered first, would still
        // count the LAN as working when the relay refuses it.
        linked
            .carried(Path::Direct(linked.lan), |path| {
                matches!(path, Path::Direct(_))
            })
            .await;
        linked.cut(true);
        linked
            .carried(Path::Forwarded(RELAY), |path| {
                path == Path::Forwarded(RELAY)
            })
            .await;
        echoed(&mut send, &mut recv, b"rly1").await;

        linked
            .laptop_paths
            .forward_refused(linked.desk, RELAY, ForwardRefusal::PaymentRequired);
        linked
            .desk_paths
            .forward_refused(linked.laptop, RELAY, ForwardRefusal::PaymentRequired);
        assert_eq!(linked.laptop_paths.carrying(linked.desk), None);
        assert_eq!(linked.desk_paths.carrying(linked.laptop), None);
        assert_eq!(
            linked.laptop_paths.socket.carrying(linked.desk),
            None,
            "the socket sends nothing more through the relay"
        );

        linked.cut(false);
        linked
            .carried(Path::Direct(linked.lan), |path| {
                matches!(path, Path::Direct(_))
            })
            .await;
        echoed(&mut send, &mut recv, b"lan2").await;
        // Past the probe interval the relay would have been probed again,
        // were it not refused.
        tokio::time::sleep(Duration::from_millis(path_core::PROBE_INTERVAL_MS + 500)).await;
        for (paths, peer) in [
            (&linked.laptop_paths, linked.desk),
            (&linked.desk_paths, linked.laptop),
        ] {
            assert!(
                !paths.lock().machines[&peer]
                    .probes
                    .contains_key(&Path::Forwarded(RELAY)),
                "the refused relay is not probed"
            );
            assert!(matches!(paths.carrying(peer), Some(Path::Direct(_))));
        }
        assert!(linked.client.close_reason().is_none(), "the link stayed up");
    }

    /// While the account is free, an address only the relay's observation
    /// gave is never probed, so never punched to; paying probes it, a lapse
    /// forgets the probe, and paying again probes it once more. An address
    /// the peer lists itself is used on either plan.
    #[tokio::test(flavor = "multi_thread")]
    async fn entitlement_a_free_plan_never_probes_an_observed_address() {
        let linked = linked(false).await;
        linked
            .carried(Path::Direct(linked.lan), |path| {
                matches!(path, Path::Direct(_))
            })
            .await;
        // An address that never answers, so a probe on it stays out.
        let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let observed = silent.local_addr().unwrap();
        let listed = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let listed = listed.local_addr().unwrap();
        let paths = &linked.laptop_paths;
        let probed = |path: Path| {
            paths.lock().machines[&linked.desk]
                .probes
                .contains_key(&path)
        };
        paths.addresses(
            linked.desk,
            &[
                PeerAddress {
                    addr: observed,
                    source: Source::Observed,
                },
                PeerAddress {
                    addr: listed,
                    source: Source::Listed,
                },
            ],
        );
        assert!(
            probed(Path::Direct(listed)),
            "a listed address is used free"
        );
        assert!(!probed(Path::Punched(observed)), "free: no punching");

        paths.plan(true);
        assert!(probed(Path::Punched(observed)), "paid: the punch goes out");

        paths.plan(false);
        assert!(!probed(Path::Punched(observed)), "a lapse forgets it");

        paths.plan(true);
        assert!(
            probed(Path::Punched(observed)),
            "paying again punches to the address the peer still has"
        );
        assert!(
            matches!(paths.carrying(linked.desk), Some(Path::Direct(_))),
            "the LAN carries the link throughout"
        );
    }

    /// A lapse leaves the link on the path it was punched onto. Once the
    /// link is off it, here because the network changed, the socket stops
    /// sending there, and the peer's packets still arriving there do not
    /// put the link back on it while the plan is free.
    #[tokio::test(flavor = "multi_thread")]
    async fn entitlement_a_lapse_keeps_a_punched_path_until_the_link_is_off_it() {
        let linked = linked(false).await;
        let paths = &linked.laptop_paths;
        paths.plan(true);
        paths.addresses(
            linked.desk,
            &[PeerAddress {
                addr: linked.lan,
                source: Source::Observed,
            }],
        );
        tokio::time::timeout(Duration::from_secs(10), async {
            while paths.carrying(linked.desk) != Some(Path::Punched(linked.lan)) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("the desk's address, known only from the relay, is punched");

        paths.plan(false);
        assert_eq!(
            paths.carrying(linked.desk),
            Some(Path::Punched(linked.lan)),
            "the lapse leaves the link where it is"
        );
        paths.network_changed();
        assert_eq!(paths.carrying(linked.desk), None, "off the punched path");
        // The desk keeps sending there (keepalives every 500 ms).
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(paths.carrying(linked.desk), None);
        assert_eq!(
            paths.socket.carrying(linked.desk),
            None,
            "the socket sends nothing more on the punched path"
        );
    }

    /// The daemon that carried a link stops just after the laptop moved its
    /// end to a path of its own. The desk ends the link, with nothing left
    /// to carry it, and the laptop hears so rather than wait for it to time
    /// out.
    #[tokio::test]
    async fn path_a_link_that_ends_with_its_forwarder_says_so_on_every_other() {
        let linked = linked(true).await;
        let desk = &linked.desk_paths.socket;
        let forwarder = LinkId(80);
        let via = desk.stand_in_at("127.0.0.1:9".parse().unwrap());
        desk.add_forwarding(forwarder, via, PathKind::ViaDaemon);
        desk.set_carrying(linked.laptop, Path::Forwarded(forwarder));

        desk.remove_forwarding(forwarder);
        linked.desk_paths.link_down(LINK);
        linked.server.close(7u8.into(), b"gone");
        let heard = tokio::time::timeout(Duration::from_secs(10), linked.client.closed());
        let heard = heard.await.expect("the laptop hears of it");
        assert!(
            matches!(&heard, quinn::ConnectionError::ApplicationClosed(close)
                if close.error_code == 7u8.into()),
            "{heard:?}"
        );
    }

    /// A link the laptop dialled at the desk's address, as a pairing does,
    /// still gives the desk its machine, and a network change tells it.
    #[tokio::test(flavor = "multi_thread")]
    async fn path_gives_the_peer_of_a_link_dialled_by_address_its_machine() {
        let linked = linked_dialling(false, true).await;
        assert_eq!(linked.laptop_paths.machines(), 1);
        assert_eq!(linked.laptop_paths.network_changed(), 1);
        assert!(linked.client.close_reason().is_none(), "the link stayed up");
    }

    /// A core that keeps what its links report and is asked nothing.
    #[derive(Default)]
    struct Heard(Mutex<Vec<crate::LinkEvent>>);

    #[async_trait::async_trait]
    impl ProfileCore for Heard {
        fn report(&self, event: crate::LinkEvent) {
            self.0.lock().unwrap().push(event);
        }

        async fn resumed(&self, _: crate::LinkEvent) -> bool {
            unreachable!()
        }

        fn trusts(&self, _: HostId) -> bool {
            unreachable!()
        }

        async fn pins(&self, _: HostId, _: Vec<u8>) -> bool {
            unreachable!()
        }

        async fn want_channel(
            &self,
            _: crate::routing::LinkId,
            _: HostId,
        ) -> Result<core_ring::ChannelId, core_ring::ChannelError> {
            unreachable!()
        }

        fn sign_in_link_up(&self, _: HostId, _: bool, _: mpsc::Sender<wire::LinkMessage>) {
            unreachable!()
        }

        fn sign_in_frame(&self, _: HostId, _: wire::link_message::Body) {
            unreachable!()
        }
    }

    /// A link's route moves to the LAN after the core was told the link is
    /// forwarded and before it is logged and its path machine takes it: the
    /// core hears it is direct, rather than reading it as relayed for as
    /// long as it is up.
    #[tokio::test(flavor = "multi_thread")]
    async fn path_tells_the_core_of_a_route_that_moved_while_the_link_came_up() {
        let linked = linked(false).await;
        let core = Arc::new(Heard::default());
        let (paths, _task) = PathDriver::start(
            linked.laptop_paths.socket.clone(),
            Some(core.clone()),
            analytics::Analytics::off(),
        );
        paths.link_up_at(
            LinkId(2),
            linked.desk,
            linked.client.remote_address(),
            PathKind::Lan,
        );
        let heard = core.0.lock().unwrap();
        assert!(
            matches!(
                heard[..],
                [crate::LinkEvent::LinkCarried {
                    link: LinkId(2),
                    kind: CarrierKind::Direct,
                    lan: true,
                }]
            ),
            "{heard:?}"
        );
    }

    /// A link resumed through a forwarder is up before its handshake ends, so
    /// the end of it can arrive once the link has moved to the LAN. The
    /// socket answers a handshake the way it came; the link is back on the
    /// LAN once the LAN answers, rather than reported there while its packets
    /// go through the forwarder for as long as it is up.
    #[tokio::test(flavor = "multi_thread")]
    async fn path_brings_back_a_link_a_late_handshake_packet_moved() {
        let linked = linked(true).await;
        linked
            .carried(Path::Direct(linked.lan), |path| {
                matches!(path, Path::Direct(_))
            })
            .await;
        let (paths, laptop) = (&linked.desk_paths, linked.laptop);
        let lan = paths.carrying(laptop);

        // An Initial: a long header with the fixed bit set.
        let mut initial = [0; 64];
        initial[0] = 0xc0;
        let until = |path: Option<Path>| {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while paths.socket.carrying(laptop) != path {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the link's packets go on {:?}, not {path:?}",
                    paths.socket.carrying(laptop)
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        {
            // Holding the machines still from before the packet is sent, so
            // the move is seen before it is put right.
            let _held = paths.lock();
            linked
                .laptop_net
                .send_to(&encode_forwarded(linked.desk, &initial), linked.relay)
                .unwrap();
            until(Some(Path::Forwarded(RELAY)));
        }
        until(lan);
        linked
            .carried(Path::Direct(linked.lan), |path| Some(path) == lan)
            .await;
    }

    /// Only the answer to the probe outstanding on a path carries it: an
    /// answer to a probe sent before a network change, a repeated answer
    /// and one past the probe's timeout all count for nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn path_counts_only_the_answer_to_the_probe_outstanding() {
        let linked = linked(false).await;
        let paths = &linked.laptop_paths;
        let desk = linked.desk;
        // Wait out the first carry, then make every path suspect with the
        // network gone quiet, so nothing answers on its own: with no relay,
        // nothing carries the link until the LAN answers again.
        linked
            .carried(Path::Direct(linked.lan), |path| {
                matches!(path, Path::Direct(_))
            })
            .await;
        linked.cut(true);
        let lan = Path::Direct(linked.lan);
        let nonce_on = |paths: &PathDriver| {
            paths.lock().machines[&desk]
                .probes
                .get(&lan)
                .map(|probe| probe.nonce)
        };
        // A network change: every path is probed afresh.
        paths.network_changed();
        let before = nonce_on(paths).expect("the LAN is probed again");
        paths.network_changed();
        let outstanding = nonce_on(paths).expect("and again");
        assert_ne!(before, outstanding);

        paths.answered(ProbeAnswered {
            from: desk,
            nonce: before,
        });
        assert!(
            nonce_on(paths) == Some(outstanding),
            "an answer to an earlier probe matches nothing"
        );
        paths.answered(ProbeAnswered {
            from: linked.laptop,
            nonce: outstanding,
        });
        assert_eq!(
            nonce_on(paths),
            Some(outstanding),
            "nor one from another host"
        );

        // Past its timeout, the right answer is too late.
        if let Some(probe) = paths
            .lock()
            .machines
            .get_mut(&desk)
            .unwrap()
            .probes
            .get_mut(&lan)
        {
            probe.sent = Instant::now() - Duration::from_millis(probe.timeout_ms);
        }
        paths.answered(ProbeAnswered {
            from: desk,
            nonce: outstanding,
        });
        assert_eq!(nonce_on(paths), None, "the late answer is used up");
        assert_eq!(paths.carrying(desk), None, "and carries nothing");

        // The answer in time is the one that counts, once.
        paths.network_changed();
        let fresh = nonce_on(paths).expect("probed again");
        paths.answered(ProbeAnswered {
            from: desk,
            nonce: fresh,
        });
        assert_eq!(
            paths.carrying(desk),
            Some(lan),
            "the answered path carries the link"
        );
        paths.answered(ProbeAnswered {
            from: desk,
            nonce: fresh,
        });
        assert_eq!(nonce_on(paths), None, "a repeated answer matches nothing");
    }
}
