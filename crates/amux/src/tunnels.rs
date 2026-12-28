//! `amux tunnel` and `amux forward`: TCP connections to ports on a paired
//! device's loopback, from this machine.
//!
//! Each is a front end on the client's tunnels: stdin and stdout joined to
//! one connection, a local port forwarded to one port there, or a SOCKS5
//! listener that opens whatever it is asked for there. The device decides
//! what means itself; nothing here checks a name.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use anyhow::{Context as _, Result, anyhow};
use client::tunnels::{Observer, Opened, Tunnels, Watch};
use tokio::io::{AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpListener;

/// Tunnels to the device named `device`, as this profile knows it, or to the
/// one the agent of that name is on: a sandbox is its agent's, and several
/// have one name.
async fn tunnels_to(client: &client::Client, device: &str) -> Result<(Tunnels, String)> {
    let inventory = client.inventory();
    let host = match inventory.resolve_host(device).await {
        Ok(host) => host,
        Err(error) => {
            let agent = inventory.resolve_agent(device).await.ok();
            let agent = agent.ok_or_else(|| anyhow!("{error}"))?;
            let id = uuid::Uuid::from_slice(&agent.host_id)?.to_string();
            let host = inventory.resolve_host(&id).await;
            host.map_err(|error| anyhow!("{error}"))?
        }
    };
    let name = host
        .host
        .as_ref()
        .map(|host| host.name.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| device.to_owned());
    let tunnels = client
        .tunnels(host.host_id())
        .map_err(|error| anyhow!("{error}"))?;
    Ok((tunnels, name))
}

/// What a refused connection says, in words a developer can act on.
fn refusal(error: &client::RpcError, device: &str) -> String {
    match error.code() {
        Some(wire::ErrorCode::Unimplemented) => format!("{device} does not answer tunnels"),
        _ => error.to_string(),
    }
}

/// `amux tunnel <device> <port>`: stdin and stdout joined to one
/// connection to `port` on the device, as `ssh -o ProxyCommand` wants.
pub async fn tunnel(client: &client::Client, device: &str, port: u16) -> Result<()> {
    let (tunnels, name) = tunnels_to(client, device).await?;
    let connection = tunnels
        .connect("localhost", port)
        .await
        .map_err(|error| anyhow!(refusal(&error, &name)))?;
    let ended = tokio_util::sync::CancellationToken::new();
    let stdio = tokio::io::join(
        stdin(),
        Stdout {
            out: tokio::io::stdout(),
            ended: ended.clone(),
        },
    );
    tokio::select! {
        biased;
        pumped = connection.pump(stdio) => {
            pumped.map_err(|error| anyhow!("the connection to {name} ended: {error}"))
        }
        () = ended.cancelled() => Ok(()),
    }
}

/// This process's stdin, read on a thread of its own. Tokio's is read by
/// the runtime, which waits for a read under way before it goes, so a
/// connection that ended would hold the command until the next keystroke.
fn stdin() -> tokio::io::DuplexStream {
    let (mut writing, reading) = tokio::io::duplex(64 * 1024);
    let runtime = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(read @ 1..) = std::io::Read::read(&mut stdin, &mut buffer) {
            if runtime
                .block_on(writing.write_all(&buffer[..read]))
                .is_err()
            {
                return;
            }
        }
    });
    reading
}

/// This process's stdout, which says when the device's side has finished.
/// Nothing but the process ending closes a stdout, and the program reading
/// it (`ssh`) waits for that, so the command ends there.
struct Stdout {
    out: tokio::io::Stdout,
    ended: tokio_util::sync::CancellationToken,
}

impl AsyncWrite for Stdout {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.out).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.out).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let flushed = Pin::new(&mut self.out).poll_flush(cx);
        if flushed.is_ready() {
            self.ended.cancel();
        }
        flushed
    }
}

/// Prints each connection a listener opens on stderr: what it asked for,
/// and why the device refused it. A test reads it as the proxy's log.
fn printing(device: String) -> Observer {
    Arc::new(move |opened: Opened| match &opened.outcome {
        Ok(()) => eprintln!("opened {}:{}", opened.host, opened.port),
        Err(error) => eprintln!(
            "refused {}:{}: {}",
            opened.host,
            opened.port,
            refusal(error, &device)
        ),
    })
}

/// A listener on this machine's loopback at `wanted`, or at `fallback`
/// when it is free and nothing was asked for, or wherever the system
/// picks.
async fn listen(wanted: Option<u16>, fallback: Option<u16>) -> Result<TcpListener> {
    if let Some(port) = wanted {
        return TcpListener::bind(("127.0.0.1", port))
            .await
            .with_context(|| format!("port {port} on this machine is taken"));
    }
    if let Some(port) = fallback
        && let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await
    {
        return Ok(listener);
    }
    Ok(TcpListener::bind(("127.0.0.1", 0)).await?)
}

/// `amux forward <device> <port>`: this machine's `local_port`, or the
/// same number when free, forwarded to `port` on the device, until
/// interrupted.
pub async fn forward(
    client: &client::Client,
    device: &str,
    port: u16,
    local_port: Option<u16>,
) -> Result<()> {
    let (tunnels, name) = tunnels_to(client, device).await?;
    let listener = listen(local_port, Some(port)).await?;
    let local = listener.local_addr()?.port();
    println!("http://localhost:{local} forwards to localhost:{port} on {name}");
    let failed = client::tunnels::forward(
        listener,
        tunnels,
        "localhost".to_owned(),
        port,
        Watch::new(printing(name)),
    )
    .await;
    Err(anyhow!("the listener on port {local} failed: {failed}"))
}

/// `amux forward <device> --socks`: a SOCKS5 proxy on this machine that
/// opens every connection it is asked for on the device, until
/// interrupted. A browser told to proxy names under `.localhost` through
/// it sees the device's servers at those names, every port included.
pub async fn socks(client: &client::Client, device: &str, local_port: Option<u16>) -> Result<()> {
    let (tunnels, name) = tunnels_to(client, device).await?;
    let listener = listen(local_port, None).await?;
    let local = listener.local_addr()?;
    println!("SOCKS5 proxy for {name} listening on {local}");
    let failed = client::tunnels::socks(listener, tunnels, Watch::new(printing(name))).await;
    Err(anyhow!("the proxy's listener on {local} failed: {failed}"))
}
