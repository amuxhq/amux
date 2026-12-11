//! A preview's proxy, as the apps open it: a SOCKS5 listener on this
//! device's loopback that opens what a web view asks for on the workspace's
//! device, keeps its port across suspension, and says in words why a page
//! did not load. The laptop previews the desk, which runs tunnels, and the
//! shed, which does not; test hosts share this machine's loopback, so a
//! server here stands for one on the desk.

use std::sync::Arc;
use std::time::Duration;

use app_runtime::values::PreviewProblemKind;
use app_runtime::{AppRuntime, Wake};
use client::SystemClock;
use net_harness::{HostDecl, Net, NetOptions, Topology};
use node::Launch;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

const PATIENCE: Duration = Duration::from_secs(30);

/// The desk runs tunnels; the shed and the laptop do not.
fn options() -> NetOptions {
    NetOptions {
        launch: Some(Arc::new(|host: &str, launch: &mut Launch| {
            let mut enabled = vec![&settings::experiments::WORKSPACES];
            if host == "desk" {
                enabled.push(&settings::experiments::TUNNELS);
            }
            launch.experiments = settings::experiments::Enabled::of(&enabled);
        })),
        ..NetOptions::default()
    }
}

async fn start() -> Net {
    let topology = Topology::new()
        .host_decl(HostDecl {
            name: "desk".to_owned(),
            ..HostDecl::default()
        })
        .host("shed")
        .host("laptop")
        .link("desk", "laptop")
        .link("shed", "laptop");
    Net::start_with(topology, options()).await.unwrap()
}

/// The app's runtime on the laptop, with its fleet open.
async fn laptop(net: &Net) -> AppRuntime {
    let wake = Arc::new(|_: Wake| {});
    let local = net.host("laptop").unwrap().host_id.as_bytes().to_vec();
    let node = client::Client::in_memory(net.entrance("laptop").unwrap(), client::Surface::Ios);
    let runtime = AppRuntime::open(node, Arc::new(SystemClock), local, wake)
        .await
        .unwrap();
    runtime.fleet_opening();
    runtime
}

fn host_id(net: &Net, name: &str) -> Vec<u8> {
    net.host(name).unwrap().host_id.as_bytes().to_vec()
}

/// Waits until the laptop's fleet says `name` answers tunnels.
async fn until_answers(runtime: &AppRuntime, net: &Net, name: &str) {
    let id = host_id(net, name);
    tokio::time::timeout(PATIENCE, async {
        while !runtime
            .fleet()
            .state()
            .host(&id)
            .is_some_and(|host| host.answers_tunnels())
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{name} never said it answers tunnels"));
}

/// A server on this loopback answering each line with itself.
async fn echo_lines() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut accepted, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let (mut reading, mut writing) = accepted.split();
                let _ = tokio::io::copy(&mut reading, &mut writing).await;
            });
        }
    });
    port
}

/// A port nothing listens on.
fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// A SOCKS5 connect to `host:port` through the proxy on `proxy`, as a web
/// view sends it (the name unresolved): the reply code and the stream.
async fn socks_connect(proxy: u16, host: &str, port: u16) -> std::io::Result<(u8, TcpStream)> {
    let mut stream = TcpStream::connect(("127.0.0.1", proxy)).await?;
    stream.write_all(&[5, 1, 0]).await?;
    let mut chosen = [0u8; 2];
    stream.read_exact(&mut chosen).await?;
    assert_eq!(chosen, [5, 0]);
    let mut request = vec![5, 1, 0, 3, u8::try_from(host.len()).unwrap()];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).await?;
    let mut reply = [0u8; 10];
    stream.read_exact(&mut reply).await?;
    Ok((reply[1], stream))
}

async fn round_trip(stream: &mut TcpStream, line: &[u8]) {
    stream.write_all(line).await.unwrap();
    let mut answer = vec![0u8; line.len()];
    stream.read_exact(&mut answer).await.unwrap();
    assert_eq!(answer, line);
}

