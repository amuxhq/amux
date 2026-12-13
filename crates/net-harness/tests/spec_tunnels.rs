//! Tunnels across devices, under the `tunnels/1` experiment, with real
//! daemons on a loopback link. A person on the laptop opens TCP connections
//! to ports on the desk's loopback through the link; the desk decides what
//! means itself, refuses agents, and says it answers on its own inventory
//! entry. Test hosts share this machine's loopback, so a server here is
//! reachable from both; each test reads what the desk was asked to open.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use client::tunnels::{Connection, PumpError, Tunnels};
use net_harness::{AgentDecl, HostDecl, Net, NetOptions, Topology, until};
use node::Launch;
use node::harness::LiveRoute;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use wire::ErrorCode;

use crate::support::*;

/// The desk runs the experiment while `on` holds, read at each start; the
/// laptop never does. Workspaces run on both.
fn options(on: Arc<AtomicBool>) -> NetOptions {
    NetOptions {
        launch: Some(Arc::new(move |host: &str, launch: &mut Launch| {
            let mut enabled = vec![&settings::experiments::WORKSPACES];
            if host == "desk" && on.load(Ordering::SeqCst) {
                enabled.push(&settings::experiments::TUNNELS);
            }
            launch.experiments = settings::experiments::Enabled::of(&enabled);
        })),
        ..NetOptions::default()
    }
}

fn linked() -> Topology {
    Topology::new()
        .host_decl(HostDecl {
            name: "desk".to_owned(),
            repositories: vec!["site".to_owned()],
            files: [("site/README.md".to_owned(), "# The site\n".to_owned())].into(),
            ..HostDecl::default()
        })
        .host("laptop")
        .link("desk", "laptop")
}

/// The desk and the laptop, linked directly, the desk running tunnels.
async fn start() -> Net {
    let net = Net::start_with(linked(), options(Arc::new(AtomicBool::new(true))))
        .await
        .unwrap();
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    net
}

/// Tunnels from the person on `from` to the device `to`.
async fn tunnels(net: &Net, from: &str, to: &str) -> Tunnels {
    let person = net.person(from).await.unwrap();
    person.tunnels(host_id(net, to).as_bytes()).unwrap()
}

/// What a connect was refused with.
async fn refused(tunnels: &Tunnels, host: &str, port: u16) -> client::RpcError {
    match tunnels.connect(host, port).await {
        Ok(_) => panic!("{host}:{port} opened"),
        Err(error) => error,
    }
}

/// A port nothing listens on.
fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// Pumps `connection` against one end of an in-memory pipe and hands back
/// the other: the test reads and writes as the person's program would.
fn piped(
    connection: Connection,
) -> (
    tokio::io::DuplexStream,
    tokio::task::JoinHandle<Result<(), PumpError>>,
) {
    let (mine, theirs) = tokio::io::duplex(256 * 1024);
    (mine, tokio::spawn(connection.pump(theirs)))
}

