//! Closes the connections of a sandbox's programs around its sleep.
//!
//! The other end, or something on the way, drops a connection nobody answers
//! on for some minutes, and a machine that stands still hears nothing of it.
//! What a program then sends goes nowhere: Linux sends it again for up to a
//! quarter of an hour before it tells the program, and an agent hangs for as
//! long. A program whose connection was closed makes another at once.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

const WITHIN: Duration = Duration::from_secs(5);

/// Closes what this machine's programs have open to anywhere outside it. Not
/// amux's own links, which it closes itself so that the other end hears of it.
pub(super) async fn close() {
    // A pretend machine's connections are those of the computer it is on.
    #[cfg(any(test, feature = "testing"))]
    if super::disk() != std::path::Path::new("/") {
        return;
    }
    let Some(listed) = ss(&["-Htnp", "state", "established"]).await else {
        return;
    };
    let ports = to_close(&listed, std::process::id());
    if ports.is_empty() {
        return;
    }
    let ports: Vec<_> = ports
        .iter()
        .map(|port| format!("sport = :{port}"))
        .collect();
    let which = format!("( {} )", ports.join(" or "));
    // It lists those it closed, and none where the kernel can't.
    let closed = ss(&["-HtnK", "state", "established", &which]).await;
    let closed = closed.map_or(0, |closed| closed.lines().count());
    tracing::info!(closed, of = ports.len(), "closed the programs' connections");
}

/// The ports here of the connections to close, of those `ss` lists.
fn to_close(listed: &str, own: u32) -> Vec<u16> {
    let own = format!("pid={own},");
    let port = |line: &str| {
        let mut parts = line.split_whitespace().skip(2);
        let here: SocketAddr = parts.next()?.parse().ok()?;
        let there: SocketAddr = parts.next()?.parse().ok()?;
        (is_outside(there.ip()) && !line.contains(&own)).then_some(here.port())
    };
    listed.lines().filter_map(port).collect()
}

/// Whether `there` is no program on this machine, nor a container on it: both
/// ends of those slept, and go on.
fn is_outside(there: IpAddr) -> bool {
    match there.to_canonical() {
        IpAddr::V4(there) => !(there.is_loopback() || there.is_private() || there.is_link_local()),
        IpAddr::V6(there) => {
            !(there.is_loopback() || there.is_unique_local() || there.is_unicast_link_local())
        }
    }
}

async fn ss(args: &[&str]) -> Option<String> {
    let ran = tokio::process::Command::new("ss")
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(WITHIN, ran).await {
        Ok(Ok(ran)) if ran.status.success() => {
            Some(String::from_utf8_lossy(&ran.stdout).into_owned())
        }
        other => {
            tracing::warn!(?other, "the programs' connections could not be closed");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_programs_have_open_to_elsewhere_is_closed() {
        let listed = r#"
0      0      172.16.0.2:41234     160.79.104.10:443  users:(("claude",pid=812,fd=23))
0      0      172.16.0.2:41240     34.120.195.249:443
0      3320   [2001:db8::2]:41250  [2606:4700::6810:1]:443 users:(("node",pid=9,fd=20))
0      0      172.16.0.2:41260     109.109.166.84:19053 users:(("amux",pid=7,fd=9))
0      0      127.0.0.1:41270      127.0.0.1:5432 users:(("node",pid=9,fd=21))
0      0      [::ffff:127.0.0.1]:3000 [::ffff:127.0.0.1]:41280 users:(("node",pid=9,fd=22))
0      0      172.17.0.1:41290     172.17.0.2:5432 users:(("node",pid=9,fd=23))
"#;
        assert_eq!(to_close(listed, 7), [41234, 41240, 41250]);
    }
}
