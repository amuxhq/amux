//! What the network specifications share: reaching a host's edge and front
//! door, waiting for a condition, pairing through the front doors, and
//! reading a peer's inventory over the link.

#![allow(dead_code)]

pub mod app;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
pub mod ground;

use std::sync::{Arc, Mutex};

use net_harness::pairing::{Pairer, Shown, YES};
use net_harness::{HostDecl, Net, PATIENCE, until};
use node::harness::LiveRoute;
use node::{Edge, Push, PushCloud, PushFuture, PushSender, Relay, RelayCarrier};
use provider_fakes::script::Step;
use tonic::Status;
use tonic::transport::Channel;
use uuid::Uuid;
use wire::answer_ask_request::Answer;
use wire::installation_service_client::InstallationServiceClient;
use wire::profile_admin_service_client::ProfileAdminServiceClient;
use wire::{SessionEvent, ask_to_pair_request, inventory_event, session_event};

/// What every daemon of this process logs from now on, with what only
/// somebody who looks for a fault has it say. Asked for before the net starts,
/// whose own reading of the links' log goes on.
pub fn captured_log() -> Arc<Mutex<Vec<u8>>> {
    use tracing_subscriber::layer::{Layer as _, SubscriberExt as _};
    use tracing_subscriber::util::SubscriberInitExt as _;

    let log = Arc::new(Mutex::new(Vec::new()));
    let writer = log.clone();
    let lines = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(move || Captured(writer.clone()))
        .with_filter(tracing_subscriber::filter::LevelFilter::DEBUG);
    tracing_subscriber::registry()
        .with(lines)
        .with(net_harness::link_log::layer())
        .init();
    log
}