#[tokio::test(flavor = "multi_thread")]
async fn bytes_cross_both_ways_and_each_side_finishes_on_its_own() {
    let net = start().await;
    let tunnels = tunnels(&net, "laptop", "desk").await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    // The opener finishes first: the server reads to the end, then answers
    // what it read, and the connection ends in order.
    let server = tokio::spawn(async move {
        let (mut accepted, _) = listener.accept().await.unwrap();
        let mut asked = Vec::new();
        accepted.read_to_end(&mut asked).await.unwrap();
        accepted
            .write_all(format!("read {} bytes", asked.len()).as_bytes())
            .await
            .unwrap();
        accepted.shutdown().await.unwrap();
        (asked, listener)
    });
    let (mut mine, pumped) = piped(tunnels.connect("localhost", port).await.unwrap());
    let sent: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();
    mine.write_all(&sent).await.unwrap();
    mine.shutdown().await.unwrap();
    let mut answer = String::new();
    mine.read_to_string(&mut answer).await.unwrap();
    assert_eq!(answer, "read 300000 bytes");
    pumped.await.unwrap().expect("ended in order");
    let (asked, listener) = server.await.unwrap();
    assert_eq!(asked, sent);

    // The target finishes first: it greets and shuts its side, and still
    // reads what the opener sends after.
    let server = tokio::spawn(async move {
        let (mut accepted, _) = listener.accept().await.unwrap();
        accepted.write_all(b"hello").await.unwrap();
        accepted.shutdown().await.unwrap();
        let mut asked = Vec::new();
        accepted.read_to_end(&mut asked).await.unwrap();
        asked
    });
    let (mut mine, pumped) = piped(
        tunnels
            .connect("eager-beaver-x7q2.localhost", port)
            .await
            .unwrap(),
    );
    let mut greeting = Vec::new();
    mine.read_to_end(&mut greeting).await.unwrap();
    assert_eq!(greeting, b"hello");
    mine.write_all(b"after your end").await.unwrap();
    mine.shutdown().await.unwrap();
    pumped.await.unwrap().expect("ended in order");
    assert_eq!(server.await.unwrap(), b"after your end");
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_on_either_side_resets_the_other() {
    let net = start().await;
    let tunnels = tunnels(&net, "laptop", "desk").await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    // The target resets once the opener's first bytes reached it, so the
    // device's connect has finished: the opener's pump ends ABORTED.
    let server = tokio::spawn(async move {
        let (mut accepted, _) = listener.accept().await.unwrap();
        let mut first = [0u8; 1];
        accepted.read_exact(&mut first).await.unwrap();
        accepted.set_zero_linger().unwrap();
        drop(accepted);
        listener
    });
    let (mut mine, pumped) = piped(tunnels.connect("127.0.0.1", port).await.unwrap());
    mine.write_all(b"x").await.unwrap();
    drop(server.await.unwrap());
    match pumped.await.unwrap() {
        Err(PumpError::Device(error)) => assert_eq!(error.code(), Some(ErrorCode::Aborted)),
        other => panic!("{other:?}"),
    }

    // The opener lets go mid-stream: the target's connection is reset, not
    // finished in order.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut accepted, _) = listener.accept().await.unwrap();
        let mut buffer = [0u8; 4096];
        loop {
            match accepted.read(&mut buffer).await {
                Ok(0) => return "finished",
                Ok(_) => {}
                Err(_) => return "reset",
            }
        }
    });
    let (mut mine, pumped) = piped(tunnels.connect("127.0.0.1", port).await.unwrap());
    mine.write_all(b"half a request").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    pumped.abort();
    drop(mine);
    assert_eq!(server.await.unwrap(), "reset");
    net.shutdown().await.unwrap();
}

