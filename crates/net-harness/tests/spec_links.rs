//! Links between hosts: one QUIC connection per pair of hosts, whatever
//! path carries its packets, from a socket of both address families. Each
//! story reaches one agent's session over one route, streams it live and
//! reads from the link log which path carried the link.
//!
//! Every host is a production daemon in this process. Direct links run
//! over loopback QUIC, discovery is the net's scripted bus, and SSH is the
//! net's stand-in on the PATH, running the far host's own `amux relay`.

use std::time::Duration;

use net_harness::{AgentDecl, HostDecl, Net, PATIENCE, Topology, observe, until};
use node::RelayCarrier;
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
use node::framed::{FramedKind, FramedPath};
use node::harness::LiveRoute;
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
use node::harness::{Advertisement, DEVICE_SERVER_NAME, LinkEndpoint, pairing_quic_client_config};
use node::link_log::{LinkTransition, PathKind};
use provider_fakes::script::Step;
use support::*;

use crate::support;

/// Two hosts bound to IPv6 alone pair, link over IPv6, and one
/// streams the other's session live.
#[tokio::test(flavor = "multi_thread")]
async fn ipv6_only_hosts_link_and_stream_a_session() {
    let ipv6_only = |name: &str| HostDecl {
        ipv6_only: true,
        ..lan_host(name, "v6")
    };
    let said = "said over IPv6";
    let topology = Topology::new()
        .host_decl(ipv6_only("desk"))
        .host_decl(ipv6_only("laptop"))
        .agent(worker_saying(said));
    let net = Net::start(topology).await.unwrap();
    for host in ["desk", "laptop"] {
        let addr = edge(&net, host).lan_addr().unwrap();
        assert!(
            addr.is_ipv6() && addr.ip().is_loopback(),
            "{host} at {addr}"
        );
        assert!(
            std::net::UdpSocket::bind(("127.0.0.1", addr.port())).is_ok(),
            "{host} holds no IPv4 socket at its port"
        );
        println!("{host} listens at {addr} only");
    }

    // Pairing dials the desk's listener at the IPv6 address its window
    // names, and the link comes up on the address pairing used.
    let peer = pair(&net, "laptop", "desk").await;
    println!("the laptop paired with the desk: {peer:?}");
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    // The log names a link a moment after its route is listed.
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;

    streams_live(&net, &["laptop"], "worker", said).await;
    net.shutdown().await.unwrap();
}

/// Two hosts on one network find each other, pair, link directly and one
/// streams the other's session live; both link logs read the link as on
/// the same network.
#[tokio::test(flavor = "multi_thread")]
async fn route_lan_reaches_a_session_on_the_same_network() {
    let said = "said on the same network";
    let topology = Topology::new()
        .host_decl(lan_host("desk", "home"))
        .host_decl(lan_host("laptop", "home"))
        .agent(worker_saying(said));
    let net = Net::start(topology).await.unwrap();

    pair(&net, "laptop", "desk").await;
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    carried_by(&net, "desk", "laptop", PathKind::Lan).await;

    streams_live(&net, &["laptop"], "worker", said).await;
    net.shutdown().await.unwrap();
}

/// Two hosts with no network between them but SSH: the laptop's link to
/// the desk runs through `ssh <target> amux relay` into the desk's link
/// socket, where the pinned handshake admits only a key the desk trusts.
/// Before the desk trusts the laptop the link is refused; once it does,
/// the link comes up over SSH at both ends and the laptop streams the
/// desk's session live.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[tokio::test(flavor = "multi_thread")]
async fn route_ssh_reaches_a_session_through_the_far_hosts_link_socket() {
    let said = "said over SSH";
    let host = |name: &str| HostDecl {
        name: name.to_owned(),
        ..HostDecl::default()
    };
    let topology = Topology::new()
        .host_decl(host("desk"))
        .host_decl(host("laptop"))
        .agent(worker_saying(said));
    let mut net = Net::start(topology).await.unwrap();
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));
    let target = net.ssh_target("desk").unwrap();

    trust_over_ssh(&net, "laptop", "desk").await;
    let refused = until("the laptop's SSH dial to fail", || async {
        edge(&net, "laptop")
            .last_dial_error(desk)
            .await
            .ok_or("no dial error yet")
    })
    .await
    .unwrap();
    assert_ne!(edge(&net, "laptop").via(desk).await, LiveRoute::Ssh);
    assert!(
        net.link_log("desk")
            .unwrap()
            .iter()
            .all(|line| line.peer != laptop),
        "the desk took no link from a key it does not trust"
    );
    println!("the desk's link socket refused the laptop's key it does not trust: {refused}");

    net.trust("desk", "laptop").await.unwrap();
    trust_over_ssh(&net, "laptop", "desk").await;
    until_via(&net, "laptop", "desk", LiveRoute::Ssh).await;
    carried_by(&net, "laptop", "desk", PathKind::Ssh).await;
    carried_by(&net, "desk", "laptop", PathKind::Ssh).await;
    println!("the laptop reached the desk over the stand-in at {target}");

    streams_live(&net, &["laptop"], "worker", said).await;
    net.shutdown().await.unwrap();
}

/// Three hosts and no relay, where the box is reached over SSH alone: the
/// desk holds a link to it over SSH, and the phone, on the desk's network,
/// reaches the box's session by going through the desk.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[tokio::test(flavor = "multi_thread")]
async fn route_via_daemon_goes_on_over_that_daemons_ssh_link() {
    is_reached_through_the_desk(LiveRoute::Direct).await;
}

/// The same where the desk itself is reached over SSH, as a server often is.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[tokio::test(flavor = "multi_thread")]
async fn route_via_daemon_begins_over_ssh_too() {
    is_reached_through_the_desk(LiveRoute::Ssh).await;
}

#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
async fn is_reached_through_the_desk(desk: LiveRoute) {
    let said = "said past an SSH link";
    let topology = Topology::new()
        .host_decl(lan_host("desk", "home"))
        .host_decl(match desk {
            LiveRoute::Direct => lan_host("phone", "home"),
            _ => HostDecl {
                name: "phone".to_owned(),
                ..HostDecl::default()
            },
        })
        .host_decl(HostDecl {
            name: "box".to_owned(),
            ..HostDecl::default()
        })
        .agent(AgentDecl::new("worker", "box").steps(vec![
            Step::Text {
                chunks: vec![said.to_owned()],
            },
            Step::TurnEnd,
        ]));
    let mut net = Net::start(topology).await.unwrap();
    match desk {
        LiveRoute::Direct => {
            pair(&net, "phone", "desk").await;
        }
        _ => {
            net.trust("desk", "phone").await.unwrap();
            trust_over_ssh(&net, "phone", "desk").await;
        }
    }
    until_via(&net, "phone", "desk", desk).await;
    net.trust("box", "desk").await.unwrap();
    trust_over_ssh(&net, "desk", "box").await;
    until_via(&net, "desk", "box", LiveRoute::Ssh).await;

    net.trust("box", "phone").await.unwrap();
    net.trust("phone", "box").await.unwrap();
    carried_by(&net, "phone", "box", PathKind::ViaDaemon).await;
    carried_by(&net, "box", "phone", PathKind::ViaDaemon).await;
    streams_live(&net, &["phone"], "worker", said).await;
    net.shutdown().await.unwrap();
}

/// A person has two servers, each added to their laptop over SSH, and the two
/// know each other. One restarts, and gets to the laptop through the other
/// before the laptop has dialled it. The laptop goes back to its own SSH: what
/// only that server reaches, as a sandbox on it, is not reached through two.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_restarts_is_linked_over_ssh_again_and_not_through_another() {
    let said = "said on what only the server reaches";
    let topology = Topology::new()
        .host_decl(lan_host("laptop", "home"))
        .host_decl(lan_host("server", "rack"))
        .host_decl(lan_host("other", "rack"))
        .host_decl(HostDecl {
            name: "box".to_owned(),
            ..HostDecl::default()
        })
        .agent(AgentDecl::new("worker", "box").steps(vec![
            Step::Text {
                chunks: vec![said.to_owned()],
            },
            Step::TurnEnd,
        ]));
    let mut net = Net::start(topology).await.unwrap();
    for server in ["server", "other"] {
        net.trust(server, "laptop").await.unwrap();
        trust_over_ssh(&net, "laptop", server).await;
        until_via(&net, "laptop", server, LiveRoute::Ssh).await;
    }
    pair(&net, "other", "server").await;
    net.trust("box", "server").await.unwrap();
    trust_over_ssh(&net, "server", "box").await;
    net.trust("box", "laptop").await.unwrap();
    net.trust("laptop", "box").await.unwrap();
    carried_by(&net, "laptop", "box", PathKind::ViaDaemon).await;

    net.stop_daemon("server").await.unwrap();
    net.restart_daemon("server").await.unwrap();
    carried_by(&net, "laptop", "server", PathKind::ViaDaemon).await;
    carried_by(&net, "laptop", "server", PathKind::Ssh).await;
    until_via(&net, "laptop", "server", LiveRoute::Ssh).await;
    carried_by(&net, "laptop", "box", PathKind::ViaDaemon).await;
    streams_live(&net, &["laptop"], "worker", said).await;
    net.shutdown().await.unwrap();
}

/// A device the desk has not paired reaches the desk's link socket and asks
/// to pair, as one on the network may, while the desk shows a code. The desk
/// closes the connection without hearing it.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[tokio::test(flavor = "multi_thread")]
async fn the_link_socket_takes_no_ask_to_pair_even_while_a_code_shows() {
    let net = Net::start(Topology::new().host_decl(lan_host("desk", "home")))
        .await
        .unwrap();
    let _shown = show_code(&net, "desk").await;
    let io = agent_dir::local_socket::connect(&edge(&net, "desk").dir().join(node::LINK_SOCKET))
        .await
        .unwrap();
    let stranger = LinkEndpoint::bind("127.0.0.1:0".parse().unwrap(), None).unwrap();
    let path = FramedPath::attach(&stranger.socket, io, FramedKind::Ssh);
    let connection = stranger
        .connect_on_framed(
            pairing_quic_client_config().unwrap(),
            path.id,
            DEVICE_SERVER_NAME,
        )
        .unwrap()
        .await
        .unwrap();
    let closed = tokio::time::timeout(PATIENCE, connection.closed())
        .await
        .expect("the desk closes it");
    assert!(
        matches!(&closed, quinn::ConnectionError::ApplicationClosed(close)
            if close.reason.starts_with(b"this host takes no asks to pair")),
        "{closed}"
    );
    net.shutdown().await.unwrap();
}

/// `amux pair <target>` on the laptop pairs it with the desk over SSH
/// alone: SSH runs `amux internal ssh-add` on the desk, the two trade
/// identities through their own daemons, each trusts the other, the laptop
/// remembers the desk's SSH destination, and the link comes up over SSH.
/// The same command aimed at the laptop itself is refused.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[tokio::test(flavor = "multi_thread")]
async fn pair_over_ssh_from_the_cli_trusts_both_ends_and_links() {
    let said = "paired over SSH";
    let host = |name: &str| HostDecl {
        name: name.to_owned(),
        ..HostDecl::default()
    };
    let topology = Topology::new()
        .host_decl(host("desk"))
        .host_decl(host("laptop"))
        .agent(worker_saying(said));
    let net = Net::start(topology).await.unwrap();
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));
    let config = net.host("laptop").unwrap().config.clone();
    let pair = |target: String| {
        let config = config.clone();
        async move {
            tokio::process::Command::new(net_harness::Binaries::built().amux())
                .arg("--config")
                .arg(&config)
                .args(["pair", &target])
                .env_remove("AMUX_LOG")
                .output()
                .await
                .unwrap()
        }
    };

    // `amux pair` takes `user@host` as SSH; the stand-in drops the user.
    let desk_target = format!("ada@{}", net.ssh_target("desk").unwrap());
    let paired = pair(desk_target.clone()).await;
    let out = String::from_utf8_lossy(&paired.stdout);
    assert!(
        paired.status.success(),
        "amux pair: {out}{}",
        String::from_utf8_lossy(&paired.stderr)
    );
    assert!(out.contains("was there already"), "{out}");
    assert!(out.contains("✓ Paired"), "{out}");
    let peers = |near: &'static str| {
        let net = &net;
        async move {
            admin(net, near)
                .await
                .list_peers(wire::ListPeersRequest {})
                .await
                .unwrap()
                .into_inner()
                .peers
        }
    };
    let desk_seen = peers("laptop").await;
    assert_eq!(desk_seen.len(), 1);
    assert_eq!(desk_seen[0].host_id, desk.as_bytes());
    assert_eq!(
        desk_seen[0]
            .ssh_target
            .as_ref()
            .map(|ssh| ssh.target.as_str()),
        Some(desk_target.as_str()),
        "the laptop remembers where it reached the desk: {desk_seen:?}"
    );
    let laptop_seen = peers("desk").await;
    assert_eq!(laptop_seen.len(), 1);
    assert_eq!(laptop_seen[0].host_id, laptop.as_bytes());
    assert!(
        laptop_seen[0].ssh_target.is_none(),
        "the desk did not dial, so it holds no way there: {laptop_seen:?}"
    );
    until_via(&net, "laptop", "desk", LiveRoute::Ssh).await;
    streams_live(&net, &["laptop"], "worker", said).await;
    println!("the CLI paired the laptop with the desk over SSH and linked");

    let refused = pair(format!("ada@{}", net.ssh_target("laptop").unwrap())).await;
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(!refused.status.success(), "pairing with itself is refused");
    assert!(said.contains("is this device"), "{said}");
    assert_eq!(peers("laptop").await.len(), 1);
    net.shutdown().await.unwrap();
}

