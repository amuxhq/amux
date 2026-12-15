//! A preview's proxy, carried by the driver as the core asks: it listens on
//! this device's loopback, opens what is sent through it on the workspace's
//! device, says when a connection failed and when one opened again, and
//! stops listening when it is closed. The laptop previews the desk, which
//! runs tunnels; test hosts share this machine's loopback, so a server here
//! stands for one on the desk.

use std::sync::Arc;
use std::time::{Duration, Instant};

use app_core::kit::{Effect, Input, Output, ProxySaid};
use app_driver::{Driver, Wake};
use client::{Client, Installation, Surface, SystemClock};
use net_harness::{Net, NetOptions, Topology};
use node::Launch;
use patience::PATIENCE;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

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

/// A SOCKS5 connect to `host:port` through the proxy on `proxy`, as a web
/// view sends it (the name unresolved): the reply code and the stream.
async fn socks_connect(proxy: u16, host: &str, port: u16) -> std::io::Result<(u8, TcpStream)> {
    let mut stream = TcpStream::connect(("127.0.0.1", proxy)).await?;
    stream.write_all(&[5, 1, 0]).await?;
    let mut chosen = [0u8; 2];
    stream.read_exact(&mut chosen).await?;
    let mut request = vec![5, 1, 0, 3, u8::try_from(host.len()).unwrap()];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).await?;
    let mut reply = [0u8; 10];
    stream.read_exact(&mut reply).await?;
    Ok((reply[1], stream))
}

/// What the driver posted of the proxy, waiting until it has something.
async fn said(driver: &Driver<()>) -> Vec<ProxySaid> {
    let start = Instant::now();
    loop {
        let came = driver.poll().into_iter().filter_map(|input| match input {
            Input::Proxy { proxy: 1, said } => Some(said),
            _ => None,
        });
        let came: Vec<ProxySaid> = came.collect();
        if !came.is_empty() {
            return came;
        }
        assert!(start.elapsed() < PATIENCE, "the proxy said nothing");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_driver_carries_a_previews_proxy_to_its_device_and_closes_it() {
    let topology = Topology::new()
        .host("desk")
        .host("laptop")
        .link("desk", "laptop");
    let net = Net::start_with(topology, options()).await.unwrap();
    let laptop = net.host("laptop").unwrap();
    let entrance = std::sync::Mutex::new(net.entrance("laptop").unwrap());
    let channel = client::local_channel(&laptop.front_door).await.unwrap();
    let installation = Installation::in_memory(channel, Surface::Ios, move |_| {
        let entrance = entrance.lock().unwrap().clone();
        Ok(Client::in_memory(entrance, Surface::Ios))
    });
    let driver = Driver::<()>::new(
        installation,
        tokio::runtime::Handle::current(),
        Arc::new(SystemClock),
        Wake::new(),
    );
    let desk = net.host("desk").unwrap().host_id.as_bytes().to_vec();
    let open = Effect::OpenProxy {
        proxy: 1,
        profile: laptop.profile.as_bytes().to_vec(),
        host: desk,
    };
    assert_eq!(
        driver.carry(Output::Effect(open)),
        None,
        "never the platform's"
    );
    let [ProxySaid::Listening(port)] = said(&driver).await[..] else {
        panic!("the proxy listens");
    };

    // The desk opens what it is sent until its link is up; a refusal is
    // said before that.
    let echo = echo_lines().await;
    let start = Instant::now();
    let mut page = loop {
        if let Ok((0, stream)) = socks_connect(port, "site-ab12.localhost", echo).await {
            break stream;
        }
        assert!(start.elapsed() < PATIENCE, "the preview never opened");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    page.write_all(b"through the preview\n").await.unwrap();
    let mut answer = [0u8; 20];
    page.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"through the preview\n");
    let _ = driver.poll();

    let (code, _) = socks_connect(port, "example.com", 80).await.unwrap();
    assert_eq!(code, 2, "the desk refused a name that is not itself");
    let [
        ProxySaid::Failed {
            host,
            port: 80,
            refused: Some(_),
        },
    ] = &said(&driver).await[..]
    else {
        panic!("the refusal is said");
    };
    assert_eq!(host, "example.com");
    let (code, _) = socks_connect(port, "localhost", echo).await.unwrap();
    assert_eq!(code, 0);
    assert_eq!(said(&driver).await, vec![ProxySaid::Opened]);

    // Closed, it listens no more.
    driver.carry(Output::Effect(Effect::CloseProxy { proxy: 1 }));
    let start = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
        assert!(start.elapsed() < PATIENCE, "the proxy kept listening");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