/// What a forwarded TCP client reads when its server's connection ends: the
/// bytes it had, and whether the end was in order. A browser takes a body
/// that ends with its connection for a whole one, so one cut short must
/// reach it as a reset.
async fn read_through_a_forward(cut_short: bool) -> (Vec<u8>, bool) {
    let net = start().await;
    let tunnels = tunnels(&net, "laptop", "desk").await;
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    let (read, has_read) = tokio::sync::oneshot::channel::<()>();
    let serving = tokio::spawn(async move {
        let (mut accepted, _) = server.accept().await.unwrap();
        accepted.write_all(b"half a body").await.unwrap();
        has_read.await.unwrap();
        if cut_short {
            accepted.set_zero_linger().unwrap();
        }
    });
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = local.local_addr().unwrap();
    let forwarding = tokio::spawn(client::tunnels::forward(
        local,
        tunnels,
        "localhost".to_owned(),
        port,
        client::tunnels::Watch::new(Arc::new(|_| {})),
    ));
    let mut browser = tokio::net::TcpStream::connect(at).await.unwrap();
    let mut body = vec![0u8; b"half a body".len()];
    browser.read_exact(&mut body).await.unwrap();
    read.send(()).unwrap();
    let ended = browser.read(&mut [0u8; 1]).await;
    serving.await.unwrap();
    forwarding.abort();
    net.shutdown().await.unwrap();
    (body, matches!(ended, Ok(0)))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_cut_short_reaches_the_reader_as_a_reset_not_an_end() {
    assert_eq!(
        read_through_a_forward(true).await,
        (b"half a body".to_vec(), false)
    );
    assert_eq!(
        read_through_a_forward(false).await,
        (b"half a body".to_vec(), true)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desk_refuses_what_is_not_itself_and_says_when_nothing_listens() {
    let net = start().await;
    let tunnels = tunnels(&net, "laptop", "desk").await;
    let port = closed_port();
    let nothing = refused(&tunnels, "localhost", port).await;
    assert_eq!(
        nothing.code(),
        Some(ErrorCode::FailedPrecondition),
        "{nothing}"
    );
    assert!(
        nothing.to_string().contains("nothing is listening"),
        "{nothing}"
    );
    for elsewhere in ["example.com", "10.0.0.1", "0.0.0.0"] {
        let refusal = refused(&tunnels, elsewhere, 80).await;
        assert_eq!(
            refusal.code(),
            Some(ErrorCode::PermissionDenied),
            "{elsewhere}: {refusal}"
        );
    }
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_are_refused_wherever_they_call_from() {
    let topology = linked().agent(
        AgentDecl::new("helper", "laptop")
            .prompt("Wait here.")
            .steps(vec![
                text("Waiting."),
                provider_fakes::script::Step::TurnEnd,
            ]),
    );
    let net = Net::start_with(topology, options(Arc::new(AtomicBool::new(true))))
        .await
        .unwrap();
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    net.settle("helper").await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let agent = net.tools("helper").await.unwrap();
    let carried = agent.tunnels(host_id(&net, "desk").as_bytes()).unwrap();
    let refusal = refused(&carried, "localhost", port).await;
    assert_eq!(
        refusal.code(),
        Some(ErrorCode::PermissionDenied),
        "{refusal}"
    );
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_entry_says_tunnels_while_the_switch_is_on_and_off_says_unimplemented() {
    let on = Arc::new(AtomicBool::new(true));
    let mut net = Net::start_with(linked(), options(on.clone()))
        .await
        .unwrap();
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    let desk = host_id(&net, "desk");
    let says = |net: &Net| {
        net.runtime("laptop")
            .unwrap()
            .host_entry_of(node::HostId::from_bytes(*desk.as_bytes()))
            .is_some_and(|entry| entry.answers_tunnels())
    };
    until("the laptop to read the desk's tunnels entry", || async {
        if says(&net) {
            Ok(())
        } else {
            Err("not yet".to_owned())
        }
    })
    .await
    .unwrap();
    assert!(
        !net.runtime("laptop")
            .unwrap()
            .host_entry()
            .answers_tunnels(),
        "the laptop does not run the experiment"
    );

    on.store(false, Ordering::SeqCst);
    net.stop_daemon("desk").await.unwrap();
    net.restart_daemon("desk").await.unwrap();
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    until("the laptop to read the entry cleared", || async {
        if says(&net) {
            Err("still there".to_owned())
        } else {
            Ok(())
        }
    })
    .await
    .unwrap();
    let tunnels = tunnels(&net, "laptop", "desk").await;
    let asked = Instant::now();
    let off = refused(&tunnels, "localhost", closed_port()).await;
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "answered at once, not timed out"
    );
    assert_eq!(off.code(), Some(ErrorCode::Unimplemented), "{off}");
    drop(tunnels);
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tunnel_through_the_relay_needs_a_paid_plan() {
    let relay_host = |name: &str| HostDecl {
        name: name.to_owned(),
        account: Some("ada".to_owned()),
        router: Some(net_harness::RouterKind::Strict),
        ..HostDecl::default()
    };
    let topology = Topology::new()
        .relay(&["ada"])
        .host_decl(relay_host("desk"))
        .host_decl(relay_host("laptop"));
    let mut net = Net::start_with(topology, options(Arc::new(AtomicBool::new(true))))
        .await
        .unwrap();
    net.trust("laptop", "desk").await.unwrap();
    net.trust("desk", "laptop").await.unwrap();
    until_via(&net, "laptop", "desk", LiveRoute::Relay).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut accepted, _) = listener.accept().await.unwrap();
        accepted.write_all(b"through the relay").await.unwrap();
        accepted.shutdown().await.unwrap();
    });
    let tunnels = tunnels(&net, "laptop", "desk").await;
    // The laptop trusted the desk first and was refused by it once, so it
    // holds the desk as having revoked it until a channel the desk answers
    // takes that back: the route can be live a moment before a channel
    // opens on it.
    let connection = until("the tunnel to open", || async {
        tunnels
            .connect("localhost", port)
            .await
            .map_err(|error| error.to_string())
    })
    .await
    .unwrap();
    let (mut mine, _pumped) = piped(connection);
    let mut said = String::new();
    mine.read_to_string(&mut said).await.unwrap();
    assert_eq!(said, "through the relay");
    server.await.unwrap();

    net.set_tier("ada", net_harness::TierDecl::Free)
        .await
        .unwrap();
    until("the tunnel to name the lapse", || async {
        match tunnels.connect("localhost", closed_port()).await {
            Err(error) if error.reason() == Some(wire::ErrorReason::PaymentRequired) => Ok(()),
            other => Err(format!("{:?}", other.err())),
        }
    })
    .await
    .unwrap();
    net.shutdown().await.unwrap();
}

/// A server whose every connection answers each line with the same line:
/// a small request's round trip.
async fn echo_lines() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut accepted, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut buffer = [0u8; 1024];
                while let Ok(read) = accepted.read(&mut buffer).await {
                    if read == 0 || accepted.write_all(&buffer[..read]).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

/// One small request and its answer on a fresh tunnel connection.
async fn round_trip(tunnels: &Tunnels, port: u16) {
    let (mut mine, _pumped) = piped(tunnels.connect("localhost", port).await.unwrap());
    mine.write_all(b"ping\n").await.unwrap();
    let mut answer = [0u8; 5];
    mine.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"ping\n");
}

/// Enough unread connections that their stream windows, at the defaults,
/// would fill any shared connection window several times over.
const STALLED: usize = 6;

/// Bytes each stalled connection has waiting: far past its windows.
const FLOOD: usize = 16 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread")]
async fn connections_nobody_reads_hold_up_no_other_connection_or_call() {
    let net = start().await;
    let tunnels = tunnels(&net, "laptop", "desk").await;
    let echo = echo_lines().await;

    // Downloads nobody reads: the server writes far more than any window
    // and the laptop's side never reads a byte of it.
    let flood = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let flood_port = flood.local_addr().unwrap().port();
    let written = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counting = written.clone();
    tokio::spawn(async move {
        loop {
            let (mut accepted, _) = flood.accept().await.unwrap();
            let counting = counting.clone();
            tokio::spawn(async move {
                let chunk = vec![7u8; 64 * 1024];
                let mut sent = 0;
                while sent < FLOOD && accepted.write_all(&chunk).await.is_ok() {
                    sent += chunk.len();
                }
                if sent >= FLOOD {
                    counting.fetch_add(1, Ordering::SeqCst);
                }
                std::future::pending::<()>().await;
            });
        }
    });
    let mut unread = Vec::new();
    for _ in 0..STALLED {
        unread.push(tunnels.connect("localhost", flood_port).await.unwrap());
    }

    // Uploads nobody reads: the server accepts and never reads, while the
    // laptop's side writes far more than any window.
    let sink = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sink_port = sink.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            let (accepted, _) = sink.accept().await.unwrap();
            held.push(accepted);
        }
    });
    let mut uploads = Vec::new();
    for _ in 0..STALLED {
        let (mut mine, pumped) = piped(tunnels.connect("localhost", sink_port).await.unwrap());
        uploads.push(tokio::spawn(async move {
            let chunk = vec![9u8; 64 * 1024];
            let mut sent = 0;
            while sent < FLOOD && mine.write_all(&chunk).await.is_ok() {
                sent += chunk.len();
            }
            (sent, pumped)
        }));
    }
    // Give both floods time to fill every window they can.
    tokio::time::sleep(Duration::from_secs(2)).await;

    // Another connection's round trips, and an ordinary call, all finish
    // while every flood is still stuck.
    // Bounded only so a frozen link fails rather than hangs: what is
    // asserted is that they finish while the floods have not.
    let frozen = "held up behind connections nobody reads";
    for _ in 0..5 {
        tokio::time::timeout(net_harness::PATIENCE, round_trip(&tunnels, echo))
            .await
            .expect(frozen);
    }
    let person = net.person("laptop").await.unwrap();
    let file = net.host("desk").unwrap().work.join("notes.md");
    std::fs::write(&file, "on the desk").unwrap();
    let mut files = wire::file_service_client(person_channel(&net, "laptop", "desk").await);
    let read = async {
        let request = wire::ReadFileRequest {
            path: file.to_string_lossy().into_owned(),
        };
        let mut answer = files.read_file(request).await.unwrap().into_inner();
        let mut bytes = Vec::new();
        while let Some(part) = answer.message().await.unwrap() {
            if let Some(wire::read_file_response::Part::Bytes(more)) = part.part {
                bytes.extend(more);
            }
        }
        bytes
    };
    let read = tokio::time::timeout(net_harness::PATIENCE, read)
        .await
        .expect(frozen);
    assert_eq!(read, b"on the desk");
    drop(person);
    assert_eq!(
        written.load(Ordering::SeqCst),
        0,
        "no unread download finished"
    );
    assert!(
        uploads.iter().all(|upload| !upload.is_finished()),
        "no unread upload finished"
    );
    drop(unread);
    for upload in uploads {
        upload.abort();
    }
    net.shutdown().await.unwrap();
}