/// Two hosts on one paid account with no network between them but the
/// relay, reached over UDP alone: each links to the relay over UDP, and
/// their own link, pinned at pairing, runs end to end through the relay's
/// forwarding. The laptop streams the desk's session live over it.
#[tokio::test(flavor = "multi_thread")]
async fn route_relay_udp_reaches_a_session_through_the_relays_forwarding() {
    let said = "said through the relay over UDP";
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(on_the_relay("desk"))
        .host_decl(on_the_relay("laptop"))
        .agent(worker_saying(said));
    let mut net = Net::start_with(topology, relay_tcp_unreachable(&["desk", "laptop"]))
        .await
        .unwrap();
    assert_eq!(carrier(&net, "desk"), Some(RelayCarrier::Quic));
    assert_eq!(carrier(&net, "laptop"), Some(RelayCarrier::Quic));
    net.trust("desk", "laptop").await.unwrap();
    net.trust("laptop", "desk").await.unwrap();

    until_via(&net, "laptop", "desk", LiveRoute::Relay).await;
    carried_by(&net, "laptop", "desk", PathKind::RelayUdp).await;
    carried_by(&net, "desk", "laptop", PathKind::RelayUdp).await;
    one_relay_link_each(&net, &["desk", "laptop"]).await;

    streams_live(&net, &["laptop"], "worker", said).await;
    still_relayed(&net, "laptop", "desk");
    net.shutdown().await.unwrap();
}

/// Signing out ends what the relay carries for this machine: the link to a
/// host the relay alone reaches, on a network of its own, closes with the
/// relay link, so the laptop
/// reads the desk offline and itself signed out, the two facts a client
/// words as "this machine is signed out". Signing in again reaches the
/// desk's session as before.
#[tokio::test(flavor = "multi_thread")]
async fn route_relay_signing_out_closes_the_links_the_relay_carried_until_signing_in() {
    let said = "said through the relay before signing out";
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(on_the_relay("desk"))
        .host_decl(on_the_relay("laptop"))
        .agent(worker_saying(said));
    let mut net = Net::start(topology).await.unwrap();
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));
    net.trust("desk", "laptop").await.unwrap();
    net.trust("laptop", "desk").await.unwrap();
    let mut fleet = net.observe_inventory("laptop").await.unwrap();

    until_via(&net, "laptop", "desk", LiveRoute::Relay).await;
    row_until(
        &mut fleet,
        desk,
        "the laptop to read the desk online",
        |row| row.online().is_some(),
    )
    .await;
    streams_live(&net, &["laptop"], "worker", said).await;

    admin(&net, "laptop")
        .await
        .sign_out(wire::SignOutRequest {})
        .await
        .unwrap();
    row_until(
        &mut fleet,
        laptop,
        "the laptop to read itself signed out",
        |row| row.account_signed_in() == Some(false),
    )
    .await;
    row_until(
        &mut fleet,
        desk,
        "the laptop to read the desk offline",
        |row| row.offline().is_some(),
    )
    .await;

    // Signed in again, the laptop links to the desk through the relay anew
    // and the session is current again.
    net.sign_in("laptop", "ada").await.unwrap();
    until_via(&net, "laptop", "desk", LiveRoute::Relay).await;
    row_until(
        &mut fleet,
        desk,
        "the laptop to read the desk online again",
        |row| row.online().is_some(),
    )
    .await;
    net.current("laptop", "worker").await.unwrap();
    net.observe("laptop", "worker", 10)
        .await
        .unwrap()
        .observe_until(observe::caught_up, PATIENCE)
        .await
        .unwrap();
    still_relayed(&net, "laptop", "desk");
    net.shutdown().await.unwrap();
}

/// A phone and a laptop at home, both signed in to one paid account, the
/// relay far away and the phone finding nothing by discovery. The phone's
/// app closes, and opens again: its first flight goes out on the LAN and
/// through the relay at once, and resumes its link on the LAN. The laptop
/// answers the handshake on the LAN, where the phone sent it, though its
/// route still went through the relay for the last link: answered there,
/// the handshake reached the phone after the packets the laptop sent on
/// the LAN once the link was up there, which the phone dropped, unable yet
/// to read them, and the catch-up waited out a retransmit. The copy of the
/// first flight the relay delivers late moves nothing: the reopened link
/// never touches the relay either way, and stays on the LAN for longer
/// than a path's probe, a missed one and the one sent again after it.
async fn a_phone_opened_again_at_home(laptop_sorts_first: bool) {
    let (laptop, phone) = {
        let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        match laptop_sorts_first {
            true => (a.min(b), a.max(b)),
            false => (a.max(b), a.min(b)),
        }
    };
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(HostDecl {
            account: Some("ada".to_owned()),
            host_id: Some(laptop),
            ..lan_host("laptop", "home")
        })
        .host_decl(HostDecl {
            account: Some("ada".to_owned()),
            host_id: Some(phone),
            discovery: false,
            ..lan_host("phone", "home")
        });
    let mut net = Net::start(topology).await.unwrap();
    let relay_one_way = Duration::from_millis(50);
    net.set_net_faults(
        "relay",
        net_harness::Faults {
            delay: relay_one_way,
            ..net_harness::Faults::default()
        },
    )
    .unwrap();
    pair(&net, "phone", "laptop").await;
    carried_by(&net, "phone", "laptop", PathKind::Lan).await;
    carried_by(&net, "laptop", "phone", PathKind::Lan).await;
    net.stop_daemon("phone").await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    let marks = [
        ("phone", "laptop", net.link_log("phone").unwrap().len()),
        ("laptop", "phone", net.link_log("laptop").unwrap().len()),
    ];
    net.restart_daemon("phone").await.unwrap();
    let caught_up = logged(
        &net,
        "phone",
        "laptop",
        LinkTransition::CaughtUp,
        marks[0].2,
    )
    .await;
    let ms = caught_up
        .first_packet_to_catch_up_ms
        .expect("the catch-up timed");
    // Well short of a retransmit, which takes the best part of a second.
    assert!(
        u128::from(ms) < 4 * relay_one_way.as_millis(),
        "caught up {ms} ms after the first packet: {caught_up:?}"
    );
    carried_by(&net, "phone", "laptop", PathKind::Lan).await;
    carried_by(&net, "laptop", "phone", PathKind::Lan).await;
    let probe_missed_and_sent_again = Duration::from_secs(9);
    let on_the_lan_both_ways = || async {
        [("phone", "laptop"), ("laptop", "phone")]
            .into_iter()
            .all(|(host, peer)| net.carrying_path(host, peer).unwrap() == Some(PathKind::Lan))
    };
    net_harness::holds_for(
        "the link on the LAN both ways",
        2 * probe_missed_and_sent_again,
        on_the_lan_both_ways,
    )
    .await
    .unwrap();
    for (host, peer, mark) in marks {
        let peer_id = host_id(&net, peer);
        let relayed: Vec<_> = net
            .link_log(host)
            .unwrap()
            .into_iter()
            .skip(mark)
            .filter(|line| line.peer == peer_id && line.path == PathKind::RelayUdp)
            .collect();
        assert!(
            relayed.is_empty(),
            "{host}'s link to {peer} touched the relay: {relayed:?}"
        );
    }
    net.shutdown().await.unwrap();
}

/// The laptop's id sorts below the phone's, as the two real ones did.
#[tokio::test(flavor = "multi_thread")]
async fn route_lan_a_phone_opened_again_at_home_catches_up_and_stays_on_the_lan() {
    a_phone_opened_again_at_home(true).await;
}

/// The phone's id sorts below the laptop's: which of two crossed dials
/// wins goes the other way.
#[tokio::test(flavor = "multi_thread")]
async fn route_lan_a_phone_sorting_first_opened_again_at_home_stays_on_the_lan() {
    a_phone_opened_again_at_home(false).await;
}

/// Signing out takes away only what the relay does for a machine: two
/// paid hosts on one network link directly, and once the laptop signs out
/// their link stays up on the LAN, the desk stays online at the laptop, and
/// a prompt the laptop sends after signing out reaches the desk's session,
/// which answers it live.
#[tokio::test(flavor = "multi_thread")]
async fn route_lan_signing_out_keeps_the_direct_link_and_the_session() {
    let said = "said over the LAN after signing out";
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(lan_host("desk", "home"))
        .host_decl(lan_host("laptop", "home"))
        .agent(worker_saying(said));
    let net = Net::start(topology).await.unwrap();
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));
    pair(&net, "laptop", "desk").await;
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    carried_by(&net, "desk", "laptop", PathKind::Lan).await;
    // Signed in once linked, so the relay's forwarding is a second path to
    // the link the LAN already carries rather than a link of its own.
    net.sign_in("desk", "ada").await.unwrap();
    net.sign_in("laptop", "ada").await.unwrap();
    let mut fleet = net.observe_inventory("laptop").await.unwrap();

    admin(&net, "laptop")
        .await
        .sign_out(wire::SignOutRequest {})
        .await
        .unwrap();
    row_until(
        &mut fleet,
        laptop,
        "the laptop to read itself signed out",
        |row| row.account_signed_in() == Some(false),
    )
    .await;
    let on_the_lan_both_ways = || async {
        [("laptop", "desk"), ("desk", "laptop")]
            .into_iter()
            .all(|(host, peer)| net.carrying_path(host, peer).unwrap() == Some(PathKind::Lan))
    };
    net_harness::holds_for(
        "the link on the LAN after signing out",
        std::time::Duration::from_secs(5),
        on_the_lan_both_ways,
    )
    .await
    .unwrap();
    row_until(
        &mut fleet,
        desk,
        "the laptop to read the desk online",
        |row| row.online().is_some(),
    )
    .await;

    net.current("laptop", "worker").await.unwrap();
    let mut chat = net.observe("laptop", "worker", 10).await.unwrap();
    chat.observe_until(observe::caught_up, PATIENCE)
        .await
        .unwrap();
    net.person("laptop")
        .await
        .unwrap()
        .agent(net.agent("worker").unwrap())
        .send_input(net_harness::prompt(
            net_harness::FakeKind::Claude,
            uuid::Uuid::new_v4().as_bytes(),
            "go",
        ))
        .await
        .unwrap();
    chat.observe_until(|events| says(events, said), PATIENCE)
        .await
        .unwrap();
    println!("signed out, the laptop's prompt reached the desk over the LAN: {said:?}");
    assert!(on_the_lan_both_ways().await, "the link is on the LAN still");
    net.shutdown().await.unwrap();
}

/// The same through the relay where the laptop's network eats UDP: its
/// link to the relay is TLS on TCP, the desk's (reaching the relay over
/// UDP alone) is UDP, and the relay forwards the laptop's link to the desk
/// from one to the other. Each end reads the link as carried on its own
/// way to the relay.
#[tokio::test(flavor = "multi_thread")]
async fn route_relay_tcp_reaches_a_session_from_a_network_that_blocks_udp() {
    let said = "said through the relay over TCP";
    // The laptop's network is its gate to the relay, which eats UDP; a
    // router would take the laptop past that gate.
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(off_the_relay("desk"))
        .host("laptop")
        .agent(worker_saying(said));
    let mut net = Net::start_with(topology, relay_tcp_unreachable(&["desk"]))
        .await
        .unwrap();
    net.block_udp("laptop", true).unwrap();
    net.sign_in("desk", "ada").await.unwrap();
    net.sign_in("laptop", "ada").await.unwrap();
    assert_eq!(carrier(&net, "desk"), Some(RelayCarrier::Quic));
    assert_eq!(carrier(&net, "laptop"), Some(RelayCarrier::Tcp));
    println!("the desk is on the relay over UDP; the laptop, UDP blocked, over TCP");
    net.trust("desk", "laptop").await.unwrap();
    net.trust("laptop", "desk").await.unwrap();

    until_via(&net, "laptop", "desk", LiveRoute::Relay).await;
    carried_by(&net, "laptop", "desk", PathKind::RelayTcp).await;
    carried_by(&net, "desk", "laptop", PathKind::RelayUdp).await;
    one_relay_link_each(&net, &["desk", "laptop"]).await;

    streams_live(&net, &["laptop"], "worker", said).await;
    still_relayed(&net, "laptop", "desk");
    net.shutdown().await.unwrap();
}

/// Three hosts and no relay. The laptop and the desk share a network; the
/// phone is on another and has paired with the laptop by address, so the
/// phone and the desk, which trust each other, have no way to each other
/// but the laptop. The laptop forwards for the two hosts it holds pinned
/// links to, and the phone's own link to the desk runs end to end through
/// it, read at both ends as through a daemon.
#[tokio::test(flavor = "multi_thread")]
async fn route_via_daemon_reaches_a_session_through_a_paired_host() {
    let said = "said through another daemon";
    let topology = Topology::new()
        .host_decl(lan_host("desk", "home"))
        .host_decl(lan_host("laptop", "home"))
        .host_decl(lan_host("phone", "cafe"))
        .agent(worker_saying(said));
    let mut net = Net::start(topology).await.unwrap();
    pair(&net, "laptop", "desk").await;
    pair(&net, "phone", "laptop").await;
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    until_via(&net, "phone", "laptop", LiveRoute::Direct).await;
    net.trust("desk", "phone").await.unwrap();
    net.trust("phone", "desk").await.unwrap();

    carried_by(&net, "phone", "desk", PathKind::ViaDaemon).await;
    carried_by(&net, "desk", "phone", PathKind::ViaDaemon).await;
    let desk = host_id(&net, "desk");
    assert!(
        net.link_log("phone")
            .unwrap()
            .iter()
            .all(|line| line.peer != desk || line.path == PathKind::ViaDaemon),
        "the phone reached the desk only through the laptop"
    );

    streams_live(&net, &["phone"], "worker", said).await;
    net.shutdown().await.unwrap();
}

