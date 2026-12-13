//! Pairing as a person runs it: the SSH identity exchange, the QR code's
//! payload, and where an ask to pair is taken from. The exchange itself is
//! the profile's core's (`daemon_core::pairing`).

pub mod qr;
pub mod ssh;

use std::net::IpAddr;

/// Whether a device at `ip` may ask this one to pair: on this machine, on
/// this network or over Tailscale. It keeps strangers from bothering a
/// machine with a public address, and is not what makes pairing safe:
/// hotel Wi-Fi is a private network too.
pub fn may_ask_from(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            ip.is_private() || ip.is_link_local() || ip.is_loopback() || qr::is_tailscale(&ip)
        }
        // Tailscale's IPv6 addresses are unique local ones.
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_loopback(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_are_taken_from_near_addresses_only() {
        for near in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.9",
            "192.168.1.4",
            "169.254.7.7",
            "100.101.102.103",
            "::1",
            "fe80::1",
            "fd7a:115c:a1e0::1",
            "::ffff:192.168.1.4",
        ] {
            assert!(may_ask_from(near.parse().unwrap()), "{near}");
        }
        for far in [
            "8.8.8.8",
            "172.32.0.1",
            "100.128.0.1",
            "2a01:4f8::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!may_ask_from(far.parse().unwrap()), "{far}");
        }
    }
}