/// A channel on `from`'s profile socket addressed to `to`.
async fn person_channel(net: &Net, from: &str, to: &str) -> tonic::transport::Channel {
    let path = net.runtime(from).unwrap().dir().join(node::PROFILE_SOCKET);
    tonic::transport::Endpoint::from_shared(format!(
        "http://{}",
        wire::authority(&host_id(net, to))
    ))
    .unwrap()
    .connect_with_connector(tower::service_fn(move |_| {
        let path = path.clone();
        async move {
            agent_dir::local_socket::connect(&path)
                .await
                .map(hyper_util::rt::TokioIo::new)
        }
    }))
    .await
    .unwrap()
}

/// The median of `times`.
fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

#[tokio::test(flavor = "multi_thread")]
async fn under_loss_a_bulk_transfer_slows_a_small_request_at_most_threefold() {
    // Paired on a LAN routed through the net's gates, so the link's
    // datagrams cross the faults.
    let mut net = Net::start_with(
        Topology::new()
            .host_decl(lan_host("desk", "home"))
            .host_decl(lan_host("laptop", "home")),
        NetOptions {
            gated_lan: true,
            ..options(Arc::new(AtomicBool::new(true)))
        },
    )
    .await
    .unwrap();
    pair(&net, "laptop", "desk").await;
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    net.set_net_faults(
        "laptop",
        net_harness::Faults {
            loss_percent: 2,
            delay: Duration::from_millis(50),
            ..net_harness::Faults::default()
        },
    )
    .unwrap();
    let tunnels = tunnels(&net, "laptop", "desk").await;
    let echo = echo_lines().await;
    let mut alone = Vec::new();
    for _ in 0..9 {
        let started = Instant::now();
        round_trip(&tunnels, echo).await;
        alone.push(started.elapsed());
    }

    // A bulk download that runs for the whole measurement.
    let bulk = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let bulk_port = bulk.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut accepted, _) = bulk.accept().await.unwrap();
        let chunk = vec![3u8; 64 * 1024];
        while accepted.write_all(&chunk).await.is_ok() {}
    });
    let (mut downloading, _pumped) = piped(tunnels.connect("localhost", bulk_port).await.unwrap());
    let received = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counting = received.clone();
    let reader = tokio::spawn(async move {
        let mut buffer = vec![0u8; 64 * 1024];
        while let Ok(read) = downloading.read(&mut buffer).await {
            if read == 0 {
                break;
            }
            counting.fetch_add(read, Ordering::Relaxed);
        }
    });
    until("the bulk transfer to be under way", || async {
        if received.load(Ordering::Relaxed) > 1024 * 1024 {
            Ok(())
        } else {
            Err("not yet".to_owned())
        }
    })
    .await
    .unwrap();
    let mut loaded = Vec::new();
    for _ in 0..9 {
        let started = Instant::now();
        round_trip(&tunnels, echo).await;
        loaded.push(started.elapsed());
    }
    let (alone, loaded) = (median(alone), median(loaded));
    eprintln!(
        "small request alone {alone:?}, beside a bulk transfer {loaded:?} ({} MiB moved)",
        received.load(Ordering::Relaxed) / (1024 * 1024)
    );
    assert!(
        loaded <= alone * 3,
        "beside a bulk transfer a small request took {loaded:?}, against {alone:?} alone"
    );
    reader.abort();
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_id_is_shared_in_one_checkout_and_survives_a_restart() {
    let mut net = start().await;
    let site = net
        .host("desk")
        .unwrap()
        .work
        .with_file_name("repositories")
        .join("site");
    let laptop = net.person("laptop").await.unwrap();
    let desk = laptop.inventory().resolve_host("desk").await.unwrap();
    let mut ids = Vec::new();
    for name in ["lead", "mate"] {
        let agent = laptop
            .host(desk.host_id())
            .agents()
            .create(wire::CreateAgentRequest {
                agent_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
                name: Some(name.to_owned()),
                folder: site.to_string_lossy().into_owned(),
                provider: wire::agents::CLAUDE.into(),
                ..wire::CreateAgentRequest::default()
            })
            .await
            .unwrap();
        ids.push(agent.agent_id);
    }
    let workspace_ids = |net: &Net| {
        let runtime = net.runtime("desk").unwrap();
        let ids = ids.clone();
        async move {
            let mut inventory = runtime
                .subscribe_inventory()
                .await
                .map_err(|error| error.to_string())?;
            let mut found = std::collections::BTreeMap::new();
            loop {
                let event = tokio::time::timeout(net_harness::PATIENCE, inventory.next())
                    .await
                    .map_err(|_| "the inventory did not catch up".to_owned())?
                    .ok_or_else(|| "the inventory ended".to_owned())?;
                match &event.of {
                    Some(wire::inventory_event::Of::Agent(row)) if ids.contains(&row.agent_id) => {
                        if let Some(entry) = wire::experimental::WORKSPACE.get(&row.experimental) {
                            found.insert(row.agent_id.clone(), entry.id);
                        }
                    }
                    Some(wire::inventory_event::Of::CaughtUp(_)) => break,
                    _ => {}
                }
            }
            let found: Vec<String> = ids.iter().filter_map(|id| found.get(id).cloned()).collect();
            if found.len() == ids.len() && found.iter().all(|id| !id.is_empty()) {
                Ok(found)
            } else {
                Err(format!("{found:?}"))
            }
        }
    };
    let before = until("both agents' workspace ids", || workspace_ids(&net))
        .await
        .unwrap();
    assert_eq!(before[0], before[1], "one checkout, one workspace");
    let id = uuid::Uuid::parse_str(&before[0]).expect("a UUID");
    assert_eq!(
        id.to_string(),
        before[0],
        "in its hyphenated lowercase form"
    );

    net.stop_daemon("desk").await.unwrap();
    net.restart_daemon("desk").await.unwrap();
    let after = until("both agents' workspace ids after a restart", || {
        workspace_ids(&net)
    })
    .await
    .unwrap();
    assert_eq!(after, before);
    net.shutdown().await.unwrap();
}