/// Three hosts and no relay, as above, but the phone and the desk have
/// never paired. The laptop, paired with both, announces each to the
/// other, so the phone lists the desk as a candidate the laptop reaches,
/// and the number both show pairs them through the laptop's forwarding:
/// a paired host forwards a pairing as it forwards a link, on no plan.
#[tokio::test(flavor = "multi_thread")]
async fn pairing_via_daemon_pairs_a_host_a_paired_host_announces() {
    let said = "said after pairing through another daemon";
    let topology = Topology::new()
        .host_decl(lan_host("desk", "home"))
        .host_decl(lan_host("laptop", "home"))
        .host_decl(lan_host("phone", "cafe"))
        .agent(worker_saying(said));
    let net = Net::start(topology).await.unwrap();
    pair(&net, "laptop", "desk").await;
    pair(&net, "phone", "laptop").await;
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    until_via(&net, "phone", "laptop", LiveRoute::Direct).await;
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));

    let mut fleet = net.observe_inventory("phone").await.unwrap();
    row_until(
        &mut fleet,
        desk,
        "the phone to list the desk through the laptop",
        |row| {
            row.candidate().is_some_and(|candidate| {
                !candidate.nearby()
                    && !candidate.relay_only()
                    && candidate
                        .through_paired()
                        .any(|host| host.host_id == laptop.as_bytes())
            })
        },
    )
    .await;

    pair_by_number(&net, "phone", "desk")
        .await
        .expect("pairing through the laptop");
    row_until(&mut fleet, desk, "the phone to trust the desk", |row| {
        row.trusted().is_some()
    })
    .await;

    carried_by(&net, "phone", "desk", PathKind::ViaDaemon).await;
    carried_by(&net, "desk", "phone", PathKind::ViaDaemon).await;
    streams_live(&net, &["phone"], "worker", said).await;
    net.shutdown().await.unwrap();
}

/// A free account: the relay lists the account's hosts, so the phone,
/// on the relay alone, sees the desk and reads it away, refused for the
/// plan; but the relay forwards nothing, so no link to the desk comes up
/// and the desk's session cannot be opened from the phone. The hosts the
/// desk reaches without the relay still reach it: the laptop on the same
/// network, and a box with nothing but SSH to the desk.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[tokio::test(flavor = "multi_thread")]
async fn entitlement_free_sees_presence_and_carries_nothing_while_lan_and_ssh_reach() {
    let said = "said on a free account";
    let mut topology = Topology::new()
        .relay(&["ada"])
        .host_decl(HostDecl {
            account: Some("ada".to_owned()),
            ..lan_host("desk", "home")
        })
        .host_decl(HostDecl {
            account: Some("ada".to_owned()),
            ..lan_host("laptop", "home")
        })
        .host_decl(on_the_relay("phone"))
        .host_decl(HostDecl {
            name: "box".to_owned(),
            ..HostDecl::default()
        })
        .agent(worker_saying(said));
    topology.relay.as_mut().unwrap().accounts[0].tier = net_harness::TierDecl::Free;
    let mut net = Net::start(topology).await.unwrap();
    let desk = host_id(&net, "desk");
    assert_eq!(tier(&net, "phone"), Some(node::Tier::Free));
    let mut refusals = edge(&net, "phone").forward_refusals();
    let mut fleet = net.observe_inventory("phone").await.unwrap();

    net.trust("desk", "phone").await.unwrap();
    net.trust("phone", "desk").await.unwrap();
    pair(&net, "laptop", "desk").await;
    net.trust("desk", "box").await.unwrap();
    trust_over_ssh(&net, "box", "desk").await;

    // The phone sees the desk, through the relay's listing, and reads it
    // away: the relay refused to forward to it for the plan.
    row_until(&mut fleet, desk, "the phone to read the desk away", |row| {
        row.away()
    })
    .await;
    let (refused, reason) = tokio::time::timeout(PATIENCE, refusals.recv())
        .await
        .expect("the relay refuses the phone's link to the desk")
        .unwrap();
    assert_eq!(
        (refused, reason),
        (desk, wire::ForwardRefusal::PaymentRequired)
    );
    let worker = net.agent("worker").unwrap().id;
    let call = open_session(&edge(&net, "phone"), desk, worker)
        .await
        .expect_err("nothing reaches the desk through the relay on a free account");
    assert!(
        net.link_log("phone")
            .unwrap()
            .iter()
            .all(|line| line.peer != desk),
        "no link between the phone and the desk came up: {:?}",
        net.link_log("phone").unwrap()
    );
    println!(
        "free: the phone reads the desk away, refused for the plan; \
         its link log holds no link to the desk; opening the session: {:?}",
        call.code()
    );

    // Off the relay the desk is reached as ever.
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    until_via(&net, "box", "desk", LiveRoute::Ssh).await;
    carried_by(&net, "box", "desk", PathKind::Ssh).await;
    streams_live(&net, &["laptop", "box"], "worker", said).await;
    net.shutdown().await.unwrap();
}

/// A paid account lapses while the laptop streams the desk's session
/// through the relay: the relay stops forwarding between the two at once
/// and tells each end, once, that the plan no longer carries the other.
/// Each closes its link to the other, and each reads the other away.
#[tokio::test(flavor = "multi_thread")]
async fn entitlement_lapse_stops_forwarding_and_both_hosts_read_away_told_once() {
    let said = "said before the lapse";
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(on_the_relay("desk"))
        .host_decl(on_the_relay("laptop"))
        .agent(worker_saying(said));
    let mut net = Net::start_with(topology, relay_tcp_unreachable(&["desk", "laptop"]))
        .await
        .unwrap();
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));
    net.trust("laptop", "desk").await.unwrap();
    net.trust("desk", "laptop").await.unwrap();
    until_via(&net, "laptop", "desk", LiveRoute::Relay).await;
    carried_by(&net, "laptop", "desk", PathKind::RelayUdp).await;
    carried_by(&net, "desk", "laptop", PathKind::RelayUdp).await;
    streams_live(&net, &["laptop"], "worker", said).await;
    let mut chat = net.observe("laptop", "worker", 10).await.unwrap();
    chat.observe_until(observe::caught_up, PATIENCE)
        .await
        .unwrap();

    // Each refusal an end hears, with when it heard it.
    let told = [
        ("desk", laptop, edge(&net, "desk").forward_refusals()),
        ("laptop", desk, edge(&net, "laptop").forward_refusals()),
    ]
    .map(|(host, peer, mut refusals)| {
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recording = heard.clone();
        tokio::spawn(async move {
            while let Ok(refusal) = refusals.recv().await {
                recording
                    .lock()
                    .unwrap()
                    .push((tokio::time::Instant::now(), refusal));
            }
        });
        (host, peer, heard)
    });
    let mut fleets = [
        ("desk", laptop, net.observe_inventory("desk").await.unwrap()),
        (
            "laptop",
            desk,
            net.observe_inventory("laptop").await.unwrap(),
        ),
    ];
    net.set_tier("ada", net_harness::TierDecl::Free)
        .await
        .unwrap();

    for (host, peer, fleet) in &mut fleets {
        row_until(
            fleet,
            *peer,
            &format!("{host} to read its peer away"),
            |row| row.away(),
        )
        .await;
    }
    for (host, peer) in [("desk", "laptop"), ("laptop", "desk")] {
        let id = host_id(&net, peer);
        until(&format!("{host}'s link to {peer} to go down"), || async {
            let log = net.link_log(host).unwrap();
            log.iter()
                .rev()
                .find(|line| line.peer == id)
                .is_some_and(|line| line.event == LinkTransition::Down)
                .then_some(())
                .ok_or_else(|| format!("{:?}", log.last()))
        })
        .await
        .unwrap();
    }
    println!("lapsed: the desk and the laptop each read the other away, their link down");

    // Each end was told once, within the interval a forwarder waits before
    // it repeats a refusal, counted from the first refusal it heard, though
    // both kept trying to reach the other.
    for (host, peer, heard) in &told {
        let first = heard
            .lock()
            .unwrap()
            .first()
            .map(|(at, _)| *at)
            .expect("each end heard a refusal before its link went");
        tokio::time::sleep_until(
            first + std::time::Duration::from_millis(node::forwarder::REFUSAL_REPEAT_MS - 1_000),
        )
        .await;
        let heard: Vec<_> = heard
            .lock()
            .unwrap()
            .iter()
            .map(|(_, refusal)| *refusal)
            .collect();
        assert_eq!(
            heard,
            vec![(*peer, wire::ForwardRefusal::PaymentRequired)],
            "{host} is told once that the plan no longer carries its peer"
        );
        println!("{host} was told once: {heard:?}");
    }
    // The laptop's open subscription to the desk's session detaches, and
    // one opened afresh shows what the laptop's replica holds and detaches
    // without catching up: the desk's session is reached no more.
    let detached =
        |events: &[wire::SessionEvent]| observe::marks(events).contains(&observe::Mark::Detached);
    chat.observe_until(detached, PATIENCE)
        .await
        .expect("the open subscription detaches");
    let mut reopened = net.observe("laptop", "worker", 10).await.unwrap();
    let events = reopened.observe_until(detached, PATIENCE).await.unwrap();
    assert!(
        !observe::caught_up(events),
        "the laptop reaches the desk's session no more: {:?}",
        observe::marks(events)
    );
    drop(chat);
    net.shutdown().await.unwrap();
}

/// Two hosts on a paid account with no network between them pair through
/// the relay: the exchange is the same pinned-handshake pairing as on the
/// same network, carried by the relay's forwarding, and the link that
/// follows runs through the relay as well.
#[tokio::test(flavor = "multi_thread")]
async fn pairing_relay_paid_pairs_through_the_relay_and_reaches_a_session() {
    let said = "said after pairing through the relay";
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(on_the_relay("desk"))
        .host_decl(on_the_relay("tablet"))
        .agent(worker_saying(said));
    let net = Net::start_with(topology, relay_tcp_unreachable(&["desk", "tablet"]))
        .await
        .unwrap();
    let desk = host_id(&net, "desk");
    // The relay announces the desk to the tablet before either has paired:
    // it is a candidate only the relay reaches, which pairs on this plan.
    let mut fleet = net.observe_inventory("tablet").await.unwrap();
    row_until(
        &mut fleet,
        desk,
        "the tablet to list the desk as a candidate",
        |row| {
            row.candidate()
                .is_some_and(|candidate| candidate.relay_only() && row.name() == "desk")
        },
    )
    .await;
    pair_by_number(&net, "tablet", "desk")
        .await
        .expect("pairing through the relay on a paid account");
    println!("the tablet paired with the desk through the relay");

    until_via(&net, "tablet", "desk", LiveRoute::Relay).await;
    carried_by(&net, "tablet", "desk", PathKind::RelayUdp).await;
    carried_by(&net, "desk", "tablet", PathKind::RelayUdp).await;
    streams_live(&net, &["tablet"], "worker", said).await;
    still_relayed(&net, "tablet", "desk");
    net.shutdown().await.unwrap();
}

/// The same on a free account: the relay forwards no pairing either, so
/// the tablet's ask is refused for the plan before it reaches the desk,
/// nobody at the desk is asked, and no link between the two comes up.
#[tokio::test(flavor = "multi_thread")]
async fn pairing_relay_free_refused_asks_nobody() {
    let mut topology = Topology::new()
        .relay(&["ada"])
        .host_decl(on_the_relay("desk"))
        .host_decl(on_the_relay("tablet"))
        .agent(worker_saying("never said"));
    topology.relay.as_mut().unwrap().accounts[0].tier = net_harness::TierDecl::Free;
    let net = Net::start(topology).await.unwrap();
    let (desk, tablet) = (host_id(&net, "desk"), host_id(&net, "tablet"));
    // The relay still announces the desk on the free plan: the tablet lists
    // it as a candidate only the relay reaches, which a client offers Pro for.
    let mut fleet = net.observe_inventory("tablet").await.unwrap();
    row_until(
        &mut fleet,
        desk,
        "the tablet to list the desk as a candidate",
        |row| row.candidate().is_some_and(wire::Candidate::relay_only),
    )
    .await;
    let mut refusals = edge(&net, "tablet").forward_refusals();
    let mut asks = pairer(&net, "desk").await.asks().await.unwrap();
    let refused = pair_by_number(&net, "tablet", "desk")
        .await
        .expect_err("no pairing through the relay on a free account");
    assert_eq!(
        why_unpaired(&refused),
        wire::pairing_error::Reason::NeedsPro,
        "the refusal names the plan, for a client to offer Pro: {refused:?}"
    );
    let (to, reason) = tokio::time::timeout(PATIENCE, refusals.recv())
        .await
        .expect("the relay refuses the tablet's pairing")
        .unwrap();
    assert_eq!((to, reason), (desk, wire::ForwardRefusal::PaymentRequired));
    let first = asks.message().await.unwrap().unwrap();
    assert!(first.asks.is_empty(), "nobody at the desk is asked");
    let worker = net.agent("worker").unwrap().id;
    open_session(&edge(&net, "tablet"), desk, worker)
        .await
        .expect_err("the tablet reaches nothing of the desk's");
    for (host, peer) in [("tablet", desk), ("desk", tablet)] {
        assert!(
            net.link_log(host)
                .unwrap()
                .iter()
                .all(|line| line.peer != peer),
            "{host}'s link log holds no link to its would-be peer"
        );
    }
    println!(
        "free: pairing through the relay refused ({:?}: {}), told {reason:?}; \
         nobody at the desk was asked",
        refused.code(),
        refused.message()
    );
    net.shutdown().await.unwrap();
}

/// Net options under which `hosts` cannot reach the relay over TCP, so
/// their links to it are UDP: a host tries TCP a moment after UDP, and on
/// a busy machine TCP can win the race.
fn relay_tcp_unreachable(hosts: &'static [&'static str]) -> net_harness::NetOptions {
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .unwrap();
    net_harness::NetOptions {
        edge: Some(std::sync::Arc::new(move |host, edge| {
            if hosts.contains(&host) {
                edge.cloud.relay_tcp = Some(closed);
            }
        })),
        ..net_harness::NetOptions::default()
    }
}

/// Net options under which `hosts` reach the relay over UDP alone, as
/// [`relay_tcp_unreachable`] has it, and each launch sends a first flight
/// to every host the profile remembers, as a daemon and the phone always
/// do: the net otherwise has only hosts with a listener dial.
fn launching_through_the_relay(hosts: &'static [&'static str]) -> net_harness::NetOptions {
    let unreachable = relay_tcp_unreachable(hosts);
    let closed = unreachable.edge.expect("the relay's TCP closed");
    net_harness::NetOptions {
        edge: Some(std::sync::Arc::new(move |host, edge| {
            closed(host, edge);
            if hosts.contains(&host) {
                edge.dial = true;
            }
        })),
        ..unreachable
    }
}