struct Captured(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What was sent to the person's phones, before it is sealed to them.
#[derive(Default)]
pub struct Pushes(pub Mutex<Vec<Push>>);

impl PushSender for Pushes {
    fn send<'a>(&'a self, push: &'a Push, _: Option<PushCloud>) -> PushFuture<'a> {
        self.0.lock().unwrap().push(push.clone());
        Box::pin(async { Ok(()) })
    }
}

/// A host listening for direct links on loopback and on the net's
/// discovery bus, in `scope`.
pub fn lan_host(name: &str, scope: &str) -> HostDecl {
    HostDecl {
        name: name.to_owned(),
        lan: true,
        discovery: true,
        scope: Some(scope.to_owned()),
        ..HostDecl::default()
    }
}

pub fn edge(net: &Net, host: &str) -> Arc<Edge> {
    net.edge(host).expect("the edge runs")
}

pub fn host_id(net: &Net, host: &str) -> Uuid {
    net.host(host).expect("the host").host_id
}

pub fn profile(net: &Net, host: &str) -> Vec<u8> {
    net.host(host)
        .expect("the host")
        .profile
        .as_bytes()
        .to_vec()
}

pub async fn door(net: &Net, host: &str) -> InstallationServiceClient<Channel> {
    net.front_door(host).await.expect("the front door answers")
}

/// `host`'s profile's administration, on its socket.
pub async fn admin(net: &Net, host: &str) -> ProfileAdminServiceClient<Channel> {
    net.admin(host).await.expect("the profile's socket answers")
}

/// Waits until each host reaches the other over `via`.
pub async fn until_via(net: &Net, a: &str, b: &str, via: LiveRoute) {
    let (a_id, b_id) = (host_id(net, a), host_id(net, b));
    let (near, far) = (edge(net, a), edge(net, b));
    until(&format!("{a} and {b} to reach each other {via:?}"), || {
        let (near, far) = (near.clone(), far.clone());
        async move {
            let seen = (near.via(b_id).await, far.via(a_id).await);
            (seen == (via, via))
                .then_some(())
                .ok_or_else(|| format!("{a} -> {b} {:?}, {b} -> {a} {:?}", seen.0, seen.1))
        }
    })
    .await
    .unwrap_or_else(|stuck| {
        // What each side's links did is what tells a crossing from a slow
        // path change.
        for (host, peer) in [(a, b_id), (b, a_id)] {
            let log: Vec<_> = net
                .link_log(host)
                .unwrap_or_default()
                .into_iter()
                .filter(|line| line.peer == peer)
                .collect();
            println!("{host}'s link log toward the other: {log:?}");
        }
        panic!("{stuck:?}")
    });
}

/// Asserts that each end of the link between `a` and `b` is carried
/// through the relay still: a story on the relay alone that finished before
/// a punch or a LAN dial could move its link would pass for the wrong
/// reason.
pub fn still_relayed(net: &Net, a: &str, b: &str) {
    for (host, peer) in [(a, b), (b, a)] {
        let path = net.carrying_path(host, peer).unwrap();
        assert!(
            matches!(
                path,
                Some(node::link_log::PathKind::RelayUdp | node::link_log::PathKind::RelayTcp)
            ),
            "{host}'s link to {peer} is carried by {path:?}, not the relay"
        );
    }
}

/// The carrier the host's relay link rides, once it is connected.
pub fn carrier(net: &Net, host: &str) -> Option<RelayCarrier> {
    match edge(net, host).relay() {
        Some(Relay::Connected { carrier, .. }) => Some(carrier),
        _ => None,
    }
}

/// Reads a peer's inventory to its CaughtUp, as `from`'s daemon follows
/// it, and returns the hosts it named.
pub async fn peer_inventory_hosts(from: &Edge, to: Uuid) -> Result<Vec<Vec<u8>>, tonic::Status> {
    let mut client = from.peer(to).await.map_err(|error| error.status())?;
    let mut events = client
        .peer
        .follow_agents(wire::FollowAgentsRequest {})
        .await?
        .into_inner();
    let mut hosts = Vec::new();
    loop {
        let response = events
            .message()
            .await?
            .ok_or_else(|| tonic::Status::aborted("the inventory ended before CaughtUp"))?;
        match response.event.and_then(|event| event.of) {
            Some(inventory_event::Of::Host(host)) => hosts.push(host.host_id().to_vec()),
            Some(inventory_event::Of::CaughtUp(_)) => return Ok(hosts),
            _ => {}
        }
    }
}

/// `host`'s person, for pairing it.
pub async fn pairer(net: &Net, host: &str) -> Pairer {
    net.pairer(host).await.expect("the host's sockets answer")
}

/// A code on `host`'s screen.
pub async fn show_code(net: &Net, host: &str) -> Shown {
    pairer(net, host)
        .await
        .invite(wire::InviteRequest::default())
        .await
        .expect("the host shows a code")
}

/// Pressing Pair on the row of `host`.
pub fn row_of(net: &Net, host: &str) -> ask_to_pair_request::Of {
    ask_to_pair_request::Of::HostId(host_id(net, host).as_bytes().to_vec())
}

/// Pairs `initiator` with `responder` by the code `responder` shows, over
/// the responder's LAN listener.
pub async fn pair(net: &Net, initiator: &str, responder: &str) -> wire::Peer {
    let shown = show_code(net, responder).await;
    pairer(net, initiator)
        .await
        .scan(&shown.link)
        .await
        .expect("the code pairs")
}

/// Pairs the two by the number both show: `asker` presses Pair on `asked`'s
/// row, and each person says the numbers match.
pub async fn pair_by_number(net: &Net, asker: &str, asked: &str) -> Result<wire::Peer, Status> {
    pair_answering(net, asker, asked, YES).await
}

/// As [`pair_by_number`], the person at `asker` giving `answer`.
pub async fn pair_answering(
    net: &Net,
    asker: &str,
    asked: &str,
    answer: Answer,
) -> Result<wire::Peer, Status> {
    let (mut near, mut far) = (pairer(net, asker).await, pairer(net, asked).await);
    let mut asking = near.ask(row_of(net, asked)).await?;
    let compare = asking.compare().await?;
    let waiting = far.asked().await?;
    assert_eq!(
        Some(waiting.number),
        compare.number,
        "both screens show one number"
    );
    assert_eq!(waiting.peer.as_ref().unwrap().name, asker);
    assert_eq!(compare.peer.as_ref().unwrap().name, asked);
    let (said, answered) = tokio::join!(
        near.answer(&compare.token, answer),
        far.answer(&waiting.token, YES)
    );
    said?;
    answered?;
    asking.paired().await
}

/// Why a pairing call ended unpaired.
pub fn why_unpaired(status: &Status) -> wire::pairing_error::Reason {
    <wire::Error as prost::Message>::decode(status.details())
        .ok()
        .and_then(|error| error.detail::<wire::PairingError>())
        .map_or(wire::pairing_error::Reason::Unspecified, |error| {
            error.reason()
        })
}

/// Opens `agent`'s session on `host` from `from` over the link, the way a
/// peer's source does, and reads it to its CaughtUp.
pub async fn open_session(
    from: &Edge,
    host: Uuid,
    agent: Uuid,
) -> Result<tonic::Streaming<wire::FollowSessionResponse>, tonic::Status> {
    let mut client = from
        .session_peer(host)
        .await
        .map_err(|error| error.status())?;
    let mut events = client
        .peer
        .follow_session(wire::FollowSessionRequest {
            agent_id: agent.as_bytes().to_vec(),
            tail: 10,
            cursor: None,
        })
        .await?
        .into_inner();
    loop {
        let response = events
            .message()
            .await?
            .ok_or_else(|| tonic::Status::aborted("the session ended before CaughtUp"))?;
        if matches!(
            response.event.and_then(|event| event.of),
            Some(wire::session_event::Of::CaughtUp(_))
        ) {
            return Ok(events);
        }
    }
}

/// Waits for a stream to end, with an error or cleanly, and says how.
pub async fn ended<T>(stream: &mut tonic::Streaming<T>, what: &str) -> String {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        match tokio::time::timeout_at(deadline, stream.message()).await {
            Err(_) => panic!("timed out waiting for {what} to end"),
            Ok(Ok(Some(_))) => continue,
            Ok(Ok(None)) => return "ended".to_owned(),
            Ok(Err(status)) => return format!("{:?}", status.code()),
        }
    }
}