/// The build's `amux`, run as a person on `host` runs it.
fn amux_on(net: &Net, host: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(net.binaries().amux());
    command
        .arg("--config")
        .arg(&net.host(host).unwrap().config)
        .env_remove("AMUX_CONFIG")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    command
}

/// The first line `child` prints, within the net's patience.
async fn first_line(child: &mut tokio::process::Child) -> String {
    use tokio::io::AsyncBufReadExt as _;
    let stdout = child.stdout.as_mut().unwrap();
    let mut line = String::new();
    tokio::time::timeout(
        net_harness::PATIENCE,
        tokio::io::BufReader::new(stdout).read_line(&mut line),
    )
    .await
    .expect("it says where it listens")
    .unwrap();
    line
}

/// The port at the end of `line`'s address.
fn port_in(line: &str) -> u16 {
    line.trim()
        .rsplit(':')
        .next()
        .and_then(|port| port.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("no port in {line:?}"))
}

/// The first of `names` found among the usual install places.
fn installed(names: &[&str]) -> Option<std::path::PathBuf> {
    let places = [
        "/usr/sbin",
        "/usr/bin",
        "/opt/homebrew/sbin",
        "/opt/homebrew/bin",
        "/usr/local/sbin",
        "/usr/local/bin",
    ];
    names.iter().find_map(|name| {
        places
            .iter()
            .map(|place| std::path::Path::new(place).join(name))
            .find(|path| path.exists())
    })
}