/// A host on the relay alone, signed in to the account `ada`: on a network
/// of its own behind a strict router, with no listener and no discovery.
fn on_the_relay(name: &str) -> HostDecl {
    HostDecl {
        name: name.to_owned(),
        account: Some("ada".to_owned()),
        router: Some(net_harness::RouterKind::Strict),
        ..HostDecl::default()
    }
}

/// Waits until the relay holds one link from each of `hosts` and no more.
async fn one_relay_link_each(net: &Net, hosts: &[&str]) {
    let mut expected: Vec<_> = hosts.iter().map(|host| (host_id(net, host), 1)).collect();
    expected.sort();
    let mut links = net.relay().unwrap().links("ada").await;
    links.sort();
    assert_eq!(links, expected, "one relay link per host");
}

/// Waits until the inventory `fleet` watches describes `host` as `check`
/// wants.
async fn row_until(
    fleet: &mut net_harness::InventoryObserver,
    host: uuid::Uuid,
    what: &str,
    check: impl Fn(&wire::HostEntry) -> bool,
) {
    let found = |events: &[wire::InventoryEvent]| {
        observe::inventory_hosts(events)
            .into_iter()
            .find(|row| row.host_id() == host.as_bytes())
    };
    fleet
        .observe_until(
            |events| found(events).is_some_and(|row| check(&row)),
            PATIENCE,
        )
        .await
        .unwrap_or_else(|stuck| panic!("{what}: {stuck}"));
}

/// `near` trusts `far` as an SSH pairing commits it, with the target it
/// reaches `far` by.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
async fn trust_over_ssh(net: &Net, near: &str, far: &str) {
    edge(net, near)
        .pair_over_ssh(
            wire::PairingIdentity {
                host_id: host_id(net, far).as_bytes().to_vec(),
                pubkey: edge(net, far).public_key().to_vec(),
                name: far.to_owned(),
                platform: wire::Platform::here() as i32,
            },
            node::OverSsh {
                target: Some(net.ssh_target(far).unwrap()),
                ..Default::default()
            },
        )
        .await
        .unwrap_or_else(|status| panic!("{near} trusts {far} over SSH: {status:?}"));
}

/// An agent on the desk whose one turn says `said`.
fn worker_saying(said: &str) -> AgentDecl {
    AgentDecl::new("worker", "desk").steps(vec![
        Step::Text {
            chunks: vec![said.to_owned()],
        },
        Step::TurnEnd,
    ])
}

