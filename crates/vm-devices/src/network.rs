//! What a program inside says to have a connection opened for it on the Mac,
//! and what may be reached so.
//!
//! It dials [`PORT`] once for each connection or exchange of datagrams, and
//! says a [`Wanted`]. It hears one byte, a [`Reached`]. Then come the bytes
//! of the connection, or datagrams, each after its length in two bytes, the
//! larger first. A machine keeps what runs inside through an update of amux,
//! so a change to any of this changes [`crate::VERSION`].

use std::net::Ipv4Addr;

/// The port of the Mac's that opens connections.
pub const PORT: u32 = 1027;
/// The address inside of whatever answers for names. Nobody has it: the Mac
/// asks who it asks itself.
pub const NAMES: Ipv4Addr = Ipv4Addr::new(10, 213, 0, 1);
/// The machine's own address, for every connection it makes.
pub const OWN: Ipv4Addr = Ipv4Addr::new(10, 213, 0, 2);

/// The length of a [`Wanted`].
pub const WANTED: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Connection,
    Datagrams,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub kind: Kind,
    pub address: Ipv4Addr,
    pub port: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reached {
    Yes = 0,
    Refused = 1,
    /// Nobody answers, or it isn't for a machine to reach.
    No = 2,
}

impl Wanted {
    pub fn to_bytes(self) -> [u8; WANTED] {
        let mut bytes = [0; WANTED];
        bytes[0] = match self.kind {
            Kind::Connection => 1,
            Kind::Datagrams => 2,
        };
        bytes[2..4].copy_from_slice(&self.port.to_be_bytes());
        bytes[4..].copy_from_slice(&self.address.octets());
        bytes
    }

    pub fn from_bytes(bytes: [u8; WANTED]) -> Option<Self> {
        let [kind, 0, high, low, a, b, c, d] = bytes else {
            return None;
        };
        Some(Wanted {
            kind: match kind {
                1 => Kind::Connection,
                2 => Kind::Datagrams,
                _ => return None,
            },
            port: u16::from_be_bytes([high, low]),
            address: Ipv4Addr::new(a, b, c, d),
        })
    }

    /// Whether it asks for names, which the Mac's own resolver answers.
    pub fn is_for_names(&self) -> bool {
        self.address == NAMES && self.port == 53
    }

    /// Whether a machine may reach it: the internet, and nothing that is
    /// only there for the Mac or its network.
    pub fn is_allowed(&self) -> bool {
        self.is_for_names() || (is_internet(self.address) && self.port != 0)
    }
}

/// Everything but what is set apart for something else (IANA's registry of
/// special-purpose addresses).
fn is_internet(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    let is_set_apart = match a {
        0 | 10 | 127 | 224.. => true,
        100 => b & 0xc0 == 64,
        169 => b == 254,
        172 => b & 0xf0 == 16,
        192 => b == 168 || (b == 0 && (c == 0 || c == 2)) || (b == 88 && c == 99),
        198 => b & 0xfe == 18 || (b == 51 && c == 100),
        203 => b == 0 && c == 113,
        _ => false,
    };
    !is_set_apart
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_reaches_the_internet_and_nothing_nearer() {
        let is_allowed = |address: &str, port| {
            let address = address.parse().unwrap();
            let kind = Kind::Connection;
            Wanted {
                kind,
                address,
                port,
            }
            .is_allowed()
        };
        for address in [
            "1.1.1.1",
            "140.82.121.4",
            "172.15.0.1",
            "172.32.0.1",
            "192.0.1.1",
        ] {
            assert!(is_allowed(address, 443), "{address}");
        }
        for address in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "100.127.9.9",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "198.18.0.1",
            "224.0.0.251",
            "255.255.255.255",
        ] {
            assert!(!is_allowed(address, 443), "{address}");
        }
        assert!(is_allowed("10.213.0.1", 53));
        assert!(!is_allowed("10.213.0.1", 80));
    }

    #[test]
    fn what_is_wanted_is_read_as_it_was_said() {
        let wanted = Wanted {
            kind: Kind::Datagrams,
            address: Ipv4Addr::new(9, 9, 9, 9),
            port: 443,
        };
        assert_eq!(Wanted::from_bytes(wanted.to_bytes()), Some(wanted));
        assert_eq!(Wanted::from_bytes([3, 0, 0, 1, 1, 1, 1, 1]), None);
    }
}