/// The promise `amux tunnel` is for: a real `ssh` reaches an SSH server
/// that listens only on the desk's loopback, with `amux tunnel` as its
/// `ProxyCommand`. What it carries is a connection to a listener beside
/// the server, not a command: `sshd` runs a command through the user's
/// login shell, and the account a build host tests as has none. The server
/// runs as this user on a port of its own, so a machine without OpenSSH's
/// server installed skips it.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_ssh_reaches_the_desks_loopback_through_amux_tunnel() {
    let (Some(sshd), Some(ssh), Some(keygen)) = (
        installed(&["sshd"]),
        installed(&["ssh"]),
        installed(&["ssh-keygen"]),
    ) else {
        eprintln!("SKIPPED: OpenSSH's server and client are not installed here");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    for key in ["host", "id"] {
        let made = std::process::Command::new(&keygen)
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(path(key))
            .status()
            .unwrap();
        assert!(made.success());
    }
    std::fs::copy(path("id.pub"), path("authorized_keys")).unwrap();
    let port = closed_port();
    std::fs::write(
        path("sshd_config"),
        format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {}\nAuthorizedKeysFile {}\n\
             PasswordAuthentication no\nKbdInteractiveAuthentication no\nUsePAM no\n\
             StrictModes no\nPidFile {}\n",
            path("host").display(),
            path("authorized_keys").display(),
            path("sshd.pid").display()
        ),
    )
    .unwrap();
    let mut server = tokio::process::Command::new(&sshd)
        .args(["-D", "-e", "-f"])
        .arg(path("sshd_config"))
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    until("sshd to listen", || async {
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .map(drop)
    })
    .await
    .unwrap();

    let greeter = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let greeted = greeter.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = greeter.accept().await {
            let _ = stream
                .write_all(b"on the desk, through amux tunnel\n")
                .await;
        }
    });

    let net = start().await;
    let laptop = net.host("laptop").unwrap();
    let proxy = format!(
        "{} --config {} tunnel desk {port}",
        net.binaries().amux().display(),
        laptop.config.display()
    );
    let said = tokio::process::Command::new(&ssh)
        .args([
            "-F",
            "/dev/null",
            "-o",
            "BatchMode=yes",
            "-o",
            "StrictHostKeyChecking=no",
        ])
        .args([
            "-o",
            "UserKnownHostsFile=/dev/null",
            "-o",
            "LogLevel=ERROR",
            "-i",
        ])
        .arg(path("id"))
        .arg("-o")
        .arg(format!("ProxyCommand={proxy}"))
        .args(["-W", &greeted.to_string(), "desk"])
        .stdin(std::process::Stdio::null())
        .env_remove("AMUX_CONFIG")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let pid = said.id().unwrap();
    let killer = tokio::spawn(async move {
        tokio::time::sleep(net_harness::PATIENCE).await;
        let _ = std::process::Command::new("kill")
            .arg(pid.to_string())
            .status();
    });
    let said = said.wait_with_output().await.unwrap();
    killer.abort();
    assert!(
        said.status.success(),
        "{}",
        String::from_utf8_lossy(&said.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&said.stdout),
        "on the desk, through amux tunnel\n"
    );
    server.start_kill().unwrap();
    let log = server.wait_with_output().await.unwrap();
    assert!(
        String::from_utf8_lossy(&log.stderr).contains("Accepted publickey"),
        "{}",
        String::from_utf8_lossy(&log.stderr)
    );
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn amux_tunnel_joins_stdin_and_stdout_to_a_port_on_the_device() {
    let net = start().await;
    let echo = echo_lines().await;
    let mut child = amux_on(&net, "laptop")
        .args(["tunnel", "desk", &echo.to_string()])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Each answer arrives while stdin is still open, as a protocol that
    // takes turns (SSH's key exchange) needs. The turns end without a
    // newline, which a line-buffered stdout would hold back.
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    for line in [&b"first turn"[..], b"\x00\x01 second turn"] {
        stdin.write_all(line).await.unwrap();
        let mut answer = vec![0u8; line.len()];
        tokio::time::timeout(net_harness::PATIENCE, stdout.read_exact(&mut answer))
            .await
            .expect("answered while stdin is open")
            .unwrap();
        assert_eq!(answer, line);
    }
    drop(stdin);
    let status = tokio::time::timeout(net_harness::PATIENCE, child.wait())
        .await
        .expect("it ends once both sides have")
        .unwrap();
    assert!(status.success(), "{status:?}");
    net.shutdown().await.unwrap();
}