/// Waits until `host`'s link log says `path` carries its link to `peer`.
async fn carried_by(net: &Net, host: &str, peer: &str, path: PathKind) {
    until(&format!("{host}'s link to {peer} on {path}"), || async {
        match net.carrying_path(host, peer) {
            Ok(Some(carrying)) if carrying == path => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await
    .unwrap();
    println!(
        "{host}'s link log: its link to {peer} is carried on {path}: {:?}",
        net.link_log(host).unwrap().last()
    );
}

/// Each of `hosts` opens `agent`'s session and reads it to its CaughtUp,
/// and each sees `said` arrive live once the agent is sent a prompt.
async fn streams_live(net: &Net, hosts: &[&str], agent: &str, said: &str) {
    let mut chats = Vec::new();
    for host in hosts {
        net.current(host, agent).await.unwrap();
        let mut chat = net.observe(host, agent, 10).await.unwrap();
        chat.observe_until(observe::caught_up, PATIENCE)
            .await
            .unwrap();
        chats.push((host, chat));
    }
    net.send(agent, "go").await.unwrap();
    for (host, chat) in &mut chats {
        chat.observe_until(|events| says(events, said), PATIENCE)
            .await
            .unwrap();
        println!("{host} streamed {agent}'s session live: {said:?}");
    }
}

/// Whether `events` hold an item saying `said`.
fn says(events: &[wire::SessionEvent], said: &str) -> bool {
    events.iter().any(|event| match &event.of {
        Some(wire::session_event::Of::Item(item)) => item.text == said,
        Some(wire::session_event::Of::Turn(entry)) => {
            entry.shown.iter().any(|item| item.text == said)
        }
        _ => false,
    })
}

/// How long the gate in front of the laptop holds each datagram, each way:
/// one round trip between the laptop and the desk is twice this.
const ONE_WAY: std::time::Duration = std::time::Duration::from_millis(150);
/// How long a story keeps a path cut for an outage rather than a blip.
const LONG_OUTAGE: std::time::Duration = std::time::Duration::from_secs(20);

/// A desk and a laptop on one network whose every datagram between them
/// crosses a gate holding it [`ONE_WAY`], paired at the gate's address and
/// linked there, which the laptop now remembers as where the desk last
/// answered.
async fn linked_through_a_slow_network() -> Net {
    linked_through_a_slow_network_as(undiscovered("desk"), undiscovered("laptop")).await
}

/// [`linked_through_a_slow_network`], with the laptop's id below the desk's:
/// where the two dial each other at once, the laptop's link stays. A desk
/// redialling the laptop as it launches can always cross the launch's first
/// flight, a laptop on a new port too: the desk's dial follows it to where
/// it is heard from.
async fn linked_where_the_laptops_dial_wins() -> Net {
    let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    linked_through_a_slow_network_as(
        HostDecl {
            host_id: Some(a.max(b)),
            ..undiscovered("desk")
        },
        HostDecl {
            host_id: Some(a.min(b)),
            ..undiscovered("laptop")
        },
    )
    .await
}

/// [`linked_through_a_slow_network`], with the desk and the laptop declared
/// as given.
async fn linked_through_a_slow_network_as(desk: HostDecl, laptop: HostDecl) -> Net {
    let mut net = Net::start_with(
        Topology::new()
            .host_decl(desk)
            .host_decl(laptop)
            .agent(worker_saying("said after the launch")),
        net_harness::NetOptions {
            gated_lan: true,
            ..net_harness::NetOptions::default()
        },
    )
    .await
    .unwrap();
    net.set_net_faults(
        "laptop",
        net_harness::Faults {
            delay: ONE_WAY,
            ..net_harness::Faults::default()
        },
    )
    .unwrap();
    let shown = show_code(&net, "desk").await;
    let gate = net.pair_gate("laptop", "desk").unwrap();
    pairer(&net, "laptop")
        .await
        .scan(&net_harness::pairing::link_at(&shown.link, gate))
        .await
        .expect("the laptop pairs with the desk through the gate");
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    remembers_where_the_desk_answered(&net).await;
    net
}

/// A host with a listener on the network `home` that discovery does not
/// announce: its peers reach it only where they remember it answering.
fn undiscovered(name: &str) -> HostDecl {
    HostDecl {
        discovery: false,
        ..lan_host(name, "home")
    }
}

/// Waits until the laptop has written down an address the desk answered
/// at, which its next launch's first flight goes to.
async fn remembers_where_the_desk_answered(net: &Net) {
    let desk = host_id(net, "desk").as_bytes().to_vec();
    until("the laptop to remember where the desk answered", || {
        let desk = desk.clone();
        async move {
            let hosts = net
                .runtime("laptop")
                .map_err(|error| error.to_string())?
                .read_store(|store| store.trusted_hosts())
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())?;
            match hosts.iter().find(|host| host.host_id == desk) {
                Some(host) if host.direct != "[]" => Ok(()),
                _ => Err("nowhere yet".to_owned()),
            }
        }
    })
    .await
    .unwrap();
}

/// Stops `host`'s daemon and starts it again, as quitting and opening the
/// app does, and returns how long `host`'s link log was before the launch.
async fn relaunch(net: &mut Net, host: &str) -> usize {
    net.stop_daemon(host).await.unwrap();
    let mark = net.link_log(host).unwrap().len();
    net.restart_daemon(host).await.unwrap();
    mark
}

/// Waits for the line in `host`'s link log, past `mark`, saying its link
/// to `peer` went through `event`, and returns it.
async fn logged(
    net: &Net,
    host: &str,
    peer: &str,
    event: LinkTransition,
    mark: usize,
) -> node::link_log::LinkEvent {
    let peer_id = host_id(net, peer);
    let line = until(
        &format!("{host}'s link log to say {event:?} for {peer}"),
        || async {
            let log = net.link_log(host).unwrap();
            log.iter()
                .skip(mark)
                .find(|line| line.peer == peer_id && line.event == event)
                .copied()
                .ok_or_else(|| format!("{:?}", &log[mark.min(log.len())..]))
        },
    )
    .await
    .unwrap();
    println!("{host}'s link log: {line:?}");
    line
}

/// The first launch after two hosts come to trust each other has no ticket
/// to resume with: a full handshake, no early data, and the catch-up at
/// least two round trips after the first packet.
#[tokio::test(flavor = "multi_thread")]
async fn first_launch_full_handshake_costs_two_round_trips() {
    let mut net = linked_through_a_slow_network().await;
    // The laptop forgets every ticket the desk gave it, as on a first
    // launch ever.
    net.stop_daemon("laptop").await.unwrap();
    let info = net.host("laptop").unwrap().clone();
    std::fs::remove_dir_all(
        node::profile_dir(&info.data_dir, info.profile).join(node::CLIENT_TICKETS_DIR),
    )
    .unwrap();
    let mark = net.link_log("laptop").unwrap().len();
    net.restart_daemon("laptop").await.unwrap();

    let up = logged(&net, "laptop", "desk", LinkTransition::Up, mark).await;
    assert!(!up.resumed, "nothing to resume: {up:?}");
    assert_eq!(up.early_data, node::link_log::EarlyData::None);
    let caught_up = logged(&net, "laptop", "desk", LinkTransition::CaughtUp, mark).await;
    let ms = caught_up
        .first_packet_to_catch_up_ms
        .expect("the catch-up timed");
    println!(
        "full handshake: caught up {ms} ms after the first packet, one round trip {} ms",
        2 * ONE_WAY.as_millis()
    );
    assert!(
        u128::from(ms) >= 4 * ONE_WAY.as_millis(),
        "two round trips at least: {ms} ms"
    );
    streams_live(&net, &["laptop"], "worker", "said after the launch").await;
    net.shutdown().await.unwrap();
}

/// A relaunch resumes the link with the ticket the desk gave the laptop:
/// its Hello and catch-up calls go as 0-RTT data the desk accepts, and with
/// the address-validation token its last process kept no Retry intervenes,
/// so the link log times the catch-up within one round trip of the link's
/// first packet.
#[tokio::test(flavor = "multi_thread")]
async fn resume_accepted_catches_up_within_one_round_trip() {
    let mut net = linked_through_a_slow_network().await;
    // An uplink spaces packets apart, and the laptop's ClientHello is two:
    // the desk has the first some milliseconds before it can tell that a
    // session is resumed.
    net.set_net_faults(
        "laptop",
        net_harness::Faults {
            delay: ONE_WAY,
            rate_bytes_per_sec: 125_000,
            ..net_harness::Faults::default()
        },
    )
    .unwrap();
    let mark = relaunch(&mut net, "laptop").await;

    let up = logged(&net, "laptop", "desk", LinkTransition::Up, mark).await;
    assert!(up.resumed, "{up:?}");
    assert_eq!(up.early_data, node::link_log::EarlyData::Accepted);
    let caught_up = logged(&net, "laptop", "desk", LinkTransition::CaughtUp, mark).await;
    let ms = caught_up
        .first_packet_to_catch_up_ms
        .expect("the catch-up timed");
    let round_trip = 2 * ONE_WAY.as_millis();
    println!("resumed: caught up {ms} ms after the first packet, one round trip {round_trip} ms");
    assert!(
        u128::from(ms) >= round_trip,
        "a round trip at least: {ms} ms"
    );
    // The laptop presents the address-validation token the desk gave its
    // last process, so no Retry costs a second round trip.
    assert!(
        u128::from(ms) < 2 * round_trip,
        "within one round trip of the first packet: {ms} ms"
    );
    streams_live(&net, &["laptop"], "worker", "said after the launch").await;
    net.shutdown().await.unwrap();
}

/// Every relaunch resumes, not every other one: a resumed link leaves the
/// laptop a ticket of its own, which the next process loads and resumes
/// with. The desk sends that ticket, and an address-validation token, once
/// the laptop's Finished reaches it, two round trips into the link, so
/// each launch is kept open until both are on disk, as a person looking at
/// their fleet keeps the app open.
#[tokio::test(flavor = "multi_thread")]
async fn resume_every_relaunch_with_the_ticket_the_last_one_kept() {
    let mut net = linked_where_the_laptops_dial_wins().await;
    let round_trip = 2 * ONE_WAY.as_millis();
    for relaunch in 1..=2 {
        until_the_laptop_keeps_a_ticket_and_a_token_from_the_desk(&net).await;
        net.stop_daemon("laptop").await.unwrap();
        // The laptop comes back on another port, so the desk, redialling it,
        // reaches it no sooner than the laptop's first flight reaches the
        // desk.
        let laptop = net.host("laptop").unwrap().clone();
        std::fs::remove_file(
            node::profile_dir(&laptop.data_dir, laptop.profile).join(node::LAN_PORT_FILE),
        )
        .unwrap();
        let mark = net.link_log("laptop").unwrap().len();
        net.restart_daemon("laptop").await.unwrap();

        let caught_up = logged(&net, "laptop", "desk", LinkTransition::CaughtUp, mark).await;
        assert!(caught_up.resumed, "relaunch {relaunch}: {caught_up:?}");
        assert_eq!(
            caught_up.early_data,
            node::link_log::EarlyData::Accepted,
            "relaunch {relaunch}"
        );
        let ms = caught_up
            .first_packet_to_catch_up_ms
            .expect("the catch-up timed");
        println!(
            "relaunch {relaunch}: resumed, caught up {ms} ms after the first packet, one round trip {round_trip} ms"
        );
        assert!(
            u128::from(ms) < 2 * round_trip,
            "relaunch {relaunch} within one round trip of the first packet: {ms} ms"
        );
    }
    streams_live(&net, &["laptop"], "worker", "said after the launch").await;
    net.shutdown().await.unwrap();
}

/// The laptop is killed and opened again, as a phone is, and resumes its
/// link to the desk while the desk still holds the killed process's link.
/// The desk takes the new link in the old one's place and dials nothing:
/// it never reads the laptop as unlinked in between. A desk that did would
/// dial the laptop where it last answered, crossing the laptop's first
/// flight; with the desk's id the lower, its link would win, and the
/// flight's catch-up would go with the laptop's own link, a round trip
/// late on the desk's.
#[tokio::test(flavor = "multi_thread")]
async fn a_killed_laptop_that_resumes_is_not_dialled_back() {
    let (low, high) = {
        let (a, b) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        (a.min(b), a.max(b))
    };
    let mut net = linked_through_a_slow_network_as(
        HostDecl {
            host_id: Some(low),
            ..undiscovered("desk")
        },
        HostDecl {
            host_id: Some(high),
            ..undiscovered("laptop")
        },
    )
    .await;
    let round_trip = 2 * ONE_WAY.as_millis();
    let laptop = host_id(&net, "laptop");
    until_the_laptop_keeps_a_ticket_and_a_token_from_the_desk(&net).await;
    // Nothing tells the desk the killed process's link is gone: what the
    // process sends as it goes is lost, as a phone's is when the system
    // ends the app. The laptop comes back on the port it had.
    let slow = net_harness::Faults {
        delay: ONE_WAY,
        ..net_harness::Faults::default()
    };
    net.set_net_faults(
        "laptop",
        net_harness::Faults {
            loss_percent: 100,
            ..slow
        },
    )
    .unwrap();
    net.kill_daemon("laptop").await.unwrap();
    // The killed host shares this test's process, so its connections close
    // after the kill returns, and each then answers whatever still reaches
    // it with its close again, for three QUIC probe timeouts: over two
    // seconds at this round trip. A killed process would say nothing, and
    // the desk rightly dials a host that closed its link, so the network
    // comes back only once they are past that.
    tokio::time::sleep(Duration::from_secs(4)).await;
    net.set_net_faults("laptop", slow).unwrap();
    let desk_mark = net.link_log("desk").unwrap().len();
    let mark = net.link_log("laptop").unwrap().len();
    net.restart_daemon("laptop").await.unwrap();

    logged(&net, "laptop", "desk", LinkTransition::Up, mark).await;
    // A dial the desk made as the laptop's link reached it would be up by
    // now, a round trip after that.
    tokio::time::sleep(Duration::from_millis(4 * round_trip as u64)).await;
    let log = net.link_log("desk").unwrap()[desk_mark..].to_vec();
    let ups = log
        .iter()
        .filter(|line| line.peer == laptop && line.event == LinkTransition::Up)
        .count();
    assert_eq!(ups, 1, "the desk's links up to the laptop: {log:#?}");
    let caught_up = logged(&net, "laptop", "desk", LinkTransition::CaughtUp, mark).await;
    assert_eq!(
        caught_up.early_data,
        node::link_log::EarlyData::Accepted,
        "the laptop's own flight: {caught_up:?}"
    );
    let ms = caught_up
        .first_packet_to_catch_up_ms
        .expect("the catch-up timed");
    println!("resumed: caught up {ms} ms after the first packet, one round trip {round_trip} ms");
    assert!(
        u128::from(ms) < 2 * round_trip,
        "within one round trip of the first packet: {ms} ms"
    );
    streams_live(&net, &["laptop"], "worker", "said after the launch").await;
    net.shutdown().await.unwrap();
}

/// A phone comes back on the port its last process listened on, every
/// launch, and is opened and closed again and again: each launch links to
/// the desk within a few seconds, however soon after the last it comes.
/// The desk, which redials the laptop where it last answered, and the
/// laptop's own first flight cross on that one port each time.
#[tokio::test(flavor = "multi_thread")]
async fn relaunch_on_the_same_port_links_every_time() {
    let mut net = linked_through_a_slow_network().await;
    for launch in 1..=6 {
        let mark = relaunch(&mut net, "laptop").await;
        links_soon(&net, "laptop", "desk", launch, mark).await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    net.shutdown().await.unwrap();
}

/// Behind an ordinary router, linked to the desk on a punched path, and
/// closed and opened again and again on the one port it keeps: each launch
/// links within a few seconds.
#[tokio::test(flavor = "multi_thread")]
async fn relaunch_behind_a_router_links_every_time() {
    let mut net =
        behind_routers(net_harness::RouterKind::Ordinary, "said behind the routers").await;
    carried_by(&net, "laptop", "desk", PathKind::Punched).await;
    for launch in 1..=6 {
        let mark = relaunch(&mut net, "laptop").await;
        links_soon(&net, "laptop", "desk", launch, mark).await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    net.shutdown().await.unwrap();
}

/// A phone and a server: the desk listens where anyone can reach it, the
/// laptop sits behind an ordinary router and keeps its one port from
/// launch to launch, and both are on the relay. The app is killed and
/// opened again a dozen times inside a minute, so the desk and the relay
/// each still hold the dead process's link when the next launch comes:
/// every launch links within a few seconds, and the link goes back to the
/// punched path once it is up.
#[tokio::test(flavor = "multi_thread")]
async fn relaunch_after_a_kill_links_every_time() {
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(HostDecl {
            lan: true,
            discovery: false,
            scope: Some("server".to_owned()),
            router: Some(net_harness::RouterKind::Open),
            ..on_the_relay("desk")
        })
        .host_decl(HostDecl {
            lan: true,
            discovery: false,
            scope: Some("phone".to_owned()),
            router: Some(net_harness::RouterKind::Ordinary),
            ..on_the_relay("laptop")
        })
        .agent(worker_saying("said to the phone"));
    let unreachable = relay_tcp_unreachable(&["desk", "laptop"]);
    let closed = unreachable.edge.expect("the relay's TCP closed");
    let options = net_harness::NetOptions {
        edge: Some(std::sync::Arc::new(move |host, edge| {
            closed(host, edge);
            // A killed process's link lasts at the desk past the next few
            // launches, and yet goes well within the wait below for it.
            if host == "desk" {
                edge.liveness = node::LinkLiveness {
                    keep_alive: Duration::from_secs(2),
                    idle_timeout: Duration::from_secs(10),
                };
            }
        })),
        ..net_harness::NetOptions::default()
    };
    let mut net = Net::start_with(topology, options).await.unwrap();
    net.trust("desk", "laptop").await.unwrap();
    net.trust("laptop", "desk").await.unwrap();
    carried_by(&net, "laptop", "desk", PathKind::Punched).await;
    for launch in 1..=12 {
        // Nothing tells the desk or the relay the killed app's links are
        // gone.
        net.kill_daemon("laptop").await.unwrap();
        let mark = net.link_log("laptop").unwrap().len();
        net.restart_daemon("laptop").await.unwrap();
        links_soon(&net, "laptop", "desk", launch, mark).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    carried_by(&net, "laptop", "desk", PathKind::Punched).await;
    // The desk holds a killed process's link until the next launch's
    // replaces it or it times out, and the one path to the laptop carries
    // them all: the dead links going down leave the live one punched. One
    // goes here after the punch, unless every one has gone by now.
    let laptop = host_id(&net, "laptop");
    until("a dead process's link to go down at the desk", || async {
        let log: Vec<_> = net
            .link_log("desk")
            .unwrap()
            .into_iter()
            .filter(|line| line.peer == laptop)
            .collect();
        let count = |event| log.iter().filter(|line| line.event == event).count();
        let held = count(LinkTransition::Up) - count(LinkTransition::Down);
        let last = log
            .iter()
            .rfind(|line| line.event != LinkTransition::CaughtUp);
        match last {
            _ if held == 1 => Ok(()),
            Some(line) if line.event == LinkTransition::Down => Ok(()),
            other => Err(format!("{held} links held, last {other:?}")),
        }
    })
    .await
    .unwrap();
    carried_by(&net, "desk", "laptop", PathKind::Punched).await;
    streams_live(&net, &["laptop"], "worker", "said to the phone").await;
    net.shutdown().await.unwrap();
}

/// The same with the laptop a real daemon process, killed outright: a kill
/// leaves nothing of it running, and its next start dials the relay and
/// the desk where they listen.
#[tokio::test(flavor = "multi_thread")]
async fn relaunch_of_a_killed_process_links_every_time() {
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(HostDecl {
            lan: true,
            discovery: false,
            scope: Some("server".to_owned()),
            router: Some(net_harness::RouterKind::Open),
            ..on_the_relay("desk")
        })
        .host_decl(HostDecl {
            lan: true,
            discovery: false,
            scope: Some("phone".to_owned()),
            process: true,
            router: None,
            ..on_the_relay("laptop")
        })
        .agent(worker_saying("said to the phone"));
    let options = net_harness::NetOptions {
        clock: net_harness::ClockMode::Wall,
        ..relay_tcp_unreachable(&["desk"])
    };
    let mut net = Net::start_with(topology, options).await.unwrap();
    net.add_link("laptop", "desk").await.unwrap();
    for launch in 1..=12 {
        net.kill_daemon("laptop").await.unwrap();
        let mark = net.link_log("laptop").unwrap().len();
        net.restart_daemon("laptop").await.unwrap();
        // The relay's name, localhost, lists an address it does not
        // listen at first: a first flight sent through that attempt goes
        // again through the one kept, rather than waiting out a retransmit
        // (the link socket's tests hold that; a time bound here would
        // measure the machine).
        let up = logged(&net, "laptop", "desk", LinkTransition::Up, mark).await;
        println!("relaunch {launch}: up: {up:?}");
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    net.shutdown().await.unwrap();
}

/// Waits for `host`'s link log, past `mark`, to say its link to `peer` is
/// up, and fails unless it was within a few seconds of the launch.
async fn links_soon(net: &Net, host: &str, peer: &str, launch: u32, mark: usize) {
    links_within(net, host, peer, launch, mark, Duration::from_secs(5)).await;
}

/// Asserts `host`'s link to `peer` comes up, after the line `mark` of its
/// link log, within `within`.
async fn links_within(
    net: &Net,
    host: &str,
    peer: &str,
    launch: u32,
    mark: usize,
    within: Duration,
) {
    let began = std::time::Instant::now();
    let up = logged(net, host, peer, LinkTransition::Up, mark).await;
    let took = began.elapsed();
    println!("relaunch {launch}: up after {took:?}: {up:?}");
    assert!(took < within, "relaunch {launch} took {took:?} to link");
}

/// Waits until the laptop keeps on disk what its next process presents
/// the desk: a ticket to resume with, and an address-validation token so
/// no Retry costs that dial a round trip. The desk sends both once the
/// laptop's Finished reaches it, and a ticket an earlier link left is no
/// sign this link's token has come.
async fn until_the_laptop_keeps_a_ticket_and_a_token_from_the_desk(net: &Net) {
    let laptop = net.host("laptop").unwrap().clone();
    let profile = node::profile_dir(&laptop.data_dir, laptop.profile);
    let desk = host_id(net, "desk").to_string();
    let desk_tickets = profile.join(node::CLIENT_TICKETS_DIR).join(&desk);
    let desk_tokens = profile.join(node::CLIENT_TOKENS_DIR).join(&desk);
    until(
        "the laptop to keep a ticket and a token from the desk",
        || {
            let tickets = tickets_beneath(&desk_tickets);
            let token = std::fs::metadata(&desk_tokens).is_ok_and(|kept| kept.len() > 0);
            async move {
                match (tickets > 0, token) {
                    (true, true) => Ok(()),
                    (false, _) => Err("no ticket on disk".to_owned()),
                    (true, false) => Err("no token on disk".to_owned()),
                }
            }
        },
    )
    .await
    .unwrap();
}

/// How many ticket files are anywhere beneath `dir`.
fn tickets_beneath(dir: &std::path::Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                tickets_beneath(&path)
            } else {
                usize::from(path.extension().is_some_and(|ext| ext == "ticket"))
            }
        })
        .sum()
}

/// The desk loses the tickets it issued while it is down, as a host whose
/// store was wiped does: the laptop's relaunch offers its ticket and its
/// calls as 0-RTT data, the desk can resume nothing and refuses the early
/// data, and the laptop sends the same calls again once the handshake
/// completes. The session is reached as on any launch.
#[tokio::test(flavor = "multi_thread")]
async fn resume_rejected_resends_the_early_calls_after_the_handshake() {
    let mut net = linked_where_the_laptops_dial_wins().await;
    net.stop_daemon("laptop").await.unwrap();
    net.stop_daemon("desk").await.unwrap();
    let desk = net.host("desk").unwrap().clone();
    std::fs::remove_dir_all(
        node::profile_dir(&desk.data_dir, desk.profile).join(node::TICKETS_DIR),
    )
    .unwrap();
    net.restart_daemon("desk").await.unwrap();
    // The laptop comes back on another port, so the desk, redialling it
    // since its own launch, reaches it no sooner than the laptop's first
    // flight reaches the desk.
    let laptop = net.host("laptop").unwrap().clone();
    std::fs::remove_file(
        node::profile_dir(&laptop.data_dir, laptop.profile).join(node::LAN_PORT_FILE),
    )
    .unwrap();
    let mark = net.link_log("laptop").unwrap().len();
    net.restart_daemon("laptop").await.unwrap();

    // The link the first flight brought up, whichever link was up first: one
    // the desk dialled may be, for the moment before the laptop's takes its
    // place.
    let caught_up = logged(&net, "laptop", "desk", LinkTransition::CaughtUp, mark).await;
    assert!(
        !caught_up.resumed,
        "the desk holds no ticket to resume: {caught_up:?}"
    );
    assert_eq!(caught_up.early_data, node::link_log::EarlyData::Rejected);
    let ms = caught_up
        .first_packet_to_catch_up_ms
        .expect("the catch-up timed");
    println!(
        "rejected: the calls went again after the handshake, caught up {ms} ms after the first packet"
    );
    streams_live(&net, &["laptop"], "worker", "said after the launch").await;
    net.shutdown().await.unwrap();
}

/// The desk restarts while the laptop is away, keeping the tickets it
/// issued: the laptop's next launch still resumes with 0-RTT accepted.
#[tokio::test(flavor = "multi_thread")]
async fn resume_after_host_restart_still_resumes() {
    let mut net = linked_where_the_laptops_dial_wins().await;
    net.stop_daemon("laptop").await.unwrap();
    net.stop_daemon("desk").await.unwrap();
    net.restart_daemon("desk").await.unwrap();
    // The laptop comes back on another port, so the desk, redialling it
    // since its own launch, reaches it no sooner than the laptop's first
    // flight reaches the desk.
    let laptop = net.host("laptop").unwrap().clone();
    std::fs::remove_file(
        node::profile_dir(&laptop.data_dir, laptop.profile).join(node::LAN_PORT_FILE),
    )
    .unwrap();
    let mark = net.link_log("laptop").unwrap().len();
    net.restart_daemon("laptop").await.unwrap();

    let caught_up = logged(&net, "laptop", "desk", LinkTransition::CaughtUp, mark).await;
    assert!(caught_up.resumed, "{caught_up:?}");
    assert_eq!(caught_up.early_data, node::link_log::EarlyData::Accepted);
    println!(
        "the desk restarted; the laptop's launch resumed and caught up {:?} ms after the first packet",
        caught_up.first_packet_to_catch_up_ms
    );
    // The desk, dialling the laptop since its own launch, hears it over the
    // resumed link all the same. One that did not would answer nothing until
    // it gave the link's handshake up, ten seconds in.
    let (desk, worker) = (host_id(&net, "desk"), net.agent("worker").unwrap().id);
    tokio::time::timeout(
        Duration::from_secs(5),
        open_session(&edge(&net, "laptop"), desk, worker),
    )
    .await
    .expect("the desk hears the laptop on the resumed link")
    .expect("the desk answers the laptop's call");
    streams_live(&net, &["laptop"], "worker", "said after the launch").await;
    net.shutdown().await.unwrap();
}

/// The desk revokes the laptop while the laptop is away. The laptop still
/// holds a ticket the desk gave it, and its next launch resumes with it:
/// the desk refuses the resumed link with the revocation before serving
/// anything it sent early, and the laptop reads the desk as no longer
/// trusting it. Neither link log holds a link between the two.
#[tokio::test(flavor = "multi_thread")]
async fn revoked_ticket_refused_with_the_revocation() {
    let mut net = linked_through_a_slow_network().await;
    let worker = net.agent("worker").unwrap().id;
    let desk = host_id(&net, "desk");
    net.stop_daemon("laptop").await.unwrap();
    let laptop = net.host("laptop").unwrap().clone();
    let tickets =
        node::profile_dir(&laptop.data_dir, laptop.profile).join(node::CLIENT_TICKETS_DIR);
    assert!(
        std::fs::read_dir(&tickets).unwrap().next().is_some(),
        "the laptop keeps a ticket from the desk"
    );
    net.untrust("desk", "laptop").await.unwrap();
    let (laptop_mark, desk_mark) = (
        net.link_log("laptop").unwrap().len(),
        net.link_log("desk").unwrap().len(),
    );
    net.restart_daemon("laptop").await.unwrap();

    let mut fleet = net.observe_inventory("laptop").await.unwrap();
    row_until(
        &mut fleet,
        desk,
        "the laptop to read the desk as no longer trusting it",
        |row| row.revoked(),
    )
    .await;
    let refused = open_session(&edge(&net, "laptop"), desk, worker)
        .await
        .expect_err("a revoked host opens nothing");
    for (host, peer, mark) in [
        ("laptop", "desk", laptop_mark),
        ("desk", "laptop", desk_mark),
    ] {
        let id = host_id(&net, peer);
        let log = net.link_log(host).unwrap();
        assert!(
            log[mark..].iter().all(|line| line.peer != id),
            "{host}'s link log holds no link to {peer}: {:?}",
            &log[mark..]
        );
    }
    println!(
        "revoked: the laptop's resumed launch was refused with the revocation; it reads the desk \
         as revoked and opens nothing there ({})",
        refused.message()
    );
    net.shutdown().await.unwrap();
}

/// A desk and a laptop on the paid account `ada` with no way to each other
/// but the relay, over UDP, linked through it; the laptop remembers the
/// desk as reached through the relay and holds a session ticket from it,
/// so its next launch can resume. On the driven clock, signed in once
/// `ttl` is the credentials' lifetime.
async fn linked_through_the_relay(ttl: std::time::Duration) -> Net {
    linked_through_the_relay_as(ttl, off_the_relay("desk"), off_the_relay("laptop")).await
}

/// [`linked_through_the_relay`], with the desk and the laptop declared as
/// given.
async fn linked_through_the_relay_as(
    ttl: std::time::Duration,
    desk: HostDecl,
    laptop: HostDecl,
) -> Net {
    let net = Net::start_with(
        Topology::new()
            .relay(&["ada"])
            .host_decl(desk)
            .host_decl(laptop)
            .agent(worker_saying("said through the relay")),
        net_harness::NetOptions {
            clock: net_harness::ClockMode::Driven,
            ..launching_through_the_relay(&["desk", "laptop"])
        },
    )
    .await
    .unwrap();
    net.relay().unwrap().set_credential_ttl(ttl);
    net.sign_in("desk", "ada").await.unwrap();
    net.sign_in("laptop", "ada").await.unwrap();
    pair_through_the_relay(&net).await;
    carried_by(&net, "laptop", "desk", PathKind::RelayUdp).await;
    carried_by(&net, "desk", "laptop", PathKind::RelayUdp).await;
    holds_a_ticket(&net, "laptop", "desk").await;
    net
}

/// Waits until `host` keeps on disk a session ticket `peer` gave it. Only a
/// link `host` dialled brings one, and the link both ends read as carried
/// may be the one `peer` dialled while `host`'s own dial is still on its
/// way; a host stopped before its dial lands relaunches with nothing to
/// resume with.
async fn holds_a_ticket(net: &Net, host: &str, peer: &str) {
    let info = net.host(host).unwrap().clone();
    let tickets = node::profile_dir(&info.data_dir, info.profile)
        .join(node::CLIENT_TICKETS_DIR)
        .join(host_id(net, peer).to_string());
    until(&format!("{host} to keep a ticket from {peer}"), || async {
        let kept = tickets_under(&tickets);
        (kept > 0)
            .then_some(())
            .ok_or_else(|| format!("no ticket under {}", tickets.display()))
    })
    .await
    .unwrap();
}

/// How many tickets lie anywhere under `dir`.
fn tickets_under(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                tickets_under(&path)
            } else {
                usize::from(path.extension().is_some_and(|ext| ext == "ticket"))
            }
        })
        .sum()
}