/// Waits until a connect through `proxy` succeeds.
async fn until_opens(proxy: u16, port: u16) -> TcpStream {
    tokio::time::timeout(PATIENCE, async {
        loop {
            if let Ok((0, stream)) = socks_connect(proxy, "site-ab12.localhost", port).await {
                return stream;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the preview never opened a connection")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preview_opens_pages_on_its_device_and_keeps_its_port_across_suspension() {
    let net = start().await;
    let runtime = laptop(&net).await;
    until_answers(&runtime, &net, "desk").await;
    let echo = echo_lines().await;
    let proxy = runtime.open_preview(&host_id(&net, "desk")).await.unwrap();
    assert_eq!(runtime.preview_problem(proxy.preview), None);

    let mut page = until_opens(proxy.port, echo).await;
    round_trip(&mut page, b"through the preview\n").await;

    // Each refusal is the SOCKS reply, and the preview says it in words.
    let (code, _) = socks_connect(proxy.port, "example.com", 80).await.unwrap();
    assert_eq!(
        code, 2,
        "not allowed: the desk refused a name that is not itself"
    );
    let problem = runtime.preview_problem(proxy.preview).unwrap();
    assert_eq!(problem.kind, PreviewProblemKind::NotTheDevice);
    assert_eq!(problem.title, "example.com:80 isn't on desk");
    let closed = closed_port();
    let (code, _) = socks_connect(proxy.port, "localhost", closed)
        .await
        .unwrap();
    assert_eq!(code, 5, "refused: nothing listens there");
    let problem = runtime.preview_problem(proxy.preview).unwrap();
    assert_eq!(problem.kind, PreviewProblemKind::NothingListening);
    assert_eq!(
        problem.title,
        format!("Nothing is running on port {closed}")
    );
    // A page that loads again clears it.
    let _again = until_opens(proxy.port, echo).await;
    assert_eq!(runtime.preview_problem(proxy.preview), None);

    // Suspension closes the listener; a connection already open keeps
    // carrying (the links decide when it ends), and resuming binds the
    // same port, which the web view's data store still names. The open
    // connections are marked cut, for the page to load again; asking
    // clears it.
    assert!(!runtime.preview_cut(proxy.preview));
    app_runtime::previews_suspend();
    tokio::time::timeout(PATIENCE, async {
        while TcpStream::connect(("127.0.0.1", proxy.port)).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the listener closed on suspension");
    tokio::time::timeout(PATIENCE, async {
        while !runtime.preview_cut(proxy.preview) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("a suspension with connections open marked them cut");
    assert!(!runtime.preview_cut(proxy.preview), "asking cleared it");
    round_trip(&mut page, b"held while suspended\n").await;
    app_runtime::previews_resume();
    let mut resumed = until_opens(proxy.port, echo).await;
    round_trip(&mut resumed, b"same port after resuming\n").await;

    // Closing the preview ends what is open and frees its port.
    runtime.close_preview(proxy.preview);
    let ended = tokio::time::timeout(PATIENCE, resumed.read(&mut [0u8; 1]))
        .await
        .expect("an open connection ended with the preview");
    assert!(!matches!(ended, Ok(1..)), "{ended:?}");
    tokio::time::timeout(PATIENCE, async {
        while TcpStream::connect(("127.0.0.1", proxy.port)).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the listener closed with the preview");
    assert_eq!(runtime.preview_problem(proxy.preview), None);
}

/// Connects through `proxy` until the preview's problem is `kind`.
async fn until_problem(
    runtime: &AppRuntime,
    proxy: &app_runtime::values::PreviewProxy,
    port: u16,
    kind: PreviewProblemKind,
) -> app_runtime::values::PreviewProblem {
    tokio::time::timeout(PATIENCE, async {
        loop {
            if let Ok((code, _)) = socks_connect(proxy.port, "site-ab12.localhost", port).await {
                assert_ne!(code, 0, "nothing should open");
            }
            if let Some(problem) = runtime.preview_problem(proxy.preview)
                && problem.kind == kind
            {
                return problem;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "never {kind:?}; last {:?}",
            runtime.preview_problem(proxy.preview)
        )
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preview_says_when_its_device_has_tunnels_off_or_cannot_be_reached() {
    let mut net = start().await;
    let runtime = laptop(&net).await;
    until_answers(&runtime, &net, "desk").await;
    let echo = echo_lines().await;

    let shed = runtime.open_preview(&host_id(&net, "shed")).await.unwrap();
    let off = until_problem(&runtime, &shed, echo, PreviewProblemKind::TunnelsOff).await;
    assert_eq!(off.title, "Previews are off on shed");

    let desk = runtime.open_preview(&host_id(&net, "desk")).await.unwrap();
    let mut page = until_opens(desk.port, echo).await;
    round_trip(&mut page, b"before the desk stops\n").await;
    net.stop_daemon("desk").await.unwrap();
    let gone = until_problem(&runtime, &desk, echo, PreviewProblemKind::Unreachable).await;
    assert_eq!(gone.title, "desk can't be reached");
}