/// The program `amux tunnel` serves, `ssh` say, waits for its output to
/// close: a server gone must end the command though nothing more comes
/// from its stdin, which that program holds open.
#[tokio::test(flavor = "multi_thread")]
async fn amux_tunnel_ends_with_the_device_s_side_while_stdin_is_open() {
    let net = start().await;
    for reset in [false, true] {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        let mut child = amux_on(&net, "laptop")
            .args(["tunnel", "desk", &port.to_string()])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let (mut accepted, _) = server.accept().await.unwrap();
        accepted.write_all(b"bye").await.unwrap();
        let mut said = [0u8; 3];
        child
            .stdout
            .as_mut()
            .unwrap()
            .read_exact(&mut said)
            .await
            .unwrap();
        if reset {
            accepted.set_zero_linger().unwrap();
        }
        drop(accepted);
        let status = tokio::time::timeout(net_harness::PATIENCE, child.wait())
            .await
            .expect("it ends with the device's side")
            .unwrap();
        assert_eq!(status.success(), !reset, "{status:?}");
        drop(stdin);
    }
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn amux_forward_carries_a_plain_tcp_client_to_the_device() {
    let net = start().await;
    let echo = echo_lines().await;
    let local = closed_port();
    let mut child = amux_on(&net, "laptop")
        .args([
            "forward",
            "desk",
            &echo.to_string(),
            "--local-port",
            &local.to_string(),
        ])
        .spawn()
        .unwrap();
    let said = first_line(&mut child).await;
    assert_eq!(
        port_in(said.split(" forwards").next().unwrap()),
        local,
        "{said}"
    );
    let mut client = tokio::net::TcpStream::connect(("127.0.0.1", local))
        .await
        .unwrap();
    client.write_all(b"plain tcp\n").await.unwrap();
    let mut answer = [0u8; 10];
    client.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"plain tcp\n");
    drop(child);
    net.shutdown().await.unwrap();
}