/// The laptop pairs with the desk through the relay, and so remembers the
/// desk as reached there, and the two link through it.
async fn pair_through_the_relay(net: &Net) {
    pair_by_number(net, "laptop", "desk")
        .await
        .expect("the laptop pairs with the desk through the relay");
    until_via(net, "laptop", "desk", LiveRoute::Relay).await;
}

/// A host on a network of its own behind a strict router, with no listener
/// and no discovery, signed in to nothing yet.
fn off_the_relay(name: &str) -> HostDecl {
    HostDecl {
        name: name.to_owned(),
        router: Some(net_harness::RouterKind::Strict),
        ..HostDecl::default()
    }
}

/// A week, as the account service issues relay credentials.
const WEEK: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);
/// How often a connected host refreshes its relay credential.
const HOUR: std::time::Duration = std::time::Duration::from_secs(3600);

/// A relaunch's first flight leaves through the relay before the relay has
/// admitted the laptop's own link to it: the relay holds those packets and
/// lets them through once it admits the laptop, and the link to the desk
/// resumes through the relay.
#[tokio::test(flavor = "multi_thread")]
async fn hold_buffer_released_on_admission_carries_the_first_flight() {
    let mut net = linked_through_the_relay(WEEK).await;
    let before = net.relay().unwrap().forward_counts();
    let mark = relaunch(&mut net, "laptop").await;

    // The desk redials the laptop as it comes back, so the first link up
    // may be the desk's; the first flight's own line is its catch-up.
    let caught_up = logged(&net, "laptop", "desk", LinkTransition::CaughtUp, mark).await;
    assert_eq!(caught_up.path, PathKind::RelayUdp);
    assert!(caught_up.resumed, "{caught_up:?}");
    let after = net.relay().unwrap().forward_counts();
    println!("the relay's forwarder before the relaunch {before:?}, after {after:?}");
    assert!(after.held > before.held, "the first flight was held");
    assert!(
        after.released > before.released,
        "and let through on admission"
    );
    streams_live(&net, &["laptop"], "worker", "said through the relay").await;
    still_relayed(&net, "laptop", "desk");
    net.shutdown().await.unwrap();
}

/// A relaunch through the relay waits on nothing but the way to the desk
/// and back: the relay reads the laptop's Hello as it arrives, before that
/// link's handshake has finished, and lets the first flight behind it go on.
#[tokio::test(flavor = "multi_thread")]
async fn relaunch_through_the_relay_catches_up_in_one_round_trip() {
    // The gate that slows a host's way to the relay stands where a router
    // would.
    let unrouted = |name| HostDecl {
        router: None,
        ..off_the_relay(name)
    };
    let mut net = linked_through_the_relay_as(WEEK, unrouted("desk"), unrouted("laptop")).await;
    let slow = net_harness::Faults {
        delay: ONE_WAY,
        ..net_harness::Faults::default()
    };
    net.set_net_faults("laptop", slow).unwrap();
    let round_trip = 2 * ONE_WAY.as_millis();
    let mark = relaunch(&mut net, "laptop").await;
    let caught_up = logged(&net, "laptop", "desk", LinkTransition::CaughtUp, mark).await;
    assert_eq!(caught_up.path, PathKind::RelayUdp);
    assert_eq!(
        caught_up.early_data,
        node::link_log::EarlyData::Accepted,
        "the laptop's own flight: {caught_up:?}"
    );
    let ms = caught_up
        .first_packet_to_catch_up_ms
        .expect("the catch-up timed");
    println!(
        "through the relay: caught up {ms} ms after the first packet, one round trip {round_trip} ms"
    );
    assert!(
        u128::from(ms) < 2 * round_trip,
        "within one round trip of the first packet: {ms} ms"
    );
    net.shutdown().await.unwrap();
}

/// The laptop relaunches holding a credential the relay no longer takes,
/// and the account service refuses it a fresh one: the relay never admits
/// its link, so the first flight it held for the desk is dropped, nothing
/// is sent for it to the desk or back to the laptop, and no link between
/// the two comes up.
#[tokio::test(flavor = "multi_thread")]
async fn hold_buffer_bad_token_drops_the_held_packets_unanswered() {
    let mut net = Net::start_with(
        Topology::new()
            .relay(&["ada"])
            .host_decl(on_the_relay("desk"))
            .host_decl(off_the_relay("laptop"))
            .agent(worker_saying("never said")),
        net_harness::NetOptions {
            clock: net_harness::ClockMode::Driven,
            ..launching_through_the_relay(&["desk", "laptop"])
        },
    )
    .await
    .unwrap();
    let relay = net.relay().unwrap();
    // The relay's clock runs nine minutes ahead while the laptop signs in:
    // the credential it keeps lapses at the relay a minute later, while the
    // laptop still reads nine minutes left on it.
    relay.run_ahead(std::time::Duration::from_secs(9 * 60));
    net.sign_in("laptop", "ada").await.unwrap();
    net.relay().unwrap().run_ahead(std::time::Duration::ZERO);
    pair_through_the_relay(&net).await;

    net.stop_daemon("laptop").await.unwrap();
    net.advance(std::time::Duration::from_secs(2 * 60)).unwrap();
    net.relay().unwrap().revoke("ada");
    let before = net.relay().unwrap().forward_counts();
    let (laptop_mark, desk_mark) = (
        net.link_log("laptop").unwrap().len(),
        net.link_log("desk").unwrap().len(),
    );
    net.restart_daemon("laptop").await.unwrap();

    let relay = net.relay().unwrap();
    // The stopped laptop's last packets for the desk may reach the relay
    // after its relay link has closed, and be held too; the desk had its
    // LinkClose already. Everything held is dropped in the end.
    let after = until("the held first flight to be dropped", || async {
        let now = relay.forward_counts();
        (now.held > before.held && now.held == now.released + now.dropped)
            .then_some(now)
            .ok_or_else(|| format!("before {before:?}, now {now:?}"))
    })
    .await
    .unwrap();
    println!("the relay's forwarder before the relaunch {before:?}, after {after:?}");
    assert_eq!(
        after.released, before.released,
        "nothing held was let through"
    );
    assert_eq!(
        after.forwarded, before.forwarded,
        "nothing went to the desk for it"
    );
    // Long enough for a link the relay let through after all to show.
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(relay.forward_counts().forwarded, before.forwarded);
    for (host, peer, mark) in [
        ("laptop", "desk", laptop_mark),
        ("desk", "laptop", desk_mark),
    ] {
        let id = host_id(&net, peer);
        let log = net.link_log(host).unwrap();
        assert!(
            log[mark..].iter().all(|line| line.peer != id),
            "{host}'s link log holds no link to {peer}: {:?}",
            &log[mark..]
        );
    }
    println!(
        "the relay refused the laptop's credential ({:?} presented): its first flight was held and dropped, the link never up",
        relay.presented()
    );
    net.shutdown().await.unwrap();
}

