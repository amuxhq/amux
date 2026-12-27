//! The Mac's end of one of the machine's connections: a program's socket, or
//! something on the internet.

use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv6Addr, Shutdown, SocketAddr, SocketAddrV6, TcpStream, UdpSocket};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;

use socket2::{Domain, Protocol, Socket, Type};
use vm_devices::network::{Kind, Reached, Wanted};

/// The longest datagram there is, and its length before it.
const DATAGRAM: usize = 2 + (64 << 10);

pub enum Far {
    Program(UnixStream),
    Internet(TcpStream),
    Datagrams(Datagrams),
}

pub struct Datagrams {
    socket: UdpSocket,
    /// A datagram on its way in, and how much of it was passed on; and what
    /// there is so far of one on its way out.
    coming: Vec<u8>,
    passed: usize,
    going: Vec<u8>,
}

impl Far {
    /// Starts to reach what is wanted. Whether it is reached shows later:
    /// [`Self::reached`].
    pub fn open(wanted: &Wanted) -> io::Result<Self> {
        if !wanted.is_allowed() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let to = if wanted.is_for_names() {
            who_knows_names()?
        } else {
            SocketAddr::new(IpAddr::V4(wanted.address), wanted.port)
        };
        match wanted.kind {
            Kind::Connection => {
                let socket =
                    Socket::new(Domain::for_address(to), Type::STREAM, Some(Protocol::TCP))?;
                socket.set_nonblocking(true)?;
                socket.set_tcp_nodelay(true)?;
                match socket.connect(&to.into()) {
                    Err(error) if error.raw_os_error() != Some(libc::EINPROGRESS) => Err(error),
                    _ => Ok(Far::Internet(socket.into())),
                }
            }
            Kind::Datagrams => {
                let any = match to {
                    SocketAddr::V4(_) => SocketAddr::from(([0, 0, 0, 0], 0)),
                    SocketAddr::V6(_) => SocketAddr::from(([0_u16; 8], 0)),
                };
                let socket = UdpSocket::bind(any)?;
                socket.set_nonblocking(true)?;
                socket.connect(to)?;
                Ok(Far::Datagrams(Datagrams {
                    socket,
                    coming: Vec::new(),
                    passed: 0,
                    going: Vec::new(),
                }))
            }
        }
    }

    /// Whether it was reached, once that is known.
    pub fn reached(&self) -> Option<Reached> {
        let Far::Internet(stream) = self else {
            return Some(Reached::Yes);
        };
        match stream.take_error() {
            Ok(None) => stream.peer_addr().is_ok().then_some(Reached::Yes),
            Ok(Some(error)) | Err(error) => Some(why(&error)),
        }
    }

    /// Nothing more goes this way. Datagrams have no such thing.
    pub fn end(&self) {
        let _ = match self {
            Far::Program(stream) => stream.shutdown(Shutdown::Write),
            Far::Internet(stream) => stream.shutdown(Shutdown::Write),
            Far::Datagrams(_) => Ok(()),
        };
    }

    /// Whether it has no more to say once nothing more is said to it.
    pub fn ends_with_us(&self) -> bool {
        matches!(self, Far::Datagrams(_))
    }
}

pub fn why(error: &io::Error) -> Reached {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => Reached::Refused,
        _ => Reached::No,
    }
}

impl AsRawFd for Far {
    fn as_raw_fd(&self) -> RawFd {
        match self {
            Far::Program(stream) => stream.as_raw_fd(),
            Far::Internet(stream) => stream.as_raw_fd(),
            Far::Datagrams(all) => all.socket.as_raw_fd(),
        }
    }
}

impl Read for Far {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        match self {
            Far::Program(stream) => stream.read(into),
            Far::Internet(stream) => stream.read(into),
            Far::Datagrams(all) => all.read(into),
        }
    }
}

impl Write for Far {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        match self {
            Far::Program(stream) => stream.write(from),
            Far::Internet(stream) => stream.write(from),
            Far::Datagrams(all) => all.write(from),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Datagrams {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.passed == self.coming.len() {
            self.passed = 0;
            self.coming.resize(DATAGRAM, 0);
            let received = loop {
                match self.socket.recv(&mut self.coming[2..]) {
                    // Nobody was there for one sent before. Another may find
                    // somebody.
                    Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {}
                    received => break received,
                }
            };
            let length = match received {
                Ok(length) => length,
                Err(error) => {
                    self.coming.clear();
                    return Err(error);
                }
            };
            let count = u16::try_from(length).expect("a datagram's length is so written");
            self.coming[..2].copy_from_slice(&count.to_be_bytes());
            self.coming.truncate(2 + length);
        }
        let rest = &self.coming[self.passed..];
        let count = rest.len().min(into.len());
        into[..count].copy_from_slice(&rest[..count]);
        self.passed += count;
        Ok(count)
    }

    /// Takes everything: a datagram there is no room for is lost, as it is
    /// anywhere.
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        let mut rest = from;
        while !rest.is_empty() {
            let wants = match self.going[..] {
                [high, low, ..] => 2 + usize::from(u16::from_be_bytes([high, low])),
                _ => 2,
            };
            let count = (wants - self.going.len()).min(rest.len());
            self.going.extend_from_slice(&rest[..count]);
            rest = &rest[count..];
            if self.going.len() == wants && (wants > 2 || self.going == [0, 0]) {
                let _ = self.socket.send(&self.going[2..]);
                self.going.clear();
            }
        }
        Ok(from.len())
    }
}

/// Whom the Mac asks for names now, which moves with the network it is on.
fn who_knows_names() -> io::Result<SocketAddr> {
    let known = fs::read_to_string("/etc/resolv.conf")?;
    known
        .lines()
        .filter_map(|line| line.strip_prefix("nameserver "))
        .find_map(|address| resolver(address.trim()))
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// An address, which for one on the network itself names the way there:
/// `fe80::1%en0`.
fn resolver(said: &str) -> Option<SocketAddr> {
    let Some((address, way)) = said.split_once('%') else {
        return Some(SocketAddr::new(said.parse().ok()?, 53));
    };
    let address: Ipv6Addr = address.parse().ok()?;
    let way = std::ffi::CString::new(way).ok()?;
    // SAFETY: it reads the name while it is called.
    let way = unsafe { libc::if_nametoindex(way.as_ptr()) };
    (way != 0).then(|| SocketAddrV6::new(address, 53, 0, way).into())
}
