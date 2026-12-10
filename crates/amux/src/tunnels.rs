//! `amux tunnel` and `amux forward`: TCP connections to ports on a paired
//! device's loopback, from this machine, under the tunnels experiment on
//! that device.
//!
//! Each is a front end on the client's tunnels: stdin and stdout joined to
//! one connection, a local port forwarded to one port there, or a SOCKS5
//! listener that opens whatever it is asked for there. The device decides
//! what means itself; nothing here checks a name.

use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use client::tunnels::{Observer, Opened, Tunnels, Watch};
use tokio::net::TcpListener;

/// Tunnels to the device named `device`, as this profile knows it.
async fn tunnels_to(client: &client::Client, device: &str) -> Result<(Tunnels, String)> {
    let host = client
        .inventory()
        .resolve_host(device)
        .await
        .map_err(|error| anyhow!("{error}"))?;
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
        Some(wire::ErrorCode::Unimplemented) => format!(
            "{device} does not answer tunnels: switch the tunnels experiment on there, in \
             Settings or with amux config set experiments.enabled '[\"tunnels\"]' (listing any \
             others it runs)"
        ),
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
    let stdio = tokio::io::join(tokio::io::stdin(), tokio::io::stdout());
    connection
        .pump(stdio)
        .await
        .map_err(|error| anyhow!("the connection to {name} ended: {error}"))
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