/// The account lapses at the account service while its hosts' week-long
/// credentials still say paid: the relay keeps forwarding until the hourly
/// refresh brings it credentials saying free, then stops and tells both
/// ends, and each link log says the link went down. The lapse is noticed
/// within the hour.
#[tokio::test(flavor = "multi_thread")]
async fn token_lapse_within_hour_is_noticed_at_the_hourly_refresh() {
    let net = linked_through_the_relay(WEEK).await;
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));
    let mut told = [
        ("desk", laptop, edge(&net, "desk").forward_refusals()),
        ("laptop", desk, edge(&net, "laptop").forward_refusals()),
    ];
    // The refresh was armed an hour after the credentials were fetched,
    // which carrying the links through the relay already took; the clock
    // has not moved since. Only the soonest of a core's timers sleeps on
    // the clock, so the hour is shown by crossing it, below.
    net.relay()
        .unwrap()
        .set_tier("ada", node::harness::Tier::Free);
    streams_live(&net, &["laptop"], "worker", "said through the relay").await;
    for (host, _, refusals) in &mut told {
        assert!(
            refusals.try_recv().is_err(),
            "{host} is told nothing before the refresh"
        );
    }
    println!("lapsed at the account service: the relay still forwards on the credentials it holds");

    net.advance(HOUR - std::time::Duration::from_millis(1))
        .unwrap();
    streams_live(&net, &["laptop"], "worker", "said through the relay").await;
    for (host, _, refusals) in &mut told {
        assert!(
            refusals.try_recv().is_err(),
            "{host} is told nothing a moment before the hour"
        );
    }
    net.advance(std::time::Duration::from_millis(1)).unwrap();
    for (host, peer, refusals) in &mut told {
        let refusal = tokio::time::timeout(PATIENCE, refusals.recv())
            .await
            .unwrap_or_else(|_| panic!("{host} is told at the refresh"))
            .unwrap();
        assert_eq!(refusal, (*peer, wire::ForwardRefusal::PaymentRequired));
    }
    for (host, peer) in [("desk", "laptop"), ("laptop", "desk")] {
        let id = host_id(&net, peer);
        until(&format!("{host}'s link to {peer} to go down"), || async {
            let log = net.link_log(host).unwrap();
            log.iter()
                .rev()
                .find(|line| line.peer == id)
                .is_some_and(|line| line.event == LinkTransition::Down)
                .then_some(())
                .ok_or_else(|| format!("{:?}", log.last()))
        })
        .await
        .unwrap();
    }
    println!(
        "an hour on, the refresh presented {:?}: the relay stopped forwarding and both links went down",
        net.relay().unwrap().presented()
    );
    net.shutdown().await.unwrap();
}

/// Two hosts on one paid account, each behind its own imitated router of
/// `kind`, signed in to the relay with nothing else between them: their
/// link comes up through the relay's forwarding, and each learns where
/// the relay sees the other.
async fn behind_routers(kind: net_harness::RouterKind, said: &str) -> Net {
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(on_another_network("desk", kind))
        .host_decl(on_another_network("laptop", kind))
        .agent(worker_saying(said));
    let mut net = Net::start_with(topology, relay_tcp_unreachable(&["desk", "laptop"]))
        .await
        .unwrap();
    net.trust("desk", "laptop").await.unwrap();
    net.trust("laptop", "desk").await.unwrap();
    // The link comes up through the relay; behind ordinary routers it may
    // be punched by the time anyone looks, so read its Up line.
    for (host, peer) in [("laptop", "desk"), ("desk", "laptop")] {
        let id = host_id(&net, peer);
        until(
            &format!("{host}'s link to {peer} up on relay_udp"),
            || async {
                let log = net.link_log(host).unwrap();
                log.iter()
                    .find(|line| line.peer == id && line.event == LinkTransition::Up)
                    .map(|line| line.path)
                    .filter(|path| *path == PathKind::RelayUdp)
                    .map(|_| ())
                    .ok_or_else(|| format!("{log:?}"))
            },
        )
        .await
        .unwrap();
    }
    println!("behind {kind:?} routers: the link came up through the relay");
    net
}

/// A second profile made on a host behind a router has a link socket of
/// its own there, as it has on a real machine: the host's own profile goes
/// on hearing the desk, and the session it is watching streams on. Sharing
/// the one socket, the new profile would take the packets meant for the
/// host, whose link then hears nothing until its idle timeout ends it,
/// half a minute later.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_profile_behind_a_router_leaves_the_hosts_link_hearing() {
    let said = "said past the second profile";
    let net = behind_routers(net_harness::RouterKind::Strict, said).await;
    net.current("laptop", "worker").await.unwrap();
    let mut chat = net.observe("laptop", "worker", 10).await.unwrap();
    chat.observe_until(observe::caught_up, PATIENCE)
        .await
        .unwrap();
    // A socket's arrivals wake whoever read it last. A link just made
    // still wakes the laptop's endpoint for its own reasons, and each time
    // it would take a shared socket back; settled, only arrivals wake it,
    // and a profile made then would keep every one of them.
    tokio::time::sleep(Duration::from_secs(2)).await;
    door(&net, "laptop")
        .await
        .create_profile(wire::CreateProfileRequest {
            label: Some("work".to_owned()),
        })
        .await
        .expect("a second profile on the laptop");
    net.send("worker", "go").await.unwrap();
    // Far less than the idle timeout: a link gone deaf is still up, and
    // would carry the reply only once it had timed out and been made again.
    chat.observe_until(|events| says(events, said), Duration::from_secs(5))
        .await
        .expect("the laptop hears the desk's reply on the link it has");
    net.shutdown().await.unwrap();
}

/// Behind ordinary routers, which keep one public port for everything a
/// host sends and let in what comes from wherever it sent: each host
/// probes the address the relay saw the other at, both routers open, and
/// the link moves off the relay onto the punched path with the session
/// still streaming.
#[tokio::test(flavor = "multi_thread")]
async fn punch_ordinary_routers_move_the_link_onto_a_punched_path() {
    let said = "said over the punched path";
    let net = behind_routers(net_harness::RouterKind::Ordinary, said).await;
    carried_by(&net, "laptop", "desk", PathKind::Punched).await;
    carried_by(&net, "desk", "laptop", PathKind::Punched).await;
    streams_live(&net, &["laptop"], "worker", said).await;
    assert_eq!(
        net.carrying_path("laptop", "desk").unwrap(),
        Some(PathKind::Punched),
        "the session streamed over the punched path"
    );
    net.shutdown().await.unwrap();
}

/// Behind strict routers, which open a public port per destination and let
/// in only what comes back from it: the address the relay saw a host at is
/// a port the host's router opened toward the relay alone, so each host's
/// probes to the other are dropped and the link stays on the relay, still
/// streaming.
#[tokio::test(flavor = "multi_thread")]
async fn punch_strict_routers_keep_the_link_on_the_relay() {
    let said = "said through the relay behind strict routers";
    let net = behind_routers(net_harness::RouterKind::Strict, said).await;
    for (host, peer) in [("laptop", "desk"), ("desk", "laptop")] {
        until(
            &format!("{host} to learn where the relay saw {peer}"),
            || async {
                let observed = observed_addresses(&net, host, peer);
                (!observed.is_empty())
                    .then_some(())
                    .ok_or_else(|| "nothing observed yet".to_owned())
            },
        )
        .await
        .unwrap();
        println!(
            "{host} probes {peer} at the address the relay saw it: {:?}",
            observed_addresses(&net, host, peer)
        );
    }
    // Long enough for every punch to time out the times that drop it.
    tokio::time::sleep(punch_given_up()).await;
    for (host, peer) in [("laptop", "desk"), ("desk", "laptop")] {
        assert_eq!(
            net.carrying_path(host, peer).unwrap(),
            Some(PathKind::RelayUdp),
            "{host}'s link to {peer} stays on the relay"
        );
        assert!(
            !ever_carried_by(&net, host, peer, PathKind::Punched),
            "{host}'s link to {peer} was never punched"
        );
        println!("{host}'s link to {peer} stayed on relay_udp");
    }
    streams_live(&net, &["laptop"], "worker", said).await;
    net.shutdown().await.unwrap();
}

/// Two hosts on one free account on the same network: their link is on the
/// LAN and stays there. Each may still list where the relay saw it while
/// the account paid, but a free account punches to no such address.
#[tokio::test(flavor = "multi_thread")]
async fn punch_free_never_probes_and_the_link_stays_on_the_lan() {
    let said = "said over the LAN on a free account";
    let on_the_lan = |name: &str| HostDecl {
        account: Some("ada".to_owned()),
        ..lan_host(name, "home")
    };
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(on_the_lan("desk"))
        .host_decl(on_the_lan("laptop"))
        .agent(worker_saying(said));
    let mut net = Net::start(topology).await.unwrap();
    net.set_tier("ada", net_harness::TierDecl::Free)
        .await
        .unwrap();
    pair(&net, "laptop", "desk").await;
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    carried_by(&net, "desk", "laptop", PathKind::Lan).await;
    streams_live(&net, &["laptop"], "worker", said).await;

    tokio::time::sleep(punch_given_up()).await;
    for (host, peer) in [("laptop", "desk"), ("desk", "laptop")] {
        assert_eq!(
            net.carrying_path(host, peer).unwrap(),
            Some(PathKind::Lan),
            "{host}'s link to {peer} stays on the LAN"
        );
        assert!(
            !ever_carried_by(&net, host, peer, PathKind::Punched),
            "{host}'s link to {peer} was never punched"
        );
        println!(
            "{host}: link to {peer} on lan throughout, though it lists {:?} as observed",
            observed_addresses(&net, host, peer)
        );
    }
    net.shutdown().await.unwrap();
}