/// The tier the host's relay link carries, once it is connected.
pub fn tier(net: &Net, host: &str) -> Option<node::Tier> {
    match edge(net, host).relay() {
        Some(Relay::Connected { tier, .. }) => Some(tier),
        _ => None,
    }
}

/// Shuts the net down and asserts that no agent process it ran is left:
/// each is pinned by its lock first, so a pid reused afterwards can't pass
/// for it.
pub async fn shutdown_leaving_no_agent(net: Net) {
    let agents: Vec<os::process::ProcessRef> = net
        .agents()
        .map(|agent| {
            let dir = net.agent_dir(&agent.name).unwrap();
            match agent_dir::lock_holder(&dir).unwrap() {
                agent_dir::Holder::Process(process) => process,
                other => panic!(
                    "{}'s agent process, named by its lock: {other:?}",
                    agent.name
                ),
            }
        })
        .collect();
    assert!(!agents.is_empty(), "the net ran agents");
    net.shutdown().await.unwrap();
    for agent in &agents {
        assert!(
            !agent.alive(),
            "agent process {} outlived the net",
            agent.pid()
        );
    }
}

/// Reads a session until an item with `text` arrives, failing on Lagged,
/// on the stream's end, or after the patience.
pub async fn until_item(stream: &mut tonic::Streaming<wire::FollowSessionResponse>, text: &str) {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        let event = tokio::time::timeout_at(deadline, stream.message())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for {text:?}"))
            .unwrap_or_else(|status| panic!("the session failed waiting for {text:?}: {status:?}"))
            .unwrap_or_else(|| panic!("the session ended waiting for {text:?}"));
        match event.event.and_then(|event| event.of) {
            Some(wire::session_event::Of::Item(item)) if item.text == text => return,
            Some(wire::session_event::Of::Lagged(_)) => panic!("lagged waiting for {text:?}"),
            _ => {}
        }
    }
}

pub fn text(text: &str) -> Step {
    Step::Text {
        chunks: vec![text.to_owned()],
    }
}

pub fn gate(name: &str) -> Step {
    Step::WaitFor { path: name.into() }
}

/// The texts of every item seen, in order, a finished turn's as its entry
/// carries them.
pub fn texts(events: &[SessionEvent]) -> Vec<String> {
    events
        .iter()
        .flat_map(|event| match &event.of {
            Some(session_event::Of::Item(item)) => vec![item.text.clone()],
            Some(session_event::Of::Turn(entry)) => {
                entry.shown.iter().map(|item| item.text.clone()).collect()
            }
            _ => Vec::new(),
        })
        .collect()
}

pub fn says(events: &[SessionEvent], wanted: &str) -> bool {
    texts(events).iter().any(|text| text.contains(wanted))
}