/// Asks the SOCKS5 proxy at `proxy` for `host:port` by name, as a browser
/// does, and answers the reply code and the connection.
async fn socks_connect(proxy: u16, host: &str, port: u16) -> (u8, tokio::net::TcpStream) {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", proxy))
        .await
        .unwrap();
    stream.write_all(&[5, 1, 0]).await.unwrap();
    let mut chosen = [0u8; 2];
    stream.read_exact(&mut chosen).await.unwrap();
    assert_eq!(chosen, [5, 0]);
    let mut request = vec![5, 1, 0, 3, u8::try_from(host.len()).unwrap()];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).await.unwrap();
    let mut reply = [0u8; 10];
    stream.read_exact(&mut reply).await.unwrap();
    (reply[1], stream)
}

#[tokio::test(flavor = "multi_thread")]
async fn amux_forward_socks_opens_what_it_is_asked_for_and_passes_refusals_on() {
    let net = start().await;
    let echo = echo_lines().await;
    let mut child = amux_on(&net, "laptop")
        .args(["forward", "desk", "--socks"])
        .spawn()
        .unwrap();
    let said = first_line(&mut child).await;
    assert!(
        said.starts_with("SOCKS5 proxy for desk listening on 127.0.0.1:"),
        "{said}"
    );
    let proxy = port_in(&said);
    let (code, mut stream) = socks_connect(proxy, "site-ab12.localhost", echo).await;
    assert_eq!(code, 0, "succeeded");
    stream.write_all(b"via socks\n").await.unwrap();
    let mut answer = [0u8; 10];
    stream.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"via socks\n");
    let (code, _) = socks_connect(proxy, "example.com", 80).await;
    assert_eq!(
        code, 2,
        "not allowed: the desk refused a name that is not itself"
    );
    let (code, _) = socks_connect(proxy, "localhost", closed_port()).await;
    assert_eq!(code, 5, "refused: nothing listens there");

    // The proxy's log names every connection, and why one was refused.
    drop(stream);
    child.start_kill().unwrap();
    let output = child.wait_with_output().await.unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        log.contains(&format!("opened site-ab12.localhost:{echo}")),
        "{log}"
    );
    assert!(log.contains("refused example.com:80"), "{log}");
    assert!(log.contains("nothing is listening"), "{log}");
    net.shutdown().await.unwrap();
}