/// A lapse leaves the link on the path it was punched onto: the relay no
/// longer forwards for the account, but the link stays punched while that
/// path answers. Once the link is off it, here because the laptop's daemon
/// restarts, a free account punches no new path, and with no free path
/// between the two routers the link stays down.
#[tokio::test(flavor = "multi_thread")]
async fn punch_lapse_keeps_the_punched_path_until_the_link_leaves_it() {
    let said = "said before the lapse";
    let mut net = behind_routers(net_harness::RouterKind::Ordinary, said).await;
    carried_by(&net, "laptop", "desk", PathKind::Punched).await;
    carried_by(&net, "desk", "laptop", PathKind::Punched).await;
    // A host whose relay link is down as the account lapses learns it only
    // when that link comes back, presenting the paid credential it kept:
    // wait for both so both learn it now.
    for host in ["desk", "laptop"] {
        until(&format!("{host}'s relay link connected"), || async {
            let id = profile(&net, host);
            let seen = door(&net, host)
                .await
                .list_profiles(wire::ListProfilesRequest {})
                .await
                .map_err(|status| status.message().to_owned())?
                .into_inner()
                .profiles
                .into_iter()
                .find(|info| info.id == id);
            seen.as_ref()
                .and_then(wire::Profile::relay_connected)
                .map(|_| ())
                .ok_or_else(|| format!("cloud {:?}", seen.as_ref().map(|info| &info.cloud)))
        })
        .await
        .unwrap();
    }
    // Both hosts' relay links are on the free plan once this returns.
    let lapsed = net
        .set_tier("ada", net_harness::TierDecl::Free)
        .await
        .unwrap();
    println!("{lapsed:?}");
    let punched_both_ways = || async {
        [("laptop", "desk"), ("desk", "laptop")]
            .into_iter()
            .all(|(host, peer)| net.carrying_path(host, peer).unwrap() == Some(PathKind::Punched))
    };
    // Past two probe intervals, each answered on the punched path.
    net_harness::holds_for(
        "the link punched both ways after the lapse",
        std::time::Duration::from_secs(12),
        punched_both_ways,
    )
    .await
    .unwrap();
    println!("both links still punched 12 s after the lapse");

    net.stop_daemon("laptop").await.unwrap();
    // The laptop's goodbye reaches the desk on its own time: the window
    // below opens once the desk has let the stopped laptop's link go.
    until("the desk to let the stopped laptop's link go", || async {
        match net.carrying_path("desk", "laptop") {
            Ok(None) => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await
    .unwrap();
    net.restart_daemon("laptop").await.unwrap();
    let never_punched_again = || async {
        [("laptop", "desk"), ("desk", "laptop")]
            .into_iter()
            .all(|(host, peer)| net.carrying_path(host, peer).unwrap() != Some(PathKind::Punched))
    };
    net_harness::holds_for(
        "no punched link once the laptop restarts on the free plan",
        punch_given_up(),
        never_punched_again,
    )
    .await
    .unwrap();
    net.shutdown().await.unwrap();
}

/// A host on a network of its own, behind a router of `kind` from its
/// first start, so the relay sees it at the router's public port alone.
fn on_another_network(name: &str, kind: net_harness::RouterKind) -> HostDecl {
    HostDecl {
        router: Some(kind),
        ..on_the_relay(name)
    }
}

/// Two paid hosts linked through the relay, each declared on a network of
/// its own behind a router of `kind`, with nothing else between them.
async fn linked_from_other_networks(kind: net_harness::RouterKind) -> Net {
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(on_another_network("desk", kind))
        .host_decl(on_another_network("laptop", kind));
    let mut net = Net::start(topology).await.unwrap();
    net.trust("desk", "laptop").await.unwrap();
    net.trust("laptop", "desk").await.unwrap();
    until_via(&net, "laptop", "desk", LiveRoute::Relay).await;
    for (host, peer) in [("laptop", "desk"), ("desk", "laptop")] {
        until(&format!("{host}'s link to {peer} up"), || async {
            net.carrying_path(host, peer)
                .unwrap()
                .map(|_| ())
                .ok_or_else(|| "no link yet".to_owned())
        })
        .await
        .unwrap();
    }
    net
}

/// Hosts the topology puts on other networks behind strict routers are
/// reached through the relay alone: the relay sees each at a port its
/// router opened toward the relay, no punch or LAN dial gets through, and
/// each end's link stays on the relay's UDP forwarding from coming up to
/// well after every punch has given up.
#[tokio::test(flavor = "multi_thread")]
async fn another_network_strict_routers_keep_the_link_on_the_relay() {
    let net = linked_from_other_networks(net_harness::RouterKind::Strict).await;
    tokio::time::sleep(punch_given_up()).await;
    for (host, peer) in [("laptop", "desk"), ("desk", "laptop")] {
        assert_eq!(
            net.carrying_path(host, peer).unwrap(),
            Some(PathKind::RelayUdp),
            "{host}'s link to {peer} stays on the relay"
        );
        for path in [PathKind::Punched, PathKind::Lan] {
            assert!(
                !ever_carried_by(&net, host, peer, path),
                "{host}'s link to {peer} was never carried by {path:?}"
            );
        }
        println!("{host}'s link to {peer} stayed on relay_udp");
    }
    net.shutdown().await.unwrap();
}

/// The same declaration with ordinary routers, which let in what comes from
/// wherever a host sent: the hosts are on other networks a punch crosses,
/// and each end's link moves off the relay onto the punched path.
#[tokio::test(flavor = "multi_thread")]
async fn another_network_ordinary_routers_let_the_link_punch() {
    let net = linked_from_other_networks(net_harness::RouterKind::Ordinary).await;
    carried_by(&net, "laptop", "desk", PathKind::Punched).await;
    carried_by(&net, "desk", "laptop", PathKind::Punched).await;
    for (host, peer) in [("laptop", "desk"), ("desk", "laptop")] {
        assert!(
            !ever_carried_by(&net, host, peer, PathKind::Lan),
            "{host}'s link to {peer} was never carried by the LAN"
        );
    }
    net.shutdown().await.unwrap();
}

/// Long enough for the relay to tell each host where it sees it (it looks
/// every 2 s), for that to reach the peer, and for every probe on a path
/// that drops them to time out the three times that give it up (2 s each).
fn punch_given_up() -> std::time::Duration {
    std::time::Duration::from_secs(10)
}

/// Whether `host`'s link log ever named `path` carrying its link to `peer`.
fn ever_carried_by(net: &Net, host: &str, peer: &str, path: PathKind) -> bool {
    let peer = host_id(net, peer);
    net.link_log(host)
        .unwrap()
        .iter()
        .any(|line| line.peer == peer && line.path == path && line.event != LinkTransition::Down)
}

/// The addresses `host` keeps for `peer` that the relay saw `peer` at, as
/// its store lists them.
fn observed_addresses(net: &Net, host: &str, peer: &str) -> Vec<String> {
    let info = net.host(host).unwrap();
    let path = node::profile_dir(&info.data_dir, info.profile).join(node::STORE);
    let peer = host_id(net, peer);
    let listed: serde_json::Value = store::Sqlite::open(&path, [0; 16])
        .ok()
        .and_then(|store| store.trusted_hosts().ok())
        .into_iter()
        .flatten()
        .find(|row| row.host_id == peer.as_bytes())
        .and_then(|row| serde_json::from_str(&row.listed).ok())
        .unwrap_or_default();
    listed
        .as_array()
        .into_iter()
        .flatten()
        .filter(|address| address["source"] == "observed")
        .filter_map(|address| address["addr"].as_str().map(str::to_owned))
        .collect()
}

/// An agent on the desk that says one line after each named gate opens:
/// a session whose items the story releases one step at a time.
fn worker_gated(lines: &[(&str, &str)]) -> AgentDecl {
    let mut steps = Vec::new();
    for (gate, said) in lines {
        steps.push(Step::WaitFor {
            path: (*gate).into(),
        });
        steps.push(Step::Text {
            chunks: vec![(*said).to_owned()],
        });
    }
    steps.push(Step::TurnEnd);
    AgentDecl::new("worker", "desk")
        .prompt("Keep me posted.")
        .steps(steps)
}

/// Opens `gate` and waits until `chat` reads `said`.
async fn released(net: &Net, chat: &mut net_harness::Observer, gate: &str, said: &str) {
    net.open_gate(gate).unwrap();
    chat.observe_until(|events| says(events, said), PATIENCE)
        .await
        .unwrap();
    println!("the laptop's open subscription read {said:?}");
}

/// The subscription `chat` held throughout read every line once, in order,
/// with one opening and no reset, lag or detach, and `host`'s link to
/// `peer` came up once and never went down: the link moved, it was not
/// replaced.
fn no_gap(net: &Net, chat: &mut net_harness::Observer, host: &str, peer: &str, lines: &[&str]) {
    let marks = observe::marks(chat.events());
    let openings = marks
        .iter()
        .filter(|mark| matches!(mark, observe::Mark::Opening(_)))
        .count();
    assert_eq!(openings, 1, "one subscription throughout: {marks:?}");
    assert!(
        !marks.iter().any(|mark| matches!(
            mark,
            observe::Mark::Reset | observe::Mark::Lagged | observe::Mark::Detached
        )),
        "no reset, lag or detach: {marks:?}"
    );
    let read: Vec<&str> = chat
        .events()
        .iter()
        .filter_map(|event| match &event.of {
            Some(wire::session_event::Of::Item(item)) if lines.contains(&item.text.as_str()) => {
                Some(item.text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(read, lines, "every line once, in order");
    let id = host_id(net, peer);
    let log: Vec<_> = net
        .link_log(host)
        .unwrap()
        .into_iter()
        .filter(|line| line.peer == id)
        .collect();
    let ups = log
        .iter()
        .filter(|line| line.event == LinkTransition::Up)
        .count();
    assert_eq!(ups, 1, "{host}'s link to {peer} came up once: {log:?}");
    assert!(
        !log.iter().any(|line| line.event == LinkTransition::Down),
        "{host}'s link to {peer} never went down: {log:?}"
    );
    println!(
        "{host}'s link to {peer}, by its link log: {:?}",
        log.iter()
            .map(|line| format!("{:?} {}", line.event, line.path))
            .collect::<Vec<_>>()
    );
}

/// Two paid hosts on one network, also signed in to the relay: the laptop
/// holds the desk's session open while the network between them is cut,
/// so the link moves onto the relay, and restored, so it moves back. The
/// cut lasts long enough for many probes on the LAN address to go
/// unanswered, and the link still comes back. The one subscription reads
/// every line said on each path with no reset, resubscribe or gap, and the
/// link never goes down.
#[tokio::test(flavor = "multi_thread")]
async fn path_change_lan_relay_lan_keeps_the_subscription_open() {
    let lines = [
        "said on the LAN",
        "said on the relay",
        "said back on the LAN",
    ];
    let mut net = Net::start_with(
        Topology::new()
            .relay(&["ada"])
            .host_decl(lan_host("desk", "home"))
            .host_decl(lan_host("laptop", "home"))
            .agent(worker_gated(&[
                ("lan", lines[0]),
                ("relay", lines[1]),
                ("back", lines[2]),
            ])),
        net_harness::NetOptions {
            gated_lan: true,
            ..relay_tcp_unreachable(&["desk", "laptop"])
        },
    )
    .await
    .unwrap();
    pair(&net, "laptop", "desk").await;
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    carried_by(&net, "desk", "laptop", PathKind::Lan).await;
    // Signed in once linked, so the relay's forwarding is a second path
    // to the link the LAN already carries rather than a link of its own.
    net.sign_in("desk", "ada").await.unwrap();
    net.sign_in("laptop", "ada").await.unwrap();
    net.current("laptop", "worker").await.unwrap();
    let mut chat = net.observe("laptop", "worker", 10).await.unwrap();
    chat.observe_until(observe::caught_up, PATIENCE)
        .await
        .unwrap();
    released(&net, &mut chat, "lan", lines[0]).await;

    net.sever_link("desk", "laptop").unwrap();
    let severed = std::time::Instant::now();
    carried_by(&net, "laptop", "desk", PathKind::RelayUdp).await;
    carried_by(&net, "desk", "laptop", PathKind::RelayUdp).await;
    released(&net, &mut chat, "relay", lines[1]).await;

    // A LAN probe goes every 5 s and times out after 2, so in 20 s four in
    // a row go unanswered: an outage, not a lost packet.
    tokio::time::sleep(LONG_OUTAGE.saturating_sub(severed.elapsed())).await;
    println!(
        "the LAN between them cut for {} ms",
        severed.elapsed().as_millis()
    );
    net.restore_link("desk", "laptop").await.unwrap();
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    carried_by(&net, "desk", "laptop", PathKind::Lan).await;
    released(&net, &mut chat, "back", lines[2]).await;

    no_gap(&net, &mut chat, "laptop", "desk", &lines);
    no_gap(&net, &mut chat, "desk", "laptop", &lines);
    net.shutdown().await.unwrap();
}

/// A laptop away from home reaches its desk over SSH alone, and comes home:
/// the desk is announced on the network it is on now. The link moves there,
/// the session the laptop holds open reads on with no gap, and the link
/// never goes down.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[tokio::test(flavor = "multi_thread")]
async fn path_change_ssh_lan_keeps_the_subscription_open() {
    let lines = ["said over SSH", "said on the LAN"];
    let mut net = Net::start(
        Topology::new()
            .host_decl(lan_host("desk", "home"))
            .host_decl(lan_host("laptop", "home"))
            .agent(worker_gated(&[("ssh", lines[0]), ("lan", lines[1])])),
    )
    .await
    .unwrap();
    for host in ["desk", "laptop"] {
        net.discovery().withdraw_host(host_id(&net, host));
    }
    until("each to have lost sight of the other", || async {
        let seen = ["desk", "laptop"].map(|host| edge(&net, host).candidates().len());
        (seen == [0, 0])
            .then_some(())
            .ok_or_else(|| format!("{seen:?}"))
    })
    .await
    .unwrap();
    net.trust("desk", "laptop").await.unwrap();
    trust_over_ssh(&net, "laptop", "desk").await;
    carried_by(&net, "laptop", "desk", PathKind::Ssh).await;
    carried_by(&net, "desk", "laptop", PathKind::Ssh).await;
    net.current("laptop", "worker").await.unwrap();
    let mut chat = net.observe("laptop", "worker", 10).await.unwrap();
    chat.observe_until(observe::caught_up, PATIENCE)
        .await
        .unwrap();
    released(&net, &mut chat, "ssh", lines[0]).await;

    net.discovery().announce(Advertisement {
        host_id: host_id(&net, "desk"),
        name: "desk".to_owned(),
        addrs: vec![edge(&net, "desk").lan_addr().unwrap()],
        scope: "home".to_owned(),
        platform: wire::Platform::here(),
    });
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    // The desk moves as it hears from the laptop there.
    released(&net, &mut chat, "lan", lines[1]).await;
    carried_by(&net, "desk", "laptop", PathKind::Lan).await;
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;

    no_gap(&net, &mut chat, "laptop", "desk", &lines);
    no_gap(&net, &mut chat, "desk", "laptop", &lines);
    net.shutdown().await.unwrap();
}

/// A desk and a laptop linked on the LAN, both on the relay, lose every
/// path at once: the LAN between them is cut and the laptop's way to the
/// relay drops UDP, until both read the other offline. Once the laptop
/// reaches the relay again, the two link through it, though the LAN their
/// last link used is still cut: a dial through the relay never goes out on
/// a gone link's path.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_lost_on_every_path_comes_back_through_the_relay_not_its_dead_path() {
    let mut net = Net::start_with(
        Topology::new()
            .relay(&["ada"])
            .host_decl(lan_host("desk", "home"))
            .host_decl(lan_host("laptop", "home"))
            .agent(worker_saying("said through the relay")),
        net_harness::NetOptions {
            gated_lan: true,
            ..relay_tcp_unreachable(&["desk", "laptop"])
        },
    )
    .await
    .unwrap();
    pair(&net, "laptop", "desk").await;
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    net.sign_in("desk", "ada").await.unwrap();
    net.sign_in("laptop", "ada").await.unwrap();
    one_relay_link_each(&net, &["desk", "laptop"]).await;

    net.sever_link("desk", "laptop").unwrap();
    net.block_udp("laptop", true).unwrap();
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));
    tokio::time::timeout(Duration::from_secs(120), async {
        while edge(&net, "laptop").via(desk).await != LiveRoute::Offline
            || edge(&net, "desk").via(laptop).await != LiveRoute::Offline
        {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("each reads the other offline once every path is gone");
    println!("every path between the desk and the laptop gone");

    net.block_udp("laptop", false).unwrap();
    let back = std::time::Instant::now();
    until_via(&net, "laptop", "desk", LiveRoute::Relay).await;
    println!(
        "linked through the relay {} ms after the laptop reached it again",
        back.elapsed().as_millis()
    );
    streams_live(&net, &["laptop"], "worker", "said through the relay").await;
    still_relayed(&net, "laptop", "desk");
    net.shutdown().await.unwrap();
}

/// A host's network changes under it mid-stream, as a phone's does leaving
/// Wi-Fi: its socket is bound afresh, its path machines are told, and the
/// link carries on from the new address with the subscription reading
/// every line, no gap, and the link never down.
#[tokio::test(flavor = "multi_thread")]
async fn path_change_phone_network_keeps_the_subscription_open() {
    let lines = ["said before the change", "said after the change"];
    let mut net = Net::start(
        Topology::new()
            .host_decl(lan_host("desk", "home"))
            .host_decl(lan_host("laptop", "home"))
            .agent(worker_gated(&[("before", lines[0]), ("after", lines[1])])),
    )
    .await
    .unwrap();
    pair(&net, "laptop", "desk").await;
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    carried_by(&net, "desk", "laptop", PathKind::Lan).await;
    net.current("laptop", "worker").await.unwrap();
    let mut chat = net.observe("laptop", "worker", 10).await.unwrap();
    chat.observe_until(observe::caught_up, PATIENCE)
        .await
        .unwrap();
    released(&net, &mut chat, "before", lines[0]).await;

    let moved = net.change_network("laptop").unwrap();
    println!("{moved:?}");
    let rebinds = net_harness::link_log::rebinds(host_id(&net, "laptop"));
    println!("the laptop's rebind lines: {rebinds:?}");
    released(&net, &mut chat, "after", lines[1]).await;
    carried_by(&net, "laptop", "desk", PathKind::Lan).await;
    carried_by(&net, "desk", "laptop", PathKind::Lan).await;

    no_gap(&net, &mut chat, "laptop", "desk", &lines);
    no_gap(&net, &mut chat, "desk", "laptop", &lines);
    net.shutdown().await.unwrap();
}
